package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.*
import kotlinx.coroutines.*
import kotlin.math.abs

internal data class Viewport(val zoom: Float = 1f,val x: Float = 0f,val y: Float = 0f)

@Composable
internal fun CanvasPhoto(modifier:Modifier,lib:Library,p:Photo,view:Viewport,change:(Viewport)->Unit,
    next:(Int)->Unit,tap:()->Unit,title:String,recipe:Recipe?,bitmap:Bitmap?=null) {
    val current by rememberUpdatedState(view)
    val update by rememberUpdatedState(change)
    val move by rememberUpdatedState(next)
    val toggle by rememberUpdatedState(tap)
    var inspect by remember(p.key) { mutableStateOf<Viewport?>(null) }
    val visible=inspect ?: view
    Box(modifier.fillMaxHeight().background(ink).clipToBounds().pointerInput(p.key) {
        fun focus(t:Offset,z:Float)=Viewport(z,(0.5f-t.x/size.width)*(z-1),(0.5f-t.y/size.height)*(z-1))
        detectTapGestures(onTap={toggle()},onDoubleTap={
            update(if(current.zoom>1f) Viewport() else focus(it,2f))
        },onLongPress={inspect=focus(it,3f)},onPress={
            try {tryAwaitRelease()} finally {inspect=null}
        })
    }.pointerInput(p.key) {
        awaitEachGesture {
            awaitFirstDown(false)
            var v=current
            var lock=v.zoom>1f
            var delta=Offset.Zero
            do {
                val event=awaitPointerEvent()
                if (event.changes.size>1 || inspect!=null) lock=true
                val motion=event.calculatePan()
                delta+=motion
                if (lock && inspect==null) {
                    val focus=event.calculateCentroid(useCurrent=false)
                    if (focus.isSpecified) {
                        val z=(v.zoom*event.calculateZoom()).coerceIn(1f,8f)
                        val bound=(z-1)/2
                        fun shift(t:Float,pan:Float,d:Float,s:Int):Float {
                            val rel=t/s-0.5f
                            return (rel+(pan-rel)*z/v.zoom+d/s).coerceIn(-bound,bound)
                        }
                        v=Viewport(z,shift(focus.x,v.x,motion.x,size.width),shift(focus.y,v.y,motion.y,size.height))
                        update(v)
                    }
                }
                if (lock && event.changes.size>1 || delta.getDistance()>viewConfiguration.touchSlop)
                    event.changes.forEach {if(it.positionChanged()) it.consume()}
            } while(event.changes.any {it.pressed})
            if (!lock && abs(delta.x)>maxOf(56.dp.toPx(),abs(delta.y)*1.4f)) move(if(delta.x<0) 1 else -1)
        }
    },contentAlignment=Alignment.Center) {
        val transform=Modifier.graphicsLayer {
            scaleX=visible.zoom;scaleY=visible.zoom
            translationX=visible.x*size.width;translationY=visible.y*size.height
        }
        if(bitmap!=null) Image(bitmap.asImageBitmap(),p.name,transform.fillMaxSize())
        else if (recipe==null) Picture(lib,p,if(visible.zoom>1.2f) 2 else 1,transform)
        else {
            var result by remember(p.key,recipe) { mutableStateOf<Bitmap?>(null) }
            var error by remember(p.key,recipe) { mutableStateOf(false) }
            LaunchedEffect(p.key,recipe) {
                try { result=lib.proof(p,recipe) }
                catch (e:CancellationException) { throw e }
                catch (_:Exception) { error=true }
            }
            if(error) Text("无法显示调整，请连接原片或切换机内图")
            else result?.let { Image(it.asImageBitmap(),"调整预览",transform.fillMaxSize()) }
                ?: CircularProgressIndicator()
        }
        if (title.isNotEmpty()) Text(title,Modifier.align(Alignment.TopStart).background(ink.copy(alpha=.82f))
            .padding(8.dp),color=accent,fontSize=12.sp)
    }
}
