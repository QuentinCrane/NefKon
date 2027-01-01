package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import ai.onnxruntime.OnnxTensor
import ai.onnxruntime.OrtEnvironment
import ai.onnxruntime.OrtSession
import ai.onnxruntime.TensorInfo
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import kotlinx.coroutines.suspendCancellableCoroutine
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.FloatBuffer
import java.security.MessageDigest
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlin.math.exp
import kotlin.math.floor
import kotlin.math.round

internal data class MobileMaskCandidate(
    val categoryId: Int, val name: String, val isThing: Boolean,
    val instanceIndex: Int?, val confidence: Float, val queries: List<Int>,
    val alpha: ByteArray, val width: Int, val height: Int
)

internal object SmartMaskInference {
    const val MODEL_SHA256 = "f41a80cd659d1ae2e4981f2423955d983d28657d747e965ddc980b7768042de1"
    const val MODEL_BYTES = 172282717L
    private val started = java.util.concurrent.atomic.AtomicBoolean(false)
    private val executor = ScheduledThreadPoolExecutor(1) { r -> Thread(r, "nefkon-mask").apply { isDaemon = true } }.apply { removeOnCancelPolicy = true }
    private var idleExpiry: java.util.concurrent.ScheduledFuture<*>? = null
    private data class Identity(val path: String, val length: Long, val modified: Long, val fileKey: Any?)
    private data class Loaded(val identity: Identity, val session: OrtSession, val options: OrtSession.SessionOptions)
    private var loaded: Loaded? = null // confined to executor
    private val epoch = AtomicLong()
    private val preparationGate=MaskPreparationGate(epoch::get)
    private val cleanupQueue=MaskCleanupQueue()
    private val requestSerial = AtomicLong()
    private val runLock = Any()
    private var activeRun: Pair<Long, OrtSession.RunOptions>? = null // protected by runLock
    private val results = SmartMaskResultCache() // confined to executor
    private var resultEpoch = -1L
    private const val INPUT_POLICY = "mobile-cpu-rgb768-512-bilinear-normalize-v1;score.5-alpha.5-overlap.8;mask64x64"
    private data class PreparedInput(val width:Int,val height:Int,val rgb:IntArray,val rgbSha:String)
    private data class SourceIdentity(val sha:String,val width:Int,val height:Int)
    private data class VerifiedModel(val identity: Identity, val sha: String)
    private val env by lazy { OrtEnvironment.getEnvironment() }

    private fun identity(file: File): Identity {
        val canonical = file.canonicalFile
        val attr = java.nio.file.Files.readAttributes(canonical.toPath(),java.nio.file.attribute.BasicFileAttributes::class.java)
        require(attr.isRegularFile) { "Invalid model file" }
        return Identity(canonical.path,attr.size(),attr.lastModifiedTime().toMillis(),attr.fileKey())
    }
    private fun drop() {
        idleExpiry?.cancel(false); idleExpiry = null
        val old = loaded ?: return
        loaded = null
        try { old.session.close() } finally { old.options.close() }
    }
    private fun verifiedModel(file: File, check: () -> Unit): VerifiedModel {
        val id = identity(file)
        require(id.length == MODEL_BYTES) { "Invalid model size" }
        val sha = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { stream ->
            val buffer = ByteArray(1024 * 1024)
            while (true) {
                check()
                val count = stream.read(buffer)
                if (count < 0) break
                sha.update(buffer, 0, count)
            }
        }
        val digest = sha.digest().joinToString("") { "%02x".format(it.toInt() and 255) }
        require(digest == MODEL_SHA256 && identity(file) == id) { "Invalid model fingerprint" }
        return VerifiedModel(id,digest)
    }
    private fun session(file: File, model: VerifiedModel, check: () -> Unit): OrtSession {
        val id = model.identity
        loaded?.takeIf { it.identity == id }?.let { return it.session }
        drop()
        val options = OrtSession.SessionOptions()
        try {
            options.setIntraOpNumThreads(Runtime.getRuntime().availableProcessors().coerceIn(1, 4))
            options.setInterOpNumThreads(1)
            options.setMemoryPatternOptimization(false)
            options.setCPUArenaAllocator(false)
            options.setOptimizationLevel(OrtSession.SessionOptions.OptLevel.ALL_OPT)
            options.addConfigEntry("session.intra_op.allow_spinning", "0")
            options.addConfigEntry("session.inter_op.allow_spinning", "0")
            val session = env.createSession(id.path, options)
            try {
                check()
                require(session.inputNames == setOf("pixel_values", "pixel_mask") &&
                    session.outputNames.containsAll(setOf("logits", "pred_masks")) && identity(file) == id)
                loaded = Loaded(id, session, options)
                return session
            } catch (t: Throwable) { session.close(); throw t }
        } catch (t: Throwable) { options.close(); throw t }
    }

    suspend fun release() {
        // A trim/model change/background invalidates queued or executing work
        // immediately, even before the serialized executor drains.
        epoch.incrementAndGet()
        synchronized(runLock) { runCatching { activeRun?.second?.setTerminate(true) } }
        if (!started.get()) return
        suspendCancellableCoroutine<Unit> { continuation ->
            executor.execute {
                try { results.clear(); drop(); if (continuation.isActive) continuation.resume(Unit) }
                catch (e: Exception) { if (continuation.isActive) continuation.resumeWithException(e) }
            }
        }
    }

    private suspend fun prepare(source: Bitmap): PreparedInput = withContext(Dispatchers.Default) {
        val context = currentCoroutineContext()
        val (w,h) = MaskPostprocess.dimensions(source.width,source.height)
        val scaled = Bitmap.createScaledBitmap(source,w,h,true)
        try {
            val rgb = IntArray(w*h)
            scaled.getPixels(rgb,0,w,0,0,w,h)
            PreparedInput(w,h,rgb,smartMaskRgbDigest(rgb) { context.ensureActive() })
        } finally { if (scaled !== source) scaled.recycle() }
    }

    // Existing cold/warm benchmark deliberately bypasses the result cache.
    suspend fun recognize(model:File,source:Bitmap):List<MobileMaskCandidate> {
        val generation=epoch.get()
        return preparationGate.run(generation){
            val input=prepare(source)
            preparationGate.check(generation)
            recognizePrepared(model,input,null,generation).candidates
        }
    }
    suspend fun recognize(model:File,source:SmartMaskSource):MobileMaskRecognition {
        val generation=epoch.get()
        return preparationGate.run(generation){
            // The native worker receives only our owned scaled array. A closed
            // source may refuse a lease before any preprocessing allocation.
            val lease=source.acquire()?:throw java.util.concurrent.CancellationException()
            val input=lease.use{prepare(it.value)}
            preparationGate.check(generation)
            recognizePrepared(model,input,SourceIdentity(source.sourceSha256,source.sourceWidth,source.sourceHeight),generation)
        }
    }
    private suspend fun recognizePrepared(model: File,input: PreparedInput,source: SourceIdentity?,generation:Long): MobileMaskRecognition =
        suspendCancellableCoroutine { continuation ->
            started.set(true)
            val request = requestSerial.incrementAndGet()
            val valid = AtomicBoolean(true)
            val submission=MaskWorkSubmission()
            fun check() { if (!continuation.isActive || !valid.get() || epoch.get()!=generation) throw java.util.concurrent.CancellationException() }
            continuation.invokeOnCancellation {
                valid.set(false)
                submission.cancel()
                synchronized(runLock) { if(activeRun?.first==request) runCatching { activeRun?.second?.setTerminate(true) } }
                cleanupQueue.schedule(executor){results.removeInvalid()}
            }
            submission.submit(executor) {
                idleExpiry?.cancel(false); idleExpiry = null
                try {
                    check()
                    if (resultEpoch != generation) { results.clear(); drop(); resultEpoch = generation }
                    // Full pinned-weight digest is deliberately rechecked before
                    // serving cached results; no size/mtime-only cache identity.
                    val verified = verifiedModel(model,::check)
                    val w=input.width;val h=input.height
                    val key=source?.let { SmartMaskCacheKey(it.sha,input.rgbSha,verified.sha,it.width,it.height,w,h,INPUT_POLICY) }
                    key?.let { cachedKey -> results.get(cachedKey)?.let { cached ->
                        check()
                        require(identity(model)==verified.identity) { "Model changed during recognition" }
                        continuation.resume(MobileMaskRecognition(cached,true))
                        return@submit
                    } }
                    val session = session(model,verified,::check)
                    val tensorInput=ByteBuffer.allocateDirect(3*w*h*4).order(ByteOrder.nativeOrder()).asFloatBuffer()
                    MaskInputNormalization.fill(input.rgb,tensorInput,::check)
                    val fit=ByteBuffer.allocateDirect(64*64*8).order(ByteOrder.nativeOrder()).asLongBuffer()
                    repeat(64*64){fit.put(1L)};fit.rewind()
                    check()
                    val result = OnnxTensor.createTensor(env,tensorInput,longArrayOf(1,3,h.toLong(),w.toLong())).use { pixels ->
                        OnnxTensor.createTensor(env,fit,longArrayOf(1,64,64)).use { mask ->
                            OrtSession.RunOptions().use { run ->
                                synchronized(runLock) { check(); activeRun=request to run }
                                try {
                                    session.run(mapOf("pixel_values" to pixels,"pixel_mask" to mask),setOf("logits","pred_masks"),run).use { outputs ->
                                        check()
                                        val logits=outputs.get("logits").get() as OnnxTensor
                                        val masks=outputs.get("pred_masks").get() as OnnxTensor
                                        require((logits.info as TensorInfo).shape.contentEquals(longArrayOf(1,100,251)))
                                        require((masks.info as TensorInfo).shape.contentEquals(longArrayOf(1,100,((h+3)/4).toLong(),((w+3)/4).toLong())))
                                        MaskPostprocess.select(logits.floatBuffer,masks.floatBuffer,w,h,::check)
                                    }
                                } finally { synchronized(runLock) { activeRun=null } }
                            }
                        }
                    }
                    check()
                    require(loaded?.identity==identity(model)) { "Model changed during inference" }
                    if(key!=null) results.put(key,result,valid)
                    check()
                    continuation.resume(MobileMaskRecognition(result,false))
                } catch (e: Exception) {
                    valid.set(false);results.removeInvalid()
                    if (continuation.isActive) continuation.resumeWithException(e)
                } catch (oom: OutOfMemoryError) {
                    valid.set(false);results.clear();runCatching { drop() }
                    if(continuation.isActive) continuation.resumeWithException(IllegalStateException("Insufficient memory for AI recognition",oom))
                } finally {
                    if (loaded != null) idleExpiry=executor.schedule({drop()},18,TimeUnit.SECONDS)
                }
            }
        }

}

/** Same panoptic competition, confidence cutoffs, sparse COCO labels and ordering as desktop. */
internal object MaskPostprocess {
    private val names = "1:person|2:bicycle|3:car|4:motorcycle|5:airplane|6:bus|7:train|8:truck|9:boat|10:traffic light|11:fire hydrant|13:stop sign|14:parking meter|15:bench|16:bird|17:cat|18:dog|19:horse|20:sheep|21:cow|22:elephant|23:bear|24:zebra|25:giraffe|27:backpack|28:umbrella|31:handbag|32:tie|33:suitcase|34:frisbee|35:skis|36:snowboard|37:sports ball|38:kite|39:baseball bat|40:baseball glove|41:skateboard|42:surfboard|43:tennis racket|44:bottle|46:wine glass|47:cup|48:fork|49:knife|50:spoon|51:bowl|52:banana|53:apple|54:sandwich|55:orange|56:broccoli|57:carrot|58:hot dog|59:pizza|60:donut|61:cake|62:chair|63:couch|64:potted plant|65:bed|67:dining table|70:toilet|72:tv|73:laptop|74:mouse|75:remote|76:keyboard|77:cell phone|78:microwave|79:oven|80:toaster|81:sink|82:refrigerator|84:book|85:clock|86:vase|87:scissors|88:teddy bear|89:hair drier|90:toothbrush|92:banner|93:blanket|95:bridge|100:cardboard|107:counter|109:curtain|112:door-stuff|118:floor-wood|119:flower|122:fruit|125:gravel|128:house|130:light|133:mirror-stuff|138:net|141:pillow|144:platform|145:playingfield|147:railroad|148:river|149:road|151:roof|154:sand|155:sea|156:shelf|159:snow|161:stairs|166:tent|168:towel|171:wall-brick|175:wall-stone|176:wall-tile|177:wall-wood|178:water-other|180:window-blind|181:window-other|184:tree-merged|185:fence-merged|186:ceiling-merged|187:sky-other-merged|188:cabinet-merged|189:table-merged|190:floor-other-merged|191:pavement-merged|192:mountain-merged|193:grass-merged|194:dirt-merged|195:paper-merged|196:food-other-merged|197:building-other-merged|198:rock-merged|199:wall-other-merged|200:rug-merged".split('|').associate { it.substringBefore(':').toInt() to it.substringAfter(':') }
    fun dimensions(w:Int,h:Int): Pair<Int,Int> {
        require(w>0 && h>0 && w<=16384 && h<=16384 && w.toLong()*h<=100_000_000)
        val factor = minOf(512.0/minOf(w,h),768.0/maxOf(w,h))
        return maxOf(1,round(w*factor).toInt()) to maxOf(1,round(h*factor).toInt())
    }
    private fun probability(x:Float):Float = (1.0/(1.0+exp(-x.coerceIn(-88f,88f).toDouble()))).toFloat()
    private fun softAlpha(p:Float):Byte=if(p>.5f)round(((p-.5f)*2f).coerceIn(0f,1f)*255f).toInt().toByte() else 0
    private fun horizontal(probabilities:FloatArray,offset:Int,x0:IntArray,x1:IntArray,ax:FloatArray,invAx:FloatArray,dst:FloatArray){
        for(x in dst.indices)dst[x]=probabilities[offset+x0[x]]*invAx[x]+probabilities[offset+x1[x]]*ax[x]
    }
    /** Shared row cache; the callback is inlined so no per-pixel dispatch or
     * allocation is needed by either exact single-query or competition path. */
    private inline fun visitRows(probabilities:FloatArray,x0:IntArray,x1:IntArray,ax:FloatArray,invAx:FloatArray,
                                 y0:IntArray,y1:IntArray,ay:FloatArray,horizontalA:FloatArray,horizontalB:FloatArray,
                                 check:()->Unit,visit:(Int,FloatArray,FloatArray,Float,Float)->Unit){
        var low=horizontalA;var high=horizontalB
        var cachedLow=-1;var cachedHigh=-1
        for(y in ay.indices){
            if(y%32==0)check()
            val lo=y0[y];val hi=y1[y]
            if(cachedLow!=lo){
                if(cachedHigh==lo){
                    val former=low;low=high;high=former
                    val formerOffset=cachedLow;cachedLow=cachedHigh;cachedHigh=formerOffset
                }else{horizontal(probabilities,lo,x0,x1,ax,invAx,low);cachedLow=lo}
            }
            if(hi!=cachedLow && hi!=cachedHigh){horizontal(probabilities,hi,x0,x1,ax,invAx,high);cachedHigh=hi}
            val upper=if(hi==cachedLow)low else high
            val fy=ay[y];visit(y,low,upper,fy,1-fy)
        }
    }
    internal fun select(logitInput:FloatBuffer,maskInput:FloatBuffer,w:Int,h:Int,check:()->Unit={}):List<MobileMaskCandidate> {
        // Absolute indexing is relative to the supplied remaining window, not its backing storage.
        val logits=if(logitInput.position()==0)logitInput else logitInput.slice()
        val masks=if(maskInput.position()==0)maskInput else maskInput.slice()
        require(w in 1..768 && h in 1..768)
        val mw=(w+3)/4; val mh=(h+3)/4
        require(logits.remaining()==100*251 && masks.remaining()==100*mw*mh)
        for(i in 0 until masks.remaining()) { if(i%65536==0)check();require(masks.get(i).isFinite()) }
        val labels=IntArray(100); val scores=FloatArray(100)
        for(q in 0 until 100) {
            var best=Float.NEGATIVE_INFINITY
            for(c in 0..250){val v=logits.get(q*251+c);require(v.isFinite());if(v>best){best=v;labels[q]=c}}
            var denominator=0.0
            for(c in 0..250) denominator+=exp((logits.get(q*251+c)-best).toDouble())
            scores[q]=(1.0/denominator).toFloat()
        }
        val candidates=(0 until 100).filter { scores[it]>.5f && labels[it] in names }
        if(candidates.isEmpty())return emptyList()
        val probabilities=FloatArray(mw*mh)
        // Pixel-center bilinear enlargement with edge clamp (Pillow F-mode resize).
        val x0=IntArray(w);val x1=IntArray(w);val ax=FloatArray(w)
        val y0=IntArray(h);val y1=IntArray(h);val ay=FloatArray(h)
        for(x in 0 until w){val f=(x+.5)*mw/w-.5;val i=floor(f).toInt();x0[x]=i.coerceIn(0,mw-1);x1[x]=(i+1).coerceIn(0,mw-1);ax[x]=(f-i).toFloat()}
        for(y in 0 until h){val f=(y+.5)*mh/h-.5;val i=floor(f).toInt();y0[y]=i.coerceIn(0,mh-1)*mw;y1[y]=(i+1).coerceIn(0,mh-1)*mw;ay[y]=(f-i).toFloat()}
        fun prepare(q:Int){for(i in probabilities.indices)probabilities[i]=probability(masks.get(q*probabilities.size+i))}
        // The two model rows used by consecutive output y positions repeat.
        // Retain just their horizontal interpolants (2*w floats), preserving
        // the original Float multiply/add order, including clamped edge rows.
        val horizontalA=FloatArray(w);val horizontalB=FloatArray(w)
        val invAx=FloatArray(w){1-ax[it]}
        // No competing query means every positive weighted sample wins. Keep
        // the exact original support, winning coverage and nonzero tests while
        // writing the sole result plane directly; no full score/winner buffers,
        // no duplicate alpha staging plane and no scatter/sort are necessary.
        if(candidates.size==1){
            val q=candidates.single();check();prepare(q)
            val alpha=ByteArray(w*h)
            var support=0;var won=0;var nonzero=false
            visitRows(probabilities,x0,x1,ax,invAx,y0,y1,ay,horizontalA,horizontalB,check){y,low,upper,fy,invFy->
                for(x in 0 until w){
                    val p=low[x]*invFy+upper[x]*fy;val weighted=p*scores[q]
                    if(weighted>=.5f)support++
                    if(weighted>0f){won++;val a=softAlpha(p);alpha[y*w+x]=a;if(a.toInt()!=0)nonzero=true}
                }
            }
            check()
            if(won==0 || support==0 || won.toDouble()/support<=.8 || !nonzero)return emptyList()
            val c=labels[q];val thing=c<=90
            return listOf(MobileMaskCandidate(c,names.getValue(c),thing,if(thing)q else null,scores[q],listOf(q),alpha,w,h))
        }
        val best=FloatArray(w*h)
        // DETR has exactly 100 queries: signed byte safely represents -1..99.
        val winner=ByteArray(w*h){-1}
        // Each query's sigmoid + bilinear probability is computed once. Keep
        // the winning soft alpha (one byte per pixel) alongside its weighted
        // competition score. This avoids a second full-resolution resample
        // for every candidate, without changing the strict tie-break, coverage
        // threshold, byte rounding or sparse COCO label semantics.
        val support=IntArray(100)
        val winningAlpha=ByteArray(w*h)
        for(q in candidates){
            check();prepare(q)
            var count=0
            visitRows(probabilities,x0,x1,ax,invAx,y0,y1,ay,horizontalA,horizontalB,check){y,low,upper,fy,invFy->
                for(x in 0 until w){
                    val i=y*w+x;val p=low[x]*invFy+upper[x]*fy;val weighted=p*scores[q]
                    if(weighted>=.5f)count++
                    if(weighted>best[i]){
                        best[i]=weighted;winner[i]=q.toByte();winningAlpha[i]=softAlpha(p)
                    }
                }
            }
            support[q]=count
        }
        val won=IntArray(100);val nonzero=BooleanArray(100)
        for(i in winner.indices){
            if(i%65536==0)check()
            val q=winner[i].toInt()
            if(q>=0){won[q]++;if(winningAlpha[i].toInt()!=0)nonzero[q]=true}
        }
        val accepted=candidates.filter{q->won[q]>0&&support[q]>0&&won[q].toDouble()/support[q]>.8&&nonzero[q]}
        // Allocate masks only for accepted queries, then scatter each winning
        // pixel to its own plane once; rejected queries never allocate a plane.
        val planes=arrayOfNulls<ByteArray>(100)
        val scenePlanes=mutableMapOf<Int,ByteArray>()
        for(q in accepted){
            check()
            // Accepted scene queries of the same class have disjoint winning
            // pixels, so they can share one output plane (equivalent to max).
            planes[q]=if(labels[q]<=90)ByteArray(w*h) else scenePlanes.getOrPut(labels[q]){ByteArray(w*h)}
        }
        for(i in winner.indices){
            if(i%65536==0)check()
            val q=winner[i].toInt()
            if(q>=0)planes[q]?.set(i,winningAlpha[i])
        }
        val objects=mutableListOf<MobileMaskCandidate>();val stuff=mutableMapOf<Int,MobileMaskCandidate>()
        for(q in accepted){
            check();val alpha=checkNotNull(planes[q]);planes[q]=null
            val c=labels[q];val thing=c<=90
            val item=MobileMaskCandidate(c,names.getValue(c),thing,if(thing)q else null,scores[q],listOf(q),alpha,w,h)
            if(thing)objects+=item else{
                val old=stuff[c]
                if(old==null)stuff[c]=item else{
                    kotlin.check(old.alpha === alpha)
                    stuff[c]=old.copy(confidence=maxOf(old.confidence,item.confidence),queries=old.queries+q)
                }
            }
        }
        return (objects+stuff.values).sortedWith(compareBy<MobileMaskCandidate>{it.isThing}.thenBy{it.categoryId}.thenBy{it.instanceIndex?:-1})
    }
}