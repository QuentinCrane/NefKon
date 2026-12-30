package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class DevelopModeTest {
    @Test fun exportModeSurvivesQueueAndLegacyRemainsIndependent() {
        val current=ExportOptions(quality=91,developMode=DevelopMode.CameraMatched)
        assertEquals(current,ExportOptions.parse(current.encode(),"share"))
        assertEquals(DevelopMode.Independent,ExportOptions.parse(current.encode().substringBeforeLast("\t"),"share").developMode)
        assertEquals(DevelopMode.Independent,DevelopMode.fromWire(999))
    }
    @Test fun digestAndProofIdentityIncludeAllSourceAndMode() {
        val id="01".repeat(31)+"ff"
        assertEquals(32,sourceDigest(id).size)
        assertNotEquals(sourceDigest(id).last(),sourceDigest(id.dropLast(2)+"fe").last())
        val r=Recipe(nativePcContrast=0f)
        val k=proofKey("same",r,DevelopMode.Independent,1)
        assertNotEquals(k,proofKey("same",r,DevelopMode.CameraMatched,1))
        assertNotEquals(k,proofKey("same",r,DevelopMode.Independent,2))
        assertNotEquals(k,proofKey("same",Recipe(),DevelopMode.Independent,1))
    }
    @Test fun nativeAndAiArePreservedButNotClaimedExecuted() {
        assertNull(Recipe().desktopRenderNotice())
        val r=Recipe(nativePcContrast=0f,nativeFlexMixer=List(24){0},aiDenoise=50)
        assertTrue(r.desktopRenderNotice()!!.contains("本机独立近似"))
        assertTrue(r.desktopRenderNotice()!!.contains("混色/分级等仅保留"))
        assertTrue(r.desktopRenderNotice()!!.contains("桌面AI未在本机执行"))
        assertEquals(0f,r.nativePcContrast)
        assertEquals(50,r.aiDenoise)
    }
}
