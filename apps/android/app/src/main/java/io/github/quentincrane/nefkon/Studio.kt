package io.github.quentincrane.nefkon

import android.app.Application
import android.content.ContentValues
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.MediaStore
import android.provider.DocumentsContract
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.io.File
import java.io.InputStream
import java.security.MessageDigest

internal object Native {
    init { System.loadLibrary("nefkon_android") }
    external fun decode(fd: Int, target: Bitmap, mode: Int): Int
    external fun develop(fd: Int, id: Long, target: Bitmap?, output: Int, edge: Int,
        ev: Float, warmth: Float, tint: Float, shadows: Float, highlights: Float,
        contrast: Float, saturation: Float, clarity: Float, sharpness: Float, denoise: Float,
        turns: Int, style: Int, left: Float, top: Float, right: Float, bottom: Float,
        mid: Float, brightness: Float, dehaze: Float, boost: Float, dynamic: Float, grain: Float,
        distortion: Float, vignette: Float, black: Float, white: Float, l: Float, c: Float, h: Float,
        low: Float, medium: Float, high: Float): Int
}

val tools = listOf("曝光", "色温", "色调", "阴影", "高光", "对比度", "饱和度", "清晰度", "锐化", "降噪",
    "裁左", "裁上", "裁右", "裁下", "中间调", "亮度", "去雾", "色彩增强", "动态范围", "颗粒",
    "畸变", "暗角", "黑场", "白场", "L · 明度", "C · 彩度", "h · 色相", "曲线 25%", "曲线 50%", "曲线 75%")

fun toolRange(i:Int) = when(i) {
    0 -> -500f..500f
    in 10..13 -> 0f..47f
    18,19 -> 0f..100f
    in 27..29 -> -25f..25f
    else -> -100f..100f
}

val looks = listOf("自然", "柔和", "鲜明", "黑白")

data class Recipe(val values: List<Int> = List(tools.size) { 0 }, val turns: Int = 0, val style: Int = 0) {
    fun change(i: Int, v: Int) = copy(values = values.toMutableList().apply { set(i,v) })
    fun rotate() = copy(turns = (turns + 1) % 4,
        values = values.take(10) + values[13] + values.subList(10,13) + values.drop(14))
    fun encode() = (values + turns + style).joinToString(",")
    fun render(input: Int, id: Long, bitmap: Bitmap?, out: Int, edge: Int): Int {
        val v = values.map { it / 100f }
        return Native.develop(input,id,bitmap,out,edge,v[0],v[1],v[2],v[3],v[4],v[5],v[6],
            v[7],v[8],v[9],turns,style,v[10],v[11],v[12],v[13],
            v[14],v[15],v[16],v[17],v[18],v[19],v[20],v[21],v[22],v[23],v[24],v[25],v[26],v[27],v[28],v[29])
    }
    companion object {
        fun parse(data: String): Recipe {
            val v = data.split(",").map(String::toInt)
            // Version 1.0.x also stored turns and style as the final two numbers.
            val values = v.dropLast(2)
            require(values.size == 14 || values.size == tools.size)
            return Recipe(values + List(tools.size-values.size) { 0 },v[v.lastIndex-1],v.last())
        }
    }
}

fun digest(input: InputStream, destination: File? = null): String {
    val hash = MessageDigest.getInstance("SHA-256")
    val block = ByteArray(131072)
    destination?.outputStream().use { output ->
        var size = 0L
        while (true) {
            val n = input.read(block)
            if (n < 0) break
            size += n
            check(size <= 512L * 1024 * 1024) { "单张照片超过 512 MB" }
            hash.update(block,0,n)
            output?.write(block,0,n)
        }
        check(size > 0) { "文件为空" }
        output?.fd?.sync()
    }
    return hash.digest().joinToString("") { "%02x".format(it) }
}

class Studio(private val app: Application, private val db: Archive) {
    private val resolver = app.contentResolver
    private val gate = Mutex()
    private val copies = File(app.filesDir,"originals").apply { mkdirs() }
    private val temp = File(app.cacheDir,"studio").apply { mkdirs() }
    private var last: Pair<String, File>? = null

    private fun original(p: Photo, hash: String) = File(copies,hash + p.extension)
    fun offline(p: Photo, hash: String) = hash.isNotBlank() && original(p,hash).isFile

    fun source(p: Photo): Uri {
        val hash = db.hash(p)
        return if (offline(p, hash)) Uri.fromFile(original(p,hash)) else p.uri
    }

    private fun stage(p: Photo): Pair<File,String> {
        val hash = db.hash(p)
        if (offline(p,hash)) return original(p,hash) to hash
        last?.let { (key,f) -> if (key == p.key && f.isFile && hash.isNotEmpty()) return f to hash }
        last = null
        temp.listFiles()?.filter { it.name.startsWith("input-") }?.forEach { it.delete() }
        check(temp.usableSpace > p.bytes + 128L * 1024 * 1024) { "本机可用空间不足" }
        val f = File.createTempFile("input-",p.extension,temp)
        try {
            val actual = checkNotNull(resolver.openInputStream(p.uri)).use { digest(it,f) }
            check(p.bytes <= 0L || f.length() == p.bytes) { "读取不完整，请检查存储设备" }
            check(hash.isEmpty() || hash == actual) { "原片已变化，请重新选择目录" }
            db.identify(p,actual)
            last = p.key to f
            return f to actual
        } catch (e: Exception) { f.delete(); throw e }
    }

    private fun runNative(p: Photo, edit: Recipe, bitmap: Bitmap?, out: Int, edge: Int): Int {
        val (file, hash) = stage(p)
        return ParcelFileDescriptor.open(file,ParcelFileDescriptor.MODE_READ_ONLY).use {
            edit.render(it.fd,hash.take(15).toLong(16),bitmap,out,edge)
        }
    }

    suspend fun preview(p: Photo, edit: Recipe, point: Int? = null) = withContext(Dispatchers.IO) {
        gate.withLock {
            ensureActive()
            val buffer = Bitmap.createBitmap(1280,1280,Bitmap.Config.ARGB_8888)
            val rect = runNative(p,edit,buffer,if(point==null) -1 else -2,point ?: 0)
            check(rect > 0) { "无法显影此照片，请检查格式或原片完整性" }
            Bitmap.createBitmap(buffer,0,0,rect ushr 16,rect and 65535)
                .also { if (it !== buffer) buffer.recycle() }
        }
    }

    suspend fun execute(task: Work) = gate.withLock {
        val p = task.photo
        if (task.kind == "copy") {
            val (file,hash) = stage(p)
            val target = original(p,hash)
            if (file != target) {
                check(file.inputStream().use { digest(it) } == hash) { "副本校验失败" }
                check(file.renameTo(target)) { "无法保存离线原片" }
                last = null
            }
        } else {
            val jpeg = File(temp,"export.jpg")
            try {
                val result = ParcelFileDescriptor.open(jpeg, ParcelFileDescriptor.MODE_CREATE or
                    ParcelFileDescriptor.MODE_TRUNCATE or ParcelFileDescriptor.MODE_WRITE_ONLY).use {
                    runNative(p,task.edit,null,it.fd,if (task.kind == "share") 2048 else 0)
                }
                check(result == 1) { "无法生成 JPEG，请检查照片格式" }
                val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeFile(jpeg.path,bounds)
                check(bounds.outWidth > 0 && bounds.outHeight > 0) { "编码校验失败" }
                publish(task,jpeg)
            } finally { jpeg.delete() }
        }
    }

    private fun publish(task: Work, file: File) {
        val name = task.photo.name.substringBeforeLast('.').take(64) + "_NK_" + task.id.take(10) + ".jpg"
        val hash = file.inputStream().use { digest(it) }
        val existing = db.output(task.id)
        if (task.kind.startsWith("folder:")) {
            // Never truncate or replace a user document, even during recovery.
            val tree=Uri.parse(task.kind.removePrefix("folder:"))
            val parent=DocumentsContract.buildDocumentUriUsingTree(tree,DocumentsContract.getTreeDocumentId(tree))
            val uri=existing ?: checkNotNull(DocumentsContract.createDocument(resolver,parent,"image/jpeg",name))
            if (existing==null) {
                db.output(task.id,uri)
                try {
                    checkNotNull(resolver.openOutputStream(uri,"w")).use { out -> file.inputStream().use { it.copyTo(out) } }
                } catch (e:Exception) {
                    if (runCatching { DocumentsContract.deleteDocument(resolver,uri) }.getOrDefault(false))
                        db.clearOutput(task.id)
                    throw e
                }
            }
            val verified=runCatching { resolver.openInputStream(uri)?.use { digest(it) } == hash }.getOrDefault(false)
            check(verified) { "外接目标待核验，请检查文件，重试仅重新校验" }
            return
        }
        if (existing != null) {
            val ok = runCatching { resolver.openInputStream(existing)?.use { digest(it) } == hash }.getOrDefault(false)
            if (ok) {
                check(resolver.update(existing,ContentValues().apply { put("is_pending",0) },null,null) == 1)
                return
            }
            resolver.query(existing,arrayOf("is_pending"),null,null,null)?.use {
                if (it.moveToFirst()) {
                    check(it.getInt(0) == 1) { "已发布的文件发生变化，未覆盖" }
                    resolver.delete(existing,null,null)
                }
            }
        }
        val uri = checkNotNull(resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, ContentValues().apply {
            put("_display_name",name)
            put("mime_type","image/jpeg")
            put("relative_path","Pictures/NefKon")
            put("is_pending",1)
        }))
        try {
            db.output(task.id,uri)
            checkNotNull(resolver.openOutputStream(uri,"w")).use { out -> file.inputStream().use { it.copyTo(out) } }
            check(resolver.openInputStream(uri)?.use { digest(it) } == hash) { "导出校验失败" }
            check(resolver.update(uri,ContentValues().apply { put("is_pending",0) },null,null) == 1)
        } catch (e: Exception) { resolver.delete(uri,null,null); throw e }
    }
}
