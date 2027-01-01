package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class ExportFormTest {
    @Test fun oldIccResultNeverAuthorizesDifferentOrReselectedFile() {
        val a=ExportIccRequest("content://a",1)
        val result=ExportIccResult(a,IccValidation(true,"1".repeat(64),4096))
        val custom=ExportForm(colorSpaceWire=OutputColorSpace.CustomIcc.wire,custom=a)
        assertTrue(custom.ready(result))
        assertEquals(a.uri,custom.options(result)?.iccUri)
        assertEquals(result.validation.sha256,custom.options(result)?.iccSha256)
        for(request in listOf(ExportIccRequest("content://b",2),a.copy(attempt=2),ExportIccRequest("",3))) {
            val form=custom.copy(custom=request)
            assertFalse(form.ready(result))
            assertNull(form.options(result))
        }
        assertFalse(custom.ready(ExportIccResult(a,IccValidation(false,"1".repeat(64)))))
        assertFalse(custom.ready(ExportIccResult(a,IccValidation(true,"0".repeat(63)))))
        assertFalse(custom.ready(ExportIccResult(a,IccValidation(true,"z".repeat(64)))))
    }
    @Test fun allExistingFormatsSizesAndMetadataRoundTrip() {
        val expected=listOf(0 to false,2048 to false,2000 to false,2000 to true,4096 to false)
        for(format in 0..4)for(size in expected.indices)for(space in OutputColorSpace.entries.take(3)) {
            val form=ExportForm(format=format,sizeChoice=size,colorSpaceWire=space.wire,embedIcc=false,
                quality=86,keepExif=false,embedXmp=false,naming=1,prefix="旅行",suffix="-1")
            val options=checkNotNull(form.options(null))
            assertEquals(expected[size],options.limitEdge to options.shortEdge)
            assertEquals(format,options.format)
            assertEquals(86,options.quality)
            assertEquals(space.wire,options.colorSpace)
            assertEquals(space!=OutputColorSpace.Srgb,options.embedIcc)
            assertFalse(options.keepExif);assertFalse(options.embedXmp)
            assertEquals(options,ExportOptions.parse(options.encode(),"export"))
        }
    }
    @Test fun switchingAwayDoesNotSerializeStaleIcc() {
        val req=ExportIccRequest("content://icc",7)
        val old=ExportIccResult(req,IccValidation(true,"e".repeat(64),500))
        val form=ExportForm(colorSpaceWire=OutputColorSpace.Srgb.wire,custom=req,embedIcc=false)
        val options=checkNotNull(form.options(old))
        assertEquals("",options.iccUri);assertEquals("",options.iccSha256);assertFalse(options.embedIcc)
    }
    @Test fun responsiveExportViewport() {
        val phone=ExportViewport.plan(390,780);assertFalse(phone.split);assertEquals(720,phone.height)
        val landscape=ExportViewport.plan(760,360);assertTrue(landscape.split)
        val tablet=ExportViewport.plan(1200,900);assertTrue(tablet.split);assertEquals(840,tablet.width)
        val small=ExportViewport.plan(300,220);assertFalse(small.split);assertTrue(small.narrow)
    }
}
