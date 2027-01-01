package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class ComparisonZoomTest {
    @Test fun validTapAnchorsAndTogglesWhileLetterboxIgnored() {
        val fit=Viewport()
        assertNull(comparisonTapZoom(fit,20f,10f,200f,200f,400,200))
        val zoom=checkNotNull(comparisonTapZoom(fit,50f,75f,200f,200f,400,200))
        assertEquals(2f,zoom.zoom,0f)
        assertEquals(50f,100f+zoom.x*200f+(50f-100f)*zoom.zoom,0.001f)
        assertEquals(75f,100f+zoom.y*200f+(75f-100f)*zoom.zoom,0.001f)
        assertEquals(fit,comparisonTapZoom(zoom,50f,75f,200f,200f,400,200))
        assertNull(comparisonTapZoom(fit,Float.NaN,75f,200f,200f,400,200))
    }
    @Test fun detailBaselineKeepsGeometryAndClearsDevelopAdjustments() {
        val edit=Recipe(ev=1.25f,warmth=.2f,rawDenoise=55,aiDenoise=0,turns=1,
            crop=listOf(.05f,.1f,.08f,.12f),straighten=2f,perspective=listOf(.1f,-.1f),distortion=.1f)
        val before=detailBaselineRecipe(edit)
        assertEquals(edit.turns,before.turns);assertEquals(edit.crop,before.crop)
        assertEquals(edit.straighten,before.straighten,0f);assertEquals(edit.perspective,before.perspective)
        assertEquals(edit.distortion,before.distortion,0f)
        assertEquals(0f,before.ev,0f);assertEquals(0,before.rawDenoise);assertEquals(0f,before.warmth,0f)
    }
}
