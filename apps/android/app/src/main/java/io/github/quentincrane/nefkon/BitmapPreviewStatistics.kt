package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/** Shared histogram requests for the same immutable published frame. No RAW
 * decode, extra full-frame copy, or strong reference to a photo in the cache. */
internal object BitmapPreviewStatistics {
    private val rgbCache=WeakFrameCache<Bitmap,Array<FloatArray>>()
    private val curveCache=WeakFrameCache<Bitmap,Array<FloatArray>>()
    private val rgbGate=Mutex();private val curveGate=Mutex()
    fun generation(image:Bitmap?):Int=image?.takeUnless{it.isRecycled}?.generationId ?: -1
    private fun valid(image:Bitmap,generation:Int)=generation>=0 && !image.isRecycled && image.generationId==generation
    fun cachedRgb(image:Bitmap,generation:Int):Array<FloatArray>?=if(valid(image,generation))rgbCache.get(image,generation) else null
    fun cachedCurves(image:Bitmap,generation:Int):Array<FloatArray>?=if(valid(image,generation))curveCache.get(image,generation) else null

    suspend fun rgb(image:Bitmap,generation:Int):Array<FloatArray>?=compute(image,generation,rgbCache,rgbGate,PreviewStatisticsMath::rgb)
    suspend fun curves(image:Bitmap,generation:Int):Array<FloatArray>?=compute(image,generation,curveCache,curveGate,PreviewStatisticsMath::curves)
    private suspend fun compute(image:Bitmap,generation:Int,cache:WeakFrameCache<Bitmap,Array<FloatArray>>,
                                gate:Mutex,sample:(Int,Int,(Int,IntArray)->Unit,()->Unit)->Array<FloatArray>):Array<FloatArray>? = try {
        withContext(Dispatchers.Default) {
            val context=currentCoroutineContext()
            gate.withLock {
                context.ensureActive()
                if(!valid(image,generation))return@withLock null
                cache.get(image,generation)?.let{return@withLock it}
                val bins=sample(image.width,image.height,{y,row->image.getPixels(row,0,image.width,0,y,image.width,1)},{context.ensureActive()})
                context.ensureActive()
                if(!valid(image,generation))null else bins.also{cache.put(image,generation,it)}
            }
        }
    } catch(e:CancellationException){throw e}
      catch(_:IllegalStateException){null}
      catch(_:IllegalArgumentException){null}
}
