package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import java.io.File

class MaskAssetInteropTest {
    private val source="01".repeat(32)
    private val id="02".repeat(32)
    @Test fun rasterRecipeRetainsAllFieldsAndBlocksCrossPhotoPaste() {
        val layer=DesktopMaskStack().addRaster(id,ev=1.2f,invert=true)
        val edited=Recipe(ev=.4f,maskStack=layer)
        val parsed=Recipe.parse(edited.toToml())
        assertEquals(layer,parsed.maskStack)
        assertEquals(listOf(id),parsed.maskStack.rasterIds)
        assertEquals(edited.toToml(),parsed.toToml())
        val target=Recipe(maskStack=DesktopMaskStack().addRaster("03".repeat(32)))
        assertEquals(target.maskStack,PasteFields.all().apply(target,edited).maskStack)
        assertTrue(PasteFields.all().apply(Recipe(),edited).maskStack.isEmpty)
        assertEquals(edited.maskStack,edited.copy(ev=1f).maskStack)
    }
    @Test fun geometryMaskRoundtripAndLayerRemove() {
        val original=DesktopMaskStack(
            layers=listOf(DesktopMaskLayer(active=true,contrast=.3f))+List(3){DesktopMaskLayer()},
            components=listOf(DesktopMaskComponent(0,"add",listOf("kind = \"linear\"","start = [0.0, 0.0]","end = [1.0, 0.0]")))
        )
        val r=Recipe.parse(Recipe(maskStack=original).toToml())
        assertEquals(original,r.maskStack)
        assertTrue(r.maskStack.removeLayer(0).isEmpty)
    }
    @Test fun envelopeHashSourceAndTamperAreFailClosed() {
        val alpha=byteArrayOf(0,40,127.toByte(),255.toByte())
        val bytes=MaskEnvelope.encode(source,5568,3712,2,2,"person",alpha)
        val asset=MaskEnvelope.hash(bytes)
        assertEquals(4,MaskEnvelope.validate(bytes,source,asset))
        assertArrayEquals(alpha,bytes.copyOfRange(bytes.size-4,bytes.size))
        assertTrue(runCatching{MaskEnvelope.validate(bytes,"03".repeat(32),asset)}.isFailure)
        val tampered=bytes.copyOf().also{it[it.lastIndex]=0}
        assertTrue(runCatching{MaskEnvelope.validate(tampered,source,asset)}.isFailure)
        val root=java.nio.file.Files.createTempDirectory("mask-assets-test").toFile()
        try {
            val store=MaskAssetStore(root)
            store.install(source,asset,bytes)
            store.install(source,asset,bytes)
            assertArrayEquals(bytes,store.bytes(source,asset))
            val recipe=Recipe(maskStack=DesktopMaskStack().addRaster(asset))
            store.checkReferences(source,recipe)
            assertTrue(runCatching{store.checkReferences("03".repeat(32),recipe)}.isFailure)
            File(store.directory(source),"$asset.nkmask").delete()
            assertTrue(runCatching{store.checkReferences(source,recipe)}.isFailure)
        } finally {root.deleteRecursively()}
    }
}