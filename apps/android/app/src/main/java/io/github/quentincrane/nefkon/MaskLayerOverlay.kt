package io.github.quentincrane.nefkon

import java.nio.ByteBuffer
import java.nio.ByteOrder

/** Keep coverage separate from the rendered photo and its histogram/export.
 * Layer adjustment amounts do not participate in the core alpha calculation. */
internal fun maskCoverageRecipe(recipe: Recipe): Recipe = recipe.copy(maskStack=recipe.maskStack.copy(
    layers=recipe.maskStack.layers.map { layer ->
        layer.copy(ev=0f,contrast=0f,highlights=0f,shadows=0f,warmth=0f,saturation=0f)
    }
))

internal data class MaskLayerOverlayKey(
    val photoKey:String, val sourceSha:String, val coverage:Recipe,
    val mode:DevelopMode, val edge:Int, val colorSpace:Int, val layer:Int,
    val width:Int, val height:Int
) {
    companion object {
        fun of(photoKey:String, sourceSha:String, recipe:Recipe, mode:DevelopMode, edge:Int,
               colorSpace:Int, layer:Int, width:Int,height:Int): MaskLayerOverlayKey? {
            if(photoKey.isEmpty() || sourceSha.length!=64 || sourceSha.any { it !in '0'..'9' && it !in 'a'..'f' }) return null
            if(width !in 1..1280 || height !in 1..1280 || edge !in 512..1280 || colorSpace !in 0..1) return null
            val selected=recipe.maskStack.layers.getOrNull(layer) ?: return null
            if(recipe.bypass || !recipe.isGroupEnabled(GROUP_LOCAL) || !selected.active || selected.disabled) return null
            return MaskLayerOverlayKey(photoKey,sourceSha,maskCoverageRecipe(recipe),mode,edge,colorSpace,layer,width,height)
        }
    }
    fun matchesRendered(recipe:Recipe?, sourceSha:String?, w:Int, h:Int, mode:DevelopMode?, color:Int):Boolean =
        recipe!=null && sourceSha==this.sourceSha && mode==this.mode && color==colorSpace &&
            width==w && height==h && maskCoverageRecipe(recipe)==coverage
}

/** JNI wire: 2 little-endian u32 dimensions, followed by exact linear gray8. */
internal class MaskLayerPlane private constructor(val width:Int,val height:Int,private val payload:ByteArray) {
    companion object {
        fun parse(bytes:ByteArray?):MaskLayerPlane? {
            if(bytes==null || bytes.size<9)return null
            val header=ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
            val w=header.int;val h=header.int
            if(w !in 1..1280 || h !in 1..1280 || bytes.size!=8+w*h)return null
            return MaskLayerPlane(w,h,bytes)
        }
    }
    /** Straight ARGB overlay, 45% at full coverage. Android owns premultiplication. */
    fun pixels(check:()->Unit={}):IntArray = IntArray(width*height) { i ->
        if(i%65536==0)check()
        val a=((payload[i+8].toInt() and 255)*115+127)/255
        if(a==0) 0 else (a shl 24) or 0x00ff4432
    }.also { check() }
}
