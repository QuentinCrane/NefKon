package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlin.math.abs

internal data class ManualMaskRequest(val layer: Int? = null, val component: Int? = null)

@Composable
internal fun ManualMaskDialog(
    p: Photo, lib: Library, edit: Recipe, request: ManualMaskRequest, initial: DesktopMaskComponent?,
    onConfirmed: (ManualMaskGeometry, MaskCombine) -> Unit, onDismiss: () -> Unit
) {
    var draft by remember(p.key, request) { mutableStateOf(initial?.let { ManualMaskGeometry.from(it) } ?: ManualMaskGeometry(ManualMaskKind.Linear)) }
    var combine by remember(p.key, request) { mutableStateOf(MaskCombine.entries.firstOrNull { it.wire == initial?.operation } ?: MaskCombine.Add) }
    var sourceFrame by remember(p.key) { mutableStateOf<SmartMaskSource?>(null) }
    val bitmap=sourceFrame?.bitmap
    var error by remember(p.key) { mutableStateOf(false) }
    val geometryActive=draft.kind!=ManualMaskKind.ColorRange && draft.kind!=ManualMaskKind.Luminance
    LaunchedEffect(p.key,geometryActive) {
        if(geometryActive && bitmap==null) {
            error=false
            try { sourceFrame=lib.studio.smartMaskSource(p) }
            catch (e: CancellationException) { throw e }
            catch (_: Exception) { error = true }
        }
    }
    val source = bitmap
    val owner=sourceFrame
    DisposableEffect(owner) { onDispose { owner?.close() } }
    val mode by lib.developMode.collectAsState()
    var colorFrame by remember(p.key,edit,mode) { mutableStateOf<MaskColorFrame?>(null) }
    var colorError by remember(p.key,edit,mode) { mutableStateOf(false) }
    LaunchedEffect(p.key,edit,mode,draft.kind==ManualMaskKind.ColorRange) {
        if(draft.kind==ManualMaskKind.ColorRange && colorFrame==null) {
            colorError=false
            try { colorFrame=lib.studio.maskColorFrame(p,edit,mode) }
            catch(e: CancellationException) { throw e }
            catch(_:Exception) { colorError=true }
        }
    }
    AlertDialog(
        onDismissRequest = onDismiss, shape = menuShape,
        title = { Text(when { request.component != null -> "编辑蒙版组件"; request.layer != null -> "组合蒙版"; else -> "新建手动蒙版" }) },
        text = {
            Column(Modifier.fillMaxWidth().heightIn(max = 500.dp).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                ManualMaskKind.entries.chunked(2).forEach { kinds ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        kinds.forEach { kind ->
                            DeskTab(kind.title, active=draft.kind==kind) {
                                draft=draft.copy(kind=kind, radiusX=if(kind==ManualMaskKind.Brush) draft.radiusX.coerceAtMost(.5f) else draft.radiusX)
                            }
                        }
                    }
                }
                if (request.layer != null || request.component != null) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        MaskCombine.entries.forEach { op ->
                            DeskTab(op.title, active=combine==op) { combine=op }
                        }
                    }
                }
                if(draft.kind!=ManualMaskKind.Luminance && draft.kind!=ManualMaskKind.ColorRange) {
                    if(source!=null) ManualMaskCanvas(source,draft) { draft=it }
                    else if(!error) LinearProgressIndicator(Modifier.fillMaxWidth())
                    else Text("预览暂不可用，可使用下方坐标调整", color=muted, fontSize=12.sp)
                    Text(if(draft.kind==ManualMaskKind.Radial) "在原图预览上由中心向外拖动" else "在原图预览上从起点拖至终点",color=muted,fontSize=12.sp)
                    FloatParam("起点 X",draft.start.x*100,0f..100f,1f,0,"%",null) { draft=draft.copy(start=draft.start.copy(x=it/100)) }
                    FloatParam("起点 Y",draft.start.y*100,0f..100f,1f,0,"%",null) { draft=draft.copy(start=draft.start.copy(y=it/100)) }
                    if(draft.kind!=ManualMaskKind.Radial) {
                        FloatParam("终点 X",draft.end.x*100,0f..100f,1f,0,"%",null) { draft=draft.copy(end=draft.end.copy(x=it/100)) }
                        FloatParam("终点 Y",draft.end.y*100,0f..100f,1f,0,"%",null) { draft=draft.copy(end=draft.end.copy(y=it/100)) }
                    }
                }
                if(draft.kind==ManualMaskKind.Radial) {
                    FloatParam("横向半径",draft.radiusX*100,1f..200f,1f,0,"%",null) { draft=draft.copy(radiusX=it/100) }
                    FloatParam("纵向半径",draft.radiusY*100,1f..200f,1f,0,"%",null) { draft=draft.copy(radiusY=it/100) }
                }
                if(draft.kind==ManualMaskKind.Brush) {
                    FloatParam("画笔半径",draft.radiusX.coerceAtMost(.5f)*100,1f..50f,1f,0,"%",null) { draft=draft.copy(radiusX=it/100) }
                    FloatParam("流量",draft.flow*100,0f..100f,1f,0,"%",null) { draft=draft.copy(flow=it/100) }
                }
                if(draft.kind==ManualMaskKind.Luminance) {
                    FloatParam("最低亮度",draft.low*100,0f..100f,1f,0,"%",null) { draft=draft.copy(low=(it/100).coerceAtMost(draft.high)) }
                    FloatParam("最高亮度",draft.high*100,0f..100f,1f,0,"%",null) { draft=draft.copy(high=(it/100).coerceAtLeast(draft.low)) }
                }
                if(draft.kind==ManualMaskKind.ColorRange) {
                    val frame=colorFrame
                    if(frame!=null) ColorRangePicker(frame) { draft=draft.copy(target=it) }
                    else if(!colorError) LinearProgressIndicator(Modifier.fillMaxWidth())
                    else Text("取色预览暂不可用，可直接设置目标颜色",color=muted,fontSize=12.sp)
                    Row(verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(8.dp)) {
                        Box(Modifier.size(28.dp).background(Color(draft.target.r,draft.target.g,draft.target.b),menuShape))
                        Text("目标颜色 · 点击照片取样",color=muted,fontSize=12.sp)
                    }
                    FloatParam("红色",draft.target.r*100,0f..100f,.1f,1,"%",null) { draft=draft.copy(target=draft.target.copy(r=it/100)) }
                    FloatParam("绿色",draft.target.g*100,0f..100f,.1f,1,"%",null) { draft=draft.copy(target=draft.target.copy(g=it/100)) }
                    FloatParam("蓝色",draft.target.b*100,0f..100f,.1f,1,"%",null) { draft=draft.copy(target=draft.target.copy(b=it/100)) }
                    FloatParam("颜色容差",draft.tolerance*100,.1f..100f,.1f,1,"%",null) { draft=draft.copy(tolerance=it/100) }
                }
                if(draft.kind!=ManualMaskKind.Linear) FloatParam("羽化",draft.feather*100,0f..100f,1f,0,"%",null) { draft=draft.copy(feather=it/100) }
                if(!draft.valid()) Text("请将起点与终点分开",color=muted,fontSize=12.sp)
            }
        },
        confirmButton = { TextButton(onClick={ onConfirmed(draft,combine) },enabled=draft.valid()) { Text("应用") } },
        dismissButton = { TextButton(onClick=onDismiss) { Text("取消") } }
    )
}

@Composable
private fun ManualMaskCanvas(source: Bitmap, draft: ManualMaskGeometry, change: (ManualMaskGeometry)->Unit) {
    val latest by rememberUpdatedState(draft)
    val latestChange by rememberUpdatedState(change)
    Box(Modifier.fillMaxWidth().height(180.dp)) {
        Image(source.asImageBitmap(),"原图几何参考",Modifier.fillMaxSize(),contentScale=ContentScale.Fit)
        Canvas(Modifier.fillMaxSize().semantics { contentDescription="拖动设置蒙版几何" }.pointerInput(source,draft.kind) {
            var initial: MaskPoint? = null
            var current: ManualMaskGeometry? = null
            detectDragGestures(
                onDragStart={ offset ->
                    initial=MaskViewport.fit(size.width.toFloat(),size.height.toFloat(),source.width,source.height)?.point(offset.x,offset.y)
                    current=initial?.let { latest.copy(start=it,end=it) }
                },
                onDragEnd={ current?.takeIf { it.valid() }?.let(latestChange); initial=null; current=null },
                onDragCancel={ initial=null;current=null }
            ) { event,_ ->
                val origin=initial ?: return@detectDragGestures
                val frame=MaskViewport.fit(size.width.toFloat(),size.height.toFloat(),source.width,source.height) ?: return@detectDragGestures
                val point=frame.point(event.position.x,event.position.y,true) ?: return@detectDragGestures
                val next=if(latest.kind==ManualMaskKind.Radial) latest.copy(start=origin,radiusX=abs(point.x-origin.x).coerceAtLeast(.01f),radiusY=abs(point.y-origin.y).coerceAtLeast(.01f))
                    else latest.copy(start=origin,end=point)
                current=next
                if(next.valid()) latestChange(next)
                event.consume()
            }
        }) {
            val frame=MaskViewport.fit(size.width,size.height,source.width,source.height) ?: return@Canvas
            fun point(p:MaskPoint)=Offset(frame.left+p.x*frame.width,frame.top+p.y*frame.height)
            val a=point(draft.start); val b=point(draft.end)
            val accent=Color(0xFFFFA34F)
            if(draft.kind==ManualMaskKind.Radial) {
                val rx=draft.radiusX*frame.width; val ry=draft.radiusY*frame.height
                drawOval(accent.copy(alpha=.18f),Offset(a.x-rx,a.y-ry),Size(rx*2,ry*2))
                drawOval(accent,Offset(a.x-rx,a.y-ry),Size(rx*2,ry*2),style=Stroke(2.dp.toPx()))
            } else {
                if(draft.kind==ManualMaskKind.Brush) drawLine(accent.copy(alpha=.28f),a,b,(draft.radiusX*minOf(frame.width,frame.height)*2).coerceAtLeast(1f),cap=androidx.compose.ui.graphics.StrokeCap.Round)
                drawLine(accent,a,b,2.dp.toPx())
                drawCircle(accent,5.dp.toPx(),b)
            }
            drawCircle(Color.White,5.dp.toPx(),a)
        }
    }
}

/** Display is quantized for Android; picked color uses original RGB16 samples. */
@Composable
private fun ColorRangePicker(frame:MaskColorFrame,onPick:(MaskRgb)->Unit) {
    val latest by rememberUpdatedState(onPick)
    val image=remember(frame) { Bitmap.createBitmap(frame.pixels(),frame.width,frame.height,Bitmap.Config.ARGB_8888) }
    DisposableEffect(image) { onDispose { image.recycle() } }
    Image(image.asImageBitmap(),"蒙版前工作色彩取样",Modifier.fillMaxWidth().height(180.dp)
        .semantics { contentDescription="点击照片取样颜色范围" }
        .pointerInput(frame) {
            detectTapGestures { offset ->
                MaskViewport.fit(size.width.toFloat(),size.height.toFloat(),frame.width,frame.height)
                    ?.point(offset.x,offset.y)?.let(frame::sample)?.let(latest)
            }
        },contentScale=ContentScale.Fit)
}
