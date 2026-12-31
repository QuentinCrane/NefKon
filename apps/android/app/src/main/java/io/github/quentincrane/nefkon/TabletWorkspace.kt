package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.*
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.coroutines.*

// Exact Windows 11 sorts + directory / edited orders (crates/core/src/catalog.rs::Sort).
internal val sortNames = listOf(
    "文件名升序",
    "文件名降序",
    "修改时间降序",
    "修改时间升序",
    "评级降序",
    "评级升序",
    "标签升序",
    "标签降序",
    "文件大小升序",
    "文件大小降序",
    "文件类型",
    "已调整优先"
)

internal fun List<Photo>.orderedBy(order: Int, a: Album): List<Photo> = when (order) {
    0 -> sortedBy { it.name.lowercase() }
    1 -> sortedByDescending { it.name.lowercase() }
    2 -> sortedWith(compareByDescending<Photo> { it.modifiedMs }.thenBy { it.name.lowercase() })
    3 -> sortedWith(compareBy<Photo> { it.modifiedMs }.thenBy { it.name.lowercase() })
    4 -> sortedWith(compareByDescending<Photo> { a.mark(it).stars }.thenBy { it.name.lowercase() })
    5 -> sortedWith(compareBy<Photo> { a.mark(it).stars }.thenBy { it.name.lowercase() })
    6 -> sortedWith(compareBy<Photo> { a.mark(it).label }.thenBy { it.name.lowercase() })
    7 -> sortedWith(compareByDescending<Photo> { a.mark(it).label }.thenBy { it.name.lowercase() })
    8 -> sortedWith(compareBy<Photo> { it.bytes }.thenBy { it.name.lowercase() })
    9 -> sortedWith(compareByDescending<Photo> { it.bytes }.thenBy { it.name.lowercase() })
    10 -> sortedWith(compareBy<Photo> { it.ext }.thenBy { it.name.lowercase() })
    11 -> sortedWith(compareByDescending<Photo> { a.mark(it).edited }.thenBy { it.name.lowercase() })
    else -> this
}

@Composable
private fun Navigator(
    a: Album,
    image: Bitmap?,
    folder: String,
    select: (String) -> Unit,
    open: () -> Unit,
    recent: (() -> Unit)?,
    offline: () -> Unit,
    refresh: () -> Unit,
    help: () -> Unit
) {
    val folders = remember(a.photos) {
        a.photos.map { it.folder }.distinct().flatMap { path ->
            path.indices.filter { path[it] == '/' }.map { path.take(it + 1) }
        }.distinct().sorted()
    }
    val counts = remember(a.marks) {
        Triple(
            a.marks.values.count { it.stars > 0 },
            a.marks.values.count { it.edited },
            a.marks.values.count { it.protected }
        )
    }
    LazyColumn(Modifier.fillMaxSize().background(deskPanel)) {
        item {
            Text("导航", Modifier.padding(12.dp), fontSize = 14.sp)
            Box(
                Modifier.fillMaxWidth().padding(horizontal = 9.dp).aspectRatio(1.5f)
                    .clip(frameShape).background(Color(0xff101010)).padding(6.dp),
                contentAlignment = Alignment.Center
            ) {
                if (image != null) Image(image.asImageBitmap(), "导航预览", Modifier.fillMaxSize())
                else Image(painterResource(R.drawable.nefkon), null, Modifier.size(48.dp))
            }
            Spacer(Modifier.height(10.dp))
            HorizontalDivider(color = rule)
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("文件夹", Modifier.weight(1f).padding(start = 12.dp), fontSize = 14.sp)
                DeskButton("浏览…", click = open)
            }
        }
        items(listOf("") + folders, key = { it }) { path ->
            val active = folder == path
            val title = if (path.isEmpty()) a.message else path.dropLast(1).substringAfterLast('/')
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 8.dp).clip(controlShape)
                    .background(if (active) studioSelected else deskDark)
                    .clickable { select(path) }.heightIn(min = 48.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Spacer(Modifier.width(3.dp).height(26.dp).background(if (active) deskOrange else Color.Transparent))
                Text(
                    if (path.isEmpty()) "▾" else "▹",
                    Modifier.padding(start = (8 + path.count { it == '/' }.coerceAtMost(4) * 8).dp, end = 6.dp),
                    color = if (active) deskOrange else muted
                )
                StudioGlyph(StudioIcon.Folder, if (active) deskOrange else muted)
                Text(title, Modifier.padding(start = 7.dp, end = 4.dp), fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
        }
        item {
            Spacer(Modifier.height(12.dp))
            HorizontalDivider(color = rule)
            DeskButton("离线原片", icon = StudioIcon.Offline, showLabel = true, active = a.tree == null && a.photos.isNotEmpty(), click = offline)
            if (recent != null) DeskButton("最近目录", icon = StudioIcon.Recent, showLabel = true, click = recent)
            if (a.tree != null) DeskButton("重新扫描", icon = StudioIcon.Refresh, showLabel = true, click = refresh)
            HorizontalDivider(color = rule)
            Text("入选 ${counts.first}  ·  已调 ${counts.second}  ·  保护 ${counts.third}", Modifier.padding(12.dp), color = muted, fontSize = 12.sp)
            DeskButton("使用说明", icon = StudioIcon.Info, showLabel = true, click = help)
        }
    }
}

@Composable
private fun Filmstrip(lib: Library, sequence: List<Photo>, p: Photo, base: Photo?, height: Dp, select: (Photo) -> Unit) {
    val list = rememberLazyListState()
    val index = sequence.indexOf(p)
    LaunchedEffect(index, sequence.size) {
        if (index >= 0) list.scrollToItem(maxOf(0, index - 1))
    }
    LazyRow(
        Modifier.fillMaxWidth().height(height).background(deskDark).padding(vertical = 5.dp),
        state = list,
        horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally)
    ) {
        items(sequence, key = { it.key }) { item ->
            Column(
                Modifier.width(height * 1.28f).fillMaxHeight()
                    .clip(frameShape).background(if (item == p) rule else deskDark)
                    .border(2.dp, when (item) { p -> deskOrange; base -> muted; else -> Color.Transparent }, frameShape)
                    .clickable(enabled = item != base) { select(item) }.padding(5.dp),
                horizontalAlignment = Alignment.CenterHorizontally
            ) {
                Box(Modifier.weight(1f).fillMaxWidth().clip(controlShape), contentAlignment = Alignment.Center) { Picture(lib, item, 0) }
                if (height >= 82.dp) Text(item.name, fontSize = 11.sp, lineHeight = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

@Composable
private fun RatingBar(p: Photo, mark: Mark, lib: Library, index: Int, total: Int, move: (Int) -> Unit, compact: Boolean) {
    var labels by remember { mutableStateOf(false) }
    val bar = Modifier.fillMaxWidth().background(deskBar)
    Row(
        if (compact) bar else bar.horizontalScroll(rememberScrollState()),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            DeskButton("保护", icon = StudioIcon.Lock, showLabel = !compact, active = mark.protected) {
                lib.change(p) { it.copy(protected = !it.protected) }
            }
            DeskButton("待删", active = mark.stars < 0, enabled = !mark.protected) {
                lib.change(p) { it.copy(stars = if (it.stars < 0) 0 else -1) }
            }
            Box {
                DeskButton(
                    if (mark.label == 0) "标签" else "● ${mark.label}",
                    active = mark.label > 0
                ) { labels = true }
                DropdownMenu(expanded = labels, onDismissRequest = { labels = false }, shape = menuShape, containerColor = deskBar) {
                    colors.forEachIndexed { i, c ->
                        DropdownMenuItem(
                            text = { Text(if (i == 0) "0 · 无标签" else "● $i · ${labelNames[i]}", color = c) },
                            onClick = { labels = false; lib.change(p) { it.copy(label = i) } }
                        )
                    }
                }
            }
        }
        Row(if (compact) Modifier.weight(1f) else Modifier) {
            val star = if (compact) Modifier.weight(1f).height(48.dp) else Modifier.size(48.dp)
            for (n in 1..5) Box(
                star.semantics { contentDescription = "评为 $n 星"; selected = mark.stars == n }
                    .clickable { lib.change(p) { it.copy(stars = if (it.stars == n) 0 else n) } },
                contentAlignment = Alignment.Center
            ) {
                Text("★", color = if (mark.stars >= n) deskOrange else Color(0xff747679), fontSize = 17.sp)
            }
        }
        if (!compact) Row(verticalAlignment = Alignment.CenterVertically) {
            DeskButton("上一张", icon = StudioIcon.Previous, enabled = index > 0) { move(-1) }
            Text("${index + 1} / $total", fontSize = 12.sp, color = muted)
            DeskButton("下一张", icon = StudioIcon.Next, enabled = index + 1 < total) { move(1) }
        }
    }
}

@Composable
private fun CompareCanvas(
    a: Album,
    lib: Library,
    sequence: List<Photo>,
    p: Photo,
    base: Photo,
    quad: Boolean,
    linked: Boolean,
    view: Viewport,
    update: (Viewport) -> Unit,
    move: (Int) -> Unit,
    hide: () -> Unit,
    select: (Photo) -> Unit,
    original: Boolean,
    portrait: Boolean,
    phone: Boolean,
    showShootingCard: Boolean,
    showFocusBox: Boolean,
    showGrid: Boolean
) {
    var peek by remember(base) { mutableStateOf(false) }
    val developMode by lib.developMode.collectAsState()
    val tiles = remember(sequence, p, base, quad) {
        val candidates = sequence.filter { it != base }
        val active = candidates.indexOf(p).coerceAtLeast(0)
        val start = (active / 3 * 3).coerceAtMost((candidates.size - 3).coerceAtLeast(0))
        if (quad && candidates.size >= 3) listOf(base) + candidates.subList(start, start + 3) else listOf(base, p)
    }
    Column(Modifier.fillMaxSize().background(Color(0xff111111))) {
        tiles.chunked(if (portrait && !quad) 1 else 2).forEach { row ->
            Row(Modifier.weight(1f).fillMaxWidth()) {
                row.forEach { item ->
                    val active = item == p
                    var independent by remember(item, linked) { mutableStateOf(view) }
                    var tileInfo by remember(item.key, showShootingCard, showFocusBox) { mutableStateOf<ShootingInfo?>(null) }
                    if (showShootingCard || showFocusBox) {
                        LaunchedEffect(item.key, a.mark(item).recipe) {
                            tileInfo = lib.inspect(item, a.mark(item).recipe)
                        }
                    }
                    Column(
                        Modifier.weight(1f).fillMaxHeight().padding(1.dp)
                            .clip(frameShape).border(2.dp, if (active) deskOrange else rule, frameShape).padding(2.dp).clip(controlShape)
                    ) {
                        val hold = phone && item == base
                        val header = Modifier.fillMaxWidth().background(deskBar)
                        val action = if (hold) header.pointerInput(base) {
                            detectTapGestures(onPress = {
                                peek = true
                                try { tryAwaitRelease() } finally { peek = false }
                            })
                        } else header.clickable(enabled = item != base) { select(item) }
                        val prefix = when {
                            hold -> "按住看 A   "
                            item == base -> "A · 固定   "
                            else -> ""
                        }
                        Text(
                            prefix + item.name,
                            action.heightIn(min = if (phone) 40.dp else 28.dp)
                                .padding(horizontal = 6.dp, vertical = if (phone) 12.dp else 6.dp),
                            fontSize = 12.sp,
                            lineHeight = 16.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        CanvasPhoto(
                            Modifier.weight(1f).fillMaxWidth(),
                            lib,
                            item,
                            if (linked || active) view else independent,
                            { if (linked || active) update(it) else independent = it },
                            { if (item != base) move(it) },
                            { if (active || item == base) hide() else select(item) },
                            "",
                            a.mark(item).takeIf { !original && (it.edited || (item.raw && developMode==DevelopMode.CameraMatched)) }?.recipe,
                            info = tileInfo,
                            showShootingCard = showShootingCard,
                            showFocusBox = showFocusBox,
                            showGrid = showGrid
                        )
                    }
                }
            }
        }
    }
    if (peek && phone) {
        CanvasPhoto(
            Modifier.fillMaxSize(),
            lib,
            base,
            view,
            {},
            {},
            {},
            "A  ·  ${base.name}",
            a.mark(base).takeIf { !original && (it.edited || (base.raw && developMode==DevelopMode.CameraMatched)) }?.recipe
        )
    }
}

@Composable
internal fun StudioWorkspace(
    tablet: Boolean,
    a: Album,
    lib: Library,
    sequence: List<Photo>,
    draft: MutableState<String?>,
    open: () -> Unit,
    help: () -> Unit,
    recent: (() -> Unit)?,
    folder: String,
    filterFolder: (String) -> Unit,
    selected: Set<String>,
    clear: () -> Unit,
    export: (List<Photo>) -> Unit,
    onOpenBurst: () -> Unit,
    gallery: @Composable (Photo?) -> Unit
) {
    var phoneTools by rememberSaveable { mutableStateOf(true) }
    var phoneGroup by rememberSaveable { mutableStateOf(phoneGroups.first()) }
    var sources by remember { mutableStateOf(false) }
    val p = a.selected
    val base = a.base
    var last by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(p) { if (p != null) last = p.key }
    val focus = p ?: remember(sequence, selected, last) {
        sequence.firstOrNull { it.key in selected } ?: sequence.firstOrNull { it.key == last } ?: sequence.firstOrNull()
    }
    val index = sequence.indexOf(focus)
    val previousRecipe = remember(sequence, index, a.marks) {
        if (index > 0) a.mark(sequence[index - 1]).recipe else null
    }
    val mark = focus?.let { a.mark(it) } ?: Mark()
    val edit = remember(draft.value, mark.recipe) { draft.value?.let(Recipe::parse) ?: mark.recipe }
    val dirty = edit != mark.recipe

    var original by remember(p) { mutableStateOf(false) }
    var view by remember(base) { mutableStateOf(Viewport()) }
    var strip by rememberSaveable { mutableStateOf(true) }
    var hidden by rememberSaveable { mutableStateOf(false) }
    var linked by rememberSaveable { mutableStateOf(true) }
    var quad by rememberSaveable { mutableStateOf(false) }
    var beforeAfter by remember(p, base) { mutableStateOf(false) }
    var pinnedSnapshot by remember(p, base) { mutableStateOf<Bitmap?>(null) }
    var detail by remember(p) { mutableStateOf(false) }
    var clipboard by remember { mutableStateOf<Recipe?>(null) }
    var selectivePasteOpen by remember { mutableStateOf(false) }
    var batchGradeOpen by remember { mutableStateOf(false) }
    var pending by remember { mutableStateOf<(() -> Unit)?>(null) }
    var saving by remember { mutableStateOf(false) }

    // Interactive canvas tools (White Balance Gray Pipette, Local Point, Clone Patch)
    var canvasTool by remember(p, base) { mutableStateOf(CanvasTool.None) }
    var activeLocal by remember(p) { mutableIntStateOf(0) }
    var activePatch by remember(p) { mutableIntStateOf(0) }
    var pendingCloneSource by remember(p, canvasTool) { mutableStateOf<Pair<Float, Float>?>(null) }

    // Viewer overlay toggles persisted in Library
    val showShootingCard by lib.showShootingCard.collectAsState()
    val showFocusBox by lib.showFocusBox.collectAsState()
    val showGrid by lib.showGridLines.collectAsState()
    val showCanvasHistogram by lib.showCanvasHistogram.collectAsState()

    val scope = rememberCoroutineScope()
    val undo by lib.history.collectAsState()
    val redo by lib.redoCount.collectAsState()
    var image by remember(focus) { mutableStateOf<Bitmap?>(null) }
    var info by remember(focus) { mutableStateOf<ShootingInfo?>(null) }
    var ready by remember(focus) { mutableStateOf(false) }
    var failure by remember(focus) { mutableStateOf("") }
    var retry by remember { mutableIntStateOf(0) }

    val developMode by lib.developMode.collectAsState()
    val proof = when {
        p == null || original -> null
        dirty || mark.edited || detail || (focus?.raw==true && developMode==DevelopMode.CameraMatched) -> edit
        else -> null
    }
    var rendered by remember(focus) { mutableStateOf<Recipe?>(null) }
    var renderedMode by remember(focus) { mutableStateOf<DevelopMode?>(null) }
    var renderedStatus by remember(focus) { mutableStateOf<DevelopStatus?>(null) }

    LaunchedEffect(focus, edit.turns, edit.straighten, edit.crop, edit.distortion, edit.perspective) {
        // First metadata for a new photo remains immediate. While adjusting
        // geometry, keep the last coherent info and coalesce intermediate work.
        if (info != null) delay(65)
        val latest = focus?.let { lib.inspect(it, edit) }
        ensureActive()
        info = latest
    }

    LaunchedEffect(focus, proof, p == null, retry,developMode) {
        ready = false
        failure = ""
        if (focus == null) return@LaunchedEffect
        try {
            val frame=when {
                proof==null || p==null -> null
                dirty -> { delay(65);lib.studio.previewFrame(focus,proof,mode=developMode) }
                else -> lib.proofFrame(focus,proof,developMode)
            }
            val result=frame?.bitmap ?: lib.load(focus,if(p==null) 0 else 1)
            ensureActive()
            image = checkNotNull(result) { "暂无预览，请检查原片" }
            rendered = proof
            renderedMode=developMode
            renderedStatus=frame?.status
            ready = true
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            failure = e.message ?: "读取失败"
        }
    }

    fun navigate(action: () -> Unit) {
        if (saving) return
        if (dirty) {
            original = false
            pending = action
        } else action()
    }

    fun save(after: (() -> Unit)? = null) {
        if (p == null || !ready || rendered != edit || renderedMode!=developMode || original || saving) return
        saving = true
        scope.launch {
            try {
                if (lib.commit(p, edit, image,developMode,renderedStatus)) {
                    draft.value = null
                    pending = null
                    after?.invoke()
                }
            } finally {
                saving = false
            }
        }
    }

    val canSave = ready && rendered == edit && renderedMode==developMode && !original && !saving
    val change: (Recipe) -> Unit = { recipe ->
        if (!saving) {
            original = false
            draft.value = if (recipe == mark.recipe) null else recipe.encode()
        }
    }

    if (selectivePasteOpen && clipboard != null && focus != null) {
        SelectivePasteDialog(
            source = clipboard!!,
            isRaw = focus.raw,
            onDismiss = { selectivePasteOpen = false },
            onApply = { fields ->
                change(fields.apply(edit, clipboard!!, focus.raw))
                selectivePasteOpen = false
            }
        )
    }

    if (batchGradeOpen && focus != null) {
        BatchGradeDialog(
            a = a,
            lib = lib,
            currentPhoto = focus,
            currentRecipe = edit,
            visiblePhotos = sequence,
            selectedKeys = selected,
            onDismiss = { batchGradeOpen = false }
        )
    }

    pending?.let { action ->
        AlertDialog(
            shape = menuShape,
            onDismissRequest = { pending = null },
            title = { Text("保存当前调整？") },
            text = { Text("${p?.name} 有未保存的修改。") },
            confirmButton = { TextButton({ save(action) }, enabled = canSave) { Text("保存并继续") } },
            dismissButton = {
                TextButton({ pending = null }, enabled = !saving) { Text("继续调整") }
                TextButton({ pending = null; draft.value = null; action() }, enabled = !saving) { Text("放弃修改") }
            }
        )
    }

    val select: (Photo) -> Unit = { item ->
        if (item != p && item != base) navigate {
            if (base == null) view = Viewport()
            lib.select(item)
        }
    }
    val move: (Int) -> Unit = { step ->
        var pos = index + step
        if (sequence.getOrNull(pos) == base) pos += step
        sequence.getOrNull(pos)?.let(select)
    }
    fun back() {
        when {
            canvasTool != CanvasTool.None -> canvasTool = CanvasTool.None
            detail -> detail = false
            hidden -> hidden = false
            pinnedSnapshot != null -> pinnedSnapshot = null
            beforeAfter -> beforeAfter = false
            base != null -> lib.compare(null, p!!)
            p != null -> navigate { view = Viewport(); lib.select(null) }
            else -> clear()
        }
    }
    BackHandler(p != null || selected.isNotEmpty() || canvasTool != CanvasTool.None) { back() }

    BoxWithConstraints(Modifier.fillMaxSize().background(Color(0xff111111))) {
        val phone = !tablet
        val landscapePhone = phone && maxWidth >= 540.dp && maxWidth > maxHeight
        val portrait = if (phone) !landscapePhone else maxHeight > maxWidth * 1.13f
        val spacious = tablet && maxWidth >= 980.dp && !portrait
        val tiny = maxWidth < 760.dp
        var left by key(tablet, spacious, p == null) { rememberSaveable { mutableStateOf(spacious || p == null) } }
        var right by key(tablet, spacious, p == null) { rememberSaveable { mutableStateOf(spacious || p != null) } }
        val showLeft = tablet && left && !hidden && !detail
        val showRight = !hidden && !detail && if (phone)
            p != null && base == null && phoneTools && !beforeAfter && pinnedSnapshot == null && (landscapePhone || maxHeight >= 330.dp)
        else right && (!showLeft || spacious)
        val leftWidth = (maxWidth * .176f).coerceIn(164.dp, 260.dp)
        val rightWidth = if (phone) (maxWidth * .39f).coerceIn(244.dp, 352.dp) else (maxWidth * .26f).coerceIn(256.dp, 372.dp)
        val showStrip = strip && (tablet || maxHeight >= if (landscapePhone) 310.dp else 480.dp)
        val filmHeight = when {
            landscapePhone -> 58.dp
            phone -> if (maxHeight >= 730.dp) 74.dp else 60.dp
            maxHeight < 540.dp -> 62.dp
            maxHeight < 690.dp -> 84.dp
            else -> 100.dp
        }

        val inspector: @Composable (Boolean) -> Unit = { horizontal ->
            if (phone && p != null) {
                PhoneInspector(
                    p = p, mark = mark, image = image, info = info, lib = lib, edit = edit,
                    group = phoneGroup, pick = { phoneGroup = it }, change = change,
                    canvasTool = canvasTool, onCanvasTool = { canvasTool = it },
                    activeLocal = activeLocal, onSelectLocal = { activeLocal = it },
                    activePatch = activePatch, onSelectPatch = { activePatch = it }
                )
            } else {
                Inspector(
                    p = focus, mark = mark, image = image, info = info, lib = lib, edit = edit,
                    editing = p != null && base == null,
                    openPhoto = { focus?.let { lib.compare(null, it) } },
                    change = change,
                    previousRecipe = previousRecipe,
                    clipboard = clipboard,
                    copy = { clipboard = edit; lib.notice("已复制全部调整") },
                    onSelectivePaste = { selectivePasteOpen = true },
                    onPinGrade = { focus?.let { lib.pinGrade(it, edit) } },
                    onOpenBatchGrade = { batchGradeOpen = true },
                    canvasTool = canvasTool, onCanvasTool = { canvasTool = it },
                    activeLocal = activeLocal, onSelectLocal = { activeLocal = it },
                    activePatch = activePatch, onSelectPatch = { activePatch = it },
                    horizontal = horizontal
                )
            }
        }
        val navigation: @Composable () -> Unit = {
            Navigator(
                a, image, folder,
                { sources = false; navigate { filterFolder(it) } },
                { sources = false; navigate(open) },
                recent?.let { { sources = false; navigate(it) } },
                { sources = false; navigate { lib.open(null) } },
                { sources = false; navigate { a.tree?.let { lib.open(Uri.parse(it)) } } },
                { sources = false; help() }
            )
        }
        if (sources) AlertDialog(
            shape = menuShape,
            onDismissRequest = { sources = false },
            text = { navigation() },
            confirmButton = { TextButton({ sources = false }) { Text("关闭") } }
        )

        val toGallery: () -> Unit = { navigate { view = Viewport(); lib.select(null) } }
        val toSingle: () -> Unit = { focus?.let { lib.compare(null, it) } }
        val compare: () -> Unit = {
            if (focus != null && base == null && sequence.size > 1) navigate {
                quad = false
                lib.compare(focus, sequence.getOrNull(index + 1) ?: sequence.first())
            }
        }
        val deliver: () -> Unit = {
            navigate { export(if (p != null) listOf(p) else if (selected.isEmpty()) sequence else sequence.filter { it.key in selected }) }
        }
        val bottom = showRight && portrait && p != null
        val aspect = remember(p, image != null) { image?.let { it.width.toFloat() / it.height } ?: 1.5f }
        val bottomHeight = if (phone) phonePanelHeight(maxWidth, maxHeight, if (showStrip) filmHeight else 0.dp, aspect)
        else (maxHeight * .32f).coerceIn(220.dp, 380.dp)

        if (detail && p != null) {
            Column {
                Row(Modifier.fillMaxWidth().background(deskBar), verticalAlignment = Alignment.CenterVertically) {
                    DeskButton("‹ 返回") { detail = false }
                    Text(p.name, Modifier.weight(1f), fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    DeskButton("1:1", active = true) { detail = false }
                }
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    val current = image
                    if (failure.isNotEmpty()) DeskButton("读取失败 · 重试") { retry++ }
                    else if (ready && rendered == edit && renderedMode==developMode && current != null) DetailCanvas(p, lib, edit, current)
                    else CircularProgressIndicator()
                }
            }
            return@BoxWithConstraints
        }

        Column(Modifier.fillMaxSize()) {
            if (phone && !hidden) {
                val menu = buildList {
                    if (p != null && base == null) {
                        if (dirty) add(PhoneCommand("取消调整") { navigate { original = false } })
                        if (focus?.raw == true) add(PhoneCommand(if(developMode==DevelopMode.CameraMatched) "切换至独立显影" else "切换至机内基准") {
                            lib.setDevelopMode(if(developMode==DevelopMode.CameraMatched) DevelopMode.Independent else DevelopMode.CameraMatched)
                        })
                        if (dirty || mark.edited) add(PhoneCommand(if (beforeAfter) "关闭前后对照" else "调整前后对照") {
                            original = false; pinnedSnapshot = null; beforeAfter = !beforeAfter
                        })
                        add(PhoneCommand(if (pinnedSnapshot != null) "退出固定对比" else "固定当前画面对比", image != null) {
                            pinnedSnapshot = if (pinnedSnapshot != null) null else image
                            beforeAfter = false
                        })
                        add(PhoneCommand("顺时针旋转 90°") { change(edit.rotate(1)) })
                        add(PhoneCommand("逆时针旋转 90°") { change(edit.rotate(3)) })
                        add(PhoneCommand("复制调整") { clipboard = edit; lib.notice("已复制全部调整") })
                        add(PhoneCommand("粘贴调整", clipboard != null) { clipboard?.let { src -> change(PasteFields.all().apply(edit, src, p.raw)) } })
                        add(PhoneCommand("选择性粘贴…", clipboard != null) { selectivePasteOpen = true })
                        add(PhoneCommand("上一张设置", previousRecipe != null) { previousRecipe?.let { prev -> change(PasteFields.all().apply(edit, prev, p.raw)) } })
                        add(PhoneCommand("设为调色样片") { lib.pinGrade(p, edit) })
                        add(PhoneCommand("批量调色…") { batchGradeOpen = true })
                        add(PhoneCommand(if (edit.bypass) "恢复全部调整" else "暂停全部调整") { change(edit.copy(bypass = !edit.bypass)) })
                        add(PhoneCommand("重置全部参数") { change(Recipe()) })
                    }
                    if (base != null) add(PhoneCommand(if (original) "看调整" else "看原图") { original = !original })
                    add(PhoneCommand("连拍审片工作台…", sequence.any { it.raw }, onOpenBurst))
                    add(PhoneCommand(if (showShootingCard) "隐藏拍摄信息卡" else "显示拍摄信息卡") { lib.setShowShootingCard(!showShootingCard) })
                    add(PhoneCommand(if (showFocusBox) "隐藏相机对焦框" else "显示相机对焦框") { lib.setShowFocusBox(!showFocusBox) })
                    add(PhoneCommand(if (showGrid) "隐藏参考网格" else "显示参考网格") { lib.setShowGridLines(!showGrid) })
                    add(PhoneCommand(if (showCanvasHistogram) "隐藏图上直方图" else "显示图上直方图") { lib.setShowCanvasHistogram(!showCanvasHistogram) })
                    add(PhoneCommand("撤销", undo > 0 && !dirty && !saving) { lib.undo() })
                    add(PhoneCommand("重做", redo > 0 && !dirty && !saving) { lib.redo() })
                    if (p != null) {
                        add(PhoneCommand(if (strip) "隐藏胶片条" else "显示胶片条") { strip = !strip })
                        add(PhoneCommand("适窗") { view = Viewport() })
                        add(PhoneCommand("上一张") { move(-1) })
                        add(PhoneCommand("下一张") { move(1) })
                    }
                    add(PhoneCommand("目录与离线原片") { sources = true })
                    add(PhoneCommand("使用说明") { help() })
                }
                PhoneHeader(
                    p, index, sequence.size, selected.size,
                    landscapePhone && this@BoxWithConstraints.maxWidth >= 706.dp,
                    dirty, canSave, { save() }, open, deliver, menu
                ) {
                    DeskTab("图库", active = p == null, click = toGallery)
                    DeskTab("单图", active = p != null && base == null, enabled = focus != null, click = toSingle)
                    DeskTab("对比", active = base != null, enabled = sequence.size >= 2, click = compare)
                    Spacer(Modifier.padding(horizontal = 3.dp).width(1.dp).height(20.dp).background(rule))
                    if (p == null) {
                        DeskButton("目录") { sources = true }
                        if (recent != null) DeskButton("最近", click = recent)
                        DeskButton("离线") { lib.open(null) }
                    } else if (base != null) {
                        DeskButton(if (quad) "双图" else "四图", enabled = sequence.size >= 4) { quad = !quad }
                        DeskButton("联动", active = linked) { linked = !linked }
                        DeskButton("替换") { lib.compare(p, base) }
                    } else {
                        DeskButton("1:1") { original = false; detail = true }
                        DeskButton("原图", active = original) { beforeAfter = false; original = !original }
                        DeskButton(if (beforeAfter) "前后" else "调整", active = beforeAfter || showRight) {
                            if (beforeAfter) beforeAfter = false else phoneTools = !phoneTools
                        }
                    }
                }
                HorizontalDivider(color = rule)
            } else if (!hidden) {
                if (!tiny || portrait) Row(
                    Modifier.fillMaxWidth().heightIn(min = 32.dp).background(deskDark).padding(horizontal = 10.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Image(painterResource(R.drawable.nefkon_mark), null, Modifier.size(22.dp))
                    Text("  NefKon", Modifier.weight(1f), fontSize = 16.sp, fontWeight = FontWeight.Medium)
                    Text(
                        focus?.name ?: "图库",
                        fontSize = 13.sp,
                        maxLines = 1,
                        color = muted,
                        modifier = Modifier.widthIn(max = this@BoxWithConstraints.maxWidth * .45f),
                        overflow = TextOverflow.Ellipsis
                    )
                    Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) {
                        Text(
                            when {
                                dirty -> "未保存"
                                p == null -> "${sequence.size} 张"
                                renderedStatus!=null && ready && renderedMode==developMode -> renderedStatus!!.title
                                mark.edited -> "已调整"
                                p.raw -> "内嵌预览"
                                else -> p.ext.uppercase()
                            },
                            color = if (dirty) deskOrange else muted,
                            fontSize = 12.sp
                        )
                    }
                }
                Row(Modifier.fillMaxWidth().background(deskBar), verticalAlignment = Alignment.CenterVertically) {
                    Row(Modifier.weight(1f).horizontalScroll(rememberScrollState())) {
                        DeskButton("导航", icon = StudioIcon.LeftPanel, active = showLeft) {
                            left = !showLeft; if (left && !spacious) right = false
                        }
                        DeskButton("打开", icon = StudioIcon.Open, showLabel = !tiny) { navigate(open) }
                        DeskButton("撤销", icon = StudioIcon.Undo, enabled = undo > 0 && !dirty && !saving) { lib.undo() }
                        if (redo > 0) DeskButton("重做", icon = StudioIcon.Redo, enabled = !dirty && !saving) { lib.redo() }
                        DeskButton("连拍", icon = StudioIcon.Burst, showLabel = !tiny, enabled = sequence.any { it.raw }, click = onOpenBurst)
                    }
                    val tab = Modifier.width(if (tiny) 60.dp else 78.dp)
                    DeskTab("图库", tab, active = p == null, click = toGallery)
                    DeskTab("单图", tab, active = p != null && base == null, enabled = focus != null, click = toSingle)
                    DeskTab("对比", tab, active = base != null, enabled = sequence.size >= 2, click = compare)
                    Row(Modifier.weight(1f), horizontalArrangement = Arrangement.End) {
                        if (dirty) DeskButton("保存", icon = StudioIcon.Save, showLabel = !tiny, active = true, enabled = canSave) { save() }
                        DeskButton(
                            if (p == null && selected.isNotEmpty()) "批量" else "导出",
                            icon = StudioIcon.Export,
                            showLabel = !tiny || selected.isNotEmpty(),
                            enabled = focus != null,
                            click = deliver
                        )
                        DeskButton("面板", icon = StudioIcon.RightPanel, active = showRight) {
                            right = !showRight; if (right && !spacious) left = false
                        }
                    }
                }
                HorizontalDivider(color = rule)
            }

            Row(Modifier.fillMaxWidth().weight(1f)) {
                if (showLeft) {
                    Box(Modifier.width(leftWidth)) { navigation() }
                    VerticalDivider(color = rule)
                }
                Column(Modifier.weight(1f).fillMaxHeight()) {
                    if (p == null) gallery(focus)
                    else {
                        if (tablet && !hidden) Row(
                            Modifier.fillMaxWidth().background(deskBar).horizontalScroll(rememberScrollState()),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween
                        ) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                DeskButton("胶片", icon = StudioIcon.Film, active = strip) { strip = !strip }
                                DeskButton("拍摄信息", icon = StudioIcon.Info, active = showShootingCard) { lib.setShowShootingCard(!showShootingCard) }
                                DeskButton("对焦框", icon = StudioIcon.Focus, active = showFocusBox) { lib.setShowFocusBox(!showFocusBox) }
                                DeskButton("参考网格", icon = StudioIcon.Grid, active = showGrid) { lib.setShowGridLines(!showGrid) }
                                DeskButton("图上直方图", icon = StudioIcon.Histogram, active = showCanvasHistogram) { lib.setShowCanvasHistogram(!showCanvasHistogram) }
                                DeskButton("全屏", icon = StudioIcon.Fullscreen) { hidden = true }
                                if (base != null) {
                                    DeskButton(if (quad) "双图" else "四图", enabled = sequence.size >= 4) { quad = !quad }
                                    DeskButton("替换基准") { lib.compare(p, base) }
                                    DeskButton("联动", active = linked) { linked = !linked }
                                    DeskButton(if (original) "看调整" else "看原图", active = original) { original = !original }
                                } else {
                                    DeskButton(if (original) "看调整" else "看原图", active = original) { original = !original }
                                    if (dirty || mark.edited) DeskButton("前后", active = beforeAfter) {
                                        original = false; pinnedSnapshot = null; beforeAfter = !beforeAfter
                                    }
                                    DeskButton(if (pinnedSnapshot != null) "退出固定" else "固定对比", active = pinnedSnapshot != null, enabled = image != null) {
                                        pinnedSnapshot = if (pinnedSnapshot != null) null else image
                                        beforeAfter = false
                                    }
                                    if (dirty) DeskButton("取消") { navigate { original = false } }
                                }
                            }
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                DeskButton("适窗") { view = Viewport() }
                                if (base == null) DeskButton("1:1") { original = false; detail = true }
                                Text("%.0f%%".format(view.zoom * 100), fontSize = 12.sp, color = muted)
                                DeskButton("缩小", icon = StudioIcon.Minus, enabled = view.zoom > 1f) {
                                    view = Viewport((view.zoom / 1.25f).coerceAtLeast(1f))
                                }
                                DeskButton("放大", icon = StudioIcon.Plus, enabled = view.zoom < 8f) {
                                    view = Viewport((view.zoom * 1.25f).coerceAtMost(8f))
                                }
                            }
                        }

                        if (canvasTool != CanvasTool.None && base == null) {
                            Row(
                                Modifier.fillMaxWidth().background(studioSelected).padding(horizontal = 12.dp, vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                val hint = when (canvasTool) {
                                    CanvasTool.GrayPipette -> "白平衡吸管：轻点画面中的中性灰区域采样"
                                    CanvasTool.LocalPoint -> "控制点模式：轻点画面添加或移动局部控制点"
                                    CanvasTool.ClonePatch -> if (pendingCloneSource == null) "克隆补丁：先轻点采样来源位置" else "克隆补丁：再轻点需要修复的目标位置"
                                    CanvasTool.None -> ""
                                }
                                Text(hint, Modifier.weight(1f), fontSize = 12.sp, color = Color.White)
                                DeskButton("结束", active = true) { canvasTool = CanvasTool.None; pendingCloneSource = null }
                            }
                        }

                        Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                            if (base != null) {
                                CompareCanvas(
                                    a, lib, sequence, p, base, quad && sequence.size >= 4,
                                    linked, view, { view = it }, move, { hidden = !hidden }, select,
                                    original, portrait, phone, showShootingCard, showFocusBox, showGrid
                                )
                            } else {
                                val current = image
                                if (current != null && pinnedSnapshot != null) {
                                    val pair: @Composable (Modifier) -> Unit = { mod ->
                                        CanvasPhoto(mod, lib, p, view, { view = it }, {}, { hidden = !hidden }, "固定快照", null, pinnedSnapshot)
                                        CanvasPhoto(mod, lib, p, view, { view = it }, move, { hidden = !hidden }, "当前画面", null, current)
                                    }
                                    if (portrait) Column { pair(Modifier.weight(1f).fillMaxWidth()) }
                                    else Row { pair(Modifier.weight(1f)) }
                                } else if (current != null && beforeAfter && !original && (dirty || mark.edited)) {
                                    val pair: @Composable (Modifier) -> Unit = { mod ->
                                        CanvasPhoto(mod, lib, p, view, { view = it }, {}, { hidden = !hidden }, "调整前", Recipe())
                                        CanvasPhoto(mod, lib, p, view, { view = it }, move, { hidden = !hidden }, "调整后", null, current)
                                    }
                                    if (portrait) Column { pair(Modifier.weight(1f).fillMaxWidth()) }
                                    else Row { pair(Modifier.weight(1f)) }
                                } else if (current != null) {
                                    CanvasPhoto(
                                        Modifier.fillMaxSize().padding(if (hidden) 0.dp else 6.dp),
                                        lib, p, view, { view = it }, move, { hidden = !hidden },
                                        "", null,
                                        if (view.zoom > 1.2f && proof == null && ready) null else current,
                                        info = info,
                                        showShootingCard = showShootingCard,
                                        showFocusBox = showFocusBox,
                                        showGrid = showGrid,
                                        showHistogram = showCanvasHistogram,
                                        canvasTool = canvasTool,
                                        activeEdit = edit,
                                        pendingCloneSource = pendingCloneSource,
                                        onToolTap = { nx, ny, rgb ->
                                            when (canvasTool) {
                                                CanvasTool.GrayPipette -> {
                                                    if (rgb != null) {
                                                        val res = lib.studio.grayBalance(rgb.first, rgb.second, rgb.third, edit.warmth, edit.tint)
                                                        if (res != null) {
                                                            change(edit.copy(warmth = res.first, tint = res.second, wbPreset = 0, wbKelvin = 0))
                                                            canvasTool = CanvasTool.None
                                                        } else {
                                                            lib.notice("该区域过亮或过暗，请选择中性灰区域")
                                                        }
                                                    }
                                                }
                                                CanvasTool.LocalPoint -> {
                                                    val freeIdx = edit.local.indexOfFirst { !it.active }
                                                    val targetIdx = if (freeIdx >= 0) freeIdx else activeLocal.coerceIn(0, 7)
                                                    val existing = edit.local[targetIdx]
                                                    activeLocal = targetIdx
                                                    change(
                                                        edit.setLocalPoint(
                                                            targetIdx,
                                                            LocalPointState(
                                                                active = true,
                                                                x = nx,
                                                                y = ny,
                                                                radius = if (existing.active) existing.radius else 0.15f,
                                                                ev = if (existing.active) existing.ev else 0f,
                                                                saturation = if (existing.active) existing.saturation else 0f
                                                            )
                                                        ).setGroupEnabled(GROUP_LOCAL, true)
                                                    )
                                                }
                                                CanvasTool.ClonePatch -> {
                                                    val src = pendingCloneSource
                                                    if (src == null) {
                                                        pendingCloneSource = nx to ny
                                                    } else {
                                                        val freeIdx = edit.patches.indexOfFirst { !it.active }
                                                        val targetIdx = if (freeIdx >= 0) freeIdx else activePatch.coerceIn(0, 7)
                                                        activePatch = targetIdx
                                                        change(
                                                            edit.setClonePatch(
                                                                targetIdx,
                                                                ClonePatchState(true, src.first, src.second, nx, ny, 0.06f)
                                                            )
                                                        )
                                                        pendingCloneSource = null
                                                    }
                                                }
                                                CanvasTool.None -> Unit
                                            }
                                        }
                                    )
                                }
                                if (failure.isNotEmpty()) Column(Modifier.background(deskPanel).padding(12.dp)) {
                                    Text(failure, fontSize = 14.sp)
                                    DeskButton("重试") { retry++ }
                                } else if (!ready) {
                                    if (image == null) CircularProgressIndicator()
                                    else LinearProgressIndicator(Modifier.fillMaxWidth().align(Alignment.BottomCenter))
                                }
                            }
                        }
                        if (!hidden) {
                            if (showStrip) Filmstrip(lib, sequence, p, base, filmHeight, select)
                            RatingBar(p, mark, lib, index, sequence.size, move, phone)
                        }
                    }
                }
                if (showRight && !bottom) {
                    VerticalDivider(color = rule)
                    Box(Modifier.width(rightWidth)) { inspector(false) }
                }
            }
            if (bottom) {
                HorizontalDivider(color = rule)
                Box(Modifier.height(bottomHeight)) { inspector(true) }
            }
        }
    }
}
