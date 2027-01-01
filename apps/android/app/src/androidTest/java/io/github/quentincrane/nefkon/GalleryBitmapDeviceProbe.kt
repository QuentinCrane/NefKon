package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import android.graphics.Color
import kotlinx.coroutines.CancellationException
import org.json.JSONObject

/** Run on a connected Android debug device only: real Bitmap identity,
 * exact valid rectangle pixels and ownership before cache publication. */
internal object GalleryBitmapDeviceProbe {
    fun run():JSONObject {
        val width=16
        val height=11
        val input=Bitmap.createBitmap(width,width,Bitmap.Config.ARGB_8888)
        val pixels=IntArray(width*width){Color.rgb(it and 255,(it*3) and 255,(it*7) and 255)}
        input.setPixels(pixels,0,width,0,0,width,width)
        val output=checkNotNull(renderExclusiveBuffer(input,{it.recycle()}) {
            Bitmap.createBitmap(it,0,0,width,height)
        })
        try {
            check(input.isRecycled)
            check(!output.isRecycled && output.width==width && output.height==height)
            val read=IntArray(width*height)
            output.getPixels(read,0,width,0,0,width,height)
            check(read.contentEquals(pixels.copyOf(read.size)))
        } finally{output.recycle()}
        val whole=Bitmap.createBitmap(width,width,Bitmap.Config.ARGB_8888)
        val same=checkNotNull(renderExclusiveBuffer(whole,{it.recycle()}){it})
        check(same===whole && !whole.isRecycled)
        try {
            checkExclusiveResult(same,{throw CancellationException("test obsolete")},{it.recycle()})
            error("Cancelled unpublished image was accepted")
        } catch(_:CancellationException){check(whole.isRecycled)}
        return JSONObject().put("pixelCount",width*height).put("cropExact",true).put("scratchReleased",true)
            .put("wholeRetained",true).put("cancelledResultReleased",true)
    }
}
