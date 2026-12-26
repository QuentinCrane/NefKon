package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import androidx.activity.compose.*
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.lazy.grid.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.coroutines.*
import kotlin.math.abs

private data class Viewport(val zoom: Float = 1f,val x: Float = 0f,val y: Float = 0f)

@Composable
fun Review(a:Album,lib:Library,p:Photo,sequence:List<Photo>,export:()->Unit) {
    val index=sequence.indexOf(p)
    val mark=a.mark(p)
    val base=a.base
    var edit by rememberSaveable(p.key) { mutableStateOf(false) }
    var hidden by rememberSaveable { mutableStateOf(false) }
    var strip by rememberSaveable { mutableStateOf(false) }
    var labels by remember { mutableStateOf(false) }
    var showEdits by rememberSaveable {mutableStateOf(true)}
    var linked by rememberSaveable { mutableStateOf(true) }
    var peek by remember { mutableStateOf(false) }
    var view by remember { mutableStateOf(Viewport()) }
    var fixed by remember { mutableStateOf(Viewport()) }
    val undo by lib.history.collectAsState()
    fun next(step:Int) {
        var pos=index+step
        if (sequence.getOrNull(pos)==base) pos+=step
        sequence.getOrNull(pos)?.let {
            if (base==null) view=Viewport()
            lib.select(it)
        }
    }
    fun back() {
        when {
            hidden -> hidden=false
            base!=null -> lib.compare(null,p)
            else -> lib.select(null)
        }
    }
    if (edit) { Editor(p,mark,lib) { edit=false }; return }
    BackHandler { back() }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wide=maxWidth>=840.dp && maxHeight>=440.dp && maxWidth>maxHeight
        val short=maxWidth>=560.dp && maxHeight<440.dp
        val split=wide || short
        val narrow=maxWidth<336.dp
        val tools:@Composable ()->Unit = {
            if (base==null && sequence.size>1) Action("对比") {
                fixed=view
                lib.compare(p,sequence.getOrNull(index+1) ?: sequence.first())
            }
            if (base!=null) {
                Action("结束对比",true) {lib.compare(null,p)}
                Action("替换基准") {lib.compare(p,base)}
                Action("联动",linked) {fixed=view;linked=!linked}
            }
            Action("胶片",strip) {strip=!strip}
            if (mark.edited || (base!=null && a.mark(base).edited)) {
                Action(if(showEdits) "看机内图" else "看调整") {showEdits=!showEdits}
            }
            Action("淘汰",mark.stars<0) {lib.change(p) {it.copy(stars=if (it.stars<0) 0 else -1)}}
            Action(if(mark.label==0) "色标" else "色标 ${mark.label}",labels) {labels=!labels}
            if (undo>0) Action("撤销") {lib.undo()}
            if (short) Text("  ${index+1}/${sequence.size}  ·  ${p.name}",color=muted,fontSize=12.sp,maxLines=1)
            if (wide) Text("   ${p.folder}   ${p.bytes/1048576} MB",color=muted,fontSize=12.sp)
        }
        Column {
            if (!hidden) {
                Row(Modifier.fillMaxWidth().background(panel).padding(horizontal=6.dp),
                    verticalAlignment=Alignment.CenterVertically) {
                    Action("‹ 返回") { back() }
                    if (!short) Text(p.name,Modifier.weight(1f),maxLines=1,overflow=TextOverflow.Ellipsis,fontSize=14.sp)
                    if (wide) Text("${index+1} / ${sequence.size}",color=muted,fontSize=13.sp)
                    if (base==null) Action("调整",mark.edited) {edit=true}
                    Action("导出") {export()}
                    if (short) Row(Modifier.weight(1f).horizontalScroll(rememberScrollState()),
                        verticalAlignment=Alignment.CenterVertically) {tools()}
                }
                if (!short) Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    verticalAlignment=Alignment.CenterVertically) {
                    tools()
                }
                if (labels) Row(Modifier.horizontalScroll(rememberScrollState())) {
                    colors.forEachIndexed { i,color ->
                        TextButton({lib.change(p){it.copy(label=i)};labels=false}) {
                            Text(if(i==0) "清除" else "● $i",color=color)
                        }
                    }
                }
            }
            val controls:@Composable (Modifier)->Unit = { button ->
                IconButton({next(-1)},button.semantics { contentDescription="上一张" }) {Text("‹",fontSize=28.sp)}
                for (n in 1..5) IconButton({lib.change(p){it.copy(stars=if(it.stars==n) 0 else n)}},
                    button.semantics {contentDescription="评为 $n 星"}) {
                    Text(if (mark.stars>=n) "★" else "☆",color=if(mark.stars>=n) accent else muted,fontSize=26.sp)
                }
                IconButton({next(1)},button.semantics { contentDescription="下一张" }) {Text("›",fontSize=28.sp)}
            }
            Row(Modifier.weight(1f).fillMaxWidth()) {
                if (split && base!=null) {
                    CanvasPhoto(Modifier.weight(1f),lib,base,if(linked) view else fixed,
                        {if(linked)view=it else fixed=it},{},{hidden=!hidden},"A  ·  ${base.name}",
                        a.mark(base).takeIf {showEdits && it.edited}?.recipe)
                    Spacer(Modifier.width(2.dp))
                }
                val showA=base!=null && peek && !split
                val active=if(showA) base else p
                CanvasPhoto(Modifier.weight(1f),lib,active,if(showA && !linked) fixed else view,
                    {if(showA && !linked) fixed=it else view=it},::next,{ hidden=!hidden },
                    if(base==null) "" else if(showA) "A  ·  ${active.name}" else "B  ·  ${p.name}",
                    a.mark(active).takeIf {showEdits && it.edited}?.recipe)
                if (wide && !hidden) Column(Modifier.width(68.dp).fillMaxHeight().background(panel)
                    .verticalScroll(rememberScrollState()),verticalArrangement=Arrangement.SpaceEvenly,
                    horizontalAlignment=Alignment.CenterHorizontally) {controls(Modifier)}
            }
            if (!hidden) {
                if (base!=null && !split) Box(Modifier.fillMaxWidth().height(48.dp).background(tile)
                    .pointerInput(base) { detectTapGestures(onPress={
                        peek=true
                        try { tryAwaitRelease() } finally {peek=false}
                    }) },contentAlignment=Alignment.Center) { Text("按住查看 A · ${base.name}",color=accent) }
                if (strip) {
                    val list=rememberLazyListState()
                    LaunchedEffect(index) {list.scrollToItem(maxOf(0,index-1))}
                    LazyRow(Modifier.height(if(short) 52.dp else 68.dp),state=list,horizontalArrangement=Arrangement.spacedBy(4.dp)) {
                        items(sequence,key={it.key}) { item ->
                            Box(Modifier.width(96.dp).fillMaxHeight()
                                .border(2.dp,if(item==p) accent else tile).clickable {
                                    if(item!=base) lib.select(item)
                                },contentAlignment=Alignment.Center) {Picture(lib,item,0)}
                        }
                    }
                }
                if (!short) Row(Modifier.fillMaxWidth().padding(vertical=3.dp),horizontalArrangement=Arrangement.Center) {
                    val mode=if(mark.edited && showEdits) "调整预览" else if(p.raw) "内嵌预览" else "JPEG"
                    Text("${index+1} / ${sequence.size}   ·   $mode   ·   ${(view.zoom*100).toInt()}%   ·   双击缩放",color=muted,fontSize=12.sp)
                }
                if (!wide) Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.Center) {
                    controls(if (narrow) Modifier.weight(1f) else Modifier)
                }
            }
        }
    }
}

@Composable
private fun CanvasPhoto(modifier:Modifier,lib:Library,p:Photo,view:Viewport,change:(Viewport)->Unit,
    next:(Int)->Unit,tap:()->Unit,title:String,recipe:Recipe?) {
    val current by rememberUpdatedState(view)
    val update by rememberUpdatedState(change)
    val move by rememberUpdatedState(next)
    val toggle by rememberUpdatedState(tap)
    var inspect by remember(p.key) { mutableStateOf<Viewport?>(null) }
    val visible=inspect ?: view
    Box(modifier.fillMaxHeight().background(Color.Black).clipToBounds().pointerInput(p.key) {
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
        if (recipe==null) Picture(lib,p,if(visible.zoom>1.2f) 2 else 1,transform)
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
