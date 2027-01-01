package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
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
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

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
