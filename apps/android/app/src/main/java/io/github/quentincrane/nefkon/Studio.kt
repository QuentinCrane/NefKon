package io.github.quentincrane.nefkon

import android.app.Application
import android.content.ContentValues
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ColorSpace
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.provider.MediaStore
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONObject
import java.io.File
import java.io.InputStream
import java.security.MessageDigest

internal object Native {
    init { System.loadLibrary("nefkon_android") }
    external fun decode(fd: Int, target: Bitmap, mode: Int): Int
    external fun cancelDevelop(): Long
    external fun cancelDevelopIf(token:Long):Boolean
    external fun cancelMaskOverlay():Long
    external fun maskLayerAlpha(fd:Int,hash:ByteArray,recipeUtf8:ByteArray,engineMode:Int,overlayToken:Long,cacheSlots:Int,maxEdge:Int,layer:Int,maskRoot:ByteArray):ByteArray?
    external fun developToml(
        fd: Int,
        hash: ByteArray,
        target: Bitmap?,
        recipeUtf8: ByteArray,
        mode: Int,
        arg: Int,
        engineMode: Int
    ): Long
    external fun developTomlEx(
        fd: Int,
        hash: ByteArray,
        target: Bitmap?,
        recipeUtf8: ByteArray,
        mode: Int,
        arg: Int,
        engineMode: Int,
        maxEdge: Int,
        colorSpace: Int,
        cancelToken: Long
    ): Long
    external fun exportToml(
        fd: Int,
        outFd: Int,
        recipeUtf8: ByteArray,
        xmpUtf8: ByteArray?,
        format: Int,
        quality: Int,
        limitEdge: Int,
        shortEdge: Int,
        keepExif: Int,
        engineMode: Int
    ): Int
    external fun exportTomlEx(
        fd: Int,
        outFd: Int,
        recipeUtf8: ByteArray,
        xmpUtf8: ByteArray?,
        format: Int,
        quality: Int,
        limitEdge: Int,
        shortEdge: Int,
        keepExif: Int,
        engineMode: Int,
        colorSpace: Int,
        embedIcc: Int,
        iccBytes: ByteArray?
    ): Int
    external fun developTomlMasks(
        fd:Int, hash:ByteArray, target:Bitmap?, recipeUtf8:ByteArray, mode:Int,arg:Int,
        engineMode:Int,maxEdge:Int,colorSpace:Int,cancelToken:Long,maskRoot:ByteArray
    ):Long
    external fun exportTomlMasks(
        fd:Int,outFd:Int,recipeUtf8:ByteArray,xmpUtf8:ByteArray?,format:Int,quality:Int,limitEdge:Int,
        shortEdge:Int,keepExif:Int,engineMode:Int,colorSpace:Int,embedIcc:Int,iccBytes:ByteArray?,
        maskRoot:ByteArray,hash:ByteArray
    ):Int
    external fun smartMaskDimensions(fd:Int,hash:ByteArray):Long
    external fun analyzeToneMasks(fd:Int,hash:ByteArray,recipeUtf8:ByteArray,engineMode:Int,maskRoot:ByteArray):ByteArray?
    external fun cancelAutoTone():Long
    external fun recommendAutoTone(fd:Int,hash:ByteArray,recipeUtf8:ByteArray,engineMode:Int,token:Long,cacheSlots:Int,maxEdge:Int):ByteArray?
    external fun inspect(fd: Int, isTiff: Int, recipeUtf8: ByteArray?): ByteArray?
    external fun estimateCameraFit(fd: Int): ByteArray?
    external fun estimateAwb(fd: Int, hash: ByteArray, engineMode: Int): ByteArray?
    external fun grayBalance(r: Int, g: Int, b: Int, warmth: Float, tint: Float): ByteArray?
    external fun maskBaseRgb16(fd:Int, hash:ByteArray, recipeUtf8:ByteArray, engineMode:Int, cancelToken:Long, cacheSlots:Int, maskRoot:ByteArray):ByteArray?
    external fun normalizeRecipe(tomlUtf8: ByteArray): ByteArray?
    external fun renderXmp(fieldsUtf8: ByteArray): ByteArray?
    external fun parseXmp(xmpUtf8: ByteArray): ByteArray?
    external fun validateIcc(colorSpace: Int, iccBytes: ByteArray?): ByteArray?
    external fun analyzeTone(fd: Int, hash: ByteArray, recipeUtf8: ByteArray, engineMode: Int): ByteArray?
}

internal class SmartMaskSource(val bitmap:Bitmap,val sourceSha256:String,val sourceWidth:Int,val sourceHeight:Int):AutoCloseable {
    private val resource = MaskResource(bitmap) { if(!it.isRecycled)it.recycle() }
    fun acquire() = resource.acquire()
    override fun close() = resource.close()
}

data class CameraFitResult(val fit: CameraFitState, val matched: Int)
data class AwbResult(val kelvin: Int, val warmth: Float, val tint: Float)

fun digest(
    input: InputStream,
    destination: File? = null,
    syncDestination: Boolean = true,
    checkActive: () -> Unit = {}
): String {
    val hash = MessageDigest.getInstance("SHA-256")
    val block = ByteArray(131072)
    destination?.outputStream().use { output ->
        var size = 0L
        while (true) {
            checkActive()
            val n = input.read(block)
            if (n < 0) break
            size += n
            check(size <= 512L * 1024 * 1024) { "单张照片超过 512 MB" }
            hash.update(block, 0, n)
            output?.write(block, 0, n)
        }
        check(size > 0) { "文件为空" }
        checkActive()
        if (syncDestination) output?.fd?.sync()
    }
    return hash.digest().joinToString("") { "%02x".format(it) }
}

class Studio(private val app: Application, private val db: Archive) {
    private val resolver = app.contentResolver
    private val revisions = app.getSharedPreferences("source_revisions", 0)
    private val gate = Mutex()
    private val copies = File(app.filesDir, "originals").apply { mkdirs() }
    private val temp = File(app.cacheDir, "studio").apply { mkdirs() }
    val deviceTier: DeviceTier = DeviceTier.detect(app)
    private val lowRam = deviceTier == DeviceTier.Low
    private val staged = StageCache(if (lowRam) 1 else 3, deviceTier.stageBytesLimit)
    private var cleanedOrphans = false
    private var lastLayout: Pair<PreviewLayout, Pair<Int, Int>>? = null
    private var nativePreviewPrepared = false

    private fun original(p: Photo, hash: String) = File(copies, hash + p.extension)
    fun offline(p: Photo, hash: String) = hash.isNotBlank() && original(p, hash).isFile

    fun source(p: Photo): Uri {
        val hash = db.hash(p)
        return if (offline(p, hash)) Uri.fromFile(original(p, hash)) else p.uri
    }

    fun currentRevision(p: Photo): Photo {
        val key = SourceRevision.mappingKey(p.uri.toString(), p.revision)
        val digest = revisions.getString(key, null) ?: return p
        val revised = runCatching { SourceRevision.withDigest(p.revision, digest) }.getOrNull() ?: return p
        return p.copy(revision = revised)
    }

    fun cancelActiveRender(): Long = runCatching { Native.cancelDevelop() }.getOrDefault(0L)
    internal fun cancelMaskOverlay():Long = runCatching { Native.cancelMaskOverlay() }.getOrDefault(0L)

    private suspend fun stage(p: Photo, verify: Boolean = false, syncVerified: Boolean = true): Pair<File, String> {
        val context = currentCoroutineContext()
        context.ensureActive()
        val hash = db.hash(p)
        if (offline(p, hash)) {
            val f = original(p, hash)
            if (verify) check(f.inputStream().use { digest(it, checkActive = { context.ensureActive() }) } == hash) { "离线原片校验失败" }
            return f to hash
        }
        if (!cleanedOrphans) {
            temp.listFiles()?.filter { it.name.startsWith("input-") || it.name.startsWith("export-") }?.forEach { it.delete() }
            cleanedOrphans = true
        }
        if(!verify)staged.get(p.key,hash)?.let{return it to hash}
        else {
            // The verified/synced path alone benefits from reusing an immutable
            // private copy. Re-hash both files; no stale cached digest is trusted.
            // The no-sync path retains the single-pass copy strategy.
            if(syncVerified){
                val reuse=try{staged.verifySynced(p.key,hash,p.bytes,
                    hashCached={file->
                        try{file.inputStream().use{digest(it,checkActive={context.ensureActive()})}}
                        catch(e:CancellationException){throw e}
                        catch(_:Exception){null}
                    },
                    hashSource={checkNotNull(resolver.openInputStream(p.uri)).use{
                        digest(it,checkActive={context.ensureActive()})
                    }})}
                catch(e:CancellationException){throw e}
                catch(e:Exception){staged.forget(p.key);throw e}
                when(reuse){
                    is VerifiedStage.Match->{
                        try{ensureSourceIdentity(p,hash,reuse.digest)}
                        catch(e:Exception){staged.forget(p.key);throw e}
                        context.ensureActive()
                        return reuse.file to reuse.digest
                    }
                    is VerifiedStage.SourceMismatch->{
                        staged.forget(p.key)
                        ensureSourceIdentity(p,hash,reuse.actual)
                    }
                    VerifiedStage.Miss->Unit
                }
            }
            staged.forget(p.key)
        }
        if (temp.usableSpace <= p.bytes + 128L * 1024 * 1024) staged.clear()
        check(temp.usableSpace > p.bytes + 128L * 1024 * 1024) { "本机可用空间不足" }
        val f = File.createTempFile("input-", p.extension, temp)
        try {
            val actual = checkNotNull(resolver.openInputStream(p.uri)).use {
                digest(it, f, syncDestination = verify && syncVerified) { context.ensureActive() }
            }
            check(p.bytes <= 0L || f.length() == p.bytes) { "读取不完整，请检查存储设备" }
            ensureSourceIdentity(p,hash,actual)
            context.ensureActive()
            db.identify(p, actual)
            staged.put(p.key,f,actual,synced=verify && syncVerified)
            return f to actual
        } catch (e: Exception) {
            f.delete()
            throw e
        }
    }

    private fun ensureSourceIdentity(p:Photo,hash:String,actual:String) {
        val expected = SourceRevision.expected(p.revision) ?: hash.takeIf { it.isNotEmpty() }
        if (expected != null && expected != actual) {
            val key = SourceRevision.mappingKey(p.uri.toString(), p.revision)
            check(revisions.edit().putString(key, actual).commit()) { "原片内容已变化；无法记录新版本，旧配方未更改" }
            error("原片内容已变化，旧配方已保留；重新扫描后作为新照片")
        }
    }

    suspend fun invalidateStage() = withContext(Dispatchers.IO) {
        cancelActiveRender()
        gate.withLock {
            staged.clear()
            lastLayout = null
            Native.developToml(-1, ByteArray(0), null, ByteArray(0), -3, 0, 0)
        }
    }

    /** Discard only derived native preview buffers, after any active render. */
    suspend fun trimPreparedPreview() = withContext(Dispatchers.IO) {
        gate.withLock {
            if (nativePreviewPrepared) {
                Native.developToml(-1, ByteArray(0), null, ByteArray(0), -4, 0, 0)
                nativePreviewPrepared = false
            }
        }
    }

    suspend fun inspect(p: Photo, recipe: Recipe? = null,check:()->Unit={}): ShootingInfo? = withContext(Dispatchers.IO) {
        ensureActive();check()
        runCatching {
            val uri = source(p)
            ensureActive();check()
            val recipeBytes = recipe?.toToml()?.toByteArray(Charsets.UTF_8)
            resolver.openFileDescriptor(uri, "r")?.use { pfd ->
                Native.inspect(pfd.fd, if (p.tiff) 1 else 0, recipeBytes)
                    ?.toString(Charsets.UTF_8)
                    ?.let(ShootingInfo::parseJson)
            }.also{ensureActive();check()}
        }.getOrElse{if(it is CancellationException)throw it;null}
    }

    fun parseXmpXml(bytes: ByteArray): List<String>? {
        val raw = runCatching { Native.parseXmp(bytes) }.getOrNull() ?: return null
        val parts = raw.toString(Charsets.UTF_8).split('\u001f')
        return parts.takeIf { it.size == xmpFieldLabels.size && it.any { v -> v.isNotEmpty() } }
    }

    suspend fun validateIcc(space: OutputColorSpace, customUri: Uri? = null): IccValidation = withContext(Dispatchers.IO) {
        val bytes = if (space == OutputColorSpace.CustomIcc) {
            if (customUri == null) return@withContext IccValidation(false, error = "请选择 ICC 文件")
            readBoundedIcc(customUri) ?: return@withContext IccValidation(false, error = "ICC 文件无法读取或超过 4 MiB")
        } else null
        val raw = runCatching { Native.validateIcc(space.wire, bytes)?.toString(Charsets.UTF_8) }.getOrNull()
        IccValidation.parseJson(raw)
    }

    private fun readBoundedIcc(uri: Uri): ByteArray? = runCatching {
        resolver.openInputStream(uri)?.use { input ->
            val max = 4 * 1024 * 1024
            val out = java.io.ByteArrayOutputStream()
            val buf = ByteArray(16384)
            var total = 0
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                total += n
                if (total > max) return@runCatching null
                out.write(buf, 0, n)
            }
            out.toByteArray().takeIf { it.size >= 132 }
        }
    }.getOrNull()

    suspend fun preview(
        p: Photo,
        edit: Recipe,
        point: Int? = null,
        mode: DevelopMode = DevelopMode.Independent,
        maxEdge: Int = 1280,
        colorSpaceWire: Int = 0
    ): Bitmap = previewFrame(p, edit, point, mode, maxEdge, colorSpaceWire).bitmap

    internal suspend fun previewFrame(
        p: Photo,
        edit: Recipe,
        point: Int? = null,
        mode: DevelopMode = DevelopMode.Independent,
        maxEdge: Int = 1280,
        colorSpaceWire: Int = 0,
        lruSlots: Int = if (lowRam) 1 else 2,
        request:VisualRenderRequest?=null
    ): DevelopedFrame {
        val unpublished=UnpublishedResource<Bitmap>{if(!it.isRecycled)it.recycle()}
        try {
            val result=withContext(Dispatchers.IO) {
                // Supersede any older queued native render immediately.
                ensureActive();request?.ensureCurrent()
                val token = request?.begin() ?: cancelActiveRender()
                gate.withLock {
                    ensureActive();request?.ensureCurrent()
                    val (file, hash) = stage(p)
                    request?.ensureCurrent()
                    val recipeBytes = edit.toToml().toByteArray(Charsets.UTF_8)
                    val clampedEdge = maxEdge.coerceIn(512, 1280)
                    val targetSpace = if (colorSpaceWire == 1) {
                        ColorSpace.get(ColorSpace.Named.DISPLAY_P3)
                    } else {
                        ColorSpace.get(ColorSpace.Named.SRGB)
                    }
                    val layout = PreviewLayout.of(hash, mode, edit, clampedEdge, colorSpaceWire)
                    val prior = lastLayout?.takeIf { point == null && it.first == layout }?.second
                    val initW = prior?.first ?: clampedEdge
                    val initH = prior?.second ?: clampedEdge
                    var buffer = Bitmap.createBitmap(initW, initH, Bitmap.Config.ARGB_8888, false, targetSpace)
                    try {
                        val hashBytes = sourceDigest(hash)
                        val report = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).use { pfd ->
                            nativePreviewPrepared = nativePreviewPrepared || point == null
                            suspend fun renderOnce(): PreviewReport {
                                val packed=scopedNativeRun(token,{Native.cancelDevelopIf(it)}){Native.developTomlMasks(
                                    pfd.fd,
                                    hashBytes,
                                    buffer,
                                    recipeBytes,
                                    if (point == null) -1 else -2,
                                    point ?: lruSlots.coerceIn(1, 2),
                                    mode.wire,
                                    clampedEdge,
                                    colorSpaceWire,
                                    token,
                                    db.maskDirectory(hash).absolutePath.toByteArray(Charsets.UTF_8)
                                )}
                                if (packed == PreviewReport.CANCELLED) throw CancellationException("preview superseded")
                                return PreviewReport.fromPacked(packed)
                                    ?: error("无法显影此照片，请检查格式或原片完整性")
                            }
                            var result = renderOnce()
                            if (result.needsResize) {
                                ensureActive();request?.ensureCurrent()
                                buffer.recycle()
                                buffer = Bitmap.createBitmap(result.width, result.height, Bitmap.Config.ARGB_8888, false, targetSpace)
                                result = renderOnce()
                                check(!result.needsResize) { "显影尺寸发生变化" }
                            }
                            result
                        }
                        ensureActive();request?.ensureCurrent()
                        val frame = Bitmap.createBitmap(buffer, 0, 0, report.width, report.height)
                            .also { if (it !== buffer) buffer.recycle() }
                        unpublished.hold(frame)
                        if (point == null) lastLayout = layout to (report.width to report.height)
                        DevelopedFrame(frame, DevelopStatus.fromWire(report.status), hash)
                    } catch (t: Throwable) {
                        if (!buffer.isRecycled) buffer.recycle()
                        throw t
                    }
                }
            }
            request?.ensureCurrent();unpublished.published()
            return result
        }finally{unpublished.close()}
    }

    /** Read-only native coverage. Independent overlay cancellation never interrupts the main viewer. */
    internal suspend fun maskLayerOverlay(p:Photo,key:MaskLayerOverlayKey,token:Long,lruSlots:Int):Bitmap {
        var produced:Bitmap?=null
        try {
            return withContext(Dispatchers.IO) {
                val context=currentCoroutineContext()
                val plane=gate.withLock {
                    context.ensureActive()
                    val (file,hash)=stage(p)
                    check(p.key==key.photoKey && hash==key.sourceSha) { "蒙版来源已变化" }
                    val payload=ParcelFileDescriptor.open(file,ParcelFileDescriptor.MODE_READ_ONLY).use {
                        Native.maskLayerAlpha(it.fd,sourceDigest(hash),key.coverage.toToml().toByteArray(Charsets.UTF_8),
                            key.mode.wire,token,lruSlots.coerceIn(1,2),key.edge,key.layer,
                            db.maskDirectory(hash).absolutePath.toByteArray(Charsets.UTF_8))
                    }
                    context.ensureActive()
                    checkNotNull(MaskLayerPlane.parse(payload)) { "蒙版预览暂不可用" }
                }
                check(plane.width==key.width && plane.height==key.height) { "蒙版与画面尺寸不一致" }
                val pixels=plane.pixels { context.ensureActive() }
                context.ensureActive()
                Bitmap.createBitmap(pixels,plane.width,plane.height,Bitmap.Config.ARGB_8888).also { produced=it }
            }
        } catch(t:Throwable) { produced?.recycle();throw t }
    }

    internal suspend fun maskColorFrame(p:Photo,edit:Recipe,mode:DevelopMode,request:VisualRenderRequest?=null):MaskColorFrame = withContext(Dispatchers.IO) {
        ensureActive();request?.ensureCurrent()
        val token=request?.begin() ?: cancelActiveRender()
        gate.withLock {
            ensureActive();request?.ensureCurrent()
            val (file,hash)=stage(p)
            request?.ensureCurrent()
            val bytes=ParcelFileDescriptor.open(file,ParcelFileDescriptor.MODE_READ_ONLY).use {
                scopedNativeRun(token,{Native.cancelDevelopIf(it)}){Native.maskBaseRgb16(it.fd,sourceDigest(hash),edit.toToml().toByteArray(Charsets.UTF_8),mode.wire,token,if(lowRam) 1 else 2,
                    db.maskDirectory(hash).absolutePath.toByteArray(Charsets.UTF_8))}
            }
            ensureActive();request?.ensureCurrent()
            checkNotNull(bytes?.let { MaskColorFrame.parse(it) }) { "颜色范围取样暂不可用" }
        }
    }

    internal suspend fun smartMaskSource(p:Photo,verifyOriginal:Boolean=false,request:VisualRenderRequest?=null):SmartMaskSource{
        // Keep ownership through the IO->main handoff, including cancellation
        // after this worker finishes but before the caller receives the frame.
        var produced: SmartMaskSource? = null
        try {
            return withContext(Dispatchers.IO) {
                ensureActive();request?.ensureCurrent()
                if(verifyOriginal) gate.withLock {
                    ensureActive();request?.ensureCurrent()
                    stage(p,verify=true,syncVerified=false)
                }
                val frame=previewFrame(p,Recipe(),mode=DevelopMode.CameraMatched,maxEdge=768,request=request)
                val bitmap=frame.bitmap
                try {
                    val dims=gate.withLock {
                        request?.ensureCurrent()
                        val (file,hash)=stage(p)
                        request?.ensureCurrent()
                        check(hash==frame.sourceHash) { "Mask source changed" }
                        ParcelFileDescriptor.open(file,ParcelFileDescriptor.MODE_READ_ONLY).use { Native.smartMaskDimensions(it.fd,sourceDigest(hash)) }
                    }
                    val w=(dims ushr 32).toInt();val h=dims.toInt()
                    check(w>0 && h>0)
                    fun error(a:Int,b:Int)=kotlin.math.abs(a.toLong()*bitmap.height-b.toLong()*bitmap.width)
                    val swap=error(h,w)<error(w,h)
                    val fw=if(swap)h else w;val fh=if(swap)w else h
                    check(error(fw,fh)<=2L*maxOf(fw,fh)) { "Mask frame geometry differs from original" }
                    ensureActive();request?.ensureCurrent()
                    SmartMaskSource(bitmap,frame.sourceHash,fw,fh).also { produced=it }
                }catch(t:Throwable){ bitmap.recycle();throw t }
            }
        } catch(t:Throwable) { produced?.close();throw t }
    }

    internal suspend fun saveSmartMask(p:Photo,source:SmartMaskSource,candidate:MobileMaskCandidate,label:String=candidate.name):String=withContext(Dispatchers.IO){
        gate.withLock {
            val (_,hash)=stage(p,verify=true)
            check(hash==source.sourceSha256) { "Mask source changed" }
            val bytes=MaskEnvelope.encode(hash,source.sourceWidth,source.sourceHeight,candidate.width,candidate.height,label,candidate.alpha)
            val id=MaskEnvelope.hash(bytes)
            db.installMaskAsset(p,hash,id,bytes)
            id
        }
    }

    internal fun reserveAutoTone():Long=Native.cancelAutoTone()
    fun cancelAutoTone(){reserveAutoTone()}

    internal suspend fun recommendAutoTone(p:Photo,edit:Recipe,mode:DevelopMode,maxEdge:Int,cacheSlots:Int,request:VisualRenderRequest?=null):Recipe?=
        withContext(Dispatchers.IO) {
            check(AutoToneMerge.allowed(edit))
            ensureActive();request?.ensureCurrent()
            val token=request?.begin() ?: reserveAutoTone()
            gate.withLock {
                ensureActive();request?.ensureCurrent()
                val (file,hash)=stage(p,verify=true)
                request?.ensureCurrent()
                val bytes=edit.toToml().toByteArray(Charsets.UTF_8)
                val normalized=Native.normalizeRecipe(bytes)?:return@withLock null
                val before=Recipe.parseDocument(normalized.toString(Charsets.UTF_8)).recipe
                val proposed=ParcelFileDescriptor.open(file,ParcelFileDescriptor.MODE_READ_ONLY).use {
                    Native.recommendAutoTone(it.fd,sourceDigest(hash),bytes,mode.wire,token,cacheSlots,maxEdge)
                }?:return@withLock null
                ensureActive();request?.ensureCurrent()
                val after=Recipe.parseDocument(proposed.toString(Charsets.UTF_8)).recipe
                AutoToneMerge.merge(edit,before,after)
            }
        }
    suspend fun analyzeTone(
        p: Photo,
        edit: Recipe,
        mode: DevelopMode = DevelopMode.Independent
    ): ToneAnalysisResult? = withContext(Dispatchers.IO) {
        gate.withLock {
            ensureActive()
            val (file, hash) = stage(p)
            val recipeBytes = edit.toToml().toByteArray(Charsets.UTF_8)
            val raw = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).use {
                Native.analyzeToneMasks(it.fd, sourceDigest(hash), recipeBytes, mode.wire,db.maskDirectory(hash).absolutePath.toByteArray(Charsets.UTF_8))
            }?.toString(Charsets.UTF_8)
            ToneAnalysisResult.parseJson(raw)
        }
    }

    suspend fun estimateCameraFit(p: Photo): CameraFitResult = withContext(Dispatchers.IO) {
        check(p.raw) { "机内观感估算仅适用于 RAW 照片" }
        gate.withLock {
            ensureActive()
            val (file, _) = stage(p)
            val raw = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).use {
                Native.estimateCameraFit(it.fd)
            }?.toString(Charsets.UTF_8) ?: error("无法估算机内观感")
            val obj = JSONObject(raw)
            if (!obj.optBoolean("ok", false)) {
                error(obj.optString("error", "无法估算机内观感"))
            }
            val parsedFit = Recipe.parseDocument("version = 2\n[edits]\n" + obj.getString("section")).recipe.cameraFit
            val fit = parsedFit ?: CameraFitState(
                tomlSection = obj.getString("section"),
                tone = obj.optBoolean("tone", true),
                geometry = obj.optBoolean("geometry", false),
                cornerEv = obj.optDouble("corner_ev", 0.0).toFloat(),
                hasRadial = obj.optBoolean("has_radial", false),
                colorRefinement = if (obj.has("color_refinement")) obj.optBoolean("color_refinement") else null,
                vividFromPortrait = if (obj.has("vivid_from_portrait")) obj.optBoolean("vivid_from_portrait") else null,
                chroma = if (obj.has("chroma")) obj.optBoolean("chroma") else null
            )
            CameraFitResult(fit, obj.optInt("matched", 0))
        }
    }

    suspend fun estimateAwb(p: Photo, mode: DevelopMode = DevelopMode.Independent,checkCurrent:()->Unit={}): AwbResult? = withContext(Dispatchers.IO) {
        gate.withLock {
            ensureActive();checkCurrent()
            val (file, hash) = stage(p,verify=true)
            ensureActive();checkCurrent()
            val raw = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).use {
                Native.estimateAwb(it.fd, sourceDigest(hash), mode.wire)
            }?.toString(Charsets.UTF_8) ?: return@withLock null
            ensureActive();checkCurrent()
            val obj = runCatching { JSONObject(raw) }.getOrNull() ?: return@withLock null
            AwbResult(
                kelvin = obj.optInt("kelvin", 0),
                warmth = obj.optDouble("warmth", Double.NaN).toFloat(),
                tint = obj.optDouble("tint", Double.NaN).toFloat()
            )
        }
    }

    fun grayBalance(r: Int, g: Int, b: Int, warmth: Float, tint: Float): Pair<Float, Float>? {
        val raw = Native.grayBalance(r, g, b, warmth, tint)?.toString(Charsets.UTF_8) ?: return null
        val obj = runCatching { JSONObject(raw) }.getOrNull() ?: return null
        return obj.optDouble("warmth", warmth.toDouble()).toFloat() to
            obj.optDouble("tint", tint.toDouble()).toFloat()
    }

    suspend fun execute(task: Work) = gate.withLock {
        val p = task.photo
        if (task.kind == "copy") {
            val (file, hash) = stage(p, verify = true)
            val target = original(p, hash)
            if (file != target) {
                check(file.inputStream().use { digest(it) } == hash) { "副本校验失败" }
                check(file.renameTo(target)) { "无法保存离线原片" }
                staged.detach(file)
            }
            return@withLock
        }
        val opts = task.options
        val outFile = File(temp, "export-${task.id}${opts.extension}")
        try {
            val customIccBytes = if (opts.colorSpace == OutputColorSpace.CustomIcc.wire) {
                check(opts.iccUri.isNotBlank()) { "缺少自选 ICC 配置文件" }
                val bytes = readBoundedIcc(Uri.parse(opts.iccUri))
                    ?: error("无法读取自选 ICC 配置文件（可能已移动或超过 4 MiB）")
                if (opts.iccSha256.length == 64) {
                    val actual = MessageDigest.getInstance("SHA-256").digest(bytes)
                        .joinToString("") { "%02x".format(it) }
                    check(actual == opts.iccSha256) { "自选 ICC 文件已变更，请重新选择后再导出" }
                }
                bytes
            } else null

            val (srcFile, sourceHash) = stage(p, verify = true)
            val recipeBytes = task.edit.toToml().toByteArray(Charsets.UTF_8)
            val xmpBytes = if (opts.embedXmp) {
                val vals = db.xmp(p)
                if (vals.any { it.isNotEmpty() }) vals.joinToString("\u001f").toByteArray(Charsets.UTF_8) else null
            } else null
            val result = ParcelFileDescriptor.open(srcFile, ParcelFileDescriptor.MODE_READ_ONLY).use { src ->
                ParcelFileDescriptor.open(
                    outFile,
                    ParcelFileDescriptor.MODE_CREATE or ParcelFileDescriptor.MODE_TRUNCATE or ParcelFileDescriptor.MODE_WRITE_ONLY
                ).use { dst ->
                    Native.exportTomlMasks(
                        src.fd,
                        dst.fd,
                        recipeBytes,
                        xmpBytes,
                        opts.format,
                        opts.quality,
                        opts.limitEdge,
                        if (opts.shortEdge) 1 else 0,
                        if (opts.keepExif) 1 else 0,
                        opts.developMode.wire,
                        opts.colorSpace,
                        if (opts.embedIcc) 1 else 0,
                        customIccBytes,
                        db.maskDirectory(sourceHash).absolutePath.toByteArray(Charsets.UTF_8),
                        sourceDigest(sourceHash)
                    )
                }
            }
            check(result != -2) { "输出 ICC 配置文件无效（仅支持矩阵/曲线型 RGB ICC）" }
            check(result == 1) { "无法生成${if (opts.isTiff) " TIFF" else " JPEG"}，请检查照片格式" }
            check(outFile.length() > 16) { "编码输出为空" }
            if (!opts.isTiff) {
                val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeFile(outFile.path, bounds)
                check(bounds.outWidth > 0 && bounds.outHeight > 0) { "编码校验失败" }
            }
            publish(task, outFile)
        } finally {
            outFile.delete()
        }
    }

    internal fun outputName(task: Work): String {
        val opts = task.options
        val stem = task.photo.name.substringBeforeLast('.').take(64)
        val cleanPre = opts.prefix.filter { it >= ' ' && it !in "/\\:*?\"<>|" }.take(24)
        val cleanSuf = opts.suffix.filter { it >= ' ' && it !in "/\\:*?\"<>|" }.take(24)
        val base = when (opts.naming) {
            0 -> "${cleanPre}${stem}${cleanSuf}_export"
            2 -> "${cleanPre}${stem}${cleanSuf}"
            else -> "${cleanPre}${stem}${cleanSuf}_NK_${task.id.take(10)}"
        }
        return base + opts.extension
    }

    private fun publish(task: Work, file: File) {
        val opts = task.options
        val name = outputName(task)
        val hash = file.inputStream().use { digest(it) }
        val existing = db.output(task.id)
        if (task.kind.startsWith("folder:")) {
            // Never truncate or replace a user document, even during recovery.
            val tree = Uri.parse(task.kind.removePrefix("folder:"))
            val parent = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
            val uri = existing ?: checkNotNull(DocumentsContract.createDocument(resolver, parent, opts.mimeType, name))
            if (existing == null) {
                db.output(task.id, uri)
                try {
                    checkNotNull(resolver.openOutputStream(uri, "w")).use { out -> file.inputStream().use { it.copyTo(out) } }
                } catch (e: Exception) {
                    if (runCatching { DocumentsContract.deleteDocument(resolver, uri) }.getOrDefault(false)) {
                        db.clearOutput(task.id)
                    }
                    throw e
                }
            }
            val verified = runCatching { resolver.openInputStream(uri)?.use { digest(it) } == hash }.getOrDefault(false)
            check(verified) { "外接目标待核验，请检查文件，重试仅重新校验" }
            return
        }
        if (existing != null) {
            val ok = runCatching { resolver.openInputStream(existing)?.use { digest(it) } == hash }.getOrDefault(false)
            if (ok) {
                check(resolver.update(existing, ContentValues().apply { put("is_pending", 0) }, null, null) == 1)
                return
            }
            resolver.query(existing, arrayOf("is_pending"), null, null, null)?.use {
                if (it.moveToFirst()) {
                    check(it.getInt(0) == 1) { "已发布的文件发生变化，未覆盖" }
                    resolver.delete(existing, null, null)
                }
            }
        }
        val uri = checkNotNull(
            resolver.insert(
                MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
                ContentValues().apply {
                    put("_display_name", name)
                    put("mime_type", opts.mimeType)
                    put("relative_path", "Pictures/NefKon")
                    put("is_pending", 1)
                }
            )
        )
        try {
            db.output(task.id, uri)
            checkNotNull(resolver.openOutputStream(uri, "w")).use { out -> file.inputStream().use { it.copyTo(out) } }
            check(resolver.openInputStream(uri)?.use { digest(it) } == hash) { "导出校验失败" }
            check(resolver.update(uri, ContentValues().apply { put("is_pending", 0) }, null, null) == 1)
        } catch (e: Exception) {
            resolver.delete(uri, null, null)
            throw e
        }
    }
}
