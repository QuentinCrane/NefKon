package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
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
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.abs

internal data class ManualMaskRequest(val layer: Int? = null, val component: Int? = null)

@Composable
internal fun ManualMaskDialog(
    p: Photo, lib: Library, edit: Recipe, request: ManualMaskRequest, initial: DesktopMaskComponent?,
    onConfirmed: (ManualMaskGeometry, MaskCombine) -> Boolean, onDismiss: () -> Unit
) {
    var draft by remember(p.key, request) { mutableStateOf(initial?.let { ManualMaskGeometry.from(it,edit.maskStack.strokePool) } ?: ManualMaskGeometry(ManualMaskKind.Linear)) }
    val capacity=BrushStrokePath.POOL_LIMIT-edit.maskStack.strokePool.size+(initial?.strokeRange?.count() ?: 0)
    var confirmError by remember(p.key,request) { mutableStateOf(false) }
    var strokePending by remember(p.key,request) { mutableStateOf(false) }
    var strokeError by remember(p.key,request) { mutableStateOf(false) }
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
    val preview: (@Composable () -> Unit)? = when {
        draft.kind==ManualMaskKind.Luminance -> null
        draft.kind==ManualMaskKind.ColorRange -> ({
            val frame=colorFrame
            if(frame!=null) ColorRangePicker(frame) { draft=draft.copy(target=it) }
            else if(!colorError) Box(Modifier.fillMaxSize(),contentAlignment=Alignment.Center){CircularProgressIndicator()}
            else Text("取色预览暂不可用，可直接输入目标颜色",color=muted,fontSize=12.sp)
        })
        else -> ({
            if(source!=null) {
                if(draft.kind==ManualMaskKind.Stroke) FreehandMaskCanvas(source,draft,capacity,onWorking={strokePending=it},
                    onResult={ path -> if(path==null) strokeError=true else { draft=draft.copy(stroke=path);strokeError=false } })
                else ManualMaskCanvas(source,draft) { draft=it }
            } else if(!error) Box(Modifier.fillMaxSize(),contentAlignment=Alignment.Center){CircularProgressIndicator()}
            else Text("预览暂不可用",color=muted,fontSize=12.sp)
        })
    }
    ManualMaskEditorLayout(title=when { request.component != null -> "编辑蒙版组件"; request.layer != null -> "组合蒙版"; else -> "新建手动蒙版" },
        preview=preview,canApply=draft.valid() && !confirmError && (draft.kind!=ManualMaskKind.Stroke || draft.stroke.size<=capacity && !strokeError && !strokePending),
        onApply={confirmError=!onConfirmed(draft,combine)},onDismiss=onDismiss) {
                if(confirmError)Text("当前照片或蒙版状态已变化，请关闭后重试",color=MaterialTheme.colorScheme.error,fontSize=12.sp)
                listOf(ManualMaskKind.Stroke,ManualMaskKind.Brush,ManualMaskKind.Linear,ManualMaskKind.Radial,ManualMaskKind.Luminance,ManualMaskKind.ColorRange).chunked(2).forEach { kinds ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        kinds.forEach { kind ->
                            DeskTab(kind.title, active=draft.kind==kind) {
                                val isBrush=kind==ManualMaskKind.Brush || kind==ManualMaskKind.Stroke
                                val wasBrush=draft.kind==ManualMaskKind.Brush || draft.kind==ManualMaskKind.Stroke
                                draft=draft.copy(kind=kind,radiusX=if(isBrush){if(wasBrush)draft.radiusX.coerceAtMost(.5f) else .04f}else draft.radiusX)
                                strokeError=false;confirmError=false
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
                if(draft.kind!=ManualMaskKind.Luminance && draft.kind!=ManualMaskKind.ColorRange && draft.kind!=ManualMaskKind.Stroke) {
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
                if(draft.kind==ManualMaskKind.Stroke) {
                    Text("在画面上涂绘或点按，应用后显示实际羽化；重画会替换当前笔触",color=muted,fontSize=12.sp)
                    Text("笔触 "+draft.stroke.size+" 点 · 剩余容量 "+capacity.coerceAtLeast(0)+" 点",color=muted,fontSize=12.sp)
                    if(strokeError) Text("笔触过长或过于复杂，请缩短后重画；上一笔未被修改",color=MaterialTheme.colorScheme.error,fontSize=12.sp)
                    else if(strokePending) Text("正在绘制笔触",color=muted,fontSize=12.sp)
                }
                if(draft.kind==ManualMaskKind.Brush || draft.kind==ManualMaskKind.Stroke) {
                    FloatParam("画笔半径",draft.radiusX.coerceAtMost(.5f)*100,.1f..50f,.1f,1,"%",null) { draft=draft.copy(radiusX=it/100) }
                    FloatParam("流量",draft.flow*100,0f..100f,1f,0,"%",null) { draft=draft.copy(flow=it/100) }
                }
                if(draft.kind==ManualMaskKind.Luminance) {
                    FloatParam("最低亮度",draft.low*100,0f..100f,1f,0,"%",null) { draft=draft.copy(low=(it/100).coerceAtMost(draft.high)) }
                    FloatParam("最高亮度",draft.high*100,0f..100f,1f,0,"%",null) { draft=draft.copy(high=(it/100).coerceAtLeast(draft.low)) }
                }
                if(draft.kind==ManualMaskKind.ColorRange) {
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
                if(!draft.valid() && draft.kind!=ManualMaskKind.Stroke) Text("请检查几何参数",color=muted,fontSize=12.sp)
    }
}

@Composable
private fun ManualMaskCanvas(source: Bitmap, draft: ManualMaskGeometry, change: (ManualMaskGeometry)->Unit) {
    val latest by rememberUpdatedState(draft)
    val latestChange by rememberUpdatedState(change)
    Box(Modifier.fillMaxSize()) {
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
    val image=remember(frame) { runCatching{Bitmap.createBitmap(frame.pixels(),frame.width,frame.height,Bitmap.Config.ARGB_8888)}.getOrNull() }
    DisposableEffect(image) { onDispose { image?.recycle() } }
    if(image==null){Text("取色预览暂不可用",color=muted);return}
    Image(image.asImageBitmap(),"蒙版前工作色彩取样",Modifier.fillMaxSize()
        .semantics { contentDescription="点击照片取样颜色范围" }
        .pointerInput(frame) {
            detectTapGestures { offset ->
                MaskViewport.fit(size.width.toFloat(),size.height.toFloat(),frame.width,frame.height)
                    ?.point(offset.x,offset.y)?.let(frame::sample)?.let(latest)
            }
        },contentScale=ContentScale.Fit)
}

/** Full-size preview remains outside the control scroller on ordinary portrait
 * and landscape/tablet windows. Extremely short windows fall back to inline. */
@Composable
private fun ManualMaskEditorLayout(title:String,preview:(@Composable ()->Unit)?,canApply:Boolean,
    onApply:()->Unit,onDismiss:()->Unit,controls:@Composable ()->Unit) {
    Dialog(onDismissRequest=onDismiss,properties=DialogProperties(usePlatformDefaultWidth=false)) {
        BoxWithConstraints(Modifier.fillMaxSize().padding(8.dp),contentAlignment=Alignment.Center) {
            val width=minOf(maxWidth,780.dp)
            val height=minOf(maxHeight,670.dp)
            val wide=width>=520.dp && height>=220.dp
            val stick=height>=335.dp
            val scroll=rememberScrollState()
            Surface(Modifier.size(width,height),shape=menuShape,color=deskPanel,tonalElevation=0.dp) {
                Column(Modifier.fillMaxSize()) {
                    Row(Modifier.fillMaxWidth().heightIn(min=48.dp).padding(horizontal=12.dp),verticalAlignment=Alignment.CenterVertically){
                        StudioGlyph(StudioIcon.Mask,deskOrange);Spacer(Modifier.width(8.dp));Text(title,fontSize=18.sp)
                    }
                    HorizontalDivider(color=rule)
                    if(wide && preview!=null){
                        Row(Modifier.weight(1f).fillMaxWidth()){
                            Box(Modifier.weight(1f).fillMaxHeight().background(deskDark).padding(8.dp),contentAlignment=Alignment.Center){preview()}
                            VerticalDivider(color=rule)
                            Column(Modifier.width((width*.45f).coerceIn(232.dp,330.dp)).fillMaxHeight().verticalScroll(scroll).padding(10.dp),verticalArrangement=Arrangement.spacedBy(8.dp)){controls()}
                        }
                    }else{
                        Column(Modifier.weight(1f).fillMaxWidth()){
                            if(stick && preview!=null){
                                Box(Modifier.fillMaxWidth().height((height*.44f).coerceIn(122.dp,300.dp)).background(deskDark).padding(6.dp),contentAlignment=Alignment.Center){preview()}
                                HorizontalDivider(color=rule)
                            }
                            Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(scroll).padding(10.dp),verticalArrangement=Arrangement.spacedBy(8.dp)){
                                if(!stick && preview!=null)Box(Modifier.fillMaxWidth().height(160.dp).background(deskDark).padding(4.dp),contentAlignment=Alignment.Center){preview()}
                                controls()
                            }
                        }
                    }
                    HorizontalDivider(color=rule)
                    Row(Modifier.fillMaxWidth().heightIn(min=48.dp).padding(horizontal=8.dp),horizontalArrangement=Arrangement.End,verticalAlignment=Alignment.CenterVertically){
                        TextButton(onClick=onDismiss){Text("取消")}
                        TextButton(onClick=onApply,enabled=canApply){Text("应用")}
                    }
                }
            }
        }
    }
}

/** One pointer sequence is one draft stroke. No render or recipe writes during
 * MOVE; a second touch cancels rather than being interpreted as another brush. */
@Composable
internal fun FreehandMaskCanvas(source:Bitmap,draft:ManualMaskGeometry,capacity:Int,onWorking:(Boolean)->Unit={},onResult:(List<Int>?)->Unit) {
    val latest by rememberUpdatedState(draft)
    val finish by rememberUpdatedState(onResult)
    val working by rememberUpdatedState(onWorking)
    val scope=rememberCoroutineScope()
    var worker by remember(source,capacity){mutableStateOf<Job?>(null)}
    val path=remember(source){Path()}
    var live by remember(source){mutableStateOf<BrushStrokePath.Capture?>(null)}
    var redraw by remember(source){mutableIntStateOf(0)}
    DisposableEffect(source,capacity){onDispose{worker?.cancel();working(false)}}
    Box(Modifier.fillMaxSize()) {
        Image(source.asImageBitmap(),"原图路径参考",Modifier.fillMaxSize(),contentScale=ContentScale.Fit)
        Canvas(Modifier.fillMaxSize().semantics{contentDescription="自由画笔，点击或拖动绘制笔触"}.pointerInput(source,capacity){
            awaitEachGesture {
                val down=awaitFirstDown(requireUnconsumed=false)
                val frame=MaskViewport.fit(size.width.toFloat(),size.height.toFloat(),source.width,source.height) ?: return@awaitEachGesture
                val start=frame.point(down.position.x,down.position.y) ?: return@awaitEachGesture
                val capture=BrushStrokePath.Capture()
                val radius=latest.radiusX
                worker?.cancel();worker=null
                capture.add(start);live=capture;redraw++;down.consume();working(true)
                var queued=false
                try{
                    while(true){
                        val event=awaitPointerEvent()
                        val change=event.changes.firstOrNull{it.id==down.id} ?: break
                        if(event.changes.any{it.id!=down.id && it.pressed} || change.isConsumed)break
                        for(historical in change.historical)frame.point(historical.position.x,historical.position.y,true)?.let(capture::add)
                        frame.point(change.position.x,change.position.y,true)?.let(capture::add)
                        redraw++;change.consume()
                        if(!change.pressed){
                            queued=true
                            worker=scope.launch {
                                try {
                                    val result=withContext(Dispatchers.Default){capture.finish(source.width.toFloat()/source.height,radius,capacity)}
                                    finish(result)
                                } finally { if(live===capture){live=null;worker=null;working(false)} }
                            }
                            break
                        }
                    }
                }finally{if(!queued){live=null;working(false)}}
            }
        }){
            @Suppress("UNUSED_VARIABLE") val generation=redraw
            val frame=MaskViewport.fit(size.width,size.height,source.width,source.height) ?: return@Canvas
            val points=live?.view() ?: draft.stroke
            if(points.isEmpty())return@Canvas
            fun map(p:Int):Offset = Offset(frame.left+(p and 65535)/65535f*frame.width,frame.top+(p ushr 16)/65535f*frame.height)
            val first=map(points.first());val accent=Color(0xFFFFA34F)
            val radius=(draft.radiusX*minOf(frame.width,frame.height)).coerceAtLeast(.5f)
            val alpha=(.12f+.26f*draft.flow)
            path.reset();path.moveTo(first.x,first.y);for(i in 1 until points.size){val p=map(points[i]);path.lineTo(p.x,p.y)}
            clipRect(frame.left,frame.top,frame.left+frame.width,frame.top+frame.height){
                if(points.size==1){drawCircle(accent.copy(alpha=alpha),radius,first);drawCircle(accent,2.dp.toPx(),first)}
                else{drawPath(path,accent.copy(alpha=alpha),style=Stroke(width=radius*2,cap=StrokeCap.Round,join=StrokeJoin.Round))
                    drawPath(path,accent,style=Stroke(width=1.dp.toPx(),cap=StrokeCap.Round,join=StrokeJoin.Round))}
            }
        }
    }
}
