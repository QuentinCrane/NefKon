package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.unit.*
import kotlinx.coroutines.*

@Composable
internal fun BoxScope.DetailCanvas(
    p: Photo,
    lib: Library,
    edit: Recipe,
    image: Bitmap,
    colorSpaceWire: Int = 0
) {
    var focus by remember(p.key) { mutableStateOf<Int?>(null) }
    var current by remember(p.key) { mutableStateOf<DetailFrame<Bitmap>?>(null) }
    var before by remember(p.key) { mutableStateOf<DetailFrame<Bitmap>?>(null) }
    var compare by remember(p.key) { mutableStateOf(false) }
    var currentError by remember(p.key) { mutableStateOf(false) }
    var beforeError by remember(p.key) { mutableStateOf(false) }
    var retry by remember(p.key) { mutableIntStateOf(0) }
    val mode by lib.developMode.collectAsState()
    val demand=lib.visualDemand.collectAsState().value
    OnVisualStop{current=null;before=null}
    val baseline=remember(edit) { detailBaselineRecipe(edit) }
    val point=focus
    val pan=remember(p.key,point){mutableStateOf(DetailPan())}
    val currentKey=point?.let { DetailFrameKey(p.key,it,edit,mode,colorSpaceWire) }
    val beforeKey=point?.let { DetailFrameKey(p.key,it,baseline,mode,colorSpaceWire) }
    // Foreground key deliberately excludes compare: toggling panes while a
    // current full RAW crop is pending does not cancel/restart that render.
    LaunchedEffect(p.key,currentKey,retry,demand) {
        if(!demand.visible){current=null;return@LaunchedEffect}
        currentError=false
        if(currentKey==null){current=null;return@LaunchedEffect}
        current=currentDetailCandidate(current,before,currentKey)
        if(current!=null)return@LaunchedEffect
        val unpublished=UnpublishedResource<Bitmap>{if(!it.isRecycled)it.recycle()}
        try {
            val bmp=lib.studio.previewFrame(p,edit,currentKey.point,mode,colorSpaceWire=colorSpaceWire,request=lib.visualRequest(demand)).bitmap
            unpublished.hold(bmp);ensureActive();lib.requireVisual(demand);current=DetailFrame(currentKey,bmp);unpublished.published()
        }catch(e:CancellationException){ensureActive();if(lib.acceptsVisual(demand))currentError=true}
        catch(_:Exception){currentError=true}
        finally{unpublished.close()}
    }
    // Start the independent baseline only when the exact foreground key is
    // ready. Both still use the serial Studio/native generation contract.
    LaunchedEffect(p.key,currentKey,beforeKey,compare,current?.key,retry,demand){
        if(!demand.visible){before=null;return@LaunchedEffect}
        beforeError=false
        before=matchingDetailFrame(before,beforeKey)
        if(currentKey==beforeKey){before=null;return@LaunchedEffect}
        if(!needsDetailBaseline(compare,current,currentKey,before,beforeKey))return@LaunchedEffect
        val key=checkNotNull(beforeKey)
        val unpublished=UnpublishedResource<Bitmap>{if(!it.isRecycled)it.recycle()}
        try{
            val bmp=lib.studio.previewFrame(p,baseline,key.point,mode,colorSpaceWire=colorSpaceWire,request=lib.visualRequest(demand)).bitmap
            unpublished.hold(bmp);ensureActive();lib.requireVisual(demand);before=DetailFrame(key,bmp);unpublished.published()
        }catch(e:CancellationException){ensureActive();if(lib.acceptsVisual(demand))beforeError=true}
        catch(_:Exception){beforeError=true}
        finally{unpublished.close()}
    }
    if(point==null) {
        Image(image.asImageBitmap(),"选择检焦位置",Modifier.fillMaxSize().pointerInput(image) {
            detectTapGestures { tap ->
                val frame=MaskViewport.fit(size.width.toFloat(),size.height.toFloat(),image.width,image.height)
                val hit=frame?.point(tap.x,tap.y)
                if(hit!=null) focus=((hit.x*10000).toInt() shl 16) or (hit.y*10000).toInt()
            }
        })
    } else {
        Column(Modifier.fillMaxSize()) {
            Row(Modifier.fillMaxWidth().background(deskBar).padding(horizontal=6.dp),
                verticalAlignment=Alignment.CenterVertically, horizontalArrangement=Arrangement.spacedBy(6.dp)) {
                DeskButton("当前",active=!compare) { compare=false }
                DeskButton("前后",active=compare) { compare=true }
                Spacer(Modifier.weight(1f))
                DeskButton("重新选点") { focus=null }
            }
            if(currentError || compare && beforeError) DeskButton("局部读取失败 · 重试") { retry++ }
            BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
                val afterBmp=current?.takeIf { it.key==currentKey }?.bitmap
                val beforeBmp=if(beforeKey==currentKey)afterBmp else before?.takeIf { it.key==beforeKey }?.bitmap
                if(!compare) DetailCropPane(afterBmp,"当前 · 1:1",Modifier.fillMaxSize(),pan)
                else if(maxWidth>=maxHeight) Row(Modifier.fillMaxSize()) {
                    DetailCropPane(beforeBmp,"调整前 · 1:1",Modifier.weight(1f).fillMaxHeight(),pan)
                    VerticalDivider(color=rule)
                    DetailCropPane(afterBmp,"当前 · 1:1",Modifier.weight(1f).fillMaxHeight(),pan)
                } else Column(Modifier.fillMaxSize()) {
                    DetailCropPane(beforeBmp,"调整前 · 1:1",Modifier.weight(1f).fillMaxWidth(),pan)
                    HorizontalDivider(color=rule)
                    DetailCropPane(afterBmp,"当前 · 1:1",Modifier.weight(1f).fillMaxWidth(),pan)
                }
            }
        }
    }
    if(point==null) Text("点击照片选择检焦位置",
        Modifier.align(Alignment.BottomCenter).background(ink).padding(10.dp))
}

@Composable
internal fun DetailCropPane(bitmap:Bitmap?,label:String,modifier:Modifier,pan:MutableState<DetailPan>) {
    Box(modifier.background(ink).clipToBounds(),contentAlignment=Alignment.Center) {
        if(bitmap==null)CircularProgressIndicator()
        else {
            val image=remember(bitmap){bitmap.asImageBitmap()}
            var viewport by remember(bitmap){mutableStateOf(IntSize.Zero)}
            Canvas(Modifier.fillMaxSize().onSizeChanged{viewport=it}
                .semantics{
                    contentDescription=label
                    onClick(label="居中查看"){pan.value=DetailPan();true}
                }.pointerInput(bitmap,viewport){
                    detectDragGestures{change,delta->
                        val next=DetailPanPolicy.drag(pan.value,delta.x,delta.y,bitmap.width,bitmap.height,viewport.width,viewport.height)
                        if(next!=pan.value){pan.value=next;change.consume()}
                    }
                }.pointerInput(bitmap){detectTapGestures(onDoubleTap={pan.value=DetailPan()})}){
                val (x,y)=DetailPanPolicy.offset(pan.value,bitmap.width,bitmap.height,size.width.toInt(),size.height.toInt())
                // Explicit equal-sized source/destination pixel rectangles (no DPI-dependent fit).
                drawImage(image,srcOffset=IntOffset.Zero,srcSize=IntSize(bitmap.width,bitmap.height),
                    dstOffset=IntOffset(x,y),dstSize=IntSize(bitmap.width,bitmap.height),filterQuality=FilterQuality.None)
            }
        }
        Text(label,Modifier.align(Alignment.TopStart).background(ink.copy(alpha=.8f)).padding(horizontal=8.dp,vertical=5.dp),fontSize=12.sp)
        if(bitmap!=null)Text("拖动查看 · 双击居中",Modifier.align(Alignment.BottomCenter).background(ink.copy(alpha=.65f)).padding(horizontal=8.dp,vertical=4.dp),fontSize=10.sp,color=muted)
    }
}
