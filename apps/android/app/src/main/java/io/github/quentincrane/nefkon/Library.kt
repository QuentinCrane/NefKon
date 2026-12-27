package io.github.quentincrane.nefkon

import android.app.Application
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.util.LruCache
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import android.provider.MediaStore

data class Album(
    val photos: List<Photo> = emptyList(),
    val marks: Map<String,Mark> = emptyMap(),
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
private data class Change(val p: Photo, val before: Mark)

class Library(app: Application) : AndroidViewModel(app) {
    private val resolver = app.contentResolver
    private val prefs = app.getSharedPreferences("album",0)
    private val db = Archive(app)
    val studio = Studio(app,db)
    val state = MutableStateFlow(Album())
    val progress = MutableStateFlow(Progress())
    val history = MutableStateFlow(0)
    val recent = MutableStateFlow(prefs.getStringSet("recent",emptySet()).orEmpty().toList())
    private val undo = ArrayDeque<Change>()
    private val redo = ArrayDeque<Change>()
    val redoCount = MutableStateFlow(0)
    private fun record(p:Photo,before:Mark) {
        redo.clear()
        redoCount.value=0
        undo.addLast(Change(p,before))
        if (undo.size>100) undo.removeFirst()
        history.value=undo.size
    }
    private var scan: Job? = null
    private val storage = Dispatchers.IO.limitedParallelism(1)
    private val previews = Semaphore(1)
    private val thumbnails = Semaphore(2)
    @Volatile private var paused = false
    private val cache = object : LruCache<String,Bitmap>(
        minOf(64,(Runtime.getRuntime().maxMemory() shr 22).toInt()) * 1024 * 1024
    ) { override fun sizeOf(key: String, value: Bitmap) = value.allocationByteCount }

    init {
        val tree = prefs.getString("tree",null)
        if (tree != null) open(tree.takeIf { it.isNotEmpty() }?.let(Uri::parse))
        viewModelScope.launch(storage) {
            val n = db.queue().size
            if (n > 0) progress.value = Progress("上次有 $n 项未完成",pending=n)
        }
    }

    fun open(uri: Uri?) {
        scan?.cancel()
        cache.evictAll()
        val tree = uri?.toString()
        val generation = state.value.generation + 1
        state.value = Album(message="正在读取…",scanning=true,tree=tree,generation=generation)
        viewModelScope.launch(storage) { undo.clear();redo.clear();history.value=0;redoCount.value=0 }
        scan = viewModelScope.launch(Dispatchers.IO) {
            fun publish(shelf: Shelf, message: String, scanning: Boolean) {
                ensureActive()
                state.update { old ->
                    if (old.generation != generation) old else old.copy(photos=shelf.photos,
                        marks=shelf.marks + old.marks.filterKeys { it in shelf.marks },
                        message=message,scanning=scanning,
                        selected=old.selected?.takeIf { it.key in shelf.marks })
                }
            }
            try {
                if (uri == null) {
                    prefs.edit().putString("tree","").apply()
                    publish(db.shelf(null,studio),"离线原片",false)
                    return@launch
                }
                checkNotNull(tree)
                resolver.takePersistableUriPermission(uri,Intent.FLAG_GRANT_READ_URI_PERMISSION)
                prefs.edit().putString("tree",tree).apply()
                val paths=(listOf(tree)+recent.value).distinct().take(8)
                recent.value=paths
                prefs.edit().putStringSet("recent",paths.toSet()).apply()
                val folders = ArrayDeque<Pair<String,String>>()
                folders.add(DocumentsContract.getTreeDocumentId(uri) to "")
                val seen = hashSetOf<String>()
                val photos = mutableListOf<Photo>()
                var indexed = 0
                val columns = arrayOf(Document.COLUMN_DOCUMENT_ID,Document.COLUMN_DISPLAY_NAME,
                    Document.COLUMN_MIME_TYPE,Document.COLUMN_SIZE,Document.COLUMN_LAST_MODIFIED)
                while (folders.isNotEmpty()) {
                    ensureActive()
                    val (parent,folder) = folders.removeFirst()
                    val children = DocumentsContract.buildChildDocumentsUriUsingTree(uri,parent)
                    checkNotNull(resolver.query(children,columns,null,null,null)).use { c ->
                        while (c.moveToNext()) {
                            ensureActive()
                            val id = c.getString(0) ?: continue
                            if (!seen.add(id)) continue
                            val name = c.getString(1) ?: continue
                            if (c.getString(2) == Document.MIME_TYPE_DIR) {
                                folders.add(id to "$folder$name/")
                                continue
                            }
                            if (name.substringAfterLast('.').lowercase() !in formats) continue
                            photos.add(Photo(DocumentsContract.buildDocumentUriUsingTree(uri,id),name,
                                "${c.getLong(3)}|${c.getLong(4)}",folder))
                            if (photos.size == 12 || photos.size - indexed == 512) {
                                db.index(tree,photos.subList(indexed,photos.size))
                                indexed = photos.size
                                if (indexed == 12) {
                                    val keys = photos.map { it.key }.toSet()
                                    val shelf = db.shelf(tree,studio)
                                    publish(Shelf(photos.toList(),shelf.marks.filterKeys { it in keys }),"扫描中",true)
                                } else state.update { it.copy(message = "已扫描 $indexed 张") }
                            }
                        }
                    }
                }
                ensureActive()
                db.index(tree,photos.subList(indexed,photos.size))
                db.finish(tree,photos)
                val title=DocumentsContract.getTreeDocumentId(uri).substringAfterLast('/').substringAfterLast(':')
                publish(db.shelf(tree,studio),if (photos.isEmpty()) "没有找到 NEF、NRW 或 JPEG" else title.take(28),false)
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) {
                ensureActive()
                publish(db.shelf(tree,studio),"设备不可用，保留上次记录，请重新连接",false)
            }
        }
    }

    fun select(p: Photo?) = state.update { it.copy(selected=p,base=if (p==null) null else it.base) }
    fun compare(base: Photo?, candidate: Photo) = state.update { it.copy(base=base,selected=candidate) }

    fun change(p: Photo, modify: (Mark) -> Mark) {
        viewModelScope.launch(storage) {
            val before = state.value.marks[p.key] ?: return@launch
            val after = modify(before)
            if (after == before) return@launch
            if (save(p,after)) {
                record(p,before)
            }
        }
    }

    private fun save(p: Photo, m: Mark): Boolean {
        return try {
            db.save(p,m)
            state.update { a -> if (p.key !in a.marks) a else a.copy(marks=a.marks +
                (p.key to m.copy(offline=a.mark(p).offline))) }
            true
        } catch (_: Exception) { notice("记录未保存，请检查可用空间"); false }
    }
    suspend fun proof(p:Photo,recipe:Recipe):Bitmap {
        val key="proof:${p.key}:${recipe.encode()}"
        return cache[key] ?: studio.preview(p,recipe).also {cache.put(key,it)}
    }
    suspend fun commit(p: Photo, recipe: Recipe, bitmap:Bitmap?): Boolean = withContext(storage) {
        val before = state.value.mark(p)
        val ok = save(p,before.copy(recipe=recipe,edited=recipe!=Recipe()))
        if (ok) {
            if(bitmap!=null) cache.put("proof:${p.key}:${recipe.encode()}",bitmap)
            record(p,before)
        }
        ok
    }
    fun undo() = restore(undo,redo)
    fun redo() = restore(redo,undo)
    private fun restore(from:ArrayDeque<Change>,to:ArrayDeque<Change>) {
        viewModelScope.launch(storage) {
            val item=from.lastOrNull() ?: return@launch
            val current=state.value.marks[item.p.key] ?: return@launch
            if (save(item.p,item.before)) {
                from.removeLast()
                to.addLast(Change(item.p,current))
            }
            history.value=undo.size
            redoCount.value=redo.size
        }
    }
    fun notice(text: String) { progress.update { if (it.busy) it else it.copy(text=text) } }
    fun pause() { paused = true }
    fun transfer(list:List<Photo>,uri:Uri) {
        if (progress.value.busy) return
        val marks=state.value.marks
        progress.value=Progress("准备桌面配方",true)
        paused=false
        viewModelScope.launch(Dispatchers.IO) {
            val temp=java.io.File(getApplication<Application>().cacheDir,"transfer.zip")
            try {
                bundle(resolver,db,studio,temp,uri,list,marks) { i ->
                    ensureActive()
                    check(!paused) { "已取消，目标文件可能为空" }
                    progress.value=Progress("核对原片 ${i+1} / ${list.size}",true)
                }
                progress.value=Progress("已校验 ${list.size} 份桌面配方")
            } catch (e:CancellationException) {throw e}
            catch (e:Exception) {progress.value=Progress(e.message ?: "配方导出失败")}
            finally {temp.delete()}
        }
    }
    fun folder(items:List<Photo>,uri:Uri) {
        try {
            resolver.takePersistableUriPermission(uri,Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
            enqueue(items,"folder:$uri")
        } catch (_:Exception) {notice("无法保留目标目录读写权限，请换一个目录")}
    }
    fun skip() {
        if (progress.value.busy) return
        progress.value=Progress("正在跳过…",true)
        viewModelScope.launch(storage) {
            val tasks=db.queue()
            tasks.firstOrNull()?.let { task ->
                if(!task.kind.startsWith("folder:")) db.output(task.id)?.let { output ->
                    runCatching {
                        resolver.query(output,arrayOf(MediaStore.MediaColumns.IS_PENDING),null,null,null)?.use {
                            if(it.moveToFirst() && it.getInt(0)==1) resolver.delete(output,null,null)
                        }
                    }
                }
                db.complete(task)
            }
            val pending=(tasks.size-1).coerceAtLeast(0)
            progress.value=Progress("已跳过，剩余 $pending 项",pending=pending)
        }
    }

    fun enqueue(items: List<Photo> = emptyList(), kind: String = "") {
        if (progress.value.busy) return
        progress.value = Progress("正在准备…",true)
        paused = false
        viewModelScope.launch {
            try {
                val tasks = withContext(storage) {
                    if (items.isNotEmpty()) db.enqueue(items,kind,state.value.marks)
                    db.queue()
                }
                var done = 0
                var reason = ""
                for (task in tasks) {
                    if (paused) break
                    progress.value = Progress("${done+1} / ${tasks.size}   ${task.photo.name}",true)
                    try {
                        withContext(Dispatchers.IO) { studio.execute(task); db.complete(task) }
                        done++
                        if (task.kind=="copy") state.update { a ->
                            val p = task.photo
                            if (p.key !in a.marks) a else a.copy(marks=a.marks+(p.key to a.mark(p).copy(offline=true)))
                        }
                    } catch (e: CancellationException) { throw e }
                    catch (e: Exception) {
                        reason = task.photo.name + " · " + when(e) {
                            is java.io.FileNotFoundException, is SecurityException -> "请重连设备并重新授权"
                            is java.io.IOException -> "读写失败，请检查设备和剩余空间"
                            else -> e.message?.take(70) ?: "请检查设备与剩余空间"
                        }
                        break
                    }
                }
                val pending = tasks.size-done
                val target = when {
                    tasks.all { it.kind=="copy" } -> "离线原片"
                    tasks.all { it.kind.startsWith("folder:") } -> "所选目录"
                    tasks.all { it.kind=="full" || it.kind=="share" } -> "相册 · Pictures/NefKon"
                    else -> "全部任务"
                }
                progress.value = Progress(if (pending==0) "已完成 $done 张 · $target"
                    else "剩余 $pending 张 · ${reason.ifBlank { "已暂停" }}",pending=pending)
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) { progress.value = Progress("无法读取任务，请检查存储空间") }
        }
    }

    suspend fun load(p: Photo, mode: Int): Bitmap? = withContext(Dispatchers.IO) {
        val key = "${p.key}:$mode"
        (if (mode == 0) thumbnails else previews).withPermit {
            cache[key]?.let { return@withPermit it }
            try {
                val uri = studio.source(p)
                val limit = intArrayOf(240,1620,3072,512)[mode]
                val image = if (p.raw) {
                    val buffer = Bitmap.createBitmap(limit,limit,Bitmap.Config.ARGB_8888)
                    fun read(level: Int) = resolver.openFileDescriptor(uri,"r")?.use {
                        Native.decode(it.fd,buffer,level)
                    } ?: 0
                    val rect = read(if(mode==3) 1 else mode).let { if (mode==0 && it==0) read(1) else it }
                    if (rect==0) { buffer.recycle(); return@withPermit null }
                    Bitmap.createBitmap(buffer,0,0,rect ushr 16,rect and 65535)
                        .also { if (it !== buffer) buffer.recycle() }
                } else ImageDecoder.decodeBitmap(ImageDecoder.createSource(resolver,uri)) { decoder,info,_ ->
                    // The tablet inspector samples the preview on a worker thread.
                    if (mode==0 || mode==1) decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                    val size = info.size
                    val factor = minOf(1f,limit.toFloat()/maxOf(size.width,size.height))
                    decoder.setTargetSize(maxOf(1,(factor*size.width).toInt()),maxOf(1,(factor*size.height).toInt()))
                }
                ensureActive()
                cache.put(key,image)
                image
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) { null }
        }
    }

    companion object { private val formats = setOf("nef","nrw","jpg","jpeg") }
}
