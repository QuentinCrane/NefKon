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
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.ui.res.painterResource
import android.net.Uri

val accent = Color(0xFFFF975E)
val ink = Color(0xff101114)
val panel = Color(0xff1c1e23)
val muted = Color(0xffb6bbc5)
val tile = Color(0xff292c32)
val colors = listOf(muted,Color(0xfffa7a71),Color(0xffffd369),Color(0xff70d5ac),Color(0xff6caeff),
    Color(0xffbe98ff),Color(0xffffa05b),Color(0xff77d7f7),Color(0xfff997d4),Color.White)

class MainActivity : ComponentActivity() {
    private val library by viewModels<Library>()
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme(colorScheme=darkColorScheme(primary=accent,onPrimary=ink,
                background=ink,surface=panel,surfaceContainer=tile)) {
                Surface(Modifier.fillMaxSize(),color=ink) {
                    val album by library.state.collectAsState()
                    val progress by library.progress.collectAsState()
                    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) {
                        it?.let(library::open)
                    }
                    Column(Modifier.safeDrawingPadding()) {
                        if (progress.text.isNotEmpty()) Row(Modifier.fillMaxWidth().background(tile)
                            .padding(start=16.dp),verticalAlignment=Alignment.CenterVertically) {
                            if (progress.busy) CircularProgressIndicator(Modifier.size(18.dp),strokeWidth=2.dp)
                            Text(progress.text,Modifier.weight(1f).padding(horizontal=8.dp),
                                fontSize=13.sp,maxLines=2,overflow=TextOverflow.Ellipsis)
                            if (progress.pending>0) {
                                TextButton({library.enqueue()}) {Text("继续")}
                                TextButton({library.skip()}) {Text("跳过一项")}
                            } else TextButton({if (progress.busy) library.pause() else library.notice("")}) {
                                Text(if (progress.busy) "暂停" else "关闭")
                            }
                        }
                        key(album.generation) {
                            Workspace(album,library) { picker.launch(album.tree?.let(Uri::parse)) }
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun Brand(compact:Boolean=false) {
    Row(verticalAlignment=Alignment.CenterVertically) {
        Image(painterResource(R.drawable.nefkon),null,Modifier.size(32.dp))
        if (compact) return@Row
        Spacer(Modifier.width(9.dp))
        Text("NefKon",fontWeight=FontWeight.Black,fontSize=23.sp,letterSpacing=(-1).sp)
    }
}

@Composable
fun Action(title:String, selected:Boolean=false, click:()->Unit) {
    TextButton(click,colors=ButtonDefaults.textButtonColors(
        containerColor=if (selected) accent else Color.Transparent,
        contentColor=if (selected) ink else Color.White)) {
        Text(title,maxLines=1,fontSize=14.sp,fontWeight=FontWeight.Medium)
    }
}

@Composable
fun Workspace(a:Album,lib:Library,choose:()->Unit) {
    var filter by rememberSaveable { mutableIntStateOf(0) }
    var label by rememberSaveable { mutableIntStateOf(0) }
    var query by rememberSaveable { mutableStateOf("") }
    var searching by rememberSaveable { mutableStateOf(false) }
    var selected by remember { mutableStateOf(setOf<String>()) }
    var batch by remember { mutableStateOf<List<Photo>?>(null) }
    val recent by lib.recent.collectAsState()
    var recentDialog by remember { mutableStateOf(false) }
    var help by remember {mutableStateOf(false)}
    if (help) Help {help=false}
    val transfer=rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        if(uri!=null) batch?.let {lib.transfer(it,uri);batch=null;selected=emptySet()}
    }
    val destination=rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri!=null) batch?.let { lib.folder(it,uri);batch=null;selected=emptySet() }
    }
    if (recentDialog) AlertDialog(onDismissRequest={recentDialog=false},title={Text("最近目录")},
        text={Column(Modifier.verticalScroll(rememberScrollState())) {
            recent.forEach { path -> TextButton({recentDialog=false;lib.open(Uri.parse(path))}) {
                Text(android.provider.DocumentsContract.getTreeDocumentId(Uri.parse(path)))
            }}
        }}, confirmButton={TextButton({recentDialog=false}) {Text("关闭")}})
    var size by rememberSaveable { mutableFloatStateOf(164f) }
    val grid = rememberLazyGridState()
    val items = remember(a.photos,a.marks,filter,query,label) {
        a.photos.filter { p ->
            val mark = a.mark(p)
            (p.folder+p.name).contains(query,true) && (label==0 || label==mark.label) &&
            when(filter) {
                1 -> mark.stars>0
                2 -> mark.stars>=4
                3 -> mark.stars<0
                4 -> mark.edited
                5 -> p.raw
                6 -> !p.raw
                7 -> mark.stars==0
                else -> true
            }
        }
    }
    val photo = a.selected
    if (photo != null) {
        val sequence = remember { if (photo in items) items else a.photos }
        Review(a,lib,photo,sequence) { batch=listOf(photo) }
    } else {
        BackHandler(selected.isNotEmpty() || searching) {
            if (selected.isNotEmpty()) selected=emptySet() else { query=""; searching=false }
        }
        BoxWithConstraints(Modifier.fillMaxSize()) {
            val short = maxHeight<480.dp && maxWidth>=560.dp
            val wide = maxWidth>=840.dp || short
            val compact = maxWidth<440.dp
            Row {
                if (wide) Column(Modifier.width(if(short) 156.dp else 208.dp).fillMaxHeight().background(panel)
                    .verticalScroll(rememberScrollState()).padding(if(short) 8.dp else 16.dp)) {
                    Box(Modifier.clickable {help=true}) {Brand()}
                    Spacer(Modifier.height(if(short) 6.dp else 28.dp))
                    Button(choose,Modifier.fillMaxWidth()) { Text("打开照片目录") }
                    Spacer(Modifier.height(16.dp))
                    Text("来源",color=muted,fontSize=12.sp)
                    Action("离线原片",a.tree==null && a.photos.isNotEmpty()) { lib.open(null) }
                    if(recent.isNotEmpty()) Action("最近目录") {recentDialog=true}
                    a.tree?.let { Action("重新扫描") { lib.open(Uri.parse(it)) } }
                    HorizontalDivider(color=tile)
                    Spacer(Modifier.height(16.dp))
                    Text("标记",color=muted,fontSize=12.sp)
                    Text("已入选   ${a.marks.values.count { it.stars>0 }}",Modifier.padding(vertical=14.dp))
                    Text("已调整   ${a.marks.values.count { it.edited }}",color=muted)
                    Spacer(Modifier.height(18.dp))
                    Text("缩略图大小",color=muted,fontSize=12.sp)
                    Slider(size,{size=it},valueRange=112f..316f)
                    Text("原片只读 · 本机保存记录",fontSize=12.sp,color=muted)
                    Action("使用说明与版本") {help=true}
                }
                Column(Modifier.fillMaxSize().padding(horizontal=14.dp)) {
                    if (!short || a.photos.isEmpty()) Row(Modifier.fillMaxWidth().height(if(compact || short) 54.dp else 68.dp),verticalAlignment=Alignment.CenterVertically) {
                        if (!wide) Box(Modifier.size(if(compact) 48.dp else 128.dp).clickable {help=true},contentAlignment=Alignment.Center) {Brand(compact)} else Text("图库",fontSize=23.sp,fontWeight=FontWeight.Bold)
                        Spacer(Modifier.weight(1f))
                        if (!wide) {
                            if(recent.isNotEmpty()) Action("最近") {recentDialog=true}
                            Action("离线") { lib.open(null) }
                            Button(choose,contentPadding=PaddingValues(horizontal=12.dp)) { Text(if(compact) "打开" else "打开目录",maxLines=1) }
                        } else if (a.photos.isNotEmpty()) Text("${items.size} / ${a.photos.size}",color=muted)
                    }
                    if (a.scanning) LinearProgressIndicator(Modifier.fillMaxWidth())
                    if (a.photos.isEmpty()) {
                        Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()),
                            verticalArrangement=Arrangement.Center,horizontalAlignment=Alignment.CenterHorizontally) {
                            Image(painterResource(R.drawable.nefkon),null,Modifier.size(84.dp))
                            Text("从存储设备打开照片",Modifier.padding(top=18.dp),fontSize=22.sp,fontWeight=FontWeight.Bold)
                            Text(if (a.message=="离线原片") "尚未保存离线副本" else a.message,
                                Modifier.padding(12.dp),color=muted)
                            Button(choose,Modifier.height(52.dp)) { Text("选择照片文件夹") }
                            Text("SD 卡  /  移动硬盘  /  本机目录",Modifier.padding(16.dp),color=muted,fontSize=13.sp)
                            Text("NEF   ·   NRW   ·   JPEG",color=accent,fontSize=12.sp)
                        }
                    } else {
                        Row(Modifier.horizontalScroll(rememberScrollState()),verticalAlignment=Alignment.CenterVertically) {
                            listOf("全部","入选","四星以上","淘汰","已调","RAW","JPEG","未评").forEachIndexed { i,t ->
                                Action(t,filter==i) { filter=i; selected=emptySet() }
                            }
                        }
                        Row(Modifier.horizontalScroll(rememberScrollState()),verticalAlignment=Alignment.CenterVertically) {
                            Text("${items.size} 张",fontSize=12.sp,color=muted)
                            Action(if (searching) "收起" else "搜索") { searching=!searching; query="" }
                            Action(if (selected.isEmpty()) "全选" else "取消 ${selected.size}") {
                                selected=if (selected.isEmpty()) items.map { it.key }.toSet() else emptySet()
                            }
                            if (items.isNotEmpty()) Action("批量操作",selected.isNotEmpty()) {
                                batch=if (selected.isEmpty()) items else items.filter {it.key in selected}
                            }
                            if (a.message.isNotBlank()) Text("  ${a.message}  ",fontSize=12.sp,color=muted)
                            if (!wide && a.tree!=null) Action("刷新") { lib.open(Uri.parse(a.tree)) }
                            Action(if (label==0) "色标" else "色标 $label",label!=0) {label=(label+1)%10;selected=emptySet()}
                        }
                        if (searching) OutlinedTextField(query,{query=it;selected=emptySet()},Modifier.fillMaxWidth(),
                            singleLine=true,placeholder={Text("文件名或子目录")})
                        if (items.isEmpty()) Text("没有符合条件的照片",Modifier.padding(20.dp),color=muted)
                        LazyVerticalGrid(GridCells.Adaptive((if (compact) size*0.8f else size).coerceAtLeast(112f).dp),state=grid,
                            modifier=Modifier.pointerInput(Unit) {
                                awaitEachGesture {
                                    awaitFirstDown(false)
                                    do {
                                        val event=awaitPointerEvent()
                                        if (event.changes.size>1) {
                                            size=(size*event.calculateZoom()).coerceIn(112f,316f)
                                            event.changes.forEach { it.consume() }
                                        }
                                    } while (event.changes.any { it.pressed })
                                }
                            },horizontalArrangement=Arrangement.spacedBy(9.dp),
                            verticalArrangement=Arrangement.spacedBy(12.dp)) {
                            items(items,key={it.key}) { p ->
                                val mark=a.mark(p)
                                val picked=p.key in selected
                                fun toggle() {selected=if (picked) selected-p.key else selected+p.key}
                                Column(Modifier.clip(RoundedCornerShape(8.dp)).background(if (picked) accent else panel)
                                    .combinedClickable(onLongClick={toggle()},onClick={
                                        if (selected.isNotEmpty()) toggle() else lib.select(p)
                                    })) {
                                    Box(Modifier.fillMaxWidth().aspectRatio(1.5f).padding(if(picked) 3.dp else 0.dp)
                                        .background(Color.Black),contentAlignment=Alignment.Center) {
                                        Picture(lib,p,if (size>215f && !grid.isScrollInProgress) 3 else 0)
                                        val tag=listOfNotNull(if (picked) "✓" else null,if(mark.offline) "离线" else null,
                                            if(mark.edited) "已调" else null).joinToString(" ")
                                        if (tag.isNotEmpty()) Text(tag,Modifier.align(Alignment.TopStart).background(ink)
                                            .padding(horizontal=4.dp),fontSize=11.sp,color=accent)
                                    }
                                    Row(Modifier.padding(7.dp),verticalAlignment=Alignment.CenterVertically) {
                                        if(mark.label>0) Text("● ",color=colors[mark.label])
                                        Text(p.name,Modifier.weight(1f),color=if(picked) ink else Color.White,
                                            maxLines=1,overflow=TextOverflow.Ellipsis,fontSize=12.sp)
                                        if (mark.stars!=0) Text(if(mark.stars<0) "×" else "★${mark.stars}",
                                            color=if(picked) ink else accent,fontSize=12.sp)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    batch?.let { list ->
        AlertDialog(onDismissRequest={batch=null},title={ Text("处理 ${list.size} 张照片") },
            text={ Column(Modifier.verticalScroll(rememberScrollState())) {
                Text("按已保存的调整生成 JPEG，保存到系统相册的 NefKon 目录。原片保持不变。",color=muted)
                fun start(kind:String) {lib.enqueue(list,kind);batch=null;selected=emptySet()}
                val busy by lib.progress.collectAsState()
                Button({start("full")},Modifier.fillMaxWidth(),enabled=!busy.busy) {Text("导出原尺寸 JPEG")}
                OutlinedButton({start("share")},Modifier.fillMaxWidth(),enabled=!busy.busy) {Text("分享尺寸 · 2048 px")}
                OutlinedButton({destination.launch(null)},Modifier.fillMaxWidth(),enabled=!busy.busy) {Text("导出 JPEG 到其他目录")}
                OutlinedButton({start("copy")},Modifier.fillMaxWidth(),enabled=!busy.busy) {Text("带走离线原片")}
                Text("副本约 ${list.sumOf { it.bytes }/1048576} MB，存入应用私有目录。卸载会清除副本和记录。",fontSize=12.sp,color=muted)
                OutlinedButton({transfer.launch("NefKon-${System.currentTimeMillis()}.zip")},Modifier.fillMaxWidth(),
                    enabled=!busy.busy && busy.pending==0) {Text("导出桌面配方包")}
                Text("仅含配方和原片校验清单。请解压到新目录，不要覆盖已有配方。",fontSize=12.sp,color=muted)
            } },confirmButton={TextButton({batch=null}) {Text("关闭")}})
    }
}

@Composable
fun Help(close:()->Unit) {
    var licenses by remember {mutableStateOf(false)}
    val context=androidx.compose.ui.platform.LocalContext.current
    var notices by remember {mutableStateOf(listOf<String>())}
    LaunchedEffect(licenses) {
        if(licenses) notices=withContext(Dispatchers.IO) {
            context.assets.open("ThirdPartyNotices.txt").bufferedReader().use {it.readText().chunked(2000)}
        }
    }
    AlertDialog(onDismissRequest=close,title={Text("NefKon  1.0.2")},text={
        if(licenses) LazyColumn(Modifier.heightIn(max=420.dp)) {
            items(notices) { Text(it,fontSize=12.sp,lineHeight=17.sp) }
        } else Column(Modifier.verticalScroll(rememberScrollState()),verticalArrangement=Arrangement.spacedBy(12.dp)) {
            Text("打开目录",color=accent)
            Text("接入读卡器或硬盘，选择 DCIM 下的照片目录。系统文件应用需能识别设备。长按缩略图多选，双指调整网格大小。")
            Text("审片",color=accent)
            Text("左右滑动换片，双击缩放，长按临时检焦。点星星评级，再点同一星清除。淘汰只做标记。对比时可固定基准，窄屏按住切换。")
            Text("调整与交付",color=accent)
            Text("调整页读取原片，1:1 可检查指定位置。保存调整仅更新本机配方。离线原片复制完成后才能拔卡继续编辑。大批量处理请保持应用在前台。")
            Text("所有处理在本机进行。JPEG 不复制原片定位信息。使用 AndroidX、Kotlin 和 Rust，含 rawler。",fontSize=13.sp,color=muted)
        }
    },dismissButton={TextButton({licenses=!licenses}) {Text(if(licenses) "说明" else "依赖声明")}},
        confirmButton={TextButton(close) {Text("关闭")}})
}

@Composable
fun Picture(lib:Library,p:Photo,mode:Int,modifier:Modifier=Modifier) {
    var image by remember(p.key) { mutableStateOf<Bitmap?>(null) }
    var error by remember(p.key) { mutableStateOf(false) }
    LaunchedEffect(p.key,mode) {
        error=false
        val result=lib.load(p,mode)
        if (result==null) error=true else image=result
    }
    image?.let { Image(it.asImageBitmap(),p.name,modifier.fillMaxSize(),contentScale=ContentScale.Fit) }
    if (error) Text(if(mode==0) "无预览" else "预览不可用，请检查设备或打开调整",
        Modifier.background(ink),fontSize=12.sp,color=muted)
    else if (image==null) CircularProgressIndicator(Modifier.size(22.dp),strokeWidth=2.dp)
}
