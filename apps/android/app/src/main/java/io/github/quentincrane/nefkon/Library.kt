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
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.sync.withPermit
import kotlin.math.pow

enum class ToolBlock(val title: String, val shortTitle: String, val terms: String) {
    Basic("基本 / 白平衡与曝光", "基础", "白平衡 wb white balance 色温 冷暖 色调 绿 品红 灰点 kelvin 曝光 曝光度 曝光补偿 ev exposure"),
    Picture("色彩风格", "色彩风格", "色彩风格 优化校准 profile raw 风格 快速锐化 中等锐化 纹理 清晰度 对比度 高光 阴影 白电平 黑电平 白色色阶 黑色色阶"),
    Dynamic("动态范围", "动态范围", "动态 d-lighting 动态范围 亮度 高光 阴影"),
    Color("亮度与色彩 / 去雾", "亮度与色彩", "亮度 色彩 高光 阴影 对比度 饱和度 去雾 去朦胧 dehaze color"),
    Curve("色调曲线", "曲线", "曲线 rgb 分通道 色阶 调色 tone curve 自由节点 平滑"),
    Lch("颜色混合器", "颜色调整", "色相 色度 色明度 颜色增强 鲜艳度 lch 旋转"),
    Portrait("人像增强", "人像", "皮肤 人像 柔化 肤色 色域"),
    Detail("降噪 / 锐化", "细节与降噪", "降噪 raw 锐化 颗粒 清晰度 detail noise grain"),
    Local("局部润饰", "局部调整", "润饰 克隆 局部 控制点 补丁 蒙版 mask clone"),
    Crop("裁剪与构图", "裁剪与构图", "裁剪 构图 比例 旋转 矫正 角度 透视 crop rotate perspective"),
    Lens("相机与镜头校正", "镜头校正", "镜头 相机 校正 畸变 暗角 机内观感 估算 负片 lens vignette negative"),
    Version("版本历史", "历史", "版本 历史 保存 快照 version");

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
    val originals: MutableList<Pair<Photo, Recipe>>
)

data class GroupTweakEntry(
    val fields: List<Boolean>,
    val appliedByKey: Map<String, Recipe>,
    val originalByKey: Map<String, Recipe>,
    val photos: List<Photo>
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
    val state = MutableStateFlow(Album())
    val progress = MutableStateFlow(Progress())
    val developMode=MutableStateFlow(DevelopMode.fromWire(prefs.getInt("develop_mode",0)))
    fun setDevelopMode(mode:DevelopMode) {
        developMode.value=mode
        prefs.edit().putInt("develop_mode",mode.wire).apply()
    }
    val history = MutableStateFlow(0)
    val redoCount = MutableStateFlow(0)
    val recent = MutableStateFlow(prefs.getStringSet("recent", emptySet()).orEmpty().toList())

    // Persisted workspace preferences aligned with Windows.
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
    val listView = MutableStateFlow(prefs.getBoolean("gallery_list", false))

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
    private val storage = Dispatchers.IO.limitedParallelism(1)
    private val previews = Semaphore(1)
    private val proofGate=kotlinx.coroutines.sync.Mutex()
    private val thumbnails = Semaphore(2)
    @Volatile private var paused = false

    private val cache = object : LruCache<String, Bitmap>(
        minOf(64, (Runtime.getRuntime().maxMemory() shr 22).toInt()) * 1024 * 1024
    ) { override fun sizeOf(key: String, value: Bitmap) = value.allocationByteCount }

    private val proofStatus=LruCache<String,DevelopStatus>(64)
    private val infoCache = object : LruCache<String, ShootingInfo>(256) {}
    private var visualCacheHidden = false
    private var nativeTrim: Job? = null

    fun resumeVisualCache() {
        // Returning to the viewer makes a still-queued background trim obsolete.
        nativeTrim?.cancel()
        nativeTrim = null
        synchronized(cache) { visualCacheHidden = false }
    }

    private fun putVisual(key: String, bitmap: Bitmap, status: DevelopStatus? = null): Unit =
        synchronized(cache) {
            if (!visualCacheHidden) {
                cache.put(key, bitmap)
                status?.let { proofStatus.put(key, it) }
            }
        }

    @Suppress("DEPRECATION")
    fun trimVisualCache(level: Int) {
        // Only derived visual data is expendable. Active viewers own their
        // bitmap references; never recycle them, touch recipes or clear staged
        // originals from a memory callback.
        val budget = visualTrimBudget(level, cache.maxSize()) ?: return
        synchronized(cache) {
            if (level >= android.content.ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN) {
                visualCacheHidden = true
            }
            cache.trimToSize(budget)
            proofStatus.evictAll()
        }
        infoCache.trimToSize(32)
        nativeTrim?.cancel()
        nativeTrim = viewModelScope.launch(Dispatchers.IO) { studio.trimPreparedPreview() }
    }

    init {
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
    fun setListView(v: Boolean) { listView.value = v; prefs.edit().putBoolean("gallery_list", v).apply() }

    private fun recordStep(entries: List<Pair<Photo, Mark>>) {
        if (entries.isEmpty()) return
        redo.clear()
        redoCount.value = 0
        undo.addLast(ChangeStep(entries))
        if (undo.size > 100) undo.removeFirst()
        history.value = undo.size
    }

    fun open(uri: Uri?) {
        scan?.cancel()
        cache.evictAll()
        proofStatus.evictAll()
        infoCache.evictAll()
        batchGradeUndo = null
        canUndoBatchGrade.value = false
        groupUndo.clear()
        groupRedo.clear()
        canUndoGroupTweak.value = false
        canRedoGroupTweak.value = false
        val tree = uri?.toString()
        val generation = state.value.generation + 1
        state.value = Album(message = "正在读取…", scanning = true, tree = tree, generation = generation)
        viewModelScope.launch(storage) { undo.clear(); redo.clear(); history.value = 0; redoCount.value = 0 }
        scan = viewModelScope.launch(Dispatchers.IO) {
            fun publish(shelf: Shelf, message: String, scanning: Boolean) {
                ensureActive()
                state.update { old ->
                    if (old.generation != generation) old else old.copy(
                        photos = shelf.photos,
                        marks = shelf.marks + old.marks.filterKeys { it in shelf.marks },
                        message = message,
                        scanning = scanning,
                        selected = old.selected?.takeIf { it.key in shelf.marks }
                    )
                }
            }
            try {
                studio.invalidateStage()
                if (uri == null) {
                    prefs.edit().putString("tree", "").apply()
                    publish(db.shelf(null, studio), "离线原片", false)
                    return@launch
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
                // Track desktop NefKon Edits/*.toml files found in scanned directories for read-only sync.
                val desktopRecipes = HashMap<String, Uri>()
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
                    checkNotNull(resolver.query(children, columns, null, null, null)).use { c ->
                        while (c.moveToNext()) {
                            ensureActive()
                            val id = c.getString(0) ?: continue
                            if (!seen.add(id)) continue
                            val name = c.getString(1) ?: continue
                            if (c.getString(2) == Document.MIME_TYPE_DIR) {
                                if (name.equals("NefKon Edits", true)) {
                                    // Scan desktop sidecar recipes inside this folder without descending as photos.
                                    val editChildren = DocumentsContract.buildChildDocumentsUriUsingTree(uri, id)
                                    runCatching {
                                        resolver.query(editChildren, arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME), null, null, null)?.use { ec ->
                                            while (ec.moveToNext()) {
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
                                if (name.equals("NefKon Versions", true) || name.equals("NefKon Metadata", true) ||
                                    name.equals("NKSC_PARAM", true) || name.equals("NefKon Exports", true)) {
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
                                db.index(tree, photos.subList(indexed, photos.size))
                                indexed = photos.size
                                if (indexed == 12) {
                                    val keys = photos.map { it.key }.toSet()
                                    val shelf = db.shelf(tree, studio, keys)
                                    publish(Shelf(photos.toList(), shelf.marks), "扫描中", true)
                                } else state.update { it.copy(message = "已扫描 $indexed 张") }
                            }
                        }
                    }
                }
                ensureActive()
                db.index(tree, photos.subList(indexed, photos.size))
                // Import matching desktop v2 TOML recipes read-only for untouched photos.
                var skippedDesktopRecipes = 0
                if (desktopRecipes.isNotEmpty()) {
                    for (p in photos) {
                        ensureActive()
                        // A detected content replacement must not inherit an old sidecar merely by filename.
                        if(SourceRevision.expected(p.revision)!=null) continue
                        val rUri = desktopRecipes["${p.folder}${p.name}".lowercase()] ?: continue
                        try {
                            val doc = resolver.openInputStream(rUri)?.use { input ->
                                DesktopRecipeImport.parse(input, Native::normalizeRecipe)
                            }
                            if (doc == null) skippedDesktopRecipes++
                            else db.importDesktopRecipeIfUnchanged(p, doc)
                        } catch (e: CancellationException) {
                            throw e
                        } catch (_: Exception) {
                            skippedDesktopRecipes++
                        }
                    }
                }
                db.finish(tree, photos)
                val title = DocumentsContract.getTreeDocumentId(uri).substringAfterLast('/').substringAfterLast(':')
                publish(
                    db.shelf(tree, studio),
                    if (photos.isEmpty()) "没有找到 NEF、NRW、JPEG、TIFF 或 PNG"
                    else title.take(28) + (if (skippedDesktopRecipes > 0) " · 跳过 ${skippedDesktopRecipes} 个无效配方" else ""),
                    false
                )
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                ensureActive()
                publish(db.shelf(tree, studio), "设备不可用，保留上次记录，请重新连接", false)
            }
        }
    }

    fun select(p: Photo?) = state.update { it.copy(selected = p, base = if (p == null) null else it.base) }
    fun compare(base: Photo?, candidate: Photo) = state.update { it.copy(base = base, selected = candidate) }

    fun change(p: Photo, modify: (Mark) -> Mark) = changeBatch(listOf(p), modify)

    fun changeBatch(photos: List<Photo>, modify: (Mark) -> Mark) {
        if (photos.isEmpty()) return
        viewModelScope.launch(storage) {
            val beforeList = mutableListOf<Pair<Photo, Mark>>()
            var blockedProtected = 0
            for (p in photos) {
                val before = state.value.marks[p.key] ?: continue
                var after = modify(before)
                // Protected photos cannot be marked as reject (-1), matching Windows.
                if (after.protected && after.stars < 0) {
                    after = after.copy(stars = before.stars.coerceAtLeast(0))
                    blockedProtected++
                }
                if (after == before) continue
                if (save(p, after)) beforeList += p to before
            }
            if (beforeList.isNotEmpty()) recordStep(beforeList)
            if (blockedProtected > 0) notice("已跳过 $blockedProtected 张受保护照片的待删除标记")
        }
    }

    private fun save(p: Photo, m: Mark): Boolean {
        return try {
            db.save(p, m)
            state.update { a ->
                if (p.key !in a.marks) a else a.copy(
                    marks = a.marks + (p.key to m.copy(offline = a.mark(p).offline, hasXmp = a.mark(p).hasXmp))
                )
            }
            true
        } catch (_: Exception) {
            notice("记录未保存，请检查可用空间")
            false
        }
    }

    suspend fun inspect(p: Photo, recipe: Recipe? = null): ShootingInfo? {
        val key = "${p.key}:${recipe?.turns ?: 0}:${recipe?.straighten ?: 0f}:${recipe?.crop ?: ""}:${recipe?.distortion ?: 0f}:${recipe?.perspective ?: ""}"
        infoCache[key]?.let { return it }
        return studio.inspect(p, recipe)?.also { infoCache.put(key, it) }
    }

    suspend fun proof(p: Photo,recipe:Recipe,mode:DevelopMode=developMode.value):Bitmap=proofFrame(p,recipe,mode).bitmap
    suspend fun proofFrame(p:Photo,recipe:Recipe,mode:DevelopMode=developMode.value):DevelopedFrame {
        val generation=state.value.generation
        // The recipe is an immutable edit snapshot for this suspended request.
        // Re-read source identity under the gate, not the same serialized recipe.
        val (sourceHash, recipeDigest) = withContext(storage) { db.hash(p) to proofRecipeDigest(recipe) }
        val key=proofKeyFromDigest(p.key,recipeDigest,mode,generation,sourceHash)
        val bitmap=cache[key]
        val status=proofStatus[key]
        if (sourceHash.isNotEmpty() && bitmap!=null && status!=null) return DevelopedFrame(bitmap,status,sourceHash)
        return proofGate.withLock {
            val currentHash=withContext(storage){db.hash(p)}
            val currentKey=proofKeyFromDigest(p.key,recipeDigest,mode,generation,currentHash)
            val ready=cache[currentKey];val available=proofStatus[currentKey]
            if(currentHash.isNotEmpty()&&ready!=null&&available!=null)return@withLock DevelopedFrame(ready,available,currentHash)
            studio.previewFrame(p,recipe,mode=mode).also {
                val resolvedKey=proofKeyFromDigest(p.key,recipeDigest,mode,generation,it.sourceHash)
                if (state.value.generation==generation) putVisual(resolvedKey,it.bitmap,it.status)
            }
        }
    }

    suspend fun commit(p: Photo, recipe: Recipe, bitmap: Bitmap?, mode:DevelopMode=developMode.value,status:DevelopStatus?=null): Boolean = withContext(storage) {
        val before = state.value.mark(p)
        val ok = save(p, before.copy(recipe = recipe, edited = recipe != Recipe()))
        if (ok) {
            if(bitmap!=null && status!=null) {
                val key=proofKey(p.key,recipe,mode,state.value.generation,db.hash(p))
                putVisual(key,bitmap,status)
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
        viewModelScope.launch(storage) {
            val undoOriginals = mutableListOf<Pair<Photo, Recipe>>()
            val historyItems = mutableListOf<Pair<Photo, Mark>>()
            var skipped = 0
            val seen = HashSet<String>()
            for (p in targets) {
                if (p.key == sample.photo.key || !seen.add(p.key)) { skipped++; continue }
                val before = state.value.marks[p.key] ?: continue
                if (before.protected) { skipped++; continue }
                val afterRecipe = fields.apply(before.recipe, sample.recipe, p.raw)
                if (afterRecipe == before.recipe) { skipped++; continue }
                val afterMark = before.copy(recipe = afterRecipe, edited = afterRecipe != Recipe())
                if (save(p, afterMark)) {
                    undoOriginals += p to before.recipe
                    historyItems += p to before
                }
            }
            if (undoOriginals.isNotEmpty()) {
                batchGradeUndo = BatchGradeUndo(fields, sample.recipe, undoOriginals)
                canUndoBatchGrade.value = true
                recordStep(historyItems)
            }
            notice("已套用调色 ${undoOriginals.size} 张，跳过 $skipped 张")
        }
    }

    fun undoBatchGrade() {
        val entry = batchGradeUndo ?: return
        batchGradeUndo = null
        canUndoBatchGrade.value = false
        viewModelScope.launch(storage) {
            val remaining = mutableListOf<Pair<Photo, Recipe>>()
            val historyItems = mutableListOf<Pair<Photo, Mark>>()
            for ((p, orig) in entry.originals) {
                val now = state.value.marks[p.key]
                if (now == null || now.protected) { remaining += p to orig; continue }
                val restored = PasteFields.reverseBatchGrade(entry.fields, entry.applied, orig, now.recipe, p.raw)
                if (restored == null) { remaining += p to orig; continue }
                val afterMark = now.copy(recipe = restored, edited = restored != Recipe())
                if (save(p, afterMark)) historyItems += p to now else remaining += p to orig
            }
            if (remaining.isNotEmpty()) {
                batchGradeUndo = entry.copy(originals = remaining)
                canUndoBatchGrade.value = true
            }
            if (historyItems.isNotEmpty()) recordStep(historyItems)
            notice("已撤销批量调色 ${historyItems.size} 张，跳过 ${remaining.size} 张")
        }
    }

    // Burst Culling group tweak & undo/redo (apps/desktop/src/cull.rs)
    fun applyGroupTweak(group: List<Photo>, fields: List<Boolean>, values: List<Float>, relative: Boolean) {
        viewModelScope.launch(storage) {
            val applied = HashMap<String, Recipe>()
            val originals = HashMap<String, Recipe>()
            val changedPhotos = mutableListOf<Photo>()
            val historyItems = mutableListOf<Pair<Photo, Mark>>()
            for (p in group) {
                val before = state.value.marks[p.key] ?: continue
                if (before.protected) continue
                val afterRecipe = BurstLogic.applyGroupTweak(before.recipe, fields, values, relative)
                if (afterRecipe == before.recipe) continue
                val afterMark = before.copy(recipe = afterRecipe, edited = afterRecipe != Recipe())
                if (save(p, afterMark)) {
                    originals[p.key] = before.recipe
                    applied[p.key] = afterRecipe
                    changedPhotos += p
                    historyItems += p to before
                }
            }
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

    fun undoGroupTweak() = stepGroupTweak(redoDirection = false)
    fun redoGroupTweak() = stepGroupTweak(redoDirection = true)

    private fun stepGroupTweak(redoDirection: Boolean) {
        val from = if (redoDirection) groupRedo else groupUndo
        val to = if (redoDirection) groupUndo else groupRedo
        val entry = from.lastOrNull() ?: return
        viewModelScope.launch(storage) {
            // Check conflicts first: abort cleanly if any photo was individually modified on tweaked fields.
            val plan = mutableListOf<Triple<Photo, Mark, Recipe>>()
            for (p in entry.photos) {
                val now = state.value.marks[p.key] ?: run { notice("整组未改动 · 照片已不在当前目录"); return@launch }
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
            val historyItems = mutableListOf<Pair<Photo, Mark>>()
            for ((p, now, restored) in plan) {
                if (save(p, now.copy(recipe = restored, edited = restored != Recipe()))) {
                    historyItems += p to now
                }
            }
            from.removeLast()
            to.addLast(entry)
            canUndoGroupTweak.value = groupUndo.isNotEmpty()
            canRedoGroupTweak.value = groupRedo.isNotEmpty()
            if (historyItems.isNotEmpty()) recordStep(historyItems)
            notice("${if (redoDirection) "已重做" else "已撤销"} ${historyItems.size} 张的整组微调")
        }
    }

    // Named Versions
    suspend fun versions(p: Photo): List<NamedVersion> = withContext(storage) { db.versions(p) }
    suspend fun saveVersion(p: Photo, name: String, recipe: Recipe): Result<Unit> = withContext(storage) {
        runCatching { db.saveVersion(p, name, recipe) }
    }
    suspend fun deleteVersion(p: Photo, name: String) = withContext(storage) { db.deleteVersion(p, name) }

    // XMP / IPTC
    suspend fun loadXmp(p: Photo): List<String> = withContext(storage) { db.xmp(p) }
    suspend fun saveXmp(p: Photo, values: List<String>) = withContext(storage) {
        db.saveXmp(p, values)
        val has = values.any { it.isNotEmpty() }
        state.update { a ->
            if (p.key !in a.marks) a else a.copy(marks = a.marks + (p.key to a.mark(p).copy(hasXmp = has)))
        }
    }

    fun undo() = restore(undo, redo)
    fun redo() = restore(redo, undo)

    private fun restore(from: ArrayDeque<ChangeStep>, to: ArrayDeque<ChangeStep>) {
        viewModelScope.launch(storage) {
            val step = from.lastOrNull() ?: return@launch
            val reverseItems = mutableListOf<Pair<Photo, Mark>>()
            for ((p, before) in step.items) {
                val current = state.value.marks[p.key] ?: continue
                if (save(p, before)) reverseItems += p to current
            }
            if (reverseItems.isNotEmpty()) {
                from.removeLast()
                to.addLast(ChangeStep(reverseItems))
            }
            history.value = undo.size
            redoCount.value = redo.size
        }
    }

    fun notice(text: String) {
        progress.update { if (it.busy) it else it.copy(text = text) }
    }

    fun pause() {
        paused = true
    }

    fun transfer(list: List<Photo>, uri: Uri) {
        if (progress.value.busy) return
        val marks = state.value.marks
        progress.value = Progress("准备桌面配方", true)
        paused = false
        viewModelScope.launch(Dispatchers.IO) {
            val temp = java.io.File(getApplication<Application>().cacheDir, "transfer.zip")
            try {
                bundle(resolver, db, studio, temp, uri, list, marks) { i ->
                    ensureActive()
                    check(!paused) { "已取消，目标文件可能为空" }
                    progress.value = Progress("核对原片 ${i + 1} / ${list.size}", true)
                }
                progress.value = Progress("已校验 ${list.size} 份桌面配方")
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                progress.value = Progress(e.message ?: "配方导出失败")
            } finally {
                temp.delete()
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
        val snapped=options.copy(developMode=developMode.value)
        progress.value = Progress("正在准备…", true)
        paused = false
        viewModelScope.launch {
            try {
                val tasks = withContext(storage) {
                    if (items.isNotEmpty()) db.enqueue(items, kind, state.value.marks, snapped)
                    db.queue()
                }
                var done = 0
                var reason = ""
                for (task in tasks) {
                    if (paused) break
                    progress.value = Progress("${done + 1} / ${tasks.size}   ${task.photo.name}", true)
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
                        reason = task.photo.name + " · " + when (e) {
                            is java.io.FileNotFoundException, is SecurityException -> "请重连设备并重新授权"
                            is java.io.IOException -> "读写失败，请检查设备和剩余空间"
                            else -> e.message?.take(70) ?: "请检查设备与剩余空间"
                        }
                        break
                    }
                }
                val pending = tasks.size - done
                val target = when {
                    tasks.all { it.kind == "copy" } -> "离线原片"
                    tasks.all { it.kind.startsWith("folder:") } -> "所选目录"
                    tasks.all { it.kind == "full" || it.kind == "share" || it.kind == "export" } -> "相册 · Pictures/NefKon"
                    else -> "全部任务"
                }
                progress.value = Progress(
                    if (pending == 0) "已完成 $done 张 · $target"
                    else "剩余 $pending 张 · ${reason.ifBlank { "已暂停" }}",
                    pending = pending
                )
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                progress.value = Progress("无法读取任务，请检查存储空间")
            }
        }
    }

    suspend fun load(p: Photo, mode: Int): Bitmap? = withContext(Dispatchers.IO) {
        val key = "${p.key}:$mode"
        cache[key]?.let{return@withContext it}
        (if (mode == 0) thumbnails else previews).withPermit {
            cache[key]?.let { return@withPermit it }
            try {
                val uri = studio.source(p)
                val limit = intArrayOf(240, 1620, 3072, 512)[mode]
                val image = if (p.raw || p.tiff) {
                    val buffer = Bitmap.createBitmap(limit, limit, Bitmap.Config.ARGB_8888)
                    fun read(level: Int) = resolver.openFileDescriptor(uri, "r")?.use {
                        Native.decode(it.fd, buffer, level)
                    } ?: 0
                    val rect = if (p.tiff) read(3)
                    else read(if (mode == 3) 1 else mode).let { if (mode == 0 && it == 0) read(1) else it }
                    if (rect == 0) {
                        buffer.recycle()
                        return@withPermit null
                    }
                    Bitmap.createBitmap(buffer, 0, 0, rect ushr 16, rect and 65535)
                        .also { if (it !== buffer) buffer.recycle() }
                } else {
                    runCatching {
                        ImageDecoder.decodeBitmap(ImageDecoder.createSource(resolver, uri)) { decoder, info, _ ->
                            if (mode == 0 || mode == 1) decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                            val size = info.size
                            val factor = minOf(1f, limit.toFloat() / maxOf(size.width, size.height))
                            decoder.setTargetSize(maxOf(1, (factor * size.width).toInt()), maxOf(1, (factor * size.height).toInt()))
                        }
                    }.getOrElse {
                        // Fallback to Rust raster decoder if platform ImageDecoder cannot decode this image.
                        val buffer = Bitmap.createBitmap(limit, limit, Bitmap.Config.ARGB_8888)
                        val rect = resolver.openFileDescriptor(uri, "r")?.use { Native.decode(it.fd, buffer, 3) } ?: 0
                        if (rect == 0) {
                            buffer.recycle()
                            return@withPermit null
                        }
                        Bitmap.createBitmap(buffer, 0, 0, rect ushr 16, rect and 65535)
                            .also { if (it !== buffer) buffer.recycle() }
                    }
                }
                ensureActive()
                putVisual(key, image)
                image
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                null
            }
        }
    }

    companion object {
        private val formats = setOf("nef", "nrw", "jpg", "jpeg", "tif", "tiff", "png")
    }
}
