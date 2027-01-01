package io.github.quentincrane.nefkon

import android.content.pm.ActivityInfo
import android.graphics.Bitmap
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.*
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.lifecycle.lifecycleScope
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
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.coroutines.*

val accent = deskOrange
val ink = Color(0xff111111)
val panel = deskPanel
val muted = Color(0xffb7bbc2)
val tile = deskBar

// Exact 10 Windows color label swatches (apps/desktop/src/review.rs).
val colors = listOf(
    muted,
    Color(0xffd0021b), // 1 红色
    Color(0xffdf582d), // 2 橙色
    Color(0xfff0a90d), // 3 黄色
    Color(0xff62a612), // 4 绿色
    Color(0xff19a2cc), // 5 青色
    Color(0xff1a64c6), // 6 蓝色
    Color(0xff5543ab), // 7 紫色
    Color(0xffad2497), // 8 品红色
    Color(0xffdf4c7e)  // 9 粉红色
)

class MainActivity : ComponentActivity() {
    private val libraryDelegate = viewModels<Library>()
    private val library by libraryDelegate

    override fun onStart() {
        super.onStart()
        // A recreated Activity may reuse a stopped ViewModel. Resume it even
        // before this Activity has first read its lazy delegate.
        library.resumeVisualCache()
    }

    override fun onStop() {
        if (libraryDelegate.isInitialized()) {
            library.suspendVisualCache()
            library.flushSessionToDisk()
        }
        lifecycleScope.launch { runCatching { SmartMaskInference.release() } }
        super.onStop()
    }

    @Suppress("DEPRECATION")
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (libraryDelegate.isInitialized()) library.trimVisualCache(level)
        if (level >= android.content.ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW) lifecycleScope.launch { runCatching { SmartMaskInference.release() } }
    }

    @Suppress("OVERRIDE_DEPRECATION", "DEPRECATION")
    override fun onLowMemory() {
        super.onLowMemory()
        // This is a memory pressure notification, not a window visibility
        // transition. Clear derived previews without suspending the foreground.
        if(libraryDelegate.isInitialized())library.trimVisualCache(android.content.ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL)
        lifecycleScope.launch { runCatching { SmartMaskInference.release() } }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            val reducedMotionPref by library.reducedMotion.collectAsState()
            val wideColorPref by library.wideColorPreview.collectAsState()
            val systemReduced = remember { MotionTokens.isSystemReducedMotion(this@MainActivity) }
            val displayColor = remember(wideColorPref) {
                DisplayColorInfo.detect(this@MainActivity, wideColorPref)
            }
            LaunchedEffect(displayColor.activePreviewColorSpaceWire) {
                runCatching {
                    window.colorMode = if (displayColor.activePreviewColorSpaceWire == 1) {
                        ActivityInfo.COLOR_MODE_WIDE_COLOR_GAMUT
                    } else {
                        ActivityInfo.COLOR_MODE_DEFAULT
                    }
                }
            }
            ProvideMotionPolicy(reducedMotionPref || systemReduced) {
                MaterialTheme(
                    colorScheme = darkColorScheme(
                        primary = accent,
                        onPrimary = ink,
                        background = ink,
                        surface = panel,
                        surfaceContainer = tile
                    )
                ) {
                    BoxWithConstraints(Modifier.fillMaxSize().background(ink)) {
                        var queueOpen by remember { mutableStateOf(false) }
                        var settingsOpen by remember { mutableStateOf(false) }
                        Surface(Modifier.fillMaxSize(), color = ink) {
                            val album by library.state.collectAsState()
                            val progress by library.progress.collectAsState()
                            val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) {
                                it?.let(library::open)
                            }
                            if (queueOpen) QueueDialog(library) { queueOpen = false }
                            if (settingsOpen) SettingsDialog(library, displayColor) { settingsOpen = false }
                            Column(Modifier.safeDrawingPadding()) {
                                if (progress.text.isNotEmpty()) Row(
                                    Modifier.fillMaxWidth().background(tile)
                                        .clickable { if (progress.pending > 0 || progress.busy) queueOpen = true }
                                        .padding(start = 16.dp),
                                    verticalAlignment = Alignment.CenterVertically
                                ) {
                                    if (progress.busy) CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                                    Text(
                                        progress.text,
                                        Modifier.weight(1f).padding(horizontal = 8.dp),
                                        fontSize = 13.sp,
                                        maxLines = 2,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                    if (progress.pending > 0) {
                                        TextButton({ queueOpen = true }) { Text("队列") }
                                        TextButton({ library.enqueue() }) { Text("继续") }
                                        TextButton({ library.skip() }) { Text("跳过") }
                                    } else TextButton({ if (progress.busy) library.pause() else library.notice("") }) {
                                        Text(if (progress.busy) "暂停" else "关闭")
                                    }
                                }
                                BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
                                  val tablet=maxWidth>=600.dp && maxHeight>=530.dp
                                key(album.generation) {
                                    Workspace(
                                        a = album,
                                        lib = library,
                                        tablet = tablet,
                                        displayColor = displayColor,
                                        onOpenSettings = { settingsOpen = true },
                                        onOpenQueue = { queueOpen = true },
                                        choose = { picker.launch(album.tree?.let(Uri::parse)) }
                                    )
                                }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun Workspace(
    a: Album,
    lib: Library,
    tablet: Boolean,
    displayColor: DisplayColorInfo,
    onOpenSettings: () -> Unit,
    onOpenQueue: () -> Unit,
    choose: () -> Unit
) {
    var compoundFilter by remember { mutableStateOf(CompoundFilter()) }
    var filterDialog by remember { mutableStateOf(false) }
    var burstDialog by remember { mutableStateOf(false) }
    var batchGradeFromGallery by remember { mutableStateOf(false) }
    var query by rememberSaveable { mutableStateOf("") }
    var searching by rememberSaveable { mutableStateOf(false) }
    var selected by remember { mutableStateOf(setOf<String>()) }
    var batch by remember { mutableStateOf<List<Photo>?>(null) }
    var pendingFolderExport by remember { mutableStateOf<Pair<List<Photo>, ExportOptions>?>(null) }
    var pendingSidecarExport by remember { mutableStateOf<List<Photo>?>(null) }
    val recent by lib.recent.collectAsState()
    val pairRawJpeg by lib.pairRawJpeg.collectAsState()
    val listView by lib.listView.collectAsState()
    var recentDialog by remember { mutableStateOf(false) }
    var help by remember { mutableStateOf(false) }

    if (help) Help { help = false }

    val transfer = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        if (uri != null) batch?.let { lib.transfer(it, uri); batch = null; selected = emptySet() }
    }
    val importZip = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            lib.importBundleZip(uri)
            batch = null
        }
    }
    val sidecarTree = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) pendingSidecarExport?.let { list ->
            lib.exportSidecars(list, uri)
            pendingSidecarExport = null
            batch = null
            selected = emptySet()
        }
    }
    val destination = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) pendingFolderExport?.let { (list, opts) ->
            lib.folder(list, uri, opts)
            pendingFolderExport = null
            batch = null
            selected = emptySet()
        }
    }

    if (recentDialog) AlertDialog(
        shape = menuShape,
        onDismissRequest = { recentDialog = false },
        title = { Text("最近目录") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                recent.forEach { path ->
                    TextButton({ recentDialog = false; lib.open(Uri.parse(path)) }) {
                        Text(android.provider.DocumentsContract.getTreeDocumentId(Uri.parse(path)))
                    }
                }
            }
        },
        confirmButton = { TextButton({ recentDialog = false }) { Text("关闭") } }
    )

    var size by rememberSaveable { mutableFloatStateOf(164f) }
    val grid = rememberLazyGridState()
    val listState = rememberLazyListState()
    var folder by rememberSaveable { mutableStateOf("") }
    var sort by rememberSaveable { mutableIntStateOf(0) }

    val effectivePair = pairRawJpeg && compoundFilter.format != 2
    val galleryIndex = remember(a.photos, effectivePair) {
        GalleryIndex(a.photos.map { it.galleryFile() }, effectivePair, ::GalleryItem)
    }
    val galleryItems = remember(galleryIndex, a.marks, compoundFilter, query, folder, sort) {
        galleryIndex.visible(query, folder, sort, a::mark, compoundFilter::matches)
    }
    val items = remember(galleryItems) { galleryItems.map { it.photo } }

    val photo = a.selected
    // Keep sequence fresh as scanning finishes without dropping the currently open photo.
    val sequence = remember(photo?.key, items, a.photos) {
        if (photo != null && photo !in items) a.photos else items
    }

    if (filterDialog) {
        CompoundFilterDialog(
            initial = compoundFilter,
            pairRawJpeg = pairRawJpeg,
            onPairChange = { lib.setPairRawJpeg(it); selected = emptySet() },
            onDismiss = { filterDialog = false },
            onApply = { compoundFilter = it; selected = emptySet(); filterDialog = false }
        )
    }

    if (burstDialog) {
        BurstDialog(
            a = a,
            lib = lib,
            visiblePhotos = items,
            selectedKeys = selected,
            onCompareGroup = { group, pinned ->
                if (group.size >= 2) {
                    val basePhoto = pinned ?: group.first()
                    val candidate = group.firstOrNull { it != basePhoto } ?: group.last()
                    lib.compare(basePhoto, candidate)
                }
            },
            onDismiss = { burstDialog = false }
        )
    }

    if (batchGradeFromGallery && items.isNotEmpty()) {
        val sourcePhoto = items.firstOrNull { it.key in selected } ?: items.first()
        BatchGradeDialog(
            a = a,
            lib = lib,
            currentPhoto = sourcePhoto,
            currentRecipe = a.mark(sourcePhoto).recipe,
            visiblePhotos = items,
            selectedKeys = selected,
            onDismiss = { batchGradeFromGallery = false }
        )
    }

    BackHandler(photo == null && selected.isEmpty() && searching) { query = ""; searching = false }

    StudioWorkspace(
        tablet = tablet,
        a = a,
        lib = lib,
        sequence = sequence,
        displayColor = displayColor,
        open = choose,
        help = { help = true },
        onOpenSettings = onOpenSettings,
        onOpenQueue = onOpenQueue,
        recent = if (recent.isEmpty()) null else { { recentDialog = true } },
        folder = folder,
        filterFolder = { folder = it; selected = emptySet(); lib.select(null) },
        selected = selected,
        clear = { selected = emptySet() },
        export = { batch = it },
        onOpenBurst = { burstDialog = true }
    ) { focus ->
        Column(Modifier.fillMaxSize()) {
            Row(
                Modifier.fillMaxWidth().background(deskBar).horizontalScroll(rememberScrollState()),
                verticalAlignment = Alignment.CenterVertically
            ) {
                DeskButton(
                    compoundFilter.summary(),
                    icon = StudioIcon.Filter,
                    showLabel = true,
                    active = compoundFilter.active()
                ) { filterDialog = true }
                DeskMenu(sortNames[sort], sortNames, sort) { sort = it }
                DeskButton(
                    if (listView) "网格" else "列表",
                    icon = if (listView) StudioIcon.GridView else StudioIcon.ListView,
                    showLabel = tablet
                ) { lib.setListView(!listView) }
                DeskButton("配对", active = pairRawJpeg) { lib.setPairRawJpeg(!pairRawJpeg); selected = emptySet() }
                DeskButton("搜索", icon = StudioIcon.Search, active = searching) { searching = !searching; query = ""; selected = emptySet() }
                DeskButton(if (selected.isEmpty()) "全选" else "取消 ${selected.size}") {
                    selected = if (selected.isEmpty()) items.map { it.key }.toSet() else emptySet()
                }
                if (tablet && !listView) {
                    DeskButton("缩小缩略图", icon = StudioIcon.Minus) { size = (size - 24).coerceAtLeast(112f) }
                    DeskButton("放大缩略图", icon = StudioIcon.Plus) { size = (size + 24).coerceAtMost(316f) }
                }
            }

            // Batch review & grading bar when multiple photos are selected in gallery.
            if (selected.isNotEmpty()) {
                val chosen = remember(items, selected) { items.filter { it.key in selected } }
                var batchLabelMenu by remember { mutableStateOf(false) }
                Row(
                    Modifier.fillMaxWidth().background(studioSelected).horizontalScroll(rememberScrollState())
                        .padding(horizontal = 6.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text("已选 ${chosen.size} 张", Modifier.padding(horizontal = 6.dp), fontSize = 12.sp, color = deskOrange)
                    val allFav = chosen.all { a.mark(it).favorite }
                    DeskButton(if (allFav) "取消收藏" else "收藏", icon = StudioIcon.Favorite, showLabel = true, active = allFav) {
                        lib.changeBatch(chosen) { it.copy(favorite = !allFav) }
                    }
                    for (n in 1..5) {
                        DeskButton("${n}★") { lib.changeBatch(chosen) { it.copy(stars = n) } }
                    }
                    DeskButton("清星") { lib.changeBatch(chosen) { it.copy(stars = 0) } }
                    DeskButton("待删") { lib.changeBatch(chosen) { it.copy(stars = -1) } }
                    Box {
                        DeskButton("色标") { batchLabelMenu = true }
                        DropdownMenu(expanded = batchLabelMenu, onDismissRequest = { batchLabelMenu = false }, shape = menuShape, containerColor = deskBar) {
                            colors.forEachIndexed { idx, c ->
                                DropdownMenuItem(
                                    text = { Text(if (idx == 0) "0 · 无标签" else "● $idx · ${labelNames[idx]}", color = c) },
                                    onClick = { batchLabelMenu = false; lib.changeBatch(chosen) { it.copy(label = idx) } }
                                )
                            }
                        }
                    }
                    val allProtected = chosen.all { a.mark(it).protected }
                    DeskButton(if (allProtected) "取消保护" else "保护", icon = StudioIcon.Lock, showLabel = true, active = allProtected) {
                        lib.changeBatch(chosen) { it.copy(protected = !allProtected) }
                    }
                    DeskButton("批量调色") { batchGradeFromGallery = true }
                    DeskButton("连拍审片", enabled = chosen.any { it.raw }) { burstDialog = true }
                }
            }

            if (searching) OutlinedTextField(
                query, { query = it; selected = emptySet() },
                Modifier.fillMaxWidth(),
                shape = controlShape,
                singleLine = true,
                placeholder = { Text("文件名或子目录") }
            )
            if (a.scanning) LinearProgressIndicator(Modifier.fillMaxWidth())

            if (galleryItems.isEmpty()) Column(
                Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center
            ) {
                Image(painterResource(R.drawable.nefkon), null, Modifier.size(64.dp))
                Text(if (a.photos.isEmpty()) a.message else "没有符合条件的照片", Modifier.padding(12.dp), color = muted)
                if (a.photos.isEmpty()) {
                    Text("NEF · NRW · JPEG · TIFF · PNG", color = muted, fontSize = 12.sp)
                    DeskButton("打开照片目录", active = true, click = choose)
                } else {
                    DeskButton("清除筛选", active = true) { folder = ""; query = ""; compoundFilter = CompoundFilter() }
                }
            } else Box(Modifier.weight(1f).padding(10.dp)) {
                if (listView) {
                    GalleryList(a, lib, galleryItems, listState, selected, { selected = it }, focus)
                } else {
                    GalleryGrid(a, lib, galleryItems, grid, size, { size = it }, !tablet, selected, { selected = it }, focus)
                }
            }

            Row(Modifier.fillMaxWidth().background(deskBar).padding(horizontal = 12.dp, vertical = 8.dp)) {
                Text(a.message, Modifier.weight(1f), fontSize = 12.sp, color = muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text("已选 ${selected.size}     ${galleryItems.size} / ${a.photos.size} 张", fontSize = 12.sp)
            }
        }
    }

    batch?.let { list ->
        val busy by lib.progress.collectAsState()
        AdvancedExportDialog(
            lib = lib,
            list = list,
            busy = busy,
            onExportGallery = { opts ->
                lib.enqueue(list, "export", opts)
                batch = null
                selected = emptySet()
            },
            onExportFolder = { opts ->
                pendingFolderExport = list to opts
                destination.launch(null)
            },
            onCopyOffline = {
                lib.enqueue(list, "copy")
                batch = null
                selected = emptySet()
            },
            onExportBundle = {
                transfer.launch("NefKon-${System.currentTimeMillis()}.zip")
            },
            onExportSidecars = {
                pendingSidecarExport = list
                sidecarTree.launch(a.tree?.let(Uri::parse))
            },
            onImportBundle = {
                importZip.launch(arrayOf("application/zip", "application/octet-stream", "*/*"))
            },
            onDismiss = { batch = null }
        )
    }
}

@Composable
fun Help(close: () -> Unit) {
    var licenses by remember { mutableStateOf(false) }
    val context = androidx.compose.ui.platform.LocalContext.current
    val versionName = remember {
        runCatching {
            context.packageManager.getPackageInfo(context.packageName, 0).versionName
        }.getOrNull().orEmpty().ifBlank { "1.4.0" }
    }
    var notices by remember { mutableStateOf(listOf<String>()) }
    LaunchedEffect(licenses) {
        if (licenses) notices = withContext(Dispatchers.IO) {
            context.assets.open("ThirdPartyNotices.txt").bufferedReader().use { it.readText().chunked(2000) }
        }
    }
    AlertDialog(
        shape = menuShape,
        onDismissRequest = close,
        title = { Text("NefKon  $versionName") },
        text = {
            if (licenses) LazyColumn(Modifier.heightIn(max = 420.dp)) {
                items(notices) { Text(it, fontSize = 12.sp, lineHeight = 17.sp) }
            } else Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("三端无损交接与格式", color = accent)
                Text("接入读卡器或硬盘，选择照片目录。支持 NEF、NRW、JPEG、TIFF 与 PNG，可合并同名 RAW + JPEG 对。支持双向导入/导出含 SHA-256 核对的配方包 ZIP 与桌面侧车目录（NefKon Edits / Versions / Metadata），完整保留配方、评级、收藏、色标、保护与 XMP。")
                Text("独立 RAW 显影与色彩管理", color = accent)
                Text("无需原厂 SDK 即可获得高光恢复、人像肤色、高 ISO 夜景和自动影调辅助。广色域屏幕可开启 Display P3 预览；导出支持 sRGB、Display P3、Adobe RGB (1998) 及自选 RGB ICC，自动嵌入 ICC 配置文件。")
                Text("专业修图与局部交互", color = accent)
                Text("常用/全部参数分层与原厂同步参数层；支持三路色轮颜色分级、带实时直方图与坐标提示的四通道曲线、画布直接拖拽控制点与克隆补丁（精准适配旋转与裁切）、蒙版预览、编辑会话实时撤销/重做、内置与自定义预设以及版本对照。")
                Text("降噪、批量队列与快捷键", color = accent)
                Text("按 ISO 自动推荐本机纯 Rust RAW 降噪与桌面 AI 降噪参数，渲染可随时中断并安全回滚。百张级任务队列支持失败隔离、续传与温控保护；平板支持外接键盘快捷键，设置面板可自定义界面、动态效果与色彩。")
                Text("所有处理均在本机完成。使用 AndroidX、Kotlin 和 Rust，含 rawler。", fontSize = 12.sp, color = muted)
            }
        },
        dismissButton = { TextButton({ licenses = !licenses }) { Text(if (licenses) "说明" else "依赖声明") } },
        confirmButton = { TextButton(close) { Text("关闭") } }
    )
}

@Composable
fun Picture(lib: Library, p: Photo, mode: Int, modifier: Modifier = Modifier, galleryScrolling:Boolean?=null) {
    var image by remember(p.key) { mutableStateOf<Bitmap?>(null) }
    var error by remember(p.key) { mutableStateOf(false) }
    var loadedSpec by remember(p.key) { mutableStateOf<VisualPreviewSpec?>(null) }
    val requested=GalleryPreviewPolicy.requested(mode,galleryScrolling==true,loadedSpec?.mode)
    val detailLimit=if(requested==2)lib.renderBudget.collectAsState().value.detailZoomLimit else 0
    val spec=VisualPreviewSpec.of(requested,detailLimit)
    val demand=lib.visualDemand.collectAsState().value
    if(spec.limit>512 || (loadedSpec?.limit?:0)>512)OnVisualStop{if((loadedSpec?.limit?:0)>512){image=null;loadedSpec=null}}
    LaunchedEffect(p.key,spec,demand) {
        if(!demand.visible){
            if((loadedSpec?.limit ?: 0)>512){image=null;loadedSpec=null}
            return@LaunchedEffect
        }
        error=false
        if(image!=null && loadedSpec==spec)return@LaunchedEffect
        val result=lib.load(p,spec,demand=demand)
        lib.requireVisual(demand)
        if(!spec.allowedBy(lib.renderBudget.value.detailZoomLimit))return@LaunchedEffect
        if(result==null){
            // Keep an already loaded smaller preview if a quality upgrade fails.
            error=galleryScrolling==null || image==null
        } else {
            image=result
            loadedSpec=spec
        }
    }
    image?.let { Image(it.asImageBitmap(), p.name, modifier.fillMaxSize(), contentScale = ContentScale.Fit) }
    if (error) Text(
        if (mode == 0) "无预览" else "预览不可用，请检查设备或打开调整",
        Modifier.background(ink),
        fontSize = 12.sp,
        color = muted
    )
    else if (image == null) CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.dp)
}

@Composable
fun GalleryGrid(
    a: Album,
    lib: Library,
    items: List<GalleryItem>,
    grid: LazyGridState,
    size: Float,
    resize: (Float) -> Unit,
    compact: Boolean,
    selected: Set<String>,
    select: (Set<String>) -> Unit,
    focus: Photo? = null
) {
    val currentSize by rememberUpdatedState(size)
    LazyVerticalGrid(
        GridCells.Adaptive((if (compact) size * 0.8f else size).coerceAtLeast(112f).dp),
        state = grid,
        modifier = Modifier.pointerInput(Unit) {
            awaitEachGesture {
                awaitFirstDown(false)
                var gestureSize=currentSize
                do {
                    val event=awaitPointerEvent()
                    if(event.changes.count{it.pressed}>=2) {
                        val next=GalleryPreviewPolicy.accumulatePinch(gestureSize,event.calculateZoom())
                        if(next!=gestureSize){
                            gestureSize=next
                            resize(gestureSize)
                        }
                        event.changes.forEach{it.consume()}
                    }
                } while(event.changes.any{it.pressed})
            }
        },
        horizontalArrangement = Arrangement.spacedBy(9.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        items(items, key = { it.photo.key }) { item ->
            val p = item.photo
            val mark = a.mark(p)
            val picked = p.key in selected
            fun toggle() { select(if (picked) selected - p.key else selected + p.key) }
            Column(
                Modifier.clip(frameShape)
                    .border(if (p == focus || picked) 2.dp else 1.dp, if (p == focus || picked) accent else rule, frameShape)
                    .background(if (picked) studioSelected else panel)
                    .combinedClickable(
                        onLongClick = { toggle() },
                        onClick = { if (selected.isNotEmpty()) toggle() else lib.select(p) }
                    )
            ) {
                Box(
                    Modifier.fillMaxWidth().aspectRatio(1.5f).padding(if (picked) 3.dp else 0.dp)
                        .background(Color.Black),
                    contentAlignment = Alignment.Center
                ) {
                    Picture(lib,p,if(size>215f)3 else 0,galleryScrolling=grid.isScrollInProgress)
                    val tag = listOfNotNull(
                        if (picked) "✓" else null,
                        if (item.pairedJpeg != null) "RAW+JPG" else null,
                        if (mark.favorite) "♥" else null,
                        if (mark.protected) "🔒" else null,
                        if (mark.offline) "离线" else null,
                        if (mark.edited) "已调" else null
                    ).joinToString(" ")
                    if (tag.isNotEmpty()) Text(
                        tag,
                        Modifier.align(Alignment.TopStart).padding(5.dp).background(ink, controlShape)
                            .padding(horizontal = 4.dp),
                        fontSize = 11.sp,
                        color = accent
                    )
                }
                Row(Modifier.padding(7.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (mark.label > 0) Text("● ", color = colors[mark.label.coerceIn(0, 9)])
                    Text(
                        p.name,
                        Modifier.weight(1f),
                        color = if (picked) accent else Color.White,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        fontSize = 12.sp
                    )
                    if (mark.stars != 0) Text(
                        if (mark.stars < 0) "×" else "★${mark.stars}",
                        color = accent,
                        fontSize = 12.sp
                    )
                }
            }
        }
    }
}

@Composable
fun GalleryList(
    a: Album,
    lib: Library,
    items: List<GalleryItem>,
    listState: LazyListState,
    selected: Set<String>,
    select: (Set<String>) -> Unit,
    focus: Photo? = null
) {
    LazyColumn(state = listState, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        items(items, key = { it.photo.key }) { item ->
            val p = item.photo
            val mark = a.mark(p)
            val picked = p.key in selected
            fun toggle() { select(if (picked) selected - p.key else selected + p.key) }
            Row(
                Modifier.fillMaxWidth().clip(frameShape)
                    .border(if (p == focus || picked) 2.dp else 1.dp, if (p == focus || picked) accent else rule, frameShape)
                    .background(if (picked) studioSelected else panel)
                    .combinedClickable(
                        onLongClick = { toggle() },
                        onClick = { if (selected.isNotEmpty()) toggle() else lib.select(p) }
                    )
                    .padding(6.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Box(Modifier.size(72.dp, 48.dp).clip(controlShape).background(Color.Black), contentAlignment = Alignment.Center) {
                    Picture(lib, p, 0)
                }
                Spacer(Modifier.width(10.dp))
                Column(Modifier.weight(1f)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        if (mark.label > 0) Text("● ", color = colors[mark.label.coerceIn(0, 9)], fontSize = 12.sp)
                        Text(
                            p.name,
                            color = if (picked) accent else Color.White,
                            fontSize = 13.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                    val meta = listOfNotNull(
                        if (item.pairedJpeg != null) "RAW+JPG" else p.ext.uppercase(),
                        "%.1f MB".format(p.bytes / 1048576f),
                        if (mark.favorite) "已收藏" else null,
                        if (mark.protected) "已保护" else null,
                        if (mark.edited) "已调" else null,
                        if (mark.offline) "离线" else null
                    ).joinToString(" · ")
                    Text(meta, fontSize = 11.sp, color = muted, maxLines = 1)
                }
                if (mark.stars != 0) Text(
                    if (mark.stars < 0) "待删" else "★${mark.stars}",
                    Modifier.padding(horizontal = 8.dp),
                    color = accent,
                    fontSize = 13.sp
                )
            }
        }
    }
}
