package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import androidx.activity.compose.*
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.lazy.grid.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.*
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.coroutines.*
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.ui.res.painterResource
import android.net.Uri

val accent = deskOrange
val ink = Color(0xff111111)
val panel = deskPanel
val muted = Color(0xffb7bbc2)
val tile = deskBar
val colors = listOf(muted,Color(0xfffa7a71),Color(0xffffd369),Color(0xff70d5ac),Color(0xff6caeff),
    Color(0xffbe98ff),Color(0xffffa05b),Color(0xff77d7f7),Color(0xfff997d4),Color.White)

class MainActivity : ComponentActivity() {
    private val library by viewModels<Library>()
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme(colorScheme=darkColorScheme(primary=accent,onPrimary=ink,
                background=ink,surface=panel,surfaceContainer=tile)) {
                BoxWithConstraints(Modifier.fillMaxSize().background(ink)) {
                    val tablet = maxWidth >= 600.dp && maxHeight >= 530.dp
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
                                Workspace(album,library,tablet) { picker.launch(album.tree?.let(Uri::parse)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun Workspace(a:Album,lib:Library,tablet:Boolean,choose:()->Unit) {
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
    if (recentDialog) AlertDialog(shape=menuShape,onDismissRequest={recentDialog=false},title={Text("最近目录")},
        text={Column(Modifier.verticalScroll(rememberScrollState())) {
            recent.forEach { path -> TextButton({recentDialog=false;lib.open(Uri.parse(path))}) {
                Text(android.provider.DocumentsContract.getTreeDocumentId(Uri.parse(path)))
            }}
        }}, confirmButton={TextButton({recentDialog=false}) {Text("关闭")}})
    var size by rememberSaveable { mutableFloatStateOf(164f) }
    val grid = rememberLazyGridState()
    var folder by rememberSaveable { mutableStateOf("") }
    var sort by rememberSaveable { mutableIntStateOf(0) }
    val items = remember(a.photos,a.marks,filter,query,label,folder,sort) {
        a.photos.filter { p ->
            val mark = a.mark(p)
            p.folder.startsWith(folder) && (p.folder+p.name).contains(query,true) && (label==0 || label==mark.label) &&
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
        }.orderedBy(sort,a)
    }
    val photo = a.selected
    // Keep the review set stable when a rating changes under an active filter.
    val sequence = if(photo!=null) remember { if(photo in items) items else a.photos } else items
    val draft = rememberSaveable(photo?.key) { mutableStateOf<String?>(null) }
    BackHandler(photo==null && selected.isEmpty() && searching) {query="";searching=false}
    StudioWorkspace(tablet,a,lib,sequence,draft,choose,{help=true},if(recent.isEmpty()) null else {{recentDialog=true}},
        folder,{folder=it;selected=emptySet();lib.select(null)},selected,
        { selected=emptySet() },{ batch=it }) { focus ->
        Column(Modifier.fillMaxSize()) {
            Row(Modifier.fillMaxWidth().background(deskBar).horizontalScroll(rememberScrollState()),
                verticalAlignment=Alignment.CenterVertically) {
                DeskMenu(if(tablet) "筛选 · ${filters[filter]}" else filters[filter],filters,filter) { filter=it;selected=emptySet() }
                DeskMenu(sortNames[sort],sortNames,sort) { sort=it }
                DeskButton(if(label==0) "色标" else "色标 $label",active=label!=0) {label=(label+1)%10;selected=emptySet()}
                DeskButton("搜索",icon=StudioIcon.Search,active=searching) {searching=!searching;query="";selected=emptySet()}
                DeskButton(if(selected.isEmpty()) "全选" else "取消 ${selected.size}") {
                    selected=if(selected.isEmpty()) items.map {it.key}.toSet() else emptySet()
                }
                if(tablet) DeskButton("缩小缩略图",icon=StudioIcon.Minus) {size=(size-24).coerceAtLeast(112f)}
                if(tablet) DeskButton("放大缩略图",icon=StudioIcon.Plus) {size=(size+24).coerceAtMost(316f)}
            }
            if(searching) OutlinedTextField(query,{query=it;selected=emptySet()},Modifier.fillMaxWidth(),
                shape=controlShape,singleLine=true,placeholder={Text("文件名或子目录")})
            if(a.scanning) LinearProgressIndicator(Modifier.fillMaxWidth())
            if(items.isEmpty()) Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()),
                horizontalAlignment=Alignment.CenterHorizontally,verticalArrangement=Arrangement.Center) {
                Image(painterResource(R.drawable.nefkon),null,Modifier.size(64.dp))
                Text(if(a.photos.isEmpty()) a.message else "没有符合条件的照片",Modifier.padding(12.dp),color=muted)
                if(a.photos.isEmpty()) {
                    if(!tablet) Text("NEF   ·   NRW   ·   JPEG",color=muted,fontSize=12.sp)
                    DeskButton("打开照片目录",active=true,click=choose)
                }
                else DeskButton("清除筛选",active=true) {folder="";query="";filter=0;label=0}
            } else Box(Modifier.weight(1f).padding(10.dp)) {
                GalleryGrid(a,lib,items,grid,size,{size=it},!tablet,selected,{selected=it},focus)
            }
            Row(Modifier.fillMaxWidth().background(deskBar).padding(horizontal=12.dp,vertical=8.dp)) {
                Text(a.message,Modifier.weight(1f),fontSize=12.sp,color=muted,maxLines=1)
                Text("已选 ${selected.size}     ${items.size} / ${a.photos.size} 张",fontSize=12.sp)
            }
        }
    }
    batch?.let { list ->
        AlertDialog(shape=menuShape,onDismissRequest={batch=null},title={ Text("处理 ${list.size} 张照片") },
            text={ Column(Modifier.verticalScroll(rememberScrollState())) {
                Text("按已保存的调整生成 JPEG，保存到系统相册的 NefKon 目录。原片保持不变。",color=muted)
                fun start(kind:String) {lib.enqueue(list,kind);batch=null;selected=emptySet()}
                val busy by lib.progress.collectAsState()
                Button({start("full")},Modifier.fillMaxWidth(),shape=controlShape,enabled=!busy.busy) {Text("导出原尺寸 JPEG")}
                OutlinedButton({start("share")},Modifier.fillMaxWidth(),shape=controlShape,enabled=!busy.busy) {Text("分享尺寸 · 2048 px")}
                OutlinedButton({destination.launch(null)},Modifier.fillMaxWidth(),shape=controlShape,enabled=!busy.busy) {Text("导出 JPEG 到其他目录")}
                OutlinedButton({start("copy")},Modifier.fillMaxWidth(),shape=controlShape,enabled=!busy.busy) {Text("带走离线原片")}
                Text("副本约 ${list.sumOf { it.bytes }/1048576} MB，存入应用私有目录。卸载会清除副本和记录。",fontSize=12.sp,color=muted)
                OutlinedButton({transfer.launch("NefKon-${System.currentTimeMillis()}.zip")},Modifier.fillMaxWidth(),
                    shape=controlShape,enabled=!busy.busy && busy.pending==0) {Text("导出桌面配方包")}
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
    AlertDialog(shape=menuShape,onDismissRequest=close,title={Text("NefKon  1.2.1")},text={
        if(licenses) LazyColumn(Modifier.heightIn(max=420.dp)) {
            items(notices) { Text(it,fontSize=12.sp,lineHeight=17.sp) }
        } else Column(Modifier.verticalScroll(rememberScrollState()),verticalArrangement=Arrangement.spacedBy(12.dp)) {
            Text("打开目录",color=accent)
            Text("接入读卡器或硬盘，选择 DCIM 下的照片目录。系统文件应用需能识别设备。长按缩略图多选，双指调整网格大小。")
            Text("工作区",color=accent)
            Text("顶部切换图库、单图和对比。手机点「调整」收放工具，平板点导航或面板收放侧栏。点照片进入全屏。点加减键微调，点参数数值归零。至少四张时，对比页可切换四图。")
            Text("审片",color=accent)
            Text("左右滑动换片，双击缩放，长按临时检焦。点星星评级，再点同一星清除。淘汰只做标记。对比时可固定基准或更换候选。")
            Text("调整与交付",color=accent)
            Text("调整时读取原片，1:1 可检查指定位置。保存调整仅更新本机配方。离线原片复制完成后才能拔卡继续编辑。大批量处理请保持应用在前台。")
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


@Composable
fun GalleryGrid(a:Album,lib:Library,items:List<Photo>,grid:LazyGridState,size:Float,resize:(Float)->Unit,
                compact:Boolean,selected:Set<String>,select:(Set<String>)->Unit,focus:Photo?=null) {
    val currentSize by rememberUpdatedState(size)
    LazyVerticalGrid(GridCells.Adaptive((if (compact) size*0.8f else size).coerceAtLeast(112f).dp),state=grid,
        modifier=Modifier.pointerInput(Unit) {
            awaitEachGesture {
                awaitFirstDown(false)
                do {
                    val event=awaitPointerEvent()
                    if (event.changes.size>1) {
                        resize((currentSize*event.calculateZoom()).coerceIn(112f,316f))
                        event.changes.forEach { it.consume() }
                    }
                } while (event.changes.any { it.pressed })
            }
        },horizontalArrangement=Arrangement.spacedBy(9.dp),
        verticalArrangement=Arrangement.spacedBy(12.dp)) {
        items(items,key={it.key}) { p ->
            val mark=a.mark(p)
            val picked=p.key in selected
            fun toggle() {select(if (picked) selected-p.key else selected+p.key)}
            Column(Modifier.clip(frameShape).border(if(p==focus || picked) 2.dp else 1.dp,
                if(p==focus || picked) accent else rule,frameShape).background(if(picked) studioSelected else panel)
                .combinedClickable(onLongClick={toggle()},onClick={
                    if (selected.isNotEmpty()) toggle() else lib.select(p)
                })) {
                Box(Modifier.fillMaxWidth().aspectRatio(1.5f).padding(if(picked) 3.dp else 0.dp)
                    .background(Color.Black),contentAlignment=Alignment.Center) {
                    Picture(lib,p,if (size>215f && !grid.isScrollInProgress) 3 else 0)
                    val tag=listOfNotNull(if (picked) "✓" else null,if(mark.offline) "离线" else null,
                        if(mark.edited) "已调" else null).joinToString(" ")
                    if (tag.isNotEmpty()) Text(tag,Modifier.align(Alignment.TopStart).padding(5.dp).background(ink,controlShape)
                        .padding(horizontal=4.dp),fontSize=11.sp,color=accent)
                }
                Row(Modifier.padding(7.dp),verticalAlignment=Alignment.CenterVertically) {
                    if(mark.label>0) Text("● ",color=colors[mark.label])
                    Text(p.name,Modifier.weight(1f),color=if(picked) accent else Color.White,
                        maxLines=1,overflow=TextOverflow.Ellipsis,fontSize=12.sp)
                    if (mark.stars!=0) Text(if(mark.stars<0) "×" else "★${mark.stars}",
                        color=accent,fontSize=12.sp)
                }
            }
        }
    }
}
