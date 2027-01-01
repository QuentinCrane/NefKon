package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.*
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
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.ensureActive
import kotlin.math.roundToInt

@Composable
internal fun CropControls(p:Photo,lib:Library,edit:Recipe,rowHeight:Dp?=null,
    colorSpaceWire:Int=0,change:(Recipe,String?)->Unit) {
    val enabled=!edit.bypass && edit.isGroupEnabled(GROUP_CROP)
    var snapshot by remember(p.key){mutableStateOf<Recipe?>(null)}
    CheckRow("启用裁剪",edit.isGroupEnabled(GROUP_CROP),!edit.bypass){change(edit.setGroupEnabled(GROUP_CROP,it),null)}
    DeskButton("画面裁剪",Modifier.fillMaxWidth(),enabled=enabled,icon=StudioIcon.Crop,showLabel=true){snapshot=edit}
    Row(Modifier.fillMaxWidth()) {
        DeskButton("顺时针 90°",Modifier.weight(1f),enabled=enabled,icon=StudioIcon.Rotate,showLabel=true){change(edit.rotate(1),null)}
        DeskButton("逆时针 90°",Modifier.weight(1f),enabled=enabled,icon=StudioIcon.RotateLeft,showLabel=true){change(edit.rotate(3),null)}
    }
    FloatParam("矫正角度",edit.straighten,-15f..15f,.1f,1,"°",rowHeight,enabled=enabled){change(edit.copy(straighten=it),"straighten")}
    FloatParam("垂直透视",edit.perspective[1]*100,-100f..100f,1f,0,"%",rowHeight,enabled=enabled){change(edit.copy(perspective=listOf(edit.perspective[0],it/100)),"persp_y")}
    FloatParam("水平透视",edit.perspective[0]*100,-100f..100f,1f,0,"%",rowHeight,enabled=enabled){change(edit.copy(perspective=listOf(it/100,edit.perspective[1])),"persp_x")}
    DeskButton("恢复构图与透视",enabled=enabled){change(edit.rotate((4-edit.turns)%4).copy(straighten=0f,perspective=listOf(0f,0f),crop=listOf(0f,0f,0f,0f)),null)}
    snapshot?.let{expected->
        val mode by lib.developMode.collectAsState()
        VisualCropDialog(p,lib,expected,mode,colorSpaceWire,onDismiss={snapshot=null}){rect->
            val album=lib.state.value
            val saved=album.mark(p).recipe
            val current=if(lib.liveDraftKey.value==p.key)lib.liveDraft.value?:saved else saved
            if(album.selected?.key!=p.key || album.base!=null || current!=expected || lib.developMode.value!=mode || !rect.valid())false
            else {if(rect!=VisualCrop.from(expected.crop))change(current.copy(crop=rect.margins()),null);snapshot=null;true}
        }
    }
}

@Composable
private fun VisualCropDialog(p:Photo,lib:Library,expected:Recipe,mode:DevelopMode,colorSpaceWire:Int,
    onDismiss:()->Unit,onApply:(VisualCrop)->Boolean) {
    var box by remember(p.key,expected){mutableStateOf(VisualCrop.from(expected.crop))}
    var aspect by remember(p.key,expected){mutableStateOf<Float?>(null)}
    var frame by remember(p.key,expected,mode,colorSpaceWire){mutableStateOf<DevelopedFrame?>(null)}
    var failure by remember{mutableStateOf(false)}
    var retry by remember{mutableIntStateOf(0)}
    var stale by remember{mutableStateOf(false)}
    val demand=lib.visualDemand.collectAsState().value
    OnVisualStop{frame=null}
    LaunchedEffect(p.key,expected,mode,colorSpaceWire,retry,demand){
        if(!demand.visible){frame=null;return@LaunchedEffect}
        failure=false
        try{val result=lib.proofFrame(p,expected.copy(crop=listOf(0f,0f,0f,0f)),mode,colorSpaceWire,demand);lib.requireVisual(demand);frame=result}
        catch(e:CancellationException){kotlin.coroutines.coroutineContext.ensureActive();if(lib.acceptsVisual(demand))failure=true}
        catch(_:Exception){failure=true}
    }
    val img=frame?.bitmap
    val fullAspect=img?.let{it.width.toFloat()/it.height}
    val ratio=aspect?.let{a->fullAspect?.let{a/it}}
    val preview:@Composable ()->Unit={
        when {
            img!=null->VisualCropCanvas(img,box,ratio){box=it}
            failure->Column(horizontalAlignment=Alignment.CenterHorizontally){Text("无法读取裁剪预览",color=muted);DeskButton("重试"){retry++}}
            else->CircularProgressIndicator()
        }
    }
    ManualMaskEditorLayout("画面裁剪",preview,frame!=null && box.valid() && !stale,
        onApply={stale=!onApply(box)},onDismiss=onDismiss,icon=StudioIcon.Crop,largePreview=true){
        Text("构图比例",fontSize=14.sp)
        val ratios=listOf("自由" to null,"1:1" to 1f,"4:3" to 4f/3f,"3:2" to 1.5f,"16:9" to 16f/9f,"9:16" to 9f/16f)
        ratios.chunked(3).forEach{row->Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.spacedBy(4.dp)){
            row.forEach{(name,value)->
                DeskButton(name,Modifier.weight(1f),active=aspect==value,enabled=fullAspect!=null && (value==null || VisualCrop.centered(value/fullAspect)!=null)){aspect=value; if(value!=null)VisualCrop.centered(value/(fullAspect?:1f))?.let{box=it}}
            }
        }}
        Text(if(aspect==null)"拖动边角调整，拖动中央移动" else "拖动四角调整，拖动中央移动",fontSize=12.sp,color=muted)
        if(img!=null)Text("保留 ${(box.width*box.height*100).roundToInt()}% 画面",fontSize=12.sp,color=muted)
        // Exact accessible input is useful when touch precision is limited.
        if(aspect==null) {
            listOf("裁左","裁上","裁右","裁下").forEachIndexed{i,name->
                val margins=box.margins()
                val hi=minOf(.95f,.96f-margins[(i+2)%4]).coerceAtLeast(0f)
                FloatParam(name,margins[i]*100f,0f..maxOf(.01f,hi*100f),.1f,1,"%",null,enabled=img!=null){
                    val values=margins.toMutableList();values[i]=(it/100f).coerceIn(0f,hi);box=VisualCrop.from(values)
                }
            }
        } else if(ratio!=null) {
            // Accessible controls for the locked ratio: change one corner while
            // maintaining aspect, or translate the rectangle without resizing.
            FloatParam("裁剪宽度",box.width*100f,4f..100f,.1f,1,"%",null,enabled=img!=null){value->
                val delta=value/100f-box.width
                box=box.move(CropHandle.BottomRight,delta,delta/ratio,ratio)
            }
            FloatParam("水平位置",box.left*100f,0f..maxOf(.01f,(1f-box.width)*100f),.1f,1,"%",null,enabled=img!=null){
                box=box.move(CropHandle.Move,it/100f-box.left,0f,ratio)
            }
            FloatParam("垂直位置",box.top*100f,0f..maxOf(.01f,(1f-box.height)*100f),.1f,1,"%",null,enabled=img!=null){
                box=box.move(CropHandle.Move,0f,it/100f-box.top,ratio)
            }
        }
        DeskButton("恢复完整画面",enabled=img!=null){aspect=null;box=VisualCrop.Full}
        if(stale)Text("照片或调整已变化，请重新打开裁剪",color=MaterialTheme.colorScheme.error,fontSize=12.sp)
    }
}

@Composable
internal fun VisualCropCanvas(bitmap:Bitmap,rect:VisualCrop,ratio:Float?,change:(VisualCrop)->Unit) {
    val img=remember(bitmap){bitmap.asImageBitmap()}
    val current by rememberUpdatedState(rect)
    val update by rememberUpdatedState(change)
    Canvas(Modifier.fillMaxSize().semantics{contentDescription="裁剪画面，拖动边角和中心"}
        .pointerInput(bitmap,ratio){
            var start:VisualCrop?=null;var handle:CropHandle?=null
            var cumulative=Offset.Zero
            detectDragGestures(onDragStart={pos->
                cumulative=Offset.Zero
                val fit=MaskViewport.fit(size.width.toFloat(),size.height.toFloat(),bitmap.width,bitmap.height)
                val active=current
                start=active
                if(fit!=null) {
                    val x=(pos.x-fit.left)/fit.width;val y=(pos.y-fit.top)/fit.height
                    handle=active.hit(x,y,24.dp.toPx()/fit.width,24.dp.toPx()/fit.height,ratio!=null)
                }
            },onDragEnd={start=null;handle=null},onDragCancel={start?.let(update);start=null;handle=null}){event,amount->
                val fit=MaskViewport.fit(size.width.toFloat(),size.height.toFloat(),bitmap.width,bitmap.height)
                val initial=start;val edge=handle
                if(fit!=null && initial!=null && edge!=null){event.consume();cumulative+=amount
                    update(initial.move(edge,cumulative.x/fit.width,cumulative.y/fit.height,ratio))}
            }
        }) {
        val fit=MaskViewport.fit(size.width,size.height,bitmap.width,bitmap.height)?:return@Canvas
        // Draw and hit-test use the same fitted photo rectangle.
        val origin=IntOffset(fit.left.roundToInt(),fit.top.roundToInt())
        val dims=IntSize(fit.width.roundToInt().coerceAtLeast(1),fit.height.roundToInt().coerceAtLeast(1))
        drawImage(img,dstOffset=origin,dstSize=dims)
        val x=fit.left+rect.left*fit.width;val y=fit.top+rect.top*fit.height
        val w=rect.width*fit.width;val h=rect.height*fit.height
        val shade=Color.Black.copy(alpha=.65f)
        fun dark(l:Float,t:Float,r:Float,b:Float){if(r>l && b>t)drawRect(shade,Offset(l,t),Size(r-l,b-t))}
        dark(fit.left,fit.top,fit.left+fit.width,y)
        dark(fit.left,y,x,y+h)
        dark(x+w,y,fit.left+fit.width,y+h)
        dark(fit.left,y+h,fit.left+fit.width,fit.top+fit.height)
        drawRect(Color.White,Offset(x,y),Size(w,h),style=Stroke(1.5.dp.toPx()))
        for(i in 1..2){
            drawLine(Color.White.copy(alpha=.55f),Offset(x+w*i/3,y),Offset(x+w*i/3,y+h),1.dp.toPx())
            drawLine(Color.White.copy(alpha=.55f),Offset(x,y+h*i/3),Offset(x+w,y+h*i/3),1.dp.toPx())
        }
        val length=minOf(15.dp.toPx(),w/3,h/3)
        for(sx in listOf(-1,1))for(sy in listOf(-1,1)) {
            val corner=Offset(if(sx<0)x else x+w,if(sy<0)y else y+h)
            drawLine(Color.White,corner,corner+Offset(-sx*length,0f),3.dp.toPx())
            drawLine(Color.White,corner,corner+Offset(0f,-sy*length),3.dp.toPx())
        }
    }
}
