package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class SmartMaskViewportTest {
    @Test fun phonePortraitKeepsOverlayAboveIndependentList() {
        val plan=SmartMaskViewport.plan(344,620)
        assertFalse(plan.side)
        assertTrue(plan.sticky)
        assertTrue(plan.previewHeight in 72..166)
        assertTrue(plan.height-96-plan.previewHeight>=160)
        assertEquals(344,plan.width)
    }
    @Test fun shortLandscapeAndTabletUseTwoPanes() {
        for((w,h) in listOf(640 to 240, 820 to 980)){
            val plan=SmartMaskViewport.plan(w,h)
            assertTrue(plan.side)
            assertTrue(plan.sticky)
            assertTrue(plan.previewWidth>=180)
            assertTrue(plan.width-plan.previewWidth>=240)
            assertTrue(plan.width<=w && plan.height<=h)
        }
    }
    @Test fun extremeShortWindowDoesNotHideResultsBehindStickyPreview() {
        val plan=SmartMaskViewport.plan(300,210)
        assertFalse(plan.side);assertFalse(plan.sticky)
        assertTrue(plan.previewHeight>0)
        assertEquals(300,plan.width);assertEquals(210,plan.height)
    }
    @Test fun sourceAndCapacityMustStillAllowMaskPublication() {
        assertTrue(SmartMaskApplyPolicy.allowed("photo:r1","photo:r1",false,Recipe()))
        assertFalse(SmartMaskApplyPolicy.allowed("photo:r1","photo:r2",false,Recipe()))
        assertFalse(SmartMaskApplyPolicy.allowed("photo:r1",null,false,Recipe()))
        assertFalse(SmartMaskApplyPolicy.allowed("photo:r1","photo:r1",true,Recipe()))
        assertFalse(SmartMaskApplyPolicy.allowed("photo:r1","photo:r1",false,Recipe(bypass=true)))
        val fullLayers=DesktopMaskStack(layers=List(4){DesktopMaskLayer(active=true)})
        assertFalse(SmartMaskApplyPolicy.allowed("photo:r1","photo:r1",false,Recipe(maskStack=fullLayers)))
        val fullComponents=DesktopMaskStack(layers=List(4){DesktopMaskLayer(active=it==0)},components=List(32){DesktopMaskComponent()})
        assertFalse(SmartMaskApplyPolicy.allowed("photo:r1","photo:r1",false,Recipe(maskStack=fullComponents)))
    }
}
