package io.github.quentincrane.nefkon

import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.roundToInt

/** Working-space sRGB16, with the same dimensions/geometry as the native base frame. */
internal data class MaskRgb(val r:Float,val g:Float,val b:Float) {
    fun valid() = listOf(r,g,b).all { it.isFinite() && it in 0f..1f }
}
internal class MaskColorFrame private constructor(val width:Int,val height:Int,private val bytes:ByteArray) {
    private fun channel(pixel:Int,channel:Int):Int {
        val i=8+pixel*6+channel*2
        return (bytes[i].toInt() and 255) or ((bytes[i+1].toInt() and 255) shl 8)
    }
    fun sample(point:MaskPoint):MaskRgb? {
        if(!point.valid()) return null
        val x=(point.x*width).toInt().coerceAtMost(width-1)
        val y=(point.y*height).toInt().coerceAtMost(height-1)
        val i=y*width+x
        return MaskRgb(channel(i,0)/65535f,channel(i,1)/65535f,channel(i,2)/65535f)
    }
    fun pixels():IntArray=IntArray(width*height) { i ->
        fun c(n:Int)=(channel(i,n)*255f/65535f).roundToInt()
        (255 shl 24) or (c(0) shl 16) or (c(1) shl 8) or c(2)
    }
    companion object {
        fun parse(bytes:ByteArray):MaskColorFrame? {
            if(bytes.size<8) return null
            val header=ByteBuffer.wrap(bytes,0,8).order(ByteOrder.LITTLE_ENDIAN)
            val w=header.int; val h=header.int
            if(w !in 1..1280 || h !in 1..1280 || bytes.size!=8+w*h*6) return null
            return MaskColorFrame(w,h,bytes)
        }
    }
}
