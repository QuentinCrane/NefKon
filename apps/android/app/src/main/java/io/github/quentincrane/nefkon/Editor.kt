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
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.unit.*
import kotlinx.coroutines.*

private data class DetailFrameKey(val point: Int, val recipe: Recipe, val mode: DevelopMode, val color: Int)
private data class DetailFrame(val key: DetailFrameKey, val bitmap: Bitmap)

@Composable
internal fun BoxScope.DetailCanvas(
    p: Photo,
    lib: Library,
    edit: Recipe,
    image: Bitmap,
    colorSpaceWire: Int = 0
) {
    var focus by remember(p.key) { mutableStateOf<Int?>(null) }
    var current by remember(p.key) { mutableStateOf<DetailFrame?>(null) }
    var before by remember(p.key) { mutableStateOf<DetailFrame?>(null) }
    var compare by remember(p.key) { mutableStateOf(false) }
    var error by remember(p.key) { mutableStateOf(false) }
    var retry by remember(p.key) { mutableIntStateOf(0) }
    val mode by lib.developMode.collectAsState()
    val baseline=remember(edit) { detailBaselineRecipe(edit) }
    val point=focus
    val currentKey=point?.let { DetailFrameKey(it,edit,mode,colorSpaceWire) }
    val beforeKey=point?.let { DetailFrameKey(it,baseline,mode,colorSpaceWire) }
    // Serial JNI operations avoid superseding each other; before is computed only
    // upon request. Retain matching current crop while switching compare modes.
    LaunchedEffect(p.key, currentKey, beforeKey, compare, retry) {
        error=false
        if(currentKey==null) { current=null;before=null;return@LaunchedEffect }
        if(current?.key!=currentKey) current=null
        if(!compare || before?.key!=beforeKey) before=null
        try {
            if(current==null) {
                val bmp=lib.studio.preview(p, edit, currentKey.point, mode, colorSpaceWire=colorSpaceWire)
                ensureActive()
                current=DetailFrame(currentKey,bmp)
            }
            if(compare && before==null && beforeKey!=null) {
                val bmp=lib.studio.preview(p, baseline, beforeKey.point, mode, colorSpaceWire=colorSpaceWire)
                ensureActive()
                before=DetailFrame(beforeKey,bmp)
            }
        } catch(e: CancellationException) { throw e }
        catch(_: Exception) { error=true }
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
            if(error) DeskButton("局部读取失败 · 重试") { retry++ }
            BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
                val afterBmp=current?.takeIf { it.key==currentKey }?.bitmap
                val beforeBmp=before?.takeIf { it.key==beforeKey }?.bitmap
                if(!compare) DetailCropPane(afterBmp,"当前 · 1:1",Modifier.fillMaxSize())
                else if(maxWidth>=maxHeight) Row(Modifier.fillMaxSize()) {
                    DetailCropPane(beforeBmp,"调整前 · 1:1",Modifier.weight(1f).fillMaxHeight())
                    VerticalDivider(color=rule)
                    DetailCropPane(afterBmp,"当前 · 1:1",Modifier.weight(1f).fillMaxHeight())
                } else Column(Modifier.fillMaxSize()) {
                    DetailCropPane(beforeBmp,"调整前 · 1:1",Modifier.weight(1f).fillMaxWidth())
                    HorizontalDivider(color=rule)
                    DetailCropPane(afterBmp,"当前 · 1:1",Modifier.weight(1f).fillMaxWidth())
                }
            }
        }
    }
    if(point==null) Text("点击照片选择检焦位置",
        Modifier.align(Alignment.BottomCenter).background(ink).padding(10.dp))
}

@Composable
private fun DetailCropPane(bitmap: Bitmap?, label: String, modifier: Modifier) {
    Box(modifier.background(ink).clipToBounds(),contentAlignment=Alignment.Center) {
        if(bitmap==null) CircularProgressIndicator()
        else Image(bitmap.asImageBitmap(),label,Modifier.fillMaxSize(),contentScale=ContentScale.None,filterQuality=FilterQuality.None)
        Text(label,Modifier.align(Alignment.TopStart).background(ink.copy(alpha=.8f)).padding(horizontal=8.dp,vertical=5.dp),fontSize=12.sp)
    }
}
