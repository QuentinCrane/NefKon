package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.file.Files
import java.nio.file.StandardOpenOption

/** Optional actual desktop fixture. The caller supplies a dedicated evidence
 * directory; generated files are published only there, never beside original photos. */
class MaskAssetInteropFixtureTest {
    private fun publish(path:File,bytes:ByteArray) {
        path.parentFile!!.mkdirs()
        if(path.exists()) assertArrayEquals(bytes,path.readBytes())
        else Files.write(path.toPath(),bytes,StandardOpenOption.CREATE_NEW,StandardOpenOption.WRITE)
    }
    @Test fun actualDesktopMaskRoundTrip() {
        val configured=System.getenv("NEFKON_SMART_INTEROP_DIR")
        assumeTrue("Set NEFKON_SMART_INTEROP_DIR for actual desktop fixture",!configured.isNullOrBlank())
        val fixture=File(checkNotNull(configured)).canonicalFile
        val source=File(fixture,"source.sha256").readText().trim().lowercase()
        MaskEnvelope.unhex(source)
        val original=System.getenv("NEFKON_SMART_INTEROP_ORIGINAL")?.takeIf { it.isNotBlank() }?.let { File(it) }
        if(original!=null){
            assertEquals(source,original.inputStream().use { digest(it) })
            println("Verified original SHA-256: $source")
        }else println("Source hash from fixture declaration: $source")
        val raw=File(fixture,"desktop-mask.toml").readText()
        val desktop=Recipe.parse(raw)
        assertTrue("Desktop fixture must contain actual raster references",desktop.maskStack.rasterIds.isNotEmpty())
        val privateStore=Files.createTempDirectory("nefkon-r38-interop").toFile()
        try {
            val store=MaskAssetStore(privateStore)
            for(id in desktop.maskStack.rasterIds){
                val bytes=File(fixture,"$id.nkmask").inputStream().use(MaskEnvelope::read)
                assertTrue(MaskEnvelope.validate(bytes,source,id)>0)
                store.install(source,id,bytes)
                val restored=store.bytes(source,id)
                assertArrayEquals(bytes,restored)
                publish(File(fixture,"android-assets/$id.nkmask"),restored)
            }
            store.checkReferences(source,desktop)
            assertEquals(desktop.maskStack,Recipe.parse(desktop.toToml()).maskStack)
            publish(File(fixture,"android-mask.toml"),desktop.toToml().toByteArray(Charsets.UTF_8))
            // Android-to-desktop generated envelope and recipe, independent of
            // model runtime. Exact known gray8 ramp establishes byte-level parity.
            val seed=File(fixture,"${desktop.maskStack.rasterIds.first()}.nkmask").readBytes()
            val dims=ByteBuffer.wrap(seed).order(ByteOrder.LITTLE_ENDIAN)
            val w=dims.getInt(72);val h=dims.getInt(76)
            val alpha=byteArrayOf(0,1,64,127,128.toByte(),255.toByte())
            val generated=MaskEnvelope.encode(source,w,h,3,2,"android-interop-fixture",alpha)
            val id=MaskEnvelope.hash(generated)
            store.install(source,id,generated)
            publish(File(fixture,"android-generated/$id.nkmask"),store.bytes(source,id))
            val android=Recipe(maskStack=DesktopMaskStack().addRaster(id,ev=1.25f,invert=true))
            publish(File(fixture,"android-generated.toml"),android.toToml().toByteArray(Charsets.UTF_8))
            println("Desktop asset count: ${desktop.maskStack.rasterIds.size}; Android-generated asset: $id")
            println("Evidence: $fixture")
        }finally{
            privateStore.deleteRecursively()
        }
    }
}