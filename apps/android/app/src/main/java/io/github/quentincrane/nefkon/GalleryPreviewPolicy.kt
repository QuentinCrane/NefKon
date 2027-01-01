package io.github.quentincrane.nefkon

import kotlinx.coroutines.CancellationException

/** Small previews load while the gallery is moving. Never downgrade an
 * already visible large preview just because scrolling starts. */
internal object GalleryPreviewPolicy {
    fun requested(mode:Int,scrolling:Boolean,loadedMode:Int?):Int =
        if(mode==3 && scrolling && loadedMode!=3) 0 else mode

    fun accumulatePinch(size:Float, zoom:Float):Float =
        if(zoom.isFinite() && zoom>0f)(size*zoom).coerceIn(112f,316f) else size
}

/** The JNI scratch target is exclusively owned until publication. Release
 * it on failure and on crop success unless the output is that same object. */
internal inline fun <T:Any> renderExclusiveBuffer(buffer:T,dispose:(T)->Unit,render:(T)->T?):T? {
    var retained=false
    try {
        val result=render(buffer)
        retained=result===buffer
        return result
    } finally {
        if(!retained)dispose(buffer)
    }
}

/** Nothing has been published to the visual cache at this point. */
internal inline fun <T:Any> checkExclusiveResult(result:T,check:()->Unit,dispose:(T)->Unit):T {
    try { check() } catch(e:CancellationException) {
        dispose(result)
        throw e
    }
    return result
}
