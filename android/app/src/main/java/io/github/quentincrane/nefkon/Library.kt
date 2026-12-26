package io.github.quentincrane.nefkon

import android.app.Application
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.util.LruCache
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit

internal object Native {
    init { System.loadLibrary("nefkon_android") }
    external fun decode(fd: Int, target: Bitmap, mode: Int): Int
}

data class Photo(val uri: Uri, val name: String, val revision: String) {
    val key = "$uri|$revision"
    val raw = name.endsWith(".nef", true)
}

data class Album(
    val photos: List<Photo> = emptyList(),
    val message: String = "选择照片文件夹",
    val scanning: Boolean = false,
    val selected: Photo? = null,
    val stars: Map<String, Int> = emptyMap()
)

class Library(app: Application) : AndroidViewModel(app) {
    private val resolver = app.contentResolver
    private val prefs = app.getSharedPreferences("album", 0)
    val state = MutableStateFlow(Album())
    var grid = LazyGridState()
        private set
    private var scan: Job? = null
    private val previews = Semaphore(1)
    private val thumbnails = Semaphore(2)
    private val cache = object : LruCache<String, Bitmap>(
        minOf(64, (Runtime.getRuntime().maxMemory() shr 22).toInt()) * 1024 * 1024
    ) {
        override fun sizeOf(key: String, value: Bitmap) = value.allocationByteCount
    }

    init { prefs.getString("tree", null)?.let { open(Uri.parse(it)) } }

    fun open(tree: Uri) {
        scan?.cancel()
        grid = LazyGridState()
        cache.evictAll()
        state.value = Album(message = "正在读取文件夹…", scanning = true)
        scan = viewModelScope.launch(Dispatchers.IO) {
            try {
                resolver.takePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION)
                prefs.edit().putString("tree", tree.toString()).apply()
                val folders = ArrayDeque<String>()
                val seen = hashSetOf<String>()
                val photos = mutableListOf<Photo>()
                val stars = mutableMapOf<String,Int>()
                folders.add(DocumentsContract.getTreeDocumentId(tree))
                fun publish(scanning: Boolean, message: String) {
                    ensureActive()
                    val snapshot = photos.toList()
                    state.update { it.copy(photos = snapshot, message = message, scanning = scanning,
                        stars = stars + it.stars) }
                }
                val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME,
                    Document.COLUMN_MIME_TYPE, Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED)
                while (folders.isNotEmpty()) {
                    ensureActive()
                    val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, folders.removeFirst())
                    checkNotNull(resolver.query(children, columns, null, null, null)).use { c ->
                        while (c.moveToNext()) {
                            ensureActive()
                            val id = c.getString(0) ?: continue
                            if (!seen.add(id)) continue
                            if (c.getString(2) == Document.MIME_TYPE_DIR) {
                                folders.add(id)
                                continue
                            }
                            val name = c.getString(1) ?: continue
                            if (name.substringAfterLast('.').lowercase() !in formats) continue
                            val photo = Photo(DocumentsContract.buildDocumentUriUsingTree(tree, id), name,
                                "${c.getLong(3)}|${c.getLong(4)}")
                            photos.add(photo)
                            stars[photo.key] = prefs.getInt(photo.key, 0)
                            if (photos.size == 12 || photos.size % 128 == 0) publish(true, "扫描中")
                        }
                    }
                }
                photos.sortBy { it.name }
                publish(false, if (photos.isEmpty()) "未找到 NEF 或 JPEG" else "读取完成")
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                ensureActive()
                state.update { it.copy(message = "无法访问，请重新连接或选择文件夹", scanning = false) }
            }
        }
    }

    fun select(photo: Photo?) = state.update { it.copy(selected = photo) }

    fun rate(photo: Photo, value: Int) {
        prefs.edit().putInt(photo.key, value).apply()
        state.update { it.copy(stars = it.stars + (photo.key to value)) }
    }

    suspend fun load(photo: Photo, mode: Int): Bitmap? = withContext(Dispatchers.IO) {
        val key = "${photo.key}:$mode"
        (if (mode == 0) thumbnails else previews).withPermit {
            cache[key]?.let { return@withPermit it }
            try {
                val limit = intArrayOf(200, 1620, 3072)[mode]
                val image = if (photo.raw) {
                    val buffer = Bitmap.createBitmap(limit, limit, Bitmap.Config.ARGB_8888)
                    fun read(level: Int) = resolver.openFileDescriptor(photo.uri, "r")?.use {
                        Native.decode(it.fd, buffer, level)
                    } ?: 0
                    val rect = read(mode).let { if (mode == 0 && it == 0) read(1) else it }
                    if (rect == 0) return@withPermit null
                    Bitmap.createBitmap(buffer, 0, 0, rect ushr 16, rect and 65535)
                        .also { if (it !== buffer) buffer.recycle() }
                } else jpeg(photo.uri,limit)
                ensureActive()
                cache.put(key, image)
                image
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) { null }
        }
    }

    private fun jpeg(uri: Uri, limit: Int): Bitmap {
        return ImageDecoder.decodeBitmap(ImageDecoder.createSource(resolver, uri)) { decoder, info, _ ->
            val size = info.size
            val factor = minOf(1f, limit.toFloat() / maxOf(size.width, size.height))
            decoder.setTargetSize(maxOf(1, (factor * size.width).toInt()),
                maxOf(1, (factor * size.height).toInt()))
        }
    }

    companion object { private val formats = setOf("nef","jpg","jpeg") }
}
