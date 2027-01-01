package io.github.quentincrane.nefkon

import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.Assert.*
import org.junit.Test

class MaskLayerOverlayTest {
    private val sha="a".repeat(64)
    private val recipe=Recipe(maskStack=DesktopMaskStack().addRaster("b".repeat(64),ev=.5f))
    private fun key(edit:Recipe=recipe, source:String=sha, photo:String="photo", layer:Int=0, width:Int=768,height:Int=512)=
        MaskLayerOverlayKey.of(photo,source,edit,DevelopMode.Independent,768,0,layer,width,height)
    @Test fun exactIdentityAndStrengthOnlyReuse() {
        val k=key()!!
        val strength=recipe.copy(maskStack=recipe.maskStack.updateLayer(0,recipe.maskStack.layers[0].copy(ev=2f,saturation=.7f)))
        assertEquals(k,key(strength));assertTrue(k.matchesRendered(strength,sha,768,512,DevelopMode.Independent,0))
        val inverted=recipe.copy(maskStack=recipe.maskStack.updateLayer(0,recipe.maskStack.layers[0].copy(invert=true)))
        assertNotEquals(k,key(inverted));assertNotEquals(k,key(recipe.copy(turns=1)))
        assertNotEquals(k,key(recipe.copy(ev=.5f)));assertNotEquals(k,key(source="c".repeat(64)))
        assertNotEquals(k,key(photo="another"));assertNotEquals(k,key(width=767))
        assertFalse(k.matchesRendered(recipe,sha,512,768,DevelopMode.Independent,0))
        assertFalse(k.matchesRendered(recipe,sha,768,512,DevelopMode.CameraMatched,0))
        assertFalse(k.matchesRendered(recipe,sha,768,512,DevelopMode.Independent,1))
        assertNull(key(recipe.copy(maskStack=recipe.maskStack.removeLayer(0))))
        assertNull(key(recipe.copy(bypass=true)))
        assertNull(key(recipe.copy(maskStack=recipe.maskStack.updateLayer(0,recipe.maskStack.layers[0].copy(disabled=true)))))
        assertNull(key(layer=4));assertNull(key(width=1281));assertNull(key(source="bad"))
    }
    @Test fun boundedWireAndLinearTransparency() {
        val wire=ByteBuffer.allocate(12).order(ByteOrder.LITTLE_ENDIAN).putInt(2).putInt(2)
            .put(byteArrayOf(0,1,128.toByte(),255.toByte())).array()
        val plane=MaskLayerPlane.parse(wire)!!
        assertEquals(2,plane.width);assertEquals(2,plane.height)
        val colors=plane.pixels();assertEquals(0,colors[0]);assertEquals(0,colors[1]);assertEquals(58,colors[2] ushr 24);assertEquals(115,colors[3] ushr 24)
        assertEquals(0x00ff4432,colors[3] and 0xffffff)
        assertNull(MaskLayerPlane.parse(wire.copyOf(11)));assertNull(MaskLayerPlane.parse(wire.copyOf(13)))
        assertNull(MaskLayerPlane.parse(ByteBuffer.allocate(9).order(ByteOrder.LITTLE_ENDIAN).putInt(Int.MAX_VALUE).putInt(1).put(0).array()))
        var checks=0;try{plane.pixels{if(++checks==1)throw java.util.concurrent.CancellationException()};fail("must cancel")}
        catch(_:java.util.concurrent.CancellationException){assertEquals(1,checks)}
    }
}
