package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class PhotoEditCapabilityTest {
    @Test fun distinguishSourceSemanticsWithoutChangingRecipe() {
        val raw=PhotoEditCapability.of(true)
        val raster=PhotoEditCapability.of(false)
        assertTrue(raw.rawControls);assertFalse(raster.rawControls)
        assertEquals(" EV",raw.exposureUnit);assertEquals("",raster.exposureUnit)
        assertNotEquals(raw.exposureLabel,raster.exposureLabel)
        val old=Recipe(ev=1.35f,wbPreset=3,wbKelvin=5200,nativeWb=2,rawDenoise=30)
        val a=raw.setExposure(old,-.6f);val b=raster.setExposure(old,-.6f)
        assertEquals(a,b);assertEquals(a,Recipe.parse(a.toToml()))
        assertEquals(5200,b.wbKelvin);assertEquals(2,b.nativeWb);assertEquals(30,b.rawDenoise)
        assertEquals(5f,raster.setExposure(old,99f).ev,0f)
    }
}
