package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class AutoWhiteBalanceTest {
    @Test fun exactFourFieldsAndNonDestructive() {
        val recipe=Recipe(ev=.3f,contrast=.2f,style=5,monochrome=true,nativeAdl=3,dynamicTone=.5f,
            bwMix=listOf(.1f,0f,0f,0f,0f,0f,0f,0f))
        val estimate=AwbResult(4875,.1f,-.2f)
        val proposed=AutoWhiteBalance.merge(recipe,estimate)
        assertEquals(recipe.copy(wbPreset=1,wbKelvin=4875,warmth=.1f,tint=-.2f),proposed)
        assertEquals(proposed,AutoWhiteBalance.merge(proposed!!,estimate))
    }

    @Test fun invalidOrInactiveNeverModifiesRecipe() {
        val recipe=Recipe()
        for (estimate in listOf(AwbResult(2499,0f,0f),AwbResult(10001,0f,0f),
            AwbResult(5500,Float.NaN,0f),AwbResult(5500,0f,Float.POSITIVE_INFINITY),
            AwbResult(5500,1.001f,0f),AwbResult(5500,0f,-1.001f))) {
            assertNull(AutoWhiteBalance.merge(recipe,estimate))
        }
        val valid=AwbResult(5500,0f,0f)
        assertNull(AutoWhiteBalance.merge(recipe.copy(bypass=true),valid))
        assertNull(AutoWhiteBalance.merge(recipe.setGroupEnabled(GROUP_WB,false),valid))
        assertNotNull(AutoWhiteBalance.merge(recipe,AwbResult(2500,-1f,1f)))
        assertNotNull(AutoWhiteBalance.merge(recipe,AwbResult(10000,1f,-1f)))
    }

    @Test fun requestIdentityRejectsCancelledSupersededAndCrossPhoto() {
        val recipe=Recipe(ev=.2f)
        val source=AutoToneTicket("a","rev1",DevelopMode.Independent,recipe)
        val wb=EditorAnalysisRequest(1,EditorAnalysisKind.WhiteBalance,source)
        fun can(active:EditorAnalysisRequest?,generation:Long=1,key:String="a",revision:String="rev1",mode:DevelopMode=DevelopMode.Independent,draft:Recipe=recipe,editing:Boolean=true)=
            wb.canCommit(active,generation,key,revision,mode,draft,editing)
        assertTrue(can(wb))
        assertFalse(can(null))
        assertFalse(can(wb,2))
        assertFalse(can(wb.copy(generation=2),2))
        assertFalse(can(wb.copy(kind=EditorAnalysisKind.Tone)))
        assertFalse(can(wb,key="b"))
        assertFalse(can(wb,revision="rev2"))
        assertFalse(can(wb,mode=DevelopMode.CameraMatched))
        assertFalse(can(wb,draft=recipe.copy(ev=.3f)))
        assertFalse(can(wb,editing=false))
    }
}
