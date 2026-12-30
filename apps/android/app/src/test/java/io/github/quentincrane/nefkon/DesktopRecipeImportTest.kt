package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayInputStream

class DesktopRecipeImportTest {
    @Test fun oversizedDesktopRecipeNeverReachesNormalizer() {
        var calls = 0
        val oversized = ByteArrayInputStream(ByteArray(65537))
        assertNull(DesktopRecipeImport.parse(oversized) { calls++; it })
        assertEquals(0, calls)
        assertEquals(65536, DesktopRecipeImport.readBounded(ByteArrayInputStream(ByteArray(65536)))?.size)
    }

    @Test fun strictNormalizerRejectionDoesNotFallBackToLenientParser() {
        val original = "version = 2\n[edits]\nev = 2.0\nnative_flex_tone = [999,0,0,0,0,0]\n"
        val bytes = original.toByteArray()
        assertNull(DesktopRecipeImport.parse(ByteArrayInputStream(bytes)) { null })
        assertEquals(original, bytes.toString(Charsets.UTF_8))
    }

    @Test fun validNativeZeroAndPaletteRoundTrip() {
        val r = Recipe(nativeWb=3, nativeTint=0f, nativePcContrast=0f,
            nativeFlexTone=List(6){0},nativeFlexMixer=List(24){0},
            nativeFlexGrading=listOf(359,100,-100,0,0,0,10,20,30),
            nativeFlexShared=listOf(50,0),nativePortrait=listOf(-0.25f,0f),nativeGrain=listOf(0,0))
        val bytes=r.toToml().toByteArray()
        val parsed=DesktopRecipeImport.parse(ByteArrayInputStream(bytes)){it}!!
        assertEquals(r,parsed.recipe)
        val sanitized=r.copy(nativeFlexTone=listOf(101,0,0,0,0,0),nativeFlexShared=listOf(101,0),nativePortrait=listOf(0.1f,0f)).sanitized()
        assertNull(sanitized.nativeFlexTone)
        assertNull(sanitized.nativeFlexShared)
        assertNull(sanitized.nativePortrait)
        assertEquals(r.nativePcContrast,sanitized.nativePcContrast)
    }
}
