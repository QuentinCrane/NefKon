package io.github.quentincrane.nefkon

import android.app.Application
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.MediaStore
import android.util.LruCache
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.sync.withPermit
import kotlin.math.pow

enum class ToolBlock(val title: String, val shortTitle: String, val terms: String) {
    Basic("基本 / 白平衡与曝光", "基础", "白平衡 wb white balance 色温 冷暖 色调 绿 品红 灰点 kelvin 曝光 曝光度 曝光补偿 ev exposure 自动影调 自动 auto 黑白 monochrome bw mix"),
    Picture("色彩风格", "色彩风格", "色彩风格 优化校准 profile raw 风格 快速锐化 中等锐化 纹理 清晰度 对比度 高光 阴影 白电平 黑电平 白色色阶 黑色色阶"),
    Dynamic("动态范围", "动态范围", "动态 d-lighting 动态范围 亮度 高光 阴影 亮暗平衡 高光阴影 压缩"),
    Color("亮度与色彩 / 去雾", "亮度与色彩", "亮度 色彩 高光 阴影 对比度 饱和度 去雾 去朦胧 dehaze color 黑白 混色 monochrome bw mix"),
    Curve("色调曲线", "曲线", "曲线 rgb 分通道 色阶 调色 tone curve 自由节点 平滑"),
    Lch("颜色混合与分级", "色彩分级", "色相 色度 色明度 颜色增强 鲜艳度 lch 旋转 颜色分级 分离色调 色轮 grading"),
    Portrait("人像增强", "人像", "皮肤 人像 柔化 肤色 色域"),
    Detail("降噪 / 锐化", "细节与降噪", "降噪 raw ai rawnind greycard nonlocal 锐化 颗粒 清晰度 detail noise grain"),
    Local("局部润饰", "局部调整", "润饰 克隆 局部 控制点 补丁 蒙版 mask clone"),
    Crop("裁剪与构图", "裁剪与构图", "裁剪 构图 比例 旋转 矫正 角度 透视 crop rotate perspective"),
    Lens("相机与镜头校正", "镜头校正", "镜头 相机 校正 畸变 暗角 机内观感 估算 负片 lens vignette negative"),
    Version("预设与版本历史", "预设/版本", "预设 preset 版本 历史 保存 快照 version");

    fun matches(query: String): Boolean {
        val q = query.trim().lowercase()
        if (q.isEmpty()) return true
        return q.split(Regex("\\s+")).all { term ->
            terms.contains(term) || title.lowercase().contains(term) || shortTitle.lowercase().contains(term)
        }
    }

    companion object {
        val DEFAULT_ORDER = entries.toList()
        fun restore(saved: String?): List<ToolBlock> {
            if (saved.isNullOrBlank()) return DEFAULT_ORDER
            val result = mutableListOf<ToolBlock>()
            for (name in saved.split(",")) {
                entries.firstOrNull { it.name == name.trim() }?.let { if (it !in result) result += it }
            }
            for (b in entries) if (b !in result) result += b
            return result
        }
    }
}

enum class AdjustmentLayout { Workshop, Lightroom }

data class GradeSample(val photo: Photo, val recipe: Recipe)
private data class BatchGradeUndo(
    val fields: PasteFields,
    val applied: Recipe,
    val sourceRaw:Boolean,
    val originals: MutableList<Pair<Photo, Recipe>>
)

data class GroupTweakEntry(
    val fields: List<Boolean>,
    val appliedByKey: Map<String, Recipe>,
    val originalByKey: Map<String, Recipe>,
    val photos: List<Photo>
)

private fun GroupTweakEntry.forPhotoKeys(keys:Set<String>)=copy(
    appliedByKey=appliedByKey.filterKeys{it in keys},originalByKey=originalByKey.filterKeys{it in keys},
    photos=photos.filter{it.key in keys}
)

data class Album(
    val photos: List<Photo> = emptyList(),
    val marks: Map<String, Mark> = emptyMap(),
    val message: String = "选择包含照片的目录",
    val scanning: Boolean = false,
    val selected: Photo? = null,
    val base: Photo? = null,
    val tree: String? = null,
    val generation: Long = 0
) {
    fun mark(p: Photo) = marks[p.key] ?: Mark()
}

data class Progress(val text: String = "", val busy: Boolean = false, val pending: Int = 0)
private data class ChangeStep(val items: List<Pair<Photo, Mark>>)

class Library(app: Application) : AndroidViewModel(app) {
    private val resolver = app.contentResolver
    private val prefs = app.getSharedPreferences("album", 0)
    private val db = Archive(app)
    val studio = Studio(app, db)
    private val thermalMonitor = ThermalMonitor(app)

    val state = MutableStateFlow(Album())
    val progress = MutableStateFlow(Progress())
    val developMode = MutableStateFlow(DevelopMode.fromWire(prefs.getInt("develop_mode", 0)))
    fun setDevelopMode(mode: DevelopMode) {
        developMode.value = mode
        prefs.edit().putInt("develop_mode", mode.wire).apply()
    }

    val history = MutableStateFlow(0)
    val redoCount = MutableStateFlow(0)
    val recent = MutableStateFlow(prefs.getStringSet("recent", emptySet()).orEmpty().toList())

    // Persisted workspace, color, motion, and performance preferences aligned with Desktop.
    val adjustmentLayout = MutableStateFlow(
        if (prefs.getString("adj_layout", "workshop") == "lightroom") AdjustmentLayout.Lightroom else AdjustmentLayout.Workshop
    )
    val toolOrder = MutableStateFlow(ToolBlock.restore(prefs.getString("tool_order", null)))
    val toolHabitsEnabled = MutableStateFlow(prefs.getBoolean("tool_habits_enabled", false))
    val recommendedTools = MutableStateFlow<List<ToolBlock>>(emptyList())
    val pairRawJpeg = MutableStateFlow(prefs.getBoolean("pair_raw_jpeg", false))
    val showShootingCard = MutableStateFlow(prefs.getBoolean("show_overlay", false))
    val showFocusBox = MutableStateFlow(prefs.getBoolean("show_focus", false))
    val showGridLines = MutableStateFlow(prefs.getBoolean("show_grid", false))
    val showCanvasHistogram = MutableStateFlow(prefs.getBoolean("canvas_hist", false))
    val showClippingWarning = MutableStateFlow(prefs.getBoolean("show_clipping", false))
    val listView = MutableStateFlow(prefs.getBoolean("gallery_list", false))
    val reducedMotion = MutableStateFlow(prefs.getBoolean("reduced_motion", false))
    val wideColorPreview = MutableStateFlow(prefs.getBoolean("wide_color_preview", true))
    val defaultExportColorSpace = MutableStateFlow(OutputColorSpace.fromWire(prefs.getInt("default_export_cs", 0)))
    val thermalGuardEnabled = MutableStateFlow(prefs.getBoolean("thermal_guard", true))
    val continueBatchOnError = MutableStateFlow(prefs.getBoolean("continue_batch_on_error", true))

    val renderBudget: StateFlow<RenderBudget> = combine(
        thermalMonitor.tier,
        thermalGuardEnabled
    ) { thermal, guard ->
        RenderBudget.compute(studio.deviceTier, thermal, guard)
    }.stateIn(
        viewModelScope,
        SharingStarted.Eagerly,
        RenderBudget.compute(studio.deviceTier, thermalMonitor.tier.value, thermalGuardEnabled.value)
    )

    // In-session typed draft & undo/redo stack (eliminates per-frame TOML churn during slider drags).
    private val editHistory = EditHistory()
    private var draftOwnerKey: String? = null
    private var draftPersistJob: Job? = null
    private val draftWrites=DraftWriteGate()
    val liveDraftKey = MutableStateFlow<String?>(null)
    val liveDraft = MutableStateFlow<Recipe?>(null)
    val draftCanUndo = MutableStateFlow(false)
    val draftCanRedo = MutableStateFlow(false)

    // Batch grading (apps/desktop/src/grade.rs)
    val pinnedGrade = MutableStateFlow<GradeSample?>(null)
    private var batchGradeUndo: BatchGradeUndo? = null
    val canUndoBatchGrade = MutableStateFlow(false)

    // Burst culling group tweak history (apps/desktop/src/cull.rs)
    private val groupUndo = ArrayDeque<GroupTweakEntry>()
    private val groupRedo = ArrayDeque<GroupTweakEntry>()
    val canUndoGroupTweak = MutableStateFlow(false)
    val canRedoGroupTweak = MutableStateFlow(false)

    private val undo = ArrayDeque<ChangeStep>()
    private val redo = ArrayDeque<ChangeStep>()
    private val habitLastSeen = HashMap<ToolBlock, Long>()

    private var scan: Job? = null
    private val scanOwner=GalleryScanOwner()
    private var prefetchJob: Job? = null
    private val storage = Dispatchers.IO.limitedParallelism(1)
    private val previews = Semaphore(1)
    private val proofGate = kotlinx.coroutines.sync.Mutex()
    private val thumbnails = Semaphore(2)
    @Volatile private var paused = false

    private val cache = object : LruCache<String, Bitmap>(
        minOf(64, (Runtime.getRuntime().maxMemory() shr 22).toInt()) * 1024 * 1024
    ) { override fun sizeOf(key: String, value: Bitmap) = value.allocationByteCount }

    private val proofStatus = LruCache<String, DevelopStatus>(64)
    private val infoCache = object : LruCache<String, ShootingInfo>(256) {}
    private var visualCacheHidden = false
    private val visualGate=VisualDemandGate(cache)
    internal val visualDemand=visualGate.state
    internal fun acceptsVisual(demand:VisualDemand)=visualGate.accepts(demand)
    internal fun requireVisual(demand:VisualDemand)=visualGate.requireCurrent(demand)
    internal fun visualRequest(demand:VisualDemand)=visualGate.request(demand,studio::cancelActiveRender)
    internal fun visualAutoRequest(demand:VisualDemand)=visualGate.request(demand,studio::reserveAutoTone)
    private var nativeTrim: Job? = null
    private var pendingRestoreSession: SessionSnapshot? = SessionRecovery.load(prefs)

    override fun onCleared() {
        draftWrites.advance();draftPersistJob?.cancel()
        thermalMonitor.close()
        super.onCleared()
    }

    fun resumeVisualCache() {
        nativeTrim?.cancel()
        nativeTrim = null
        synchronized(cache) {
            visualCacheHidden = false
            visualGate.transition(true)
        }
    }

    @Suppress("DEPRECATION")
    fun suspendVisualCache(){
        synchronized(cache){
            if(!visualGate.transition(false))return
            visualCacheHidden=true
            // Native export has an independent path; these cancel only visual
            // and editor analysis work, never persisted drafts or export queue.
            studio.cancelActiveRender()
            studio.cancelMaskOverlay()
            runCatching{studio.cancelAutoTone()}
        }
        trimVisualCache(android.content.ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN)
    }

    fun flushSessionToDisk() {
        val token=draftWrites.advance()
        draftPersistJob?.cancel()
        val a=state.value
        SessionRecovery.saveSelection(prefs,a.tree,a.selected?.key,a.base?.key)
        try {
            val draft=SessionRecovery.prepareDraft(liveDraftKey.value,liveDraft.value)
            var saved=true
            draftWrites.publish(token){saved=SessionRecovery.savePreparedDraft(prefs,draft,synchronous=true)}
            if(!saved)notice("草稿暂未写入存储")
        } catch(e:Exception) {
            android.util.Log.w("NefKon","Draft flush failed",e)
            notice("草稿暂未写入存储")
        }
    }

    private fun syncDraftFlows() {
        draftCanUndo.value = editHistory.canUndo
        draftCanRedo.value = editHistory.canRedo
    }

    fun bindDraftPhoto(p: Photo?, savedRecipe: Recipe) {
        val key = p?.key
        if (key == draftOwnerKey) return
        draftWrites.advance();draftPersistJob?.cancel()
        draftOwnerKey = key
        if (key == null) {
            editHistory.reset(Recipe())
            liveDraftKey.value = null
            liveDraft.value = null
            syncDraftFlows()
            return
        }
        val restored = pendingRestoreSession?.draftRecipeFor(key)
        if (restored != null && restored != savedRecipe) {
            editHistory.reset(savedRecipe)
            editHistory.record(restored)
            liveDraftKey.value = key
            liveDraft.value = restored
            pendingRestoreSession = pendingRestoreSession?.copy(draftPhotoKey = "", draftToml = "")
            notice("已恢复上次未保存的编辑草稿")
        } else {
            editHistory.reset(savedRecipe)
            liveDraftKey.value = null
            liveDraft.value = null
        }
        syncDraftFlows()
    }

    fun updateDraft(p: Photo, savedRecipe: Recipe, next: Recipe, coalesceKey: String? = null) {
        if (draftOwnerKey != p.key) bindDraftPhoto(p, savedRecipe)
        if(next!=editHistory.current)cancelNeighborPrefetch()
        editHistory.record(next, coalesceKey)
        val dirty = editHistory.current != savedRecipe
        liveDraftKey.value = if (dirty) p.key else null
        liveDraft.value = if (dirty) editHistory.current else null
        syncDraftFlows()
        scheduleDraftPersist()
    }

    fun undoDraft(p: Photo, savedRecipe: Recipe): Boolean {
        if (draftOwnerKey != p.key || !editHistory.canUndo) return false
        val next = editHistory.undo() ?: return false
        cancelNeighborPrefetch()
        val dirty = next != savedRecipe
        liveDraftKey.value = if (dirty) p.key else null
        liveDraft.value = if (dirty) next else null
        syncDraftFlows()
        scheduleDraftPersist()
        return true
    }

    fun redoDraft(p: Photo, savedRecipe: Recipe): Boolean {
        if (draftOwnerKey != p.key || !editHistory.canRedo) return false
        val next = editHistory.redo() ?: return false
        cancelNeighborPrefetch()
        val dirty = next != savedRecipe
        liveDraftKey.value = if (dirty) p.key else null
        liveDraft.value = if (dirty) next else null
        syncDraftFlows()
        scheduleDraftPersist()
        return true
    }

    fun clearDraft(savedRecipe: Recipe = Recipe()) {
        editHistory.reset(savedRecipe)
        liveDraftKey.value = null
        liveDraft.value = null
        syncDraftFlows()
        val token=draftWrites.advance()
        draftPersistJob?.cancel()
        try { draftWrites.publish(token){SessionRecovery.savePreparedDraft(prefs,SessionRecovery.PreparedDraft(null,null))} }
        catch(e:Exception){android.util.Log.w("NefKon","Draft clear failed",e);notice("草稿清除暂未写入存储")}
    }

    private fun scheduleDraftPersist() {
        val token=draftWrites.advance()
        draftPersistJob?.cancel()
        val key=liveDraftKey.value
        val recipe=liveDraft.value
        draftPersistJob=viewModelScope.launch(Dispatchers.IO) {
            delay(350)
            if(!draftWrites.isCurrent(token))return@launch
            try {
                val draft=SessionRecovery.prepareDraft(key,recipe)
                ensureActive()
                draftWrites.publish(token){SessionRecovery.savePreparedDraft(prefs,draft)}
            }catch(e:CancellationException){throw e}
            catch(e:Exception){
                android.util.Log.w("NefKon","Draft preparation failed",e)
                withContext(Dispatchers.Main){
                    if(draftWrites.isCurrent(token))notice("草稿暂未写入存储")
                }
            }
        }
    }

    /** False means a new album owns the cache; fresh unpublished caller owns disposal. */
    private fun putVisual(key: String, bitmap: Bitmap, status: DevelopStatus? = null, generation:Long?=null,wanted:()->Boolean={true}): Boolean =
        synchronized(cache) {
            if((generation!=null && state.value.generation!=generation)||!wanted())return@synchronized false
            if (!visualCacheHidden && !VisualPreviewSpec.exceedsDetailBudget(key,renderBudget.value.detailZoomLimit)) {
                cache.put(key, bitmap)
                status?.let { proofStatus.put(key, it) }
            }
            true
        }

    @Suppress("DEPRECATION")
    fun trimVisualCache(level: Int) {
        val budget = visualTrimBudget(level, cache.maxSize()) ?: return
        synchronized(cache) {
            if (level >= android.content.ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN) {
                visualCacheHidden = true
            }
            cache.trimToSize(budget)
            proofStatus.evictAll()
        }
        infoCache.trimToSize(if(budget==0)0 else 32)
        cancelNeighborPrefetch()
        nativeTrim?.cancel()
        nativeTrim = viewModelScope.launch(Dispatchers.IO) { studio.trimPreparedPreview() }
    }

    init {
        viewModelScope.launch {
            renderBudget.map{it.detailZoomLimit}.distinctUntilChanged().collect{limit ->
                synchronized(cache){
                    cache.snapshot().keys.filter{VisualPreviewSpec.exceedsDetailBudget(it,limit)}.forEach{cache.remove(it)}
                }
            }
        }
        refreshToolRecommendations()
        val tree = prefs.getString("tree", null)
        if (tree != null) open(tree.takeIf { it.isNotEmpty() }?.let(Uri::parse))
        viewModelScope.launch(storage) {
            val n = db.queue().size
            if (n > 0) progress.value = Progress("上次有 $n 项未完成", pending = n)
        }
    }

    fun setAdjustmentLayout(layout: AdjustmentLayout) {
        adjustmentLayout.value = layout
        prefs.edit().putString("adj_layout", if (layout == AdjustmentLayout.Lightroom) "lightroom" else "workshop").apply()
    }

    fun setToolOrder(order: List<ToolBlock>) {
        toolOrder.value = order
        prefs.edit().putString("tool_order", order.joinToString(",") { it.name }).apply()
    }

    fun setToolHabitsEnabled(enabled: Boolean) {
        toolHabitsEnabled.value = enabled
        prefs.edit().putBoolean("tool_habits_enabled", enabled).apply()
        habitLastSeen.clear()
        refreshToolRecommendations()
    }

    fun recordToolUse(block: ToolBlock) {
        if (!toolHabitsEnabled.value || block == ToolBlock.Version) return
        val nowMs = System.currentTimeMillis()
        val prev = habitLastSeen[block]
        if (prev != null && nowMs - prev < 900L) return
        habitLastSeen[block] = nowMs
        val nowSec = nowMs / 1000L
        val k = "habit_${block.name}"
        val events = prefs.getInt("${k}_e", 0) + 1
        val oldScore = prefs.getFloat("${k}_s", 0f).toDouble()
        val updated = prefs.getLong("${k}_u", nowSec)
        val decay = 2.0.pow(-(nowSec - updated).coerceAtLeast(0L) / (14.0 * 24.0 * 3600.0))
        val newScore = (oldScore * decay + 1.0).coerceAtMost(1_000_000.0).toFloat()
        prefs.edit()
            .putInt("${k}_e", events)
            .putFloat("${k}_s", newScore)
            .putLong("${k}_u", nowSec)
            .apply()
    }

    fun refreshToolRecommendations() {
        if (!toolHabitsEnabled.value) {
            recommendedTools.value = emptyList()
            return
        }
        val nowSec = System.currentTimeMillis() / 1000L
        val scored = toolOrder.value
            .filter { it != ToolBlock.Version }
            .mapNotNull { b ->
                val k = "habit_${b.name}"
                val events = prefs.getInt("${k}_e", 0)
                val rawScore = prefs.getFloat("${k}_s", 0f).toDouble()
                val updated = prefs.getLong("${k}_u", nowSec)
                val score = rawScore * 2.0.pow(-(nowSec - updated).coerceAtLeast(0L) / (14.0 * 24.0 * 3600.0))
                if (events >= 2 && score >= 0.25) b to score else null
            }
            .sortedByDescending { it.second }
            .take(3)
            .map { it.first }
        recommendedTools.value = scored
    }

    fun clearToolHabits() {
        val edit = prefs.edit()
        for (b in ToolBlock.entries) {
            val k = "habit_${b.name}"
            edit.remove("${k}_e").remove("${k}_s").remove("${k}_u")
        }
        edit.apply()
        habitLastSeen.clear()
        recommendedTools.value = emptyList()
    }

    fun orderedToolBlocks(): List<ToolBlock> {
        val base = toolOrder.value
        val rec = recommendedTools.value
        if (!toolHabitsEnabled.value || rec.isEmpty()) return base
        val eligible = buildList {
            for (b in rec) if (b in base && b != ToolBlock.Version) add(b)
            for (b in base) if (b != ToolBlock.Version && b !in this) add(b)
        }.iterator()
        return base.map { b -> if (b == ToolBlock.Version) b else if (eligible.hasNext()) eligible.next() else b }
    }

    fun setPairRawJpeg(v: Boolean) { pairRawJpeg.value = v; prefs.edit().putBoolean("pair_raw_jpeg", v).apply() }
    fun setShowShootingCard(v: Boolean) { showShootingCard.value = v; prefs.edit().putBoolean("show_overlay", v).apply() }
    fun setShowFocusBox(v: Boolean) { showFocusBox.value = v; prefs.edit().putBoolean("show_focus", v).apply() }
    fun setShowGridLines(v: Boolean) { showGridLines.value = v; prefs.edit().putBoolean("show_grid", v).apply() }
    fun setShowCanvasHistogram(v: Boolean) { showCanvasHistogram.value = v; prefs.edit().putBoolean("canvas_hist", v).apply() }
    fun setShowClippingWarning(v: Boolean) { showClippingWarning.value = v; prefs.edit().putBoolean("show_clipping", v).apply() }
    fun setListView(v: Boolean) { listView.value = v; prefs.edit().putBoolean("gallery_list", v).apply() }
    fun setReducedMotion(v: Boolean) { reducedMotion.value = v; prefs.edit().putBoolean("reduced_motion", v).apply() }
    fun setWideColorPreview(v: Boolean) { wideColorPreview.value = v; prefs.edit().putBoolean("wide_color_preview", v).apply() }
    fun setDefaultExportColorSpace(sp: OutputColorSpace) {
        defaultExportColorSpace.value = sp
        prefs.edit().putInt("default_export_cs", sp.wire).apply()
    }
    fun setThermalGuardEnabled(v: Boolean) { thermalGuardEnabled.value = v; prefs.edit().putBoolean("thermal_guard", v).apply() }
    fun setContinueBatchOnError(v: Boolean) { continueBatchOnError.value = v; prefs.edit().putBoolean("continue_batch_on_error", v).apply() }

    fun resetPreferences() {
        setAdjustmentLayout(AdjustmentLayout.Workshop)
        setToolOrder(ToolBlock.DEFAULT_ORDER)
        setReducedMotion(false)
        setPairRawJpeg(false)
        setListView(false)
        setShowShootingCard(false)
        setShowFocusBox(false)
        setShowGridLines(false)
        setShowCanvasHistogram(false)
        setShowClippingWarning(false)
        setWideColorPreview(true)
        setDevelopMode(DevelopMode.Independent)
        setDefaultExportColorSpace(OutputColorSpace.Srgb)
        setThermalGuardEnabled(true)
        setContinueBatchOnError(true)
    }

    private fun recordStep(entries: List<Pair<Photo, Mark>>) {
        if (entries.isEmpty()) return
        redo.clear()
        redoCount.value = 0
        undo.addLast(ChangeStep(firstHistoryStates(entries){it.first.key}))
        if (undo.size > 100) undo.removeFirst()
        history.value = undo.size
    }

    fun open(uri: Uri?) {
        scan?.cancel()
        cancelNeighborPrefetch()
        // Change generation and clear derived cache under the same publication
        // lock, so decode finishing during folder switch cannot repopulate it.
        val tree = uri?.toString()
        val generation = state.value.generation + 1
        infoCache.evictAll()
        synchronized(cache){
            state.value = Album(message = "正在读取…", scanning = true, tree = tree, generation = generation)
            canUndoBatchGrade.value=false;canUndoGroupTweak.value=false;canRedoGroupTweak.value=false
            cache.evictAll()
            proofStatus.evictAll()
        }
        viewModelScope.launch(storage) {
            batchGradeUndo=null;groupUndo.clear();groupRedo.clear()
            canUndoBatchGrade.value=false;canUndoGroupTweak.value=false;canRedoGroupTweak.value=false
            undo.clear();redo.clear();history.value=0;redoCount.value=0
        }
        scan = viewModelScope.launch(Dispatchers.IO) {
            val signal=android.os.CancellationSignal()
            scanOwner.run {
                ensureActive()
                fun publish(shelf: Shelf, message: String, scanning: Boolean, restoreSession: Boolean = false) {
                    ensureActive()
                    state.update { old ->
                        if (old.generation != generation) old else {
                            var nextSelected = old.selected?.takeIf { it.key in shelf.marks }
                            var nextBase = old.base?.takeIf { it.key in shelf.marks }
                            if (restoreSession && nextSelected == null) {
                                val snap = pendingRestoreSession
                                if (snap != null) {
                                    val (s, b) = SessionRecovery.resolveSelection(snap, tree, shelf.photos)
                                    if (s != null) {
                                        nextSelected = s
                                        nextBase = b
                                    }
                                    pendingRestoreSession = snap.copy(selectedKey = "", baseKey = "")
                                }
                            }
                            old.copy(
                                photos = shelf.photos,
                                marks = shelf.marks + old.marks.filterKeys { it in shelf.marks },
                                message = message,
                                scanning = scanning,
                                selected = nextSelected,
                                base = nextBase
                            )
                        }
                    }
                }
                try {
                    studio.invalidateStage()
                    scopedGalleryScanRun(signal::cancel) {
                        if (uri == null) {
                            prefs.edit().putString("tree", "").apply()
                            publish(db.shelf(null, studio,checkActive={ensureActive()}), "离线原片", false, restoreSession = true)
                            return@scopedGalleryScanRun
                        }
                        checkNotNull(tree)
                        runCatching { resolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
                        prefs.edit().putString("tree", tree).apply()
                        val paths = (listOf(tree) + recent.value).distinct().take(8)
                        recent.value = paths
                        prefs.edit().putStringSet("recent", paths.toSet()).apply()

                        val folders = ArrayDeque<Pair<String, String>>()
                        folders.add(DocumentsContract.getTreeDocumentId(uri) to "")
                        val seen = hashSetOf<String>()
                        val photos = mutableListOf<Photo>()
                        val desktopRecipes = HashMap<String, Uri>()
                        val desktopVersions = HashMap<String, MutableList<Pair<String, Uri>>>()
                        val desktopXmp = HashMap<String, Uri>()
                        val desktopMaskFolders = HashMap<String,String>()
                        var indexed = 0
                        val columns = arrayOf(
                            Document.COLUMN_DOCUMENT_ID,
                            Document.COLUMN_DISPLAY_NAME,
                            Document.COLUMN_MIME_TYPE,
                            Document.COLUMN_SIZE,
                            Document.COLUMN_LAST_MODIFIED
                        )
                        while (folders.isNotEmpty()) {
                            ensureActive()
                            val (parent, folder) = folders.removeFirst()
                            val children = DocumentsContract.buildChildDocumentsUriUsingTree(uri, parent)
                            checkNotNull(resolver.query(children, columns, null, null, null, signal)).use { c ->
                                while (c.moveToNext()) {
                                    ensureActive()
                                    val id = c.getString(0) ?: continue
                                    val name = c.getString(1) ?: continue
                                    if (!GalleryVisibility.automaticChild(name)) continue
                                    if (!seen.add(id)) continue
                                    if (c.getString(2) == Document.MIME_TYPE_DIR) {
                                        if (name.equals("NefKon Edits", true)) {
                                            val editChildren = DocumentsContract.buildChildDocumentsUriUsingTree(uri, id)
                                            runCatching {
                                                resolver.query(editChildren, arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME), null, null, null, signal)?.use { ec ->
                                                    while (ec.moveToNext()) {
                                                        ensureActive()
                                                        val eid = ec.getString(0) ?: continue
                                                        val ename = ec.getString(1) ?: continue
                                                        if (ename.endsWith(".toml", true)) {
                                                            val photoName = ename.dropLast(5)
                                                            desktopRecipes["$folder$photoName".lowercase()] =
                                                                DocumentsContract.buildDocumentUriUsingTree(uri, eid)
                                                        }
                                                    }
                                                }
                                            }
                                            continue
                                        }
                                        if (name.equals("NefKon Versions", true)) {
                                            val verRoot = DocumentsContract.buildChildDocumentsUriUsingTree(uri, id)
                                            runCatching {
                                                resolver.query(verRoot, arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE), null, null, null, signal)?.use { vc ->
                                                    while (vc.moveToNext()) {
                                                        ensureActive()
                                                        val pid = vc.getString(0) ?: continue
                                                        val photoName = vc.getString(1) ?: continue
                                                        if (vc.getString(2) != Document.MIME_TYPE_DIR) continue
                                                        val sub = DocumentsContract.buildChildDocumentsUriUsingTree(uri, pid)
                                                        resolver.query(sub, arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME), null, null, null, signal)?.use { sc ->
                                                            while (sc.moveToNext()) {
                                                                ensureActive()
                                                                val vid = sc.getString(0) ?: continue
                                                                val vfile = sc.getString(1) ?: continue
                                                                if (vfile.endsWith(".toml", true)) {
                                                                    val vName = vfile.dropLast(5)
                                                                    desktopVersions.getOrPut("$folder$photoName".lowercase()) { mutableListOf() } +=
                                                                        vName to DocumentsContract.buildDocumentUriUsingTree(uri, vid)
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            continue
                                        }
                                        if(name.equals("NefKon Masks",true)){
                                            val root=DocumentsContract.buildChildDocumentsUriUsingTree(uri,id)
                                            resolver.query(root,arrayOf(Document.COLUMN_DOCUMENT_ID,Document.COLUMN_DISPLAY_NAME,Document.COLUMN_MIME_TYPE),null,null,null,signal)?.use{mc->
                                                while(mc.moveToNext()){
                                                    ensureActive()
                                                    if(mc.getString(2)==Document.MIME_TYPE_DIR) {
                                                        val leaf=mc.getString(1) ?: continue
                                                        val pid=mc.getString(0) ?: continue
                                                        desktopMaskFolders["$folder$leaf".lowercase()]=pid
                                                    }
                                                }
                                            }
                                            continue
                                        }
                                        if (name.equals("NefKon Metadata", true)) {
                                            val metaRoot = DocumentsContract.buildChildDocumentsUriUsingTree(uri, id)
                                            runCatching {
                                                resolver.query(metaRoot, arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME), null, null, null, signal)?.use { mc ->
                                                    while (mc.moveToNext()) {
                                                        ensureActive()
                                                        val mid = mc.getString(0) ?: continue
                                                        val mname = mc.getString(1) ?: continue
                                                        if (mname.endsWith(".xmp", true)) {
                                                            val photoName = mname.dropLast(4)
                                                            desktopXmp["$folder$photoName".lowercase()] =
                                                                DocumentsContract.buildDocumentUriUsingTree(uri, mid)
                                                        }
                                                    }
                                                }
                                            }
                                            continue
                                        }
                                        if (name.equals("NKSC_PARAM", true) || name.equals("NefKon Exports", true)) {
                                            continue
                                        }
                                        folders.add(id to "$folder$name/")
                                        continue
                                    }
                                    val ext = name.substringAfterLast('.', "").lowercase()
                                    if (ext !in formats) continue
                                    photos.add(
                                        studio.currentRevision(Photo(
                                            DocumentsContract.buildDocumentUriUsingTree(uri, id),
                                            name,
                                            "${c.getLong(3)}|${c.getLong(4)}",
                                            folder
                                        ))
                                    )
                                    if (photos.size == 12 || photos.size - indexed == 512) {
                                        db.index(tree, photos.subList(indexed, photos.size)){ensureActive()}
                                        indexed = photos.size
                                        if (indexed == 12) {
                                            val keys = photos.map { it.key }.toSet()
                                            val shelf = db.shelf(tree, studio, keys){ensureActive()}
                                            publish(Shelf(photos.toList(), shelf.marks), "扫描中", true)
                                        } else state.update { if(it.generation!=generation)it else it.copy(message = "已扫描 $indexed 张") }
                                    }
                                }
                            }
                        }
                        ensureActive()
                        db.index(tree, photos.subList(indexed, photos.size)){ensureActive()}

                        // Read-only bidirectional import of desktop NefKon Edits, Versions, and Metadata.
                        var skippedDesktopRecipes = 0
                        if (desktopRecipes.isNotEmpty() || desktopVersions.isNotEmpty() || desktopXmp.isNotEmpty()) {
                            for (p in photos) {
                                ensureActive()
                                if (SourceRevision.expected(p.revision) != null) continue
                                val relKey = "${p.folder}${p.name}".lowercase()
                                var maskHash:String?=null
                                // SAF direct import hashes full original lazily only when
                                // a recipe or named version actually references a raster.
                                fun installMasks(recipe:Recipe) {
                                    val ids=recipe.maskStack.rasterIds
                                    if(ids.isEmpty())return
                                    val verified=maskHash ?: checkNotNull(resolver.openInputStream(studio.source(p))).use{input->
                                        digest(input,checkActive={ensureActive()})
                                    }.also { actual->
                                        val old=db.hash(p)
                                        check(old.isBlank() || old==actual) { "Original changed" }
                                        db.identify(p,actual);maskHash=actual
                                    }
                                    val pid=desktopMaskFolders[relKey] ?: error("Missing AI mask folder")
                                    val root=DocumentsContract.buildChildDocumentsUriUsingTree(uri,pid)
                                    val files=HashMap<String,Uri>()
                                    resolver.query(root,arrayOf(Document.COLUMN_DOCUMENT_ID,Document.COLUMN_DISPLAY_NAME,Document.COLUMN_MIME_TYPE),null,null,null,signal)?.use{mc->
                                        while(mc.moveToNext()){
                                            ensureActive()
                                            val name=mc.getString(1) ?: continue
                                            if(mc.getString(2)==Document.MIME_TYPE_DIR || !name.endsWith(".nkmask"))continue
                                            val aid=mc.getString(0) ?: continue
                                            check(files.put(name.removeSuffix(".nkmask"),DocumentsContract.buildDocumentUriUsingTree(uri,aid))==null) { "Duplicate mask asset" }
                                        }
                                    }
                                    for(id in ids){
                                        ensureActive()
                                        val asset=files[id] ?: error("Missing AI mask asset")
                                        val bytes=checkNotNull(resolver.openInputStream(asset)).use(MaskEnvelope::read)
                                        ensureActive()
                                        db.installMaskAsset(p,verified,id,bytes)
                                    }
                                }
                                desktopRecipes[relKey]?.let { rUri ->
                                    try {
                                        val doc = resolver.openInputStream(rUri)?.use { input ->
                                            DesktopRecipeImport.parse(input, Native::normalizeRecipe){ensureActive()}
                                        }
                                        if (doc == null) skippedDesktopRecipes++
                                        else {
                                            installMasks(doc.recipe)
                                            ensureActive()
                                            db.importDesktopRecipeIfUnchanged(p,doc)
                                        }
                                        } catch (e: CancellationException) {
                                        throw e
                                    } catch (_: Exception) {
                                        skippedDesktopRecipes++
                                    }
                                }
                                desktopVersions[relKey]?.forEach { (vName, vUri) ->
                                    ensureActive()
                                    runCatching {
                                        resolver.openInputStream(vUri)?.use { input ->
                                            DesktopRecipeImport.parse(input, Native::normalizeRecipe){ensureActive()}
                                        }?.let { vDoc ->
                                            installMasks(vDoc.recipe)
                                            ensureActive()
                                            db.importDesktopVersionIfMissing(p,vName,vDoc.recipe)
                                        }
                                    }
                                }
                                desktopXmp[relKey]?.let { xUri ->
                                    ensureActive()
                                    runCatching {
                                        resolver.openInputStream(xUri)?.use { readBoundedScanPayload(it,4*1024*1024){ensureActive()} }
                                            ?.let(studio::parseXmpXml)
                                            ?.let { fields -> ensureActive();db.importDesktopXmpIfEmpty(p, fields) }
                                    }
                                }
                            }
                        }
                        ensureActive()
                        db.finish(tree, photos){ensureActive()}
                        val title = DocumentsContract.getTreeDocumentId(uri).substringAfterLast('/').substringAfterLast(':')
                        publish(
                            db.shelf(tree, studio,checkActive={ensureActive()}),
                            if (photos.isEmpty()) "没有找到 NEF、NRW、JPEG、TIFF 或 PNG"
                            else title.take(28) + (if (skippedDesktopRecipes > 0) " · 跳过 ${skippedDesktopRecipes} 个无效配方" else ""),
                            false,
                            restoreSession = true
                        )
                    }
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    ensureActive()
                    publish(db.shelf(tree, studio,checkActive={ensureActive()}), "设备不可用，保留上次记录，请重新连接", false, restoreSession = true)
                }
            }
        }
    }

    fun select(p: Photo?) {
        if(state.value.selected?.key!=p?.key)cancelNeighborPrefetch()
        state.update { it.copy(selected = p, base = if (p == null) null else it.base) }
        SessionRecovery.saveSelection(prefs, state.value.tree, p?.key, if (p == null) null else state.value.base?.key)
    }

    fun compare(base: Photo?, candidate: Photo) {
        cancelNeighborPrefetch()
        state.update { it.copy(base = base, selected = candidate) }
        SessionRecovery.saveSelection(prefs, state.value.tree, candidate.key, base?.key)
    }

    fun cancelNeighborPrefetch() { prefetchJob?.cancel();prefetchJob=null }

    /** Best-effort background embedded previews only while the same demand is live. */
    fun prefetchAround(sequence: List<Photo>, current: Photo,index:Int) {
        cancelNeighborPrefetch()
        val visual=visualDemand.value
        if(!visual.visible)return
        val count=renderBudget.value.prefetchNeighbors
        if(index !in sequence.indices || sequence[index].key!=current.key)return
        val targets=NeighborPrefetchPolicy.targets(sequence,index,count)
        if(targets.isEmpty())return
        val demand=NeighborPrefetchDemand(state.value.generation,current.key)
        fun wanted(ordinal:Int):Boolean {
            val album=state.value
            val visible=synchronized(cache){!visualCacheHidden}
            return acceptsVisual(visual) && liveDraftKey.value!=current.key && demand.allows(album.generation,album.selected?.key,album.base?.key,
                renderBudget.value.prefetchNeighbors,ordinal,visible)
        }
        prefetchJob=viewModelScope.launch(Dispatchers.IO) {
            delay(220)
            for((ordinal,nextPhoto) in targets.withIndex()) {
                ensureActive()
                if(!wanted(ordinal))break
                val spec=VisualPreviewSpec.of(1,renderBudget.value.detailZoomLimit)
                if(cache[spec.cacheKey(nextPhoto.key)]==null)
                    load(nextPhoto,spec,demand.generation,visual){wanted(ordinal)}
            }
        }
    }

    fun change(p: Photo, modify: (Mark) -> Mark) = changeBatch(listOf(p), modify)

    fun changeBatch(photos: List<Photo>, modify: (Mark) -> Mark) {
        if (photos.isEmpty()) return
        val generation=state.value.generation
        viewModelScope.launch(storage) {
            val batch=DeferredMarkWrites(generation)
            if(!batch.active())return@launch
            val beforeList = mutableListOf<Pair<Photo, Mark>>()
            var blockedProtected = 0
            try {
                for (p in photos) {
                    ensureActive();if(!batch.active())break
                    val before = batch.current(p) ?: continue
                    var after = modify(before)
                    if (after.protected && after.stars < 0) {
                        after = after.copy(stars = before.stars.coerceAtLeast(0))
                        blockedProtected++
                    }
                    if (after == before) continue
                    if (batch.save(p, after,before)) beforeList += p to before
                }
            } finally { batch.publish() }
            batch.finish {
                if (beforeList.isNotEmpty()) recordStep(beforeList)
                if (blockedProtected > 0) notice("已跳过 $blockedProtected 张受保护照片的待删除标记")
            }
        }
    }

    private fun persistMark(p:Photo,m:Mark,recipeWritten:Boolean,encoding:BatchRecipeEncoding?=null):Boolean=try {
        if(!recipeWritten)db.saveReview(p,m)
        else if(encoding!=null)db.save(p,m,encoding::encode)
        else db.save(p,m)
        true
    }catch(_:Exception){
        notice("记录未保存，请检查可用空间");false
    }

    /** All use is inside the serial storage dispatcher. The actual gallery
     * map is copied at most once per bounded batch, never once per DB write. */
    private inner class DeferredMarkWrites(private val generation:Long) {
        private val buffer=MarkBatchBuffer()
        private val encoding=BatchRecipeEncoding()
        fun active()=state.value.generation==generation
        fun current(p:Photo):Mark? {
            val album=state.value
            return if(album.generation==generation)buffer.current(album.marks,p.key) else null
        }
        fun save(p:Photo,m:Mark,basis:Mark):Boolean {
            val album=state.value
            if(album.generation!=generation || p.key !in album.marks)return false
            // Use the authoring state the command actually read, not an
            // unrelated recipe refresh arriving between modify and save.
            val recipeWritten=recipeWriteRequired(basis,m)
            if(!persistMark(p,m,recipeWritten,encoding))return false
            buffer.stage(p.key,m,recipeWritten)
            if(buffer.size>=MarkBatchBuffer.PUBLISH_LIMIT)publish()
            return true
        }
        fun publish(){
            if(buffer.size==0)return
            state.update{album->
                if(album.generation!=generation)album else {
                    val merged=buffer.merge(album.marks)
                    if(merged===album.marks)album else album.copy(marks=merged)
                }
            }
            buffer.clear()
        }
        fun finish(history:()->Unit) {
            synchronized(cache){if(active())history()}
        }
    }

    private fun save(p:Photo,m:Mark,basis:Mark):Boolean {
        val request=state.value
        val generation=request.generation
        val recipeWritten=recipeWriteRequired(basis,m)
        if(!persistMark(p,m,recipeWritten))return false
        state.update{album->
            val current=album.marks[p.key]
            if(album.generation!=generation || current==null)album else
                album.copy(marks=album.marks+(p.key to mergePublishedMark(m,current,recipeWritten)))
        }
        return true
    }

    internal suspend fun inspect(p: Photo, recipe: Recipe? = null,demand:VisualDemand=visualDemand.value): ShootingInfo? {
        requireVisual(demand)
        val key = "${p.key}:${recipe?.turns ?: 0}:${recipe?.straighten ?: 0f}:${recipe?.crop ?: ""}:${recipe?.distortion ?: 0f}:${recipe?.perspective ?: ""}"
        infoCache[key]?.let { return it }
        return studio.inspect(p, recipe){requireVisual(demand)}?.also { synchronized(cache){requireVisual(demand);infoCache.put(key, it)} }
    }

    suspend fun proof(p: Photo, recipe: Recipe, mode: DevelopMode = developMode.value): Bitmap =
        proofFrame(p, recipe, mode).bitmap

    internal suspend fun proofFrame(
        p: Photo,
        recipe: Recipe,
        mode: DevelopMode = developMode.value,
        colorSpaceWire: Int = 0,
        demand:VisualDemand=visualDemand.value
    ): DevelopedFrame {
        requireVisual(demand)
        val generation = state.value.generation
        val budget = renderBudget.value
        val (sourceHash, recipeDigest) = withContext(storage) { db.hash(p) to proofRecipeDigest(recipe) }
        val suffix = ":e${budget.previewEdge}:c$colorSpaceWire"
        val key = proofKeyFromDigest(p.key, recipeDigest, mode, generation, sourceHash) + suffix
        requireVisual(demand)
        if(state.value.generation!=generation)throw CancellationException("album changed")
        val bitmap = cache[key]
        val status = proofStatus[key]
        if (sourceHash.isNotEmpty() && bitmap != null && status != null) return DevelopedFrame(bitmap, status, sourceHash)
        return proofGate.withLock {
            requireVisual(demand)
            val currentHash = withContext(storage) { db.hash(p) }
            requireVisual(demand)
            if(state.value.generation!=generation)throw CancellationException("album changed")
            val currentKey = proofKeyFromDigest(p.key, recipeDigest, mode, generation, currentHash) + suffix
            val ready = cache[currentKey]; val available = proofStatus[currentKey]
            if (currentHash.isNotEmpty() && ready != null && available != null) {
                return@withLock DevelopedFrame(ready, available, currentHash)
            }
            studio.previewFrame(
                p, recipe, mode = mode,
                maxEdge = budget.previewEdge,
                colorSpaceWire = colorSpaceWire,
                lruSlots = budget.nativeLruSlots,request=visualRequest(demand)
            ).also {
                if(state.value.generation!=generation || !acceptsVisual(demand)){
                    if(!it.bitmap.isRecycled)it.bitmap.recycle()
                    throw CancellationException("album changed")
                }
                val resolvedKey=proofKeyFromDigest(p.key,recipeDigest,mode,generation,it.sourceHash)+suffix
                if(!putVisual(resolvedKey,it.bitmap,it.status,generation){acceptsVisual(demand)}){
                    if(!it.bitmap.isRecycled)it.bitmap.recycle()
                    throw CancellationException("album changed before preview publication")
                }
            }
        }
    }

    suspend fun commit(
        p: Photo,
        recipe: Recipe,
        bitmap: Bitmap?,
        mode: DevelopMode = developMode.value,
        status: DevelopStatus? = null,
        colorSpaceWire: Int = 0
    ): Boolean = withContext(storage) {
        val generation=state.value.generation
        val before = state.value.mark(p)
        val ok = save(p, before.copy(recipe = recipe, edited = recipe != Recipe()),before)
        if (ok && state.value.generation==generation) {
            if (bitmap != null && status != null) {
                val budget = renderBudget.value
                val key = proofKey(p.key, recipe, mode, generation, db.hash(p)) +
                    ":e${budget.previewEdge}:c$colorSpaceWire"
                putVisual(key, bitmap, status,generation)
            }
            recordStep(listOf(p to before))
        }
        ok
    }

    // Batch Grade (apps/desktop/src/grade.rs)
    fun pinGrade(photo: Photo, recipe: Recipe) {
        pinnedGrade.value = GradeSample(photo, recipe)
        notice("已记录调色样片 ${photo.name}")
    }

    fun applyBatchGrade(sample: GradeSample, fields: PasteFields, targets: List<Photo>) {
        if (!fields.any()) return
        val generation=state.value.generation
        viewModelScope.launch(storage) {
            val batch=DeferredMarkWrites(generation)
            if(!batch.active())return@launch
            val undoOriginals = mutableListOf<Pair<Photo, Recipe>>()
            val historyItems = mutableListOf<Pair<Photo, Mark>>()
            var skipped = 0
            val seen = HashSet<String>()
            try {
                for (p in targets) {
                    ensureActive();if(!batch.active())break
                    if (p.key == sample.photo.key || !seen.add(p.key)) { skipped++; continue }
                    val before = batch.current(p) ?: continue
                    if (before.protected) { skipped++; continue }
                    val afterRecipe = fields.apply(before.recipe, sample.recipe, p.raw,sample.photo.raw)
                    if (afterRecipe == before.recipe) { skipped++; continue }
                    val afterMark = before.copy(recipe = afterRecipe, edited = afterRecipe != Recipe())
                    if (batch.save(p, afterMark,before)) {
                        undoOriginals += p to before.recipe
                        historyItems += p to before
                    }
                }
            } finally { batch.publish() }
            batch.finish {
                if (undoOriginals.isNotEmpty()) {
                    batchGradeUndo = BatchGradeUndo(fields, sample.recipe,sample.photo.raw, undoOriginals)
                    canUndoBatchGrade.value = true
                    recordStep(historyItems)
                }
                notice("已套用调色 ${undoOriginals.size} 张，跳过 $skipped 张")
            }
        }
    }

    fun applyPresetBatch(preset: AdjustmentPreset, targets: List<Photo>) {
        if (targets.isEmpty()) return
        val generation=state.value.generation
        viewModelScope.launch(storage) {
            val batch=DeferredMarkWrites(generation)
            if(!batch.active())return@launch
            val historyItems = mutableListOf<Pair<Photo, Mark>>()
            var skipped = 0
            try {
                for (p in targets) {
                    ensureActive();if(!batch.active())break
                    val before = batch.current(p) ?: continue
                    if (before.protected) { skipped++; continue }
                    val afterRecipe = preset.applyTo(before.recipe, p.raw)
                    if (afterRecipe == before.recipe) { skipped++; continue }
                    val afterMark = before.copy(recipe = afterRecipe, edited = afterRecipe != Recipe())
                    if (batch.save(p, afterMark,before)) historyItems += p to before
                }
            } finally { batch.publish() }
            batch.finish {
                if (historyItems.isNotEmpty()) recordStep(historyItems)
                notice("预设「${preset.name}」已套用 ${historyItems.size} 张，跳过 $skipped 张")
            }
        }
    }

    fun undoBatchGrade() {
        val generation=state.value.generation
        viewModelScope.launch(storage) {
            val batch=DeferredMarkWrites(generation)
            if(!batch.active())return@launch
            val entry=batchGradeUndo ?: return@launch
            batchGradeUndo=null;canUndoBatchGrade.value=false
            val remaining = mutableListOf<Pair<Photo, Recipe>>()
            val historyItems = mutableListOf<Pair<Photo, Mark>>()
            try {
                for ((p, orig) in entry.originals) {
                    ensureActive();if(!batch.active())break
                    val now = batch.current(p)
                    if (now == null || now.protected) { remaining += p to orig; continue }
                    val restored = PasteFields.reverseBatchGrade(entry.fields, entry.applied, orig, now.recipe, p.raw,entry.sourceRaw)
                    if (restored == null) { remaining += p to orig; continue }
                    val afterMark = now.copy(recipe = restored, edited = restored != Recipe())
                    if (batch.save(p, afterMark,now)) historyItems += p to now else remaining += p to orig
                }
            } finally { batch.publish() }
            batch.finish {
                if (remaining.isNotEmpty()) {
                    batchGradeUndo = entry.copy(originals = remaining)
                    canUndoBatchGrade.value = true
                }
                if (historyItems.isNotEmpty()) recordStep(historyItems)
                notice("已撤销批量调色 ${historyItems.size} 张，跳过 ${remaining.size} 张")
            }
        }
    }

    // Burst Culling group tweak & undo/redo (apps/desktop/src/cull.rs)
    fun applyGroupTweak(group: List<Photo>, fields: List<Boolean>, values: List<Float>, relative: Boolean) {
        val generation=state.value.generation
        viewModelScope.launch(storage) {
            val batch=DeferredMarkWrites(generation)
            if(!batch.active())return@launch
            val applied = HashMap<String, Recipe>()
            val originals = HashMap<String, Recipe>()
            val changedPhotos = mutableListOf<Photo>()
            val historyItems = mutableListOf<Pair<Photo, Mark>>()
            try {
                for (p in group) {
                    ensureActive();if(!batch.active())break
                    val before = batch.current(p) ?: continue
                    if (before.protected) continue
                    val afterRecipe = BurstLogic.applyGroupTweak(before.recipe, fields, values, relative)
                    if (afterRecipe == before.recipe) continue
                    val afterMark = before.copy(recipe = afterRecipe, edited = afterRecipe != Recipe())
                    if (batch.save(p, afterMark,before)) {
                        if(originals.putIfAbsent(p.key,before.recipe)==null)changedPhotos+=p
                        applied[p.key] = afterRecipe
                        historyItems += p to before
                    }
                }
            } finally { batch.publish() }
            batch.finish {
                if (changedPhotos.isNotEmpty()) {
                    groupRedo.clear()
                    groupUndo.addLast(GroupTweakEntry(fields, applied, originals, changedPhotos))
                    if (groupUndo.size > 32) groupUndo.removeFirst()
                    canUndoGroupTweak.value = groupUndo.isNotEmpty()
                    canRedoGroupTweak.value = false
                    recordStep(historyItems)
                    notice("已更新 ${changedPhotos.size} / ${group.size} 张的整组微调，保留评级与裁切")
                } else {
                    notice("本组没有需要修改的照片")
                }
            }
        }
    }

    fun undoGroupTweak() = stepGroupTweak(redoDirection = false)
    fun redoGroupTweak() = stepGroupTweak(redoDirection = true)

    private fun stepGroupTweak(redoDirection: Boolean) {
        val generation=state.value.generation
        viewModelScope.launch(storage) {
            val batch=DeferredMarkWrites(generation)
            if(!batch.active())return@launch
            val from=if(redoDirection)groupRedo else groupUndo
            val to=if(redoDirection)groupUndo else groupRedo
            val entry=from.lastOrNull() ?: return@launch
            val plan = mutableListOf<Triple<Photo, Mark, Recipe>>()
            for (p in entry.photos) {
                ensureActive();if(!batch.active())return@launch
                val now = batch.current(p) ?: run { notice("整组未改动 · 照片已不在当前目录"); return@launch }
                if (now.protected) { notice("整组未改动 · ${p.name} 已受保护"); return@launch }
                val expected = if (redoDirection) entry.originalByKey[p.key] else entry.appliedByKey[p.key]
                val target = if (redoDirection) entry.appliedByKey[p.key] else entry.originalByKey[p.key]
                if (expected == null || target == null) { notice("整组未改动 · 历史记录缺失"); return@launch }
                val restored = BurstLogic.reverseGroupTweak(entry.fields, expected, target, now.recipe)
                if (restored == null) {
                    notice("整组未改动 · ${p.name} 的同项参数已被单独修改")
                    return@launch
                }
                plan += Triple(p, now, restored)
            }
            val settled=try {
                settleHistory(plan){(p,now,restored)->
                    ensureActive();if(!batch.active())return@launch
                    if(batch.current(p)==null)HistoryWrite.Missing
                    else if(batch.save(p,now.copy(recipe=restored,edited=restored!=Recipe()),now))HistoryWrite.Applied(p to now)
                    else HistoryWrite.Retry
                }
            }finally{batch.publish()}
            batch.finish {
                val applied=settled.applied
                if(applied.isNotEmpty() || settled.missing>0){
                    from.removeLast()
                    val retryKeys=settled.retry.map{it.first.key}.toHashSet()
                    if(retryKeys.isNotEmpty())from.addLast(entry.forPhotoKeys(retryKeys))
                    if(applied.isNotEmpty()){
                        to.addLast(entry.forPhotoKeys(applied.map{it.first.key}.toHashSet()))
                        if(to.size>32)to.removeFirst()
                        recordStep(applied)
                    }
                }
                canUndoGroupTweak.value=groupUndo.isNotEmpty()
                canRedoGroupTweak.value=groupRedo.isNotEmpty()
                notice(buildString{
                    append(if(redoDirection)"已重做" else "已撤销")
                    append(" ${applied.size} 张连拍微调")
                    if(settled.retry.isNotEmpty())append(" · ${settled.retry.size} 张可重试")
                    if(settled.missing>0)append(" · ${settled.missing} 张已不在目录")
                })
            }
        }
    }

    // Named Versions
    suspend fun versions(p: Photo): List<NamedVersion> = withContext(storage) { db.versions(p) }
    suspend fun saveVersion(p: Photo, name: String, recipe: Recipe): Result<Unit> = withContext(storage) {
        runCatching { db.saveVersion(p, name, recipe) }
    }
    suspend fun renameVersion(p: Photo, oldName: String, newName: String): Result<Unit> = withContext(storage) {
        runCatching { db.renameVersion(p, oldName, newName) }
    }
    suspend fun deleteVersion(p: Photo, name: String) = withContext(storage) { db.deleteVersion(p, name) }

    // User Presets
    suspend fun loadPresets(): List<AdjustmentPreset> = withContext(storage) { db.presets() }
    suspend fun savePreset(name: String, category: String, recipe: Recipe, fields: PasteFields,replaceExisting:Boolean=false,sourceRaw:Boolean?=null): Result<Unit> =
        withContext(storage) { runCatching { db.savePreset(name, category, recipe, fields,replaceExisting,sourceRaw) } }
    suspend fun deletePreset(name: String) = withContext(storage) { db.deletePreset(name) }

    // XMP / IPTC
    suspend fun loadXmp(p: Photo): List<String> = withContext(storage) { db.xmp(p) }
    suspend fun saveXmp(p: Photo, values: List<String>) = withContext(storage) {
        val has = db.saveXmp(p, values)
        state.update { a ->
            if (p.key !in a.marks) a else a.copy(marks = a.marks + (p.key to a.mark(p).copy(hasXmp = has)))
        }
    }

    fun undo() = restore(undo, redo)
    fun redo() = restore(redo, undo)

    private fun restore(from: ArrayDeque<ChangeStep>, to: ArrayDeque<ChangeStep>) {
        val generation=state.value.generation
        viewModelScope.launch(storage) {
            val batch=DeferredMarkWrites(generation)
            if(!batch.active())return@launch
            val step = from.lastOrNull() ?: return@launch
            val settled=try {
                settleHistory(step.items){(p,before)->
                    ensureActive();if(!batch.active())return@launch
                    val current=batch.current(p)
                    if(current==null)HistoryWrite.Missing
                    else if(batch.save(p,before,current))HistoryWrite.Applied(p to current)
                    else HistoryWrite.Retry
                }
            }finally{batch.publish()}
            batch.finish {
                if(settled.applied.isNotEmpty() || settled.missing>0){
                    from.removeLast()
                    if(settled.retry.isNotEmpty())from.addLast(ChangeStep(settled.retry))
                    if(settled.applied.isNotEmpty()){
                        to.addLast(ChangeStep(settled.applied))
                        if(to.size>100)to.removeFirst()
                    }
                }
                history.value=undo.size
                redoCount.value=redo.size
                if(settled.retry.isNotEmpty() || settled.missing>0)notice(buildString{
                    append("已处理 ${settled.applied.size} 张")
                    if(settled.retry.isNotEmpty())append(" · ${settled.retry.size} 张可重试")
                    if(settled.missing>0)append(" · ${settled.missing} 张已不在目录")
                })
            }
        }
    }

    fun notice(text: String) {
        progress.update { if (it.busy) it else it.copy(text = text) }
    }

    fun pause() {
        paused = true
    }

    // Bidirectional Handoff: ZIP export, ZIP import, and direct sidecar folder export.
    fun transfer(list: List<Photo>, uri: Uri) {
        if (progress.value.busy) return
        val marks = state.value.marks
        progress.value = Progress("准备桌面配方", true)
        paused = false
        viewModelScope.launch(Dispatchers.IO) {
            var temp:java.io.File?=null
            try {
                val staged=java.io.File.createTempFile("transfer-", ".zip",getApplication<Application>().cacheDir)
                temp=staged
                val checkActive:()->Unit={
                    ensureActive()
                    check(!paused){"已取消；请重新导出，目标文件可能不完整"}
                }
                bundle(resolver,db,studio,staged,uri,list,marks,checkActive=checkActive,
                    publishing={progress.value=Progress("正在写入并校验配方包…",true)}) {i->
                    progress.value=Progress("核对原片 ${i+1} / ${list.size}",true)
                }
                progress.value=Progress("已校验 ${list.size} 份桌面配方")
            } catch(e:CancellationException){
                throw e
            } catch(e:Exception){
                progress.value=Progress(e.message ?: "配方导出失败")
            } finally {
                temp?.delete()
            }
        }
    }

    fun importBundleZip(uri:Uri,overwriteLocal:Boolean=false) {
        if(progress.value.busy)return
        val initial=state.value
        if(initial.scanning){notice("目录读取完成后再导入配方包");return}
        if(initial.photos.isEmpty()){notice("先打开包含对应原片的目录，再导入配方包");return}
        progress.value=Progress("正在校验并导入配方包…",true)
        viewModelScope.launch(Dispatchers.IO){
            try{
                val report=importBundle(resolver,db,studio,uri,initial.photos,overwriteLocal,checkActive={ensureActive()}){i,total->
                    ensureActive();progress.value=Progress("导入配方 ${i+1} / $total",true)
                }
                // The explicit import remains bound to its captured photos even if the user navigates away.
                // It cannot subsequently replace a newer gallery or independently changed live controls.
                if(state.value.generation==initial.generation){
                    val refreshed=db.shelf(initial.tree,studio,checkActive={ensureActive()})
                    synchronized(cache){
                        if(state.value.generation==initial.generation){
                            cache.evictAll();proofStatus.evictAll()
                            state.update{old->
                                if(old.generation!=initial.generation)old else {
                                    val merged=if(old.marks===initial.marks)refreshed.marks else refreshed.marks.mapValues{(key,fresh)->
                                        val before=initial.marks[key];val live=old.marks[key]
                                        if(before!=null&&live!=null&&before!=live)mergeHandoffMark(before,live,fresh) else fresh
                                    }
                                    old.copy(photos=refreshed.photos,marks=merged,selected=old.selected?.takeIf{it.key in merged},base=old.base?.takeIf{it.key in merged})
                                }
                            }
                        }
                    }
                }
                progress.value=Progress(report.summary())
            }catch(e:CancellationException){throw e}catch(e:Exception){progress.value=Progress("配方包导入失败：${e.message?:"格式不正确"}")}
        }
    }
    fun exportSidecars(list: List<Photo>, treeUri: Uri) {
        if (progress.value.busy) return
        val marks = state.value.marks
        progress.value = Progress("正在写入桌面侧车目录…", true)
        paused = false
        viewModelScope.launch(Dispatchers.IO) {
            try {
                runCatching {
                    resolver.takePersistableUriPermission(
                        treeUri,
                        Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION
                    )
                }
                val count = exportSidecarFolder(resolver, db, studio, treeUri, list, marks) { i ->
                    ensureActive()
                    check(!paused) { "已取消侧车目录导出" }
                    progress.value = Progress("写入侧车 ${i + 1} / ${list.size}", true)
                }
                progress.value = Progress("已写入 $count 份桌面侧车配方与清单")
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                progress.value = Progress("侧车导出失败：${e.message ?: "请检查写入权限"}")
            }
        }
    }

    fun folder(items: List<Photo>, uri: Uri, options: ExportOptions = ExportOptions()) {
        try {
            resolver.takePersistableUriPermission(
                uri,
                Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION
            )
            enqueue(items, "folder:$uri", options)
        } catch (_: Exception) {
            notice("无法保留目标目录读写权限，请换一个目录")
        }
    }

    suspend fun loadQueueSnapshot(): List<Work> = withContext(storage) { db.queue() }

    suspend fun removeQueuedTask(id: String) = withContext(storage) {
        db.deleteTask(id)
        val remaining = db.queue().size
        progress.value = if (remaining > 0) Progress("队列剩余 $remaining 项", pending = remaining) else Progress("")
    }

    suspend fun clearQueue() = withContext(storage) {
        db.clearQueue()
        progress.value = Progress("已清空任务队列")
    }

    fun skip() {
        if (progress.value.busy) return
        progress.value = Progress("正在跳过…", true)
        viewModelScope.launch(storage) {
            val tasks = db.queue()
            tasks.firstOrNull()?.let { task ->
                if (!task.kind.startsWith("folder:")) db.output(task.id)?.let { output ->
                    runCatching {
                        resolver.query(output, arrayOf(MediaStore.MediaColumns.IS_PENDING), null, null, null)?.use {
                            if (it.moveToFirst() && it.getInt(0) == 1) resolver.delete(output, null, null)
                        }
                    }
                }
                db.complete(task)
            }
            val pending = (tasks.size - 1).coerceAtLeast(0)
            progress.value = Progress("已跳过，剩余 $pending 项", pending = pending)
        }
    }

    fun enqueue(items: List<Photo> = emptyList(), kind: String = "", options: ExportOptions = ExportOptions()) {
        if (progress.value.busy) return
        val snapped = options.copy(developMode = developMode.value)
        val queuedItems=items.toList()
        // Snapshot only the selected authoring records; a resume of existing
        // work does not retain an entire possibly large gallery map.
        val queuedMarks=state.value.marks.let{marks->
            buildMap(queuedItems.size){for(p in queuedItems)marks[p.key]?.let{put(p.key,it)}}
        }
        progress.value = Progress("正在准备…", true)
        paused = false
        viewModelScope.launch {
            try {
                val tasks = withContext(storage) {
                    if (queuedItems.isNotEmpty()) db.enqueue(queuedItems, kind, queuedMarks, snapped)
                    else db.clearTaskErrors()
                    db.queue()
                }
                var done = 0
                var failed = 0
                var reason = ""
                val keepGoing = continueBatchOnError.value
                for (task in tasks) {
                    if (paused) break
                    if (renderBudget.value.pauseBatchForCooling) {
                        reason = "设备温度过高已自动暂停，降温后点「继续」"
                        break
                    }
                    progress.value = Progress("${done + failed + 1} / ${tasks.size}   ${task.photo.name}", true)
                    try {
                        withContext(Dispatchers.IO) { studio.execute(task); db.complete(task) }
                        done++
                        if (task.kind == "copy") state.update { a ->
                            val p = task.photo
                            if (p.key !in a.marks) a else a.copy(marks = a.marks + (p.key to a.mark(p).copy(offline = true)))
                        }
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        failed++
                        val errMsg = when (e) {
                            is java.io.FileNotFoundException, is SecurityException -> "请重连设备并重新授权"
                            is java.io.IOException -> "读写失败，请检查设备和剩余空间"
                            else -> e.message?.take(70) ?: "请检查设备与剩余空间"
                        }
                        withContext(storage) { db.recordTaskError(task.id, errMsg) }
                        reason = "${task.photo.name} · $errMsg"
                        if (!keepGoing) break
                    }
                }
                val pending = withContext(storage) { db.queue().size }
                val target = when {
                    tasks.all { it.kind == "copy" } -> "离线原片"
                    tasks.all { it.kind.startsWith("folder:") } -> "所选目录"
                    tasks.all { it.kind == "full" || it.kind == "share" || it.kind == "export" } -> "相册 · Pictures/NefKon"
                    else -> "全部任务"
                }
                progress.value = Progress(
                    when {
                        pending == 0 -> "已完成 $done 张 · $target"
                        failed > 0 -> "已完成 $done 张 · 失败 $failed 张 · 剩余 $pending 项（$reason）"
                        else -> "已完成 $done 张 · 剩余 $pending 项 · ${reason.ifBlank { "已暂停" }}"
                    },
                    pending = pending
                )
            } catch (e: CancellationException) {
                throw e
            } catch (e:IllegalArgumentException) {
                progress.value = Progress(e.message ?: "导出任务参数无效")
            } catch (_: Exception) {
                progress.value = Progress("无法读取任务，请检查存储空间")
            }
        }
    }

    /** The native decoder writes to a fresh software square, then returns
     * its exact valid rectangle. The crop is the only published bitmap. */
    private fun decodeVisualBuffer(limit:Int,read:(Bitmap)->Int):Bitmap? =
        renderExclusiveBuffer(Bitmap.createBitmap(limit,limit,Bitmap.Config.ARGB_8888), {it.recycle()}) { buffer ->
            val rect=read(buffer)
            val width=rect ushr 16
            val height=rect and 65535
            if(width !in 1..limit || height !in 1..limit)null
            else Bitmap.createBitmap(buffer,0,0,width,height)
        }

    internal suspend fun load(p:Photo,mode:Int,demand:VisualDemand=visualDemand.value):Bitmap?=
        load(p,VisualPreviewSpec.of(mode,renderBudget.value.detailZoomLimit),demand=demand)

    internal suspend fun load(p:Photo,spec:VisualPreviewSpec,
        generation:Long=state.value.generation,demand:VisualDemand=visualDemand.value,stillWanted:()->Boolean={true}):Bitmap?=withContext(Dispatchers.IO) {
        val mode=spec.mode
        val key=spec.cacheKey(p.key)
        fun valid()=acceptsVisual(demand) && state.value.generation==generation && stillWanted() && spec.allowedBy(renderBudget.value.detailZoomLimit)
        if(!valid())return@withContext null
        cache[key]?.let { return@withContext it }
        (if (mode == 0) thumbnails else previews).withPermit {
            if(!valid())return@withPermit null
            cache[key]?.let { return@withPermit it }
            try {
                val uri = studio.source(p)
                if(!valid())return@withPermit null
                ensureActive()
                val limit=spec.limit
                val image = if (p.raw || p.tiff) {
                    decodeVisualBuffer(limit) {buffer ->
                        fun read(level:Int)=resolver.openFileDescriptor(uri,"r")?.use {
                            Native.decode(it.fd,buffer,level)
                        }?:0
                        if(p.tiff)read(3)
                        else read(if(mode==3)1 else mode).let{if(mode==0 && it==0)read(1) else it}
                    }
                } else {
                    try {
                        ImageDecoder.decodeBitmap(ImageDecoder.createSource(resolver,uri)){decoder,info,_ ->
                            if(mode==0 || mode==1)decoder.allocator=ImageDecoder.ALLOCATOR_SOFTWARE
                            val size=info.size
                            val factor=minOf(1f,limit.toFloat()/maxOf(size.width,size.height))
                            decoder.setTargetSize(maxOf(1,(factor*size.width).toInt()),maxOf(1,(factor*size.height).toInt()))
                        }
                    } catch(e:CancellationException){throw e}
                    catch(_:Exception){
                        ensureActive()
                        if(!valid())return@withPermit null
                        decodeVisualBuffer(limit){buffer ->
                            resolver.openFileDescriptor(uri,"r")?.use{Native.decode(it.fd,buffer,3)}?:0
                        }
                    }
                }?:return@withPermit null
                checkExclusiveResult(image,{ensureActive()},{it.recycle()})
                publishExclusiveVisual(image,{it.recycle()}){
                    valid() && putVisual(key,it,generation=generation,wanted={acceptsVisual(demand)&&stillWanted()})
                }
            } catch(e:CancellationException){throw e}
            catch(_:OutOfMemoryError){null}
            catch(_:Exception){null}
        }
    }

    companion object {
        private val formats = setOf("nef", "nrw", "jpg", "jpeg", "tif", "tiff", "png")
    }
}
