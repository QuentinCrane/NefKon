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

@Composable
fun Editor(p:Photo,mark:Mark,lib:Library,close:()->Unit) {
    var data by rememberSaveable(p.key) {mutableStateOf(mark.recipe.encode())}
    val edit=remember(data){Recipe.parse(data)}
    var tool by rememberSaveable {mutableIntStateOf(0)}
    var original by remember {mutableStateOf(false)}
    val requested=if(original) Recipe() else edit
    var preview by remember {mutableStateOf<Bitmap?>(null)}
    var rendered by remember {mutableStateOf<Recipe?>(null)}
    var error by remember {mutableStateOf("")}
    var discard by remember {mutableStateOf(false)}
    var saving by remember {mutableStateOf(false)}
    var detail by remember {mutableStateOf(false)}
    var focus by remember {mutableStateOf<Int?>(null)}
    var region by remember {mutableStateOf<Bitmap?>(null)}
    var retry by remember {mutableIntStateOf(0)}
    val scope=rememberCoroutineScope()
    fun leave() { if(edit!=mark.recipe) discard=true else close() }
    BackHandler {if(detail) {detail=false;focus=null} else if (!saving) leave()}
    LaunchedEffect(focus) {
        region=null
        val point=focus ?: return@LaunchedEffect
        try {region=lib.studio.preview(p,edit,point)}
        catch (e:CancellationException) {throw e}
        catch (_:Exception) {lib.notice("无法读取原尺寸局部");focus=null}
    }
    if(discard) AlertDialog(onDismissRequest={discard=false},title={ Text("放弃本次调整？") },
        confirmButton={TextButton(close){Text("放弃")}},dismissButton={TextButton({discard=false}){Text("继续调整")}})
    LaunchedEffect(requested,retry) {
        error=""
        if (rendered==requested) return@LaunchedEffect
        if (preview!=null) delay(55)
        try {
            val result=lib.studio.preview(p,requested)
            ensureActive()
            preview=result
            rendered=requested
        } catch(e:CancellationException) {throw e}
        catch(e:Exception) { error=e.message ?: "读取失败，请检查原片" }
    }
    Column(Modifier.fillMaxSize()) {
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val narrow=maxWidth<400.dp
            Row(Modifier.fillMaxWidth().padding(horizontal=8.dp),verticalAlignment=Alignment.CenterVertically) {
                Action("取消") {if (!saving) leave()}
                Text(if(narrow) "" else p.name,Modifier.weight(1f),maxLines=1,overflow=TextOverflow.Ellipsis)
                Action("1:1",detail) {detail=!detail;focus=null;original=false}
                if (!detail) Action(if(original) "看调整" else "看原图") {original=!original}
                Button({
                    saving=true
                    scope.launch {
                        if (lib.commit(p,edit,preview)) close()
                        saving=false
                    }
                },contentPadding=PaddingValues(horizontal=12.dp),enabled=!detail && !saving && rendered==edit && !original && error.isEmpty()) {Text("保存")}
            }
        }
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
            val side=maxWidth>=560.dp && maxWidth>maxHeight
            val wide=side && maxWidth>=840.dp && maxHeight>=400.dp
            val panelWidth=if(wide) 320.dp else (maxWidth*0.37f).coerceIn(232.dp,296.dp)
            val canvas:@Composable (Modifier)->Unit = { mod ->
                Box(mod.background(Color.Black).clipToBounds(),contentAlignment=Alignment.Center) {
                    var zoom by remember {mutableFloatStateOf(1f)}
                    var pan by remember {mutableStateOf(Offset.Zero)}
                    val image=preview
                    if (detail && image!=null) {
                        val crop=region
                        if(focus==null) Image(image.asImageBitmap(),"选择检焦位置",Modifier.fillMaxSize().pointerInput(image) {
                            detectTapGestures { tap ->
                                val fit=minOf(size.width.toFloat()/image.width,size.height.toFloat()/image.height)
                                val x=((tap.x-size.width/2f)/(image.width*fit)+.5f)
                                val y=((tap.y-size.height/2f)/(image.height*fit)+.5f)
                                if (x in 0f..1f && y in 0f..1f) focus=((x*10000).toInt() shl 16) or (y*10000).toInt()
                            }
                        }) else if(crop==null) CircularProgressIndicator()
                        else Image(crop.asImageBitmap(),"原尺寸局部",Modifier.fillMaxSize().clickable {focus=null},
                            contentScale=ContentScale.None,filterQuality=FilterQuality.None)
                        Text(if(focus==null) "点按画面选择检焦位置" else "原尺寸 1:1 · 点按返回",
                            Modifier.align(Alignment.BottomCenter).background(ink).padding(10.dp))
                    } else preview?.let {
                        Image(it.asImageBitmap(),"显影结果",Modifier.fillMaxSize().pointerInput(Unit) {
                            detectTransformGestures { c,d,z,_ ->
                                val relative=c-Offset(size.width/2f,size.height/2f)
                                val next=(zoom*z).coerceIn(1f,5f)
                                pan=if(next==1f) Offset.Zero else relative+(pan-relative)*next/zoom+d
                                zoom=next
                            }
                        }.pointerInput(Unit) {
                            detectTapGestures(onDoubleTap={zoom=if(zoom==1f) 2f else 1f;pan=Offset.Zero})
                        }.graphicsLayer {
                            scaleX=zoom;scaleY=zoom;translationX=pan.x;translationY=pan.y
                        },contentScale=ContentScale.Fit)
                    }
                    if (error.isNotEmpty()) Column(Modifier.background(ink).padding(16.dp)) {
                        Text(error)
                        Action("重试") {retry++}
                    } else if (rendered!=requested) {
                        if(preview==null) Column(horizontalAlignment=Alignment.CenterHorizontally) {
                            CircularProgressIndicator()
                            Text(if(p.raw) "正在读取传感器数据…" else "准备调整…",Modifier.padding(12.dp))
                        } else LinearProgressIndicator(Modifier.fillMaxWidth().align(Alignment.BottomCenter))
                    }
                    Text(if(original) "调整前" else if(p.raw) "RAW 显影" else "JPEG 调整",
                        Modifier.align(Alignment.TopStart).background(ink.copy(alpha=.75f)).padding(9.dp),
                        color=accent,fontSize=13.sp)
                }
            }
            val controls:@Composable ()->Unit = {
                Column(Modifier.background(panel).padding(horizontal=12.dp)) {
                    Row(Modifier.horizontalScroll(rememberScrollState())) {
                        Action("旋转") {original=false;data=edit.rotate().encode()}
                        Action("重置") {original=false;data=Recipe().encode()}
                        looks.forEachIndexed { i,title ->
                            Action(title,edit.style==i) {original=false;data=edit.copy(style=i).encode()}
                        }
                    }
                    val v=edit.values[tool]
                    val range=when(tool) {0 -> -500f..500f; in 10..13 -> 0f..47f; else -> -100f..100f}
                    Row(verticalAlignment=Alignment.CenterVertically) {
                        Text(tools[tool],Modifier.weight(1f),fontWeight=FontWeight.Bold)
                        Text(if(tool==0) "%.2f EV".format(v/100f) else "$v%",color=accent)
                        Action("归零") {original=false;data=edit.change(tool,0).encode()}
                    }
                    Slider(v.toFloat(),{original=false;data=edit.change(tool,it.toInt()).encode()},valueRange=range)
                    if (wide) {
                        tools.chunked(3).forEachIndexed { row,group ->
                            Row {group.forEachIndexed { col,title ->
                                val i=row*3+col
                                Action(title,tool==i) {tool=i}
                            }}
                        }
                    } else Row(Modifier.horizontalScroll(rememberScrollState())) {
                        tools.forEachIndexed {i,title -> Action(title,tool==i){tool=i}}
                    }
                }
            }
            if(detail) canvas(Modifier.fillMaxSize())
            else if (side) Row {
                canvas(Modifier.weight(1f).fillMaxHeight())
                Column(Modifier.width(panelWidth).fillMaxHeight().background(panel).verticalScroll(rememberScrollState())) { controls() }
            } else Column {
                canvas(Modifier.weight(1f).fillMaxWidth())
                controls()
            }
        }
    }
}
