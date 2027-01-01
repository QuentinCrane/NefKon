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
import androidx.compose.ui.input.key.*
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.LifecycleOwner
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.collect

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
    openQueue: () -> Unit,
    openSettings: () -> Unit,
    help: () -> Unit
) {
    val folders = remember(a.photos) {
        a.photos.map { it.folder }.distinct().flatMap { path ->
            path.indices.filter { path[it] == '/' }.map { path.take(it + 1) }
        }.distinct().sorted()
    }
    val counts = remember(a.marks) {
        listOf(
            a.marks.values.count { it.stars > 0 },
            a.marks.values.count { it.favorite },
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
            Text(
                "入选 ${counts[0]} · 收藏 ${counts[1]} · 已调 ${counts[2]} · 保护 ${counts[3]}",
                Modifier.padding(12.dp),
                color = muted,
                fontSize = 12.sp
            )
            DeskButton("任务队列", icon = StudioIcon.Queue, showLabel = true, click = openQueue)
            DeskButton("设置", icon = StudioIcon.Settings, showLabel = true, click = openSettings)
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
            DeskButton("收藏", icon = StudioIcon.Favorite, showLabel = !compact, active = mark.favorite) {
                lib.change(p) { it.copy(favorite = !it.favorite) }
            }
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
    showGrid: Boolean,
    showClipping: Boolean,
    colorSpaceWire: Int
) {
    var peek by remember(base) { mutableStateOf(false) }
    val visualDemand=lib.visualDemand.collectAsState().value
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
                        LaunchedEffect(item.key, a.mark(item).recipe,visualDemand) {
                            if(!visualDemand.visible)return@LaunchedEffect
                            tileInfo = lib.inspect(item, a.mark(item).recipe,visualDemand)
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
                            a.mark(item).takeIf { !original && (it.edited || (item.raw && developMode == DevelopMode.CameraMatched)) }?.recipe,
                            info = tileInfo,
                            showShootingCard = showShootingCard,
                            showFocusBox = showFocusBox,
                            showGrid = showGrid,
                            showClipping = showClipping,
                            colorSpaceWire = colorSpaceWire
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
            a.mark(base).takeIf { !original && (it.edited || (base.raw && developMode == DevelopMode.CameraMatched)) }?.recipe,
            colorSpaceWire = colorSpaceWire
        )
    }
}

@Composable
internal fun StudioWorkspace(
    tablet: Boolean,
    a: Album,
    lib: Library,
    sequence: List<Photo>,
    displayColor: DisplayColorInfo,
    open: () -> Unit,
    help: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenQueue: () -> Unit,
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
    var phoneInspectorTab by rememberSaveable { mutableIntStateOf(0) }
    var phoneRatingOverride by rememberSaveable { mutableStateOf<Boolean?>(null) }
    var phoneStripOverride by rememberSaveable{mutableStateOf<Boolean?>(null)}
    val mobileAdjustmentLayout by lib.adjustmentLayout.collectAsState()
    var sources by remember { mutableStateOf(false) }
    val p = a.selected
    val base = a.base
    var last by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(p) { if (p != null) last = p.key }
    val focus = p ?: remember(sequence, selected, last) {
        sequence.firstOrNull { it.key in selected } ?: sequence.firstOrNull { it.key == last } ?: sequence.firstOrNull()
    }
    val index = remember(sequence,focus?.key) { sequence.indexOf(focus) }
    val previousRecipe = remember(sequence, index, a.marks) {
        if (index > 0) sequence[index - 1].let{AdjustmentTransfer(a.mark(it).recipe,it.raw)} else null
    }
    val mark = focus?.let { a.mark(it) } ?: Mark()

    // Typed in-session draft + undo/redo stack owned by Library (survives recomposition, zero TOML churn on drags).
    val liveDraftKey by lib.liveDraftKey.collectAsState()
    val liveDraft by lib.liveDraft.collectAsState()
    val draftCanUndo by lib.draftCanUndo.collectAsState()
    val draftCanRedo by lib.draftCanRedo.collectAsState()
    LaunchedEffect(p?.key, mark.recipe) {
        if (p == null) {
            lib.bindDraftPhoto(null, Recipe())
        } else if (liveDraftKey != p.key) {
            lib.bindDraftPhoto(p, mark.recipe)
        } else if (liveDraft == null) {
            lib.clearDraft(mark.recipe)
        }
    }
    val edit = if (p != null && liveDraftKey == p.key && liveDraft != null) liveDraft!! else mark.recipe
    val dirty = p != null && edit != mark.recipe

    var original by remember(p) { mutableStateOf(false) }
    var view by remember(base) { mutableStateOf(Viewport()) }
    var strip by rememberSaveable { mutableStateOf(true) }
    var hidden by rememberSaveable { mutableStateOf(false) }
    var linked by rememberSaveable { mutableStateOf(true) }
    var quad by rememberSaveable { mutableStateOf(false) }
    var beforeAfter by remember(p, base) { mutableStateOf(false) }
    var pinnedSnapshot by remember(p, base) { mutableStateOf<Bitmap?>(null) }
    var comparedVersionRecipe by remember(p, base) { mutableStateOf<Recipe?>(null) }
    var detail by remember(p) { mutableStateOf(false) }
    var clipboard by remember { mutableStateOf<AdjustmentTransfer?>(null) }
    var selectivePasteOpen by remember { mutableStateOf(false) }
    var batchGradeOpen by remember { mutableStateOf(false) }
    var pendingBatchPreset by remember { mutableStateOf<AdjustmentPreset?>(null) }
    var pending by remember { mutableStateOf<(() -> Unit)?>(null) }
    var saving by remember { mutableStateOf(false) }

    // Interactive canvas tools (White Balance Gray Pipette, Local Point, Clone Patch) + feather mask overlay
    var canvasTool by remember(p, base) { mutableStateOf(CanvasTool.None) }
    var activeLocal by remember(p) { mutableIntStateOf(0) }
    var activePatch by remember(p) { mutableIntStateOf(0) }
    var showLocalMask by remember(p) { mutableStateOf(false) }
    var maskOverlayLayer by remember(p,base) { mutableStateOf<Int?>(null) }
    var maskOverlay by remember(p,base) { mutableStateOf<Pair<MaskLayerOverlayKey,Bitmap>?>(null) }
    var maskOverlayError by remember(p,base) { mutableStateOf(false) }
    var maskOverlayRetry by remember(p,base) { mutableIntStateOf(0) }
    var overlayTaskToken by remember(p,base) { mutableLongStateOf(0L) }
    var pendingCloneSource by remember(p, canvasTool) { mutableStateOf<Pair<Float, Float>?>(null) }

    // Cancel-safe denoise transaction (Task 5)
    val denoiseTx = remember(p?.key) { DenoiseTransaction() }
    var denoiseTxSeq by remember(p?.key) { mutableLongStateOf(0L) }
    var denoiseBusy by remember(p?.key) { mutableStateOf(false) }

    // Viewer overlay toggles & adaptive performance budget persisted in Library
    val showShootingCard by lib.showShootingCard.collectAsState()
    val showFocusBox by lib.showFocusBox.collectAsState()
    val showGrid by lib.showGridLines.collectAsState()
    val showCanvasHistogram by lib.showCanvasHistogram.collectAsState()
    val showClipping by lib.showClippingWarning.collectAsState()
    val renderBudget by lib.renderBudget.collectAsState()
    val visualDemand=lib.visualDemand.collectAsState().value
    val progress by lib.progress.collectAsState()

    val scope = rememberCoroutineScope()
    val undo by lib.history.collectAsState()
    val redo by lib.redoCount.collectAsState()
    var image by remember(focus) { mutableStateOf<Bitmap?>(null) }
    var info by remember(focus) { mutableStateOf<ShootingInfo?>(null) }
    var ready by remember(focus) { mutableStateOf(false) }
    var failure by remember(focus) { mutableStateOf("") }
    var retry by remember { mutableIntStateOf(0) }

    val developMode by lib.developMode.collectAsState()
    val previewColorSpace = displayColor.activePreviewColorSpaceWire
    val proof = when {
        p == null || original -> null
        dirty || mark.edited || detail || (focus?.raw == true && developMode == DevelopMode.CameraMatched) -> edit
        else -> null
    }
    var rendered by remember(focus) { mutableStateOf<Recipe?>(null) }
    var renderedMode by remember(focus) { mutableStateOf<DevelopMode?>(null) }
    var renderedStatus by remember(focus) { mutableStateOf<DevelopStatus?>(null) }
    var renderedSourceHash by remember(focus) { mutableStateOf<String?>(null) }
    var renderedEdge by remember(focus) { mutableIntStateOf(0) }
    var renderedColor by remember(focus) { mutableIntStateOf(0) }

    // A view-only coverage request belongs to the single-image editor. Retain
    // only one plane and reuse it across local strength-only slider edits.
    val maskOverlayAllowed=p!=null && base==null && !original && !detail && !beforeAfter &&
        pinnedSnapshot==null && comparedVersionRecipe==null
    val selectedLayer=maskOverlayLayer?.let { edit.maskStack.layers.getOrNull(it) }
    val layerAvailable=maskOverlayAllowed && !edit.bypass && edit.isGroupEnabled(GROUP_LOCAL) &&
        selectedLayer?.active==true && !selectedLayer.disabled
    LaunchedEffect(layerAvailable,maskOverlayLayer) {
        if(maskOverlayLayer!=null && !layerAvailable) maskOverlayLayer=null
    }
    val wantedMaskOverlay=remember(layerAvailable,image,renderedSourceHash,maskOverlayLayer,p,edit,developMode,renderedEdge,previewColorSpace) {
        if(layerAvailable) {
            val bmp=image; val sha=renderedSourceHash; val layer=maskOverlayLayer
            if(bmp!=null && sha!=null && layer!=null)
                MaskLayerOverlayKey.of(p.key,sha,edit,developMode,renderedEdge,previewColorSpace,layer,bmp.width,bmp.height)
            else null
        } else null
    }
    val readyMaskOverlay=wantedMaskOverlay?.takeIf { ready && rendered==edit && renderedMode==developMode && renderedColor==previewColorSpace }
    LaunchedEffect(wantedMaskOverlay,readyMaskOverlay,maskOverlayRetry,visualDemand) {
        if(overlayTaskToken!=0L){lib.studio.cancelMaskOverlay();overlayTaskToken=0L}
        if(!lib.acceptsVisual(visualDemand) || wantedMaskOverlay==null){maskOverlay=null;maskOverlayError=false;return@LaunchedEffect}
        if(maskOverlay?.first!=wantedMaskOverlay){maskOverlay=null;maskOverlayError=false}
        if(readyMaskOverlay==null || maskOverlay?.first==wantedMaskOverlay)return@LaunchedEffect
        val photo=p ?: return@LaunchedEffect
        val token=lib.studio.cancelMaskOverlay()
        if(token==0L){maskOverlayError=true;return@LaunchedEffect}
        overlayTaskToken=token;maskOverlayError=false
        val unpublished=UnpublishedResource<Bitmap>{if(!it.isRecycled)it.recycle()}
        try {
            val result=lib.studio.maskLayerOverlay(photo,wantedMaskOverlay,token,renderBudget.nativeLruSlots)
            unpublished.hold(result)
            ensureActive();lib.requireVisual(visualDemand)
            maskOverlay=wantedMaskOverlay to result;unpublished.published()
        } catch(e:CancellationException){throw e}
        catch(_:Exception){maskOverlayError=true}
        catch(_:OutOfMemoryError){maskOverlayError=true}
        finally {unpublished.close();if(overlayTaskToken==token)overlayTaskToken=0L}
    }
    val shownMaskOverlay=remember(maskOverlay,wantedMaskOverlay,image,rendered,renderedSourceHash,renderedMode,renderedColor) {
        maskOverlay?.takeIf { (key,_) ->
            val bmp=image
            bmp!=null && key==wantedMaskOverlay && key.matchesRendered(rendered,renderedSourceHash,bmp.width,bmp.height,renderedMode,renderedColor)
        }?.second
    }
    val overlayContext=LocalContext.current
    DisposableEffect(overlayContext,p?.key,base?.key) {
        fun release() {
            if(overlayTaskToken!=0L)lib.studio.cancelMaskOverlay()
            overlayTaskToken=0L;maskOverlayLayer=null;maskOverlay=null;maskOverlayError=false
        }
        val owner=overlayContext.visualLifecycleOwner()
        val observer=LifecycleEventObserver { _, event -> if(event==Lifecycle.Event.ON_STOP)release() }
        val callbacks=object:android.content.ComponentCallbacks2 {
            override fun onConfigurationChanged(newConfig:android.content.res.Configuration)=Unit
            @Suppress("DEPRECATION")
            override fun onTrimMemory(level:Int){if(level>=android.content.ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW)release()}
            @Suppress("OVERRIDE_DEPRECATION","DEPRECATION")
            override fun onLowMemory(){release()}
        }
        owner?.lifecycle?.addObserver(observer)
        val app=overlayContext.applicationContext
        app.registerComponentCallbacks(callbacks)
        onDispose {
            app.unregisterComponentCallbacks(callbacks);owner?.lifecycle?.removeObserver(observer)
            if(overlayTaskToken!=0L)lib.studio.cancelMaskOverlay()
        }
    }

    // Never let speculative neighbor I/O compete with a pending foreground
    // frame, active edits, detail inspection or an isolated comparison.
    val neighborEligible=visualDemand.visible && NeighborPrefetchPolicy.eligible(ready && renderedMode==developMode && renderedColor==previewColorSpace && renderedEdge==renderBudget.previewEdge,dirty,p!=null && base==null &&
        !beforeAfter && !original && pinnedSnapshot==null && comparedVersionRecipe==null && maskOverlayLayer==null && canvasTool==CanvasTool.None,detail,renderBudget.prefetchNeighbors)
    LaunchedEffect(p?.key,base?.key,a.generation,sequence,index,neighborEligible,renderBudget.prefetchNeighbors) {
        if(neighborEligible && p!=null) lib.prefetchAround(sequence,p,index)
        else lib.cancelNeighborPrefetch()
    }
    DisposableEffect(lib){onDispose{lib.cancelNeighborPrefetch()}}

    LaunchedEffect(focus, edit.turns, edit.straighten, edit.crop, edit.distortion, edit.perspective,visualDemand) {
        if(!visualDemand.visible)return@LaunchedEffect
        if (info != null) delay(65)
        val latest = focus?.let { lib.inspect(it, edit,visualDemand) }
        lib.requireVisual(visualDemand)
        ensureActive()
        info = latest
    }

    // One in-flight preview per photo/context. Conflation retains the newest
    // draft during a drag; an absolute rate deadline does not restart on input.
    val latestProof by rememberUpdatedState(proof)
    val latestDirty by rememberUpdatedState(dirty)
    val latestPreviewBudget by rememberUpdatedState(renderBudget)
    var previousVisualEpoch by remember{mutableLongStateOf(visualDemand.epoch)}
    LaunchedEffect(focus, p == null, retry, developMode, previewColorSpace, renderBudget.previewEdge,visualDemand) {
        if(!visualDemand.visible)return@LaunchedEffect
        val resumed=previousVisualEpoch!=visualDemand.epoch
        previousVisualEpoch=visualDemand.epoch
        val retain=resumed && ready && image!=null && rendered==latestProof && renderedMode==developMode &&
            renderedColor==previewColorSpace && renderedEdge==renderBudget.previewEdge
        if(!retain){ready=false;failure=""}
        val selected = focus ?: return@LaunchedEffect
        val pace = PreviewPacer()
        var completed = retain
        var lastRecipe: Recipe? = if(retain) rendered else null
        snapshotFlow { latestProof }.conflate().collect {
            if(!lib.acceptsVisual(visualDemand))return@collect
            val incoming=latestProof
            val heavy=incoming?.rawDenoise?.let { it!=rendered?.rawDenoise && it>0 }==true
            val wait=pace.waitMs(android.os.SystemClock.elapsedRealtime(),if(heavy) 110L else latestPreviewBudget.debounceMs)
            if(wait>0) delay(wait)
            if(!lib.acceptsVisual(visualDemand))return@collect
            val requested=latestProof
            val requestedBudget=latestPreviewBudget
            if(completed && lastRecipe==requested) {
                ready=true
                return@collect
            }
            ready=false
            failure=""
            pace.started(android.os.SystemClock.elapsedRealtime())
            var attempts=0
            while(true) {
                val unpublished=UnpublishedResource<Bitmap>{if(!it.isRecycled)it.recycle()}
                try {
                    val direct=requested!=null && p!=null && latestDirty
                    val frame=when {
                        requested==null || p==null -> null
                        direct -> lib.studio.previewFrame(selected,requested,mode=developMode,
                            maxEdge=requestedBudget.previewEdge,colorSpaceWire=previewColorSpace,
                            lruSlots=requestedBudget.nativeLruSlots,request=lib.visualRequest(visualDemand))
                        else -> lib.proofFrame(selected,requested,developMode,previewColorSpace,visualDemand)
                    }
                    if(direct)frame?.bitmap?.let(unpublished::hold)
                    val result=frame?.bitmap ?: lib.load(selected,if(p==null) 0 else 1,visualDemand)
                    ensureActive();lib.requireVisual(visualDemand)
                    image=checkNotNull(result) { "缺少预览，请检查原片" }
                    unpublished.published()
                    rendered=requested
                    renderedMode=developMode
                    renderedStatus=frame?.status
                    renderedSourceHash=frame?.sourceHash;renderedEdge=requestedBudget.previewEdge;renderedColor=previewColorSpace
                    completed=true;lastRecipe=requested
                    // Intermediate same-photo frames are useful while adjusting;
                    // only the exact latest recipe is marked ready/saveable.
                    ready=latestProof==requested
                    if(ready && denoiseTx.inProgress) {
                        denoiseTx.commit(denoiseTxSeq)
                        denoiseBusy=false
                    }
                    break
                } catch(e: CancellationException) {
                    ensureActive() // real context/selection cancellation must exit
                    if(!lib.acceptsVisual(visualDemand))break
                    if(latestProof!=requested) break // pending latest draft follows
                    if(attempts++==0) { delay(12);continue }
                    failure="预览已中断，请重试"
                    break
                } catch(e: Exception) {
                    // Never roll back a newer edit because an older frame failed.
                    if(lib.acceptsVisual(visualDemand) && latestProof==requested) {
                        if(denoiseTx.inProgress) {
                            val rollback=denoiseTx.cancel(denoiseTxSeq)
                            denoiseBusy=false
                            if(rollback!=null && p!=null) {
                                lib.updateDraft(p, mark.recipe, rollback, null)
                                lib.notice("降噪渲染失败，已恢复修改前配方")
                            }
                        }
                        failure=e.message ?: "读取失败"
                    }
                    break
                }finally{unpublished.close()}
            }
        }
    }

    var autoJob by remember { mutableStateOf<Job?>(null) }
    var autoTicket by remember { mutableStateOf<EditorAnalysisRequest?>(null) }
    var autoSerial by remember { mutableLongStateOf(0L) }
    val autoBusy=autoTicket?.kind==EditorAnalysisKind.Tone
    val autoWbBusy=autoTicket?.kind==EditorAnalysisKind.WhiteBalance
    fun cancelEditorAnalysis() {
        if(autoTicket==null)return
        autoSerial++
        if(autoTicket?.kind==EditorAnalysisKind.Tone)lib.studio.cancelAutoTone()
        autoJob?.cancel();autoJob=null;autoTicket=null
    }
    val autoOwner=LocalContext.current.visualLifecycleOwner()
    DisposableEffect(p?.key,p?.revision,base?.key,developMode,beforeAfter,comparedVersionRecipe,pinnedSnapshot,original,autoOwner){
        val observer=LifecycleEventObserver{_,event -> if(event==Lifecycle.Event.ON_STOP)cancelEditorAnalysis()}
        autoOwner?.lifecycle?.addObserver(observer)
        onDispose{autoOwner?.lifecycle?.removeObserver(observer);cancelEditorAnalysis()}
    }
    fun navigate(action: () -> Unit) {
        cancelEditorAnalysis()
        if (saving) return
        if (dirty) {
            original = false
            pending = action
        } else action()
    }

    fun save(after: (() -> Unit)? = null) {
        cancelEditorAnalysis()
        if (p == null || !ready || rendered != edit || renderedMode != developMode || original || saving) return
        saving = true
        scope.launch {
            try {
                if (lib.commit(p, edit, image, developMode, renderedStatus, previewColorSpace)) {
                    lib.clearDraft(edit)
                    pending = null
                    after?.invoke()
                }
            } finally {
                saving = false
            }
        }
    }

    val canSave = ready && rendered == edit && renderedMode == developMode && !original && !saving
    val change: (Recipe, String?) -> Unit = { recipe, coalesceKey ->
        if (!saving && p != null) {
            cancelEditorAnalysis()
            original = false
            comparedVersionRecipe = null
            if (recipe.rawDenoise != edit.rawDenoise && denoiseTx.inProgress) lib.studio.cancelActiveRender()
            if (recipe.rawDenoise != edit.rawDenoise && recipe.rawDenoise > 0) {
                if (!denoiseTx.inProgress) {
                    denoiseTxSeq++
                    denoiseTx.begin(denoiseTxSeq, edit)
                }
                denoiseBusy = true
            }
            lib.updateDraft(p, mark.recipe, recipe, coalesceKey)
        }
    }

    val canAnalyze=visualDemand.visible && p!=null && base==null && !saving && !denoiseBusy && !original &&
        !beforeAfter && comparedVersionRecipe==null && pinnedSnapshot==null
    val canAuto=canAnalyze && AutoToneMerge.allowed(edit)
    val canAutoWb=canAnalyze && p.raw && AutoWhiteBalance.allowed(edit)
    fun startEditorAnalysis(kind:EditorAnalysisKind) {
        if(autoTicket?.kind==kind){cancelEditorAnalysis();return}
        val photo=p?:return
        if(!lib.acceptsVisual(visualDemand) || !(if(kind==EditorAnalysisKind.Tone)canAuto else canAutoWb))return
        cancelEditorAnalysis()
        val serial=++autoSerial
        val ticket=EditorAnalysisRequest(serial,kind,AutoToneTicket(photo.key,photo.revision,developMode,edit))
        autoTicket=ticket
        autoJob=scope.launch {
            try {
                ensureActive();lib.requireVisual(visualDemand)
                val proposed=when(kind){
                    EditorAnalysisKind.Tone -> lib.studio.recommendAutoTone(photo,edit,developMode,
                        renderBudget.previewEdge,renderBudget.nativeLruSlots,lib.visualAutoRequest(visualDemand))
                    EditorAnalysisKind.WhiteBalance -> lib.studio.estimateAwb(photo,developMode){lib.requireVisual(visualDemand)}
                        ?.let{AutoWhiteBalance.merge(edit,it)}
                }
                ensureActive();lib.requireVisual(visualDemand)
                val album=lib.state.value
                val active=album.selected
                val saved=active?.let{album.mark(it).recipe}?:Recipe()
                val current=if(lib.liveDraftKey.value==active?.key)lib.liveDraft.value?:saved else saved
                val editing=album.base==null && !saving && !original && !beforeAfter &&
                    comparedVersionRecipe==null && pinnedSnapshot==null && !denoiseBusy
                if(ticket.canCommit(autoTicket,autoSerial,active?.key,active?.revision,lib.developMode.value,current,editing)) {
                    autoTicket=null;autoJob=null
                    if(proposed!=null) {
                        if(proposed!=current){
                            if(kind==EditorAnalysisKind.WhiteBalance)lib.recordToolUse(ToolBlock.Basic)
                            change(proposed,null)
                        }
                    } else lib.notice(if(kind==EditorAnalysisKind.Tone)"未能完成自动调色" else "未能估算白平衡")
                }
            } catch(e:CancellationException){throw e}
            catch(e:Exception){if(serial==autoSerial)lib.notice(if(kind==EditorAnalysisKind.Tone)"自动调色未完成" else "自动白平衡未完成")}
            finally{if(serial==autoSerial){autoTicket=null;autoJob=null}}
        }
    }
    val autoTone:()->Unit = { startEditorAnalysis(EditorAnalysisKind.Tone) }
    val autoWb:()->Unit = { startEditorAnalysis(EditorAnalysisKind.WhiteBalance) }
    val toggleMonochrome:()->Unit={
        if(p!=null && base==null && !saving && !edit.bypass && edit.isGroupEnabled(GROUP_STYLE)) {
            change(edit.copy(monochrome=!edit.monochrome),null)
        }
    }
    val cancelDenoise: () -> Unit = {
        lib.studio.cancelActiveRender()
        val prev = denoiseTx.cancel()
        denoiseBusy = false
        if (prev != null && p != null) {
            lib.updateDraft(p, mark.recipe, prev, null)
            lib.notice("已取消降噪并还原至修改前配方")
        }
    }

    val canUndoAction = !saving && ((p != null && draftCanUndo) || (!dirty && undo > 0))
    val canRedoAction = !saving && ((p != null && draftCanRedo) || (!dirty && redo > 0))
    fun performUndo() {
        cancelEditorAnalysis()
        if (saving) return
        if (p != null && draftCanUndo) {
            original = false
            lib.undoDraft(p, mark.recipe)
        } else if (!dirty && undo > 0) {
            lib.undo()
        }
    }
    fun performRedo() {
        cancelEditorAnalysis()
        if (saving) return
        if (p != null && draftCanRedo) {
            original = false
            lib.redoDraft(p, mark.recipe)
        } else if (!dirty && redo > 0) {
            lib.redo()
        }
    }

    if (selectivePasteOpen && clipboard != null && focus != null) {
        SelectivePasteDialog(
            source = clipboard!!.recipe,
            isRaw = focus.raw,
            sourceRaw=clipboard!!.sourceRaw,
            onDismiss = { selectivePasteOpen = false },
            onApply = { fields ->
                change(fields.apply(edit, clipboard!!, focus.raw), null)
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

    pendingBatchPreset?.let { preset ->
        val targets = remember(sequence, selected) {
            if (selected.isNotEmpty()) sequence.filter { it.key in selected } else sequence
        }
        AlertDialog(
            shape = menuShape,
            onDismissRequest = { pendingBatchPreset = null },
            title = { Text("批量套用预设「${preset.name}」") },
            text = {
                Text(
                    "将套用到当前${if (selected.isNotEmpty()) "已选" else "可见"}的 ${targets.size} 张照片（自动跳过受保护照片，支持一键撤销）。",
                    fontSize = 13.sp
                )
            },
            confirmButton = {
                TextButton({
                    lib.applyPresetBatch(preset, targets)
                    pendingBatchPreset = null
                }) { Text("确认套用") }
            },
            dismissButton = { TextButton({ pendingBatchPreset = null }) { Text("取消") } }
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
                TextButton({ pending = null; lib.clearDraft(mark.recipe); action() }, enabled = !saving) { Text("放弃修改") }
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
            autoTicket!=null -> cancelEditorAnalysis()
            canvasTool != CanvasTool.None -> { canvasTool = CanvasTool.None; pendingCloneSource = null }
            detail -> detail = false
            hidden -> hidden = false
            comparedVersionRecipe != null -> comparedVersionRecipe = null
            pinnedSnapshot != null -> pinnedSnapshot = null
            beforeAfter -> beforeAfter = false
            base != null -> lib.compare(null, p!!)
            p != null && !tablet && phoneInspectorTab!=0 -> phoneInspectorTab=0
            p != null && !tablet && phoneTools -> phoneTools=false
            p != null -> navigate { view = Viewport(); lib.select(null) }
            else -> clear()
        }
    }
    BackHandler(p != null || selected.isNotEmpty() || canvasTool != CanvasTool.None || comparedVersionRecipe != null) { back() }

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

    // Hardware keyboard shortcut handler for tablets/Chromebooks (bubbles after text fields so search/XMP typing is never intercepted).
    val keyboardModifier = Modifier.focusable().onKeyEvent { ev ->
        if (ev.type != KeyEventType.KeyDown) return@onKeyEvent false
        val ctrl = ev.isCtrlPressed || ev.isMetaPressed
        val shift = ev.isShiftPressed
        when {
            ctrl && ev.key == Key.Z && shift -> { if (canRedoAction) performRedo(); true }
            ctrl && ev.key == Key.Z -> { if (canUndoAction) performUndo(); true }
            ctrl && ev.key == Key.Y -> { if (canRedoAction) performRedo(); true }
            ctrl && ev.key == Key.S -> { if (dirty && canSave) save(); true }
            ctrl && ev.key == Key.C && p != null -> { clipboard = AdjustmentTransfer(edit,focus?.raw); lib.notice(if (edit.maskStack.rasterIds.isEmpty()) "已复制全部调整" else "已复制可复用调整，智能蒙版仅用于本照片"); true }
            ctrl && ev.key == Key.V && shift && p != null && clipboard != null -> { selectivePasteOpen = true; true }
            ctrl && ev.key == Key.V && p != null && clipboard != null -> {
                clipboard?.let { src -> change(PasteFields.all().apply(edit, src, p.raw), null) }
                true
            }
            ctrl && ev.key == Key.E && focus != null -> { deliver(); true }
            ctrl && ev.key == Key.O -> { navigate(open); true }
            ctrl && ev.key == Key.Comma -> { onOpenSettings(); true }
            ev.key == Key.Escape -> { back(); true }
            !ctrl && p != null && ev.key == Key.DirectionLeft -> { move(-1); true }
            !ctrl && p != null && ev.key == Key.DirectionRight -> { move(1); true }
            !ctrl && p != null && ev.key == Key.Zero -> { lib.change(p) { it.copy(stars = 0) }; true }
            !ctrl && p != null && ev.key == Key.One -> { lib.change(p) { it.copy(stars = if (it.stars == 1) 0 else 1) }; true }
            !ctrl && p != null && ev.key == Key.Two -> { lib.change(p) { it.copy(stars = if (it.stars == 2) 0 else 2) }; true }
            !ctrl && p != null && ev.key == Key.Three -> { lib.change(p) { it.copy(stars = if (it.stars == 3) 0 else 3) }; true }
            !ctrl && p != null && ev.key == Key.Four -> { lib.change(p) { it.copy(stars = if (it.stars == 4) 0 else 4) }; true }
            !ctrl && p != null && ev.key == Key.Five -> { lib.change(p) { it.copy(stars = if (it.stars == 5) 0 else 5) }; true }
            !ctrl && p != null && ev.key == Key.X && !mark.protected -> { lib.change(p) { it.copy(stars = if (it.stars < 0) 0 else -1) }; true }
            !ctrl && p != null && ev.key == Key.P -> { lib.change(p) { it.copy(protected = !it.protected) }; true }
            !ctrl && p != null && ev.key == Key.L -> { lib.change(p) { it.copy(favorite = !it.favorite) }; true }
            !ctrl && ev.key == Key.G -> { toGallery(); true }
            !ctrl && ev.key == Key.Enter && p == null && focus != null -> { toSingle(); true }
            !ctrl && ev.key == Key.C && sequence.size >= 2 -> { compare(); true }
            !ctrl && p != null && ev.key == Key.Backslash -> {
                original = false; pinnedSnapshot = null; comparedVersionRecipe = null; beforeAfter = !beforeAfter; true
            }
            !ctrl && p != null && ev.key == Key.J -> { lib.setShowClippingWarning(!showClipping); true }
            !ctrl && p != null && ev.key == Key.F -> { hidden = !hidden; true }
            else -> false
        }
    }

    BoxWithConstraints(Modifier.fillMaxSize().background(Color(0xff111111)).then(keyboardModifier)) {
        val phonePlan=MobileWorkspacePlan.forWindow(maxWidth.value.toInt(),maxHeight.value.toInt(),phoneTools,strip,phoneRatingOverride,phoneStripOverride)
        val phone = !phonePlan.tablet
        val landscapePhone = phone && phonePlan.sideDock
        val portrait = if(phone)!landscapePhone else maxHeight>maxWidth*1.13f
        val spacious = !phone && maxWidth>=980.dp && !portrait
        val tiny = maxWidth<760.dp
        var left by key(phone,spacious,p==null){rememberSaveable{mutableStateOf(spacious||p==null)}}
        var right by key(phone,spacious,p==null){rememberSaveable{mutableStateOf(spacious||p!=null)}}
        val showLeft = !phone && left && !hidden && !detail
        val comparable=p!=null && base==null && !beforeAfter && pinnedSnapshot==null && comparedVersionRecipe==null
        val showRight = !hidden && !detail && if(phone)
            comparable && phoneTools && (landscapePhone || maxHeight>=330.dp)
        else right && (!showLeft||spacious)
        val leftWidth=(maxWidth*.176f).coerceIn(164.dp,260.dp)
        val rightWidth=if(phone)phonePlan.paneWidth.dp else (maxWidth*.26f).coerceIn(256.dp,372.dp)
        val filmHeight=phonePlan.filmHeight.dp
        val showStrip=filmHeight>0.dp
        val showRating=!phone || phonePlan.ratingVisible

        val inspector: @Composable (Boolean) -> Unit = { horizontal ->
            if (phone && p != null) {
                PhoneInspector(
                    p = p, mark = mark, image = image, info = info, lib = lib, edit = edit,
                    group=phoneGroup,pick={phoneGroup=it},viewTab=phoneInspectorTab,onViewTab={phoneInspectorTab=it},
                    closePanel={phoneTools=false;phoneInspectorTab=0;canvasTool=CanvasTool.None},change=change,
                    onAutoWb=autoWb,autoWbBusy=autoWbBusy,canAutoWb=canAutoWb,
                    canvasTool = canvasTool, onCanvasTool = { canvasTool = it },
                    activeLocal = activeLocal, onSelectLocal = { activeLocal = it },
                    activePatch = activePatch, onSelectPatch = { activePatch = it },
                    showLocalMask = showLocalMask, onToggleLocalMask = { showLocalMask = it },
                    maskOverlayLayer=maskOverlayLayer, onLayerOverlay=if(maskOverlayAllowed) { index -> maskOverlayLayer=index } else null,
                    denoiseBusy = denoiseBusy, onCancelDenoise = cancelDenoise,
                    onBatchApplyPreset = { pendingBatchPreset = it },
                    onCompareRecipe = { r ->
                        original = false; pinnedSnapshot = null; beforeAfter = false; comparedVersionRecipe = r
                    },
                    displayColor = displayColor
                )
            } else {
                Inspector(
                    p = focus, mark = mark, image = image, info = info, lib = lib, edit = edit,
                    editing = p != null && base == null,
                    openPhoto = { focus?.let { lib.compare(null, it) } },
                    change = change,
                    onAutoWb=autoWb,autoWbBusy=autoWbBusy,canAutoWb=canAutoWb,
                    previousRecipe = previousRecipe,
                    clipboard = clipboard,
                    copy = { clipboard = AdjustmentTransfer(edit,focus?.raw); lib.notice(if (edit.maskStack.rasterIds.isEmpty()) "已复制全部调整" else "已复制可复用调整，智能蒙版仅用于本照片") },
                    onSelectivePaste = { selectivePasteOpen = true },
                    onPinGrade = { focus?.let { lib.pinGrade(it, edit) } },
                    onOpenBatchGrade = { batchGradeOpen = true },
                    onBatchApplyPreset = { pendingBatchPreset = it },
                    onCompareRecipe = { r ->
                        original = false; pinnedSnapshot = null; beforeAfter = false; comparedVersionRecipe = r
                    },
                    canvasTool = canvasTool, onCanvasTool = { canvasTool = it },
                    activeLocal = activeLocal, onSelectLocal = { activeLocal = it },
                    activePatch = activePatch, onSelectPatch = { activePatch = it },
                    showLocalMask = showLocalMask, onToggleLocalMask = { showLocalMask = it },
                    maskOverlayLayer=maskOverlayLayer, onLayerOverlay=if(maskOverlayAllowed) { index -> maskOverlayLayer=index } else null,
                    denoiseBusy = denoiseBusy, onCancelDenoise = cancelDenoise,
                    displayColor = displayColor,
                    horizontal = horizontal
                )
            }
        }
        val movableInspector=remember { movableContentOf { content: @Composable () -> Unit -> content() } }
        val navigation: @Composable () -> Unit = {
            Navigator(
                a, image, folder,
                { sources = false; navigate { filterFolder(it) } },
                { sources = false; navigate(open) },
                recent?.let { { sources = false; navigate(it) } },
                { sources = false; navigate { lib.open(null) } },
                { sources = false; navigate { a.tree?.let { lib.open(Uri.parse(it)) } } },
                { sources = false; onOpenQueue() },
                { sources = false; onOpenSettings() },
                { sources = false; help() }
            )
        }
        if (sources) AlertDialog(
            shape = menuShape,
            onDismissRequest = { sources = false },
            text = { navigation() },
            confirmButton = { TextButton({ sources = false }) { Text("关闭") } }
        )

        val bottom = showRight && portrait && p != null
        val aspect = remember(p, image != null) { image?.let { it.width.toFloat() / it.height } ?: 1.5f }
        val bottomHeight = if (phone) phonePanelHeight(maxWidth,maxHeight,filmHeight,aspect,if(showRating)48.dp else 0.dp)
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
                    else if (ready && rendered == edit && renderedMode == developMode && current != null) {
                        DetailCanvas(p, lib, edit, current, previewColorSpace)
                    } else CircularProgressIndicator()
                }
            }
            return@BoxWithConstraints
        }

        Column(Modifier.fillMaxSize()) {
            if (phone && !hidden) {
                val menu = buildList {
                    if (p != null && base == null) {
                        if (dirty) add(PhoneCommand("取消调整") { navigate { original = false } })
                        if (focus?.raw == true) add(PhoneCommand(if (developMode == DevelopMode.CameraMatched) "切换至独立显影" else "切换至机内基准") {
                            lib.setDevelopMode(if (developMode == DevelopMode.CameraMatched) DevelopMode.Independent else DevelopMode.CameraMatched)
                        })
                        add(PhoneCommand(if (beforeAfter) "关闭前后对照" else "调整前后对照") {
                            original = false; pinnedSnapshot = null; comparedVersionRecipe = null; beforeAfter = !beforeAfter
                        })
                        add(PhoneCommand(if (pinnedSnapshot != null) "退出固定对比" else "固定当前画面对比", image != null) {
                            pinnedSnapshot = if (pinnedSnapshot != null) null else image
                            beforeAfter = false; comparedVersionRecipe = null
                        })
                        add(PhoneCommand("顺时针旋转 90°") { change(edit.rotate(1), null) })
                        add(PhoneCommand("逆时针旋转 90°") { change(edit.rotate(3), null) })
                        add(PhoneCommand("复制调整") { clipboard = AdjustmentTransfer(edit,focus?.raw); lib.notice(if (edit.maskStack.rasterIds.isEmpty()) "已复制全部调整" else "已复制可复用调整，智能蒙版仅用于本照片") })
                        add(PhoneCommand("粘贴调整", clipboard != null) { clipboard?.let { src -> change(PasteFields.all().apply(edit, src, p.raw), null) } })
                        add(PhoneCommand("选择性粘贴…", clipboard != null) { selectivePasteOpen = true })
                        add(PhoneCommand("上一张设置", previousRecipe != null) { previousRecipe?.let { prev -> change(PasteFields.all().apply(edit, prev, p.raw), null) } })
                        add(PhoneCommand("设为调色样片") { lib.pinGrade(p, edit) })
                        add(PhoneCommand("批量调色…") { batchGradeOpen = true })
                        add(PhoneCommand(if (edit.bypass) "恢复全部调整" else "暂停全部调整") { change(edit.copy(bypass = !edit.bypass), null) })
                        add(PhoneCommand("重置全部参数") { change(Recipe(), null) })
                    }
                    if (base != null) add(PhoneCommand(if (original) "看调整" else "看原图") { original = !original })
                    add(PhoneCommand("连拍审片工作台…", sequence.any { it.raw }, onOpenBurst))
                    add(PhoneCommand(if (showClipping) "关闭溢出警示" else "显示高光/暗部溢出警示") { lib.setShowClippingWarning(!showClipping) })
                    add(PhoneCommand(if (showShootingCard) "隐藏拍摄信息卡" else "显示拍摄信息卡") { lib.setShowShootingCard(!showShootingCard) })
                    add(PhoneCommand(if (showFocusBox) "隐藏相机对焦框" else "显示相机对焦框") { lib.setShowFocusBox(!showFocusBox) })
                    add(PhoneCommand(if (showGrid) "隐藏参考网格" else "显示参考网格") { lib.setShowGridLines(!showGrid) })
                    add(PhoneCommand(if (showCanvasHistogram) "隐藏图上直方图" else "显示图上直方图") { lib.setShowCanvasHistogram(!showCanvasHistogram) })
                    add(PhoneCommand("撤销", canUndoAction) { performUndo() })
                    add(PhoneCommand("重做", canRedoAction) { performRedo() })
                    if (p != null) {
                        add(PhoneCommand(if(showRating)"收起评分栏" else "显示评分栏"){
                            phoneRatingOverride=!showRating
                            if(!showRating && this@BoxWithConstraints.maxHeight<500.dp){phoneTools=false;phoneInspectorTab=0;canvasTool=CanvasTool.None}
                        })
                        add(PhoneCommand(if(showStrip)"隐藏胶片栏" else "显示胶片栏",showStrip || this@BoxWithConstraints.maxHeight>=400.dp || landscapePhone && this@BoxWithConstraints.maxHeight>=330.dp){
                            strip=!showStrip;phoneStripOverride=!showStrip
                            if(!showStrip && this@BoxWithConstraints.maxHeight<690.dp){phoneTools=false;phoneInspectorTab=0;canvasTool=CanvasTool.None}
                        })
                        add(PhoneCommand("适窗") { view = Viewport() })
                        add(PhoneCommand("上一张") { move(-1) })
                        add(PhoneCommand("下一张") { move(1) })
                    }
                    add(PhoneCommand("任务队列…") { onOpenQueue() })
                    add(PhoneCommand("设置…") { onOpenSettings() })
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
                    if(p!=null && base==null){
                        DeskButton(if(autoBusy)"取消自动" else "自动",icon=StudioIcon.Effects,showLabel=true,active=autoBusy,enabled=canAuto || autoBusy,click=autoTone)
                        DeskButton("黑白",icon=StudioIcon.Monochrome,showLabel=true,active=edit.monochrome,enabled=!saving && !edit.bypass && edit.isGroupEnabled(GROUP_STYLE),click=toggleMonochrome)
                    }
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
                        DeskButton("原图", active = original) { beforeAfter = false; comparedVersionRecipe = null; original = !original }
                        DeskButton(if (beforeAfter || comparedVersionRecipe != null) "返回" else "调整", active = beforeAfter || comparedVersionRecipe != null || showRight) {
                            when {
                                comparedVersionRecipe != null -> comparedVersionRecipe = null
                                beforeAfter -> beforeAfter = false
                                else -> {phoneTools = !phoneTools;if(!phoneTools){phoneInspectorTab=0;canvasTool=CanvasTool.None}}
                            }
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
                            buildString {
                                append(
                                    when {
                                        dirty -> "未保存"
                                        p == null -> "${sequence.size} 张"
                                        renderedStatus != null && ready && renderedMode == developMode -> renderedStatus!!.title
                                        mark.edited -> "已调整"
                                        p.raw -> "内嵌预览"
                                        else -> p.ext.uppercase()
                                    }
                                )
                                if (previewColorSpace == 1) append(" · P3")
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
                        DeskButton("撤销", icon = StudioIcon.Undo, enabled = canUndoAction) { performUndo() }
                        if (canRedoAction) DeskButton("重做", icon = StudioIcon.Redo, enabled = canRedoAction) { performRedo() }
                        DeskButton("连拍", icon = StudioIcon.Burst, showLabel = !tiny, enabled = sequence.any { it.raw }, click = onOpenBurst)
                    }
                    val tab = Modifier.width(if (tiny) 60.dp else 78.dp)
                    DeskTab("图库", tab, active = p == null, click = toGallery)
                    DeskTab("单图", tab, active = p != null && base == null, enabled = focus != null, click = toSingle)
                    DeskTab("对比", tab, active = base != null, enabled = sequence.size >= 2, click = compare)
                    Row(Modifier.weight(1f), horizontalArrangement = Arrangement.End) {
                        if (dirty) DeskButton("保存", icon = StudioIcon.Save, showLabel = !tiny, active = true, enabled = canSave) { save() }
                        DeskButton("队列", icon = StudioIcon.Queue, active = progress.pending > 0 || progress.busy, click = onOpenQueue)
                        DeskButton("设置", icon = StudioIcon.Settings, click = onOpenSettings)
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
                NefKonSidePanel(visible = showLeft, fromEnd = false) {
                    Row {
                        Box(Modifier.width(leftWidth)) { navigation() }
                        VerticalDivider(color = rule)
                    }
                }
                Column(Modifier.weight(1f).fillMaxHeight()) {
                    if (p == null) gallery(focus)
                    else {
                        if (!phone && !hidden) Row(
                            Modifier.fillMaxWidth().background(deskBar).horizontalScroll(rememberScrollState()),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween
                        ) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                if(base==null){
                                    DeskButton(if(autoBusy)"取消自动" else "自动",icon=StudioIcon.Effects,showLabel=true,active=autoBusy,enabled=canAuto || autoBusy,click=autoTone)
                                    DeskButton("黑白",icon=StudioIcon.Monochrome,showLabel=true,active=edit.monochrome,enabled=!saving && !edit.bypass && edit.isGroupEnabled(GROUP_STYLE),click=toggleMonochrome)
                                }
                                DeskButton("胶片", icon = StudioIcon.Film, active = strip) { strip = !strip }
                                DeskButton("拍摄信息", icon = StudioIcon.Info, active = showShootingCard) { lib.setShowShootingCard(!showShootingCard) }
                                DeskButton("对焦框", icon = StudioIcon.Focus, active = showFocusBox) { lib.setShowFocusBox(!showFocusBox) }
                                DeskButton("参考网格", icon = StudioIcon.Grid, active = showGrid) { lib.setShowGridLines(!showGrid) }
                                DeskButton("图上直方图", icon = StudioIcon.Histogram, active = showCanvasHistogram) { lib.setShowCanvasHistogram(!showCanvasHistogram) }
                                DeskButton("溢出", active = showClipping) { lib.setShowClippingWarning(!showClipping) }
                                DeskButton("全屏", icon = StudioIcon.Fullscreen) { hidden = true }
                                if (base != null) {
                                    DeskButton(if (quad) "双图" else "四图", enabled = sequence.size >= 4) { quad = !quad }
                                    DeskButton("替换基准") { lib.compare(p, base) }
                                    DeskButton("联动", active = linked) { linked = !linked }
                                    DeskButton(if (original) "看调整" else "看原图", active = original) { original = !original }
                                } else {
                                    DeskButton(if (original) "看调整" else "看原图", active = original) { original = !original }
                                    DeskButton("前后", active = beforeAfter) {
                                        original = false; pinnedSnapshot = null; comparedVersionRecipe = null; beforeAfter = !beforeAfter
                                    }
                                    DeskButton(if (pinnedSnapshot != null) "退出固定" else "固定对比", active = pinnedSnapshot != null, enabled = image != null) {
                                        pinnedSnapshot = if (pinnedSnapshot != null) null else image
                                        beforeAfter = false; comparedVersionRecipe = null
                                    }
                                    if (comparedVersionRecipe != null) {
                                        DeskButton("退出方案对比", active = true) { comparedVersionRecipe = null }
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
                                    CanvasTool.LocalPoint -> "控制点模式：轻点添加控制点，或直接拖动已有标记微调位置"
                                    CanvasTool.ClonePatch -> if (pendingCloneSource == null) "克隆补丁：轻点采样来源，或直接拖动已有源/目标标记" else "克隆补丁：再轻点需要修复的目标位置"
                                    CanvasTool.None -> ""
                                }
                                Text(hint, Modifier.weight(1f), fontSize = 12.sp, color = Color.White)
                                if (canvasTool == CanvasTool.LocalPoint) {
                                    DeskButton("蒙版", active = showLocalMask) { showLocalMask = !showLocalMask }
                                }
                                DeskButton("结束", active = true) { canvasTool = CanvasTool.None; pendingCloneSource = null }
                            }
                        }

                        Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                            if (base != null) {
                                CompareCanvas(
                                    a, lib, sequence, p, base, quad && sequence.size >= 4,
                                    linked, view, { view = it }, move, { hidden = !hidden }, select,
                                    original, portrait, phone, showShootingCard, showFocusBox, showGrid,
                                    showClipping, previewColorSpace
                                )
                            } else {
                                val current = image
                                if (current != null && comparedVersionRecipe != null) {
                                    val pair: @Composable (Modifier) -> Unit = { mod ->
                                        CanvasPhoto(mod, lib, p, view, { view = it }, {}, { comparedVersionRecipe = null }, "对比方案", comparedVersionRecipe, colorSpaceWire = previewColorSpace, tapToZoom = true)
                                        CanvasPhoto(mod, lib, p, view, { view = it }, move, { hidden = !hidden }, "当前画面", null, current, showClipping = showClipping, colorSpaceWire = previewColorSpace, tapToZoom = true)
                                    }
                                    if (portrait) Column { pair(Modifier.weight(1f).fillMaxWidth()) }
                                    else Row { pair(Modifier.weight(1f)) }
                                } else if (current != null && pinnedSnapshot != null) {
                                    val pair: @Composable (Modifier) -> Unit = { mod ->
                                        CanvasPhoto(mod, lib, p, view, { view = it }, {}, { hidden = !hidden }, "固定快照", null, pinnedSnapshot, colorSpaceWire = previewColorSpace, tapToZoom = true)
                                        CanvasPhoto(mod, lib, p, view, { view = it }, move, { hidden = !hidden }, "当前画面", null, current, showClipping = showClipping, colorSpaceWire = previewColorSpace, tapToZoom = true)
                                    }
                                    if (portrait) Column { pair(Modifier.weight(1f).fillMaxWidth()) }
                                    else Row { pair(Modifier.weight(1f)) }
                                } else if (current != null && beforeAfter && !original) {
                                    val pair: @Composable (Modifier) -> Unit = { mod ->
                                        CanvasPhoto(mod, lib, p, view, { view = it }, {}, { hidden = !hidden }, "调整前", Recipe(), colorSpaceWire = previewColorSpace, tapToZoom = true)
                                        CanvasPhoto(mod, lib, p, view, { view = it }, move, { hidden = !hidden }, "调整后", null, current, showClipping = showClipping, colorSpaceWire = previewColorSpace, tapToZoom = true)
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
                                        showClipping = showClipping,
                                        colorSpaceWire = previewColorSpace,
                                        canvasTool = canvasTool,
                                        activeEdit = edit,
                                        activeLocal = activeLocal,
                                        activePatch = activePatch,
                                        showLocalMask = showLocalMask,
                                        layerMaskOverlay = shownMaskOverlay,
                                        pendingCloneSource = pendingCloneSource,
                                        onSelectLocal = { activeLocal = it },
                                        onSelectPatch = { activePatch = it },
                                        onDragCommit = { updated -> change(updated, null) },
                                        onToolTap = { nx, ny, rgb ->
                                            val imgAspect = current.width.toFloat() / current.height.coerceAtLeast(1)
                                            when (canvasTool) {
                                                CanvasTool.GrayPipette -> {
                                                    if (rgb != null) {
                                                        val res = lib.studio.grayBalance(rgb.first, rgb.second, rgb.third, edit.warmth, edit.tint)
                                                        if (res != null) {
                                                            change(edit.copy(warmth = res.first, tint = res.second, wbPreset = 0, wbKelvin = 0), null)
                                                            canvasTool = CanvasTool.None
                                                        } else {
                                                            lib.notice("该区域过亮或过暗，请选择中性灰区域")
                                                        }
                                                    }
                                                }
                                                CanvasTool.LocalPoint -> {
                                                    val src = LocalGeometry.toSource(nx to ny, edit, imgAspect) ?: (nx to ny)
                                                    val added = LocalGeometry.addControl(edit, src)
                                                    if (added != null) {
                                                        activeLocal = added.second
                                                        change(added.first, null)
                                                    } else {
                                                        val targetIdx = activeLocal.coerceIn(0, 7)
                                                        val existing = edit.local[targetIdx]
                                                        change(
                                                            edit.setLocalPoint(
                                                                targetIdx,
                                                                existing.copy(active = true, x = src.first, y = src.second)
                                                            ).setGroupEnabled(GROUP_LOCAL, true).copy(bypass = false),
                                                            null
                                                        )
                                                    }
                                                }
                                                CanvasTool.ClonePatch -> {
                                                    val mapped = LocalGeometry.toSource(nx to ny, edit, imgAspect) ?: (nx to ny)
                                                    val src = pendingCloneSource
                                                    if (src == null) {
                                                        pendingCloneSource = mapped
                                                    } else {
                                                        val added = LocalGeometry.addClone(edit, src, mapped)
                                                        if (added != null) {
                                                            activePatch = added.second
                                                            change(added.first, null)
                                                        } else {
                                                            val targetIdx = activePatch.coerceIn(0, 7)
                                                            change(
                                                                edit.setClonePatch(
                                                                    targetIdx,
                                                                    ClonePatchState(true, src.first, src.second, mapped.first, mapped.second, 0.06f)
                                                                ).setGroupEnabled(GROUP_LOCAL, true).copy(bypass = false),
                                                                null
                                                            )
                                                        }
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
                            if(maskOverlayLayer!=null && maskOverlayAllowed) {
                                Row(Modifier.align(Alignment.BottomStart).padding(8.dp).clip(controlShape).background(ink.copy(alpha=.85f)).padding(start=9.dp),verticalAlignment=Alignment.CenterVertically) {
                                    Text(when {
                                        maskOverlayError -> "蒙版覆盖暂不可用"
                                        shownMaskOverlay==null -> "载入蒙版…"
                                        else -> "蒙版 ${(maskOverlayLayer ?: 0)+1}"
                                    },fontSize=12.sp,color=Color.White)
                                    if(maskOverlayError) DeskButton("重试") { maskOverlayRetry++ }
                                    DeskButton("关闭覆盖",active=true) { maskOverlayLayer=null }
                                }
                            }
                        }
                        if (!hidden) {
                            if (showStrip) Filmstrip(lib, sequence, p, base, filmHeight, select)
                            if(showRating)RatingBar(p,mark,lib,index,sequence.size,move,phone)
                        }
                    }
                }
                if(!bottom)NefKonSidePanel(visible=showRight,fromEnd=true) {
                    Row {
                        VerticalDivider(color = rule)
                        Box(Modifier.width(rightWidth)){movableInspector{inspector(false)}}
                    }
                }
            }
            if (bottom) {
                HorizontalDivider(color = rule)
                Box(Modifier.height(bottomHeight)){movableInspector{inspector(true)}}
            } else if(phone && portrait && comparable && !hidden && !detail && this@BoxWithConstraints.maxHeight>=330.dp) {
                HorizontalDivider(color=rule)
                MobileToolRail(mobileAdjustmentLayout,phoneGroup,false,{key -> phoneGroup=key;phoneInspectorTab=0;phoneTools=true})
            }
        }
    }
}
