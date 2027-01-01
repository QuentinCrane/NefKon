package io.github.quentincrane.nefkon

import androidx.compose.ui.unit.dp
import org.junit.Assert.*
import org.junit.Test

class MobileWorkspacePlanTest {
    @Test fun portraitWindowsLeavePhotoSpaceAndScrollingArea() {
        for ((w,h) in listOf(320 to 510,360 to 640,411 to 858,360 to 500)) {
            val p=MobileWorkspacePlan.forWindow(w,h,true,true,null)
            assertFalse(p.tablet);assertFalse(p.sideDock)
            val rating=if(p.ratingVisible)48 else 0
            for(aspect in listOf(.67f,1.5f,2.0f)) {
                val dock=phonePanelHeight(w.dp,h.dp,p.filmHeight.dp,aspect,rating.dp).value
                assertTrue("tools too short on $w x $h: $dock",dock>=164)
                assertTrue("photo lost on $w x $h: $dock",h-96-rating-p.filmHeight-dock>=135)
            }
        }
    }
    @Test fun shortLandscapeUsesSideDockAndProtectsPhotoWidth() {
        for((w,h) in listOf(500 to 300,568 to 300,640 to 360,844 to 390,1024 to 400)){
            val p=MobileWorkspacePlan.forWindow(w,h,true,true,null)
            assertFalse(p.tablet);assertTrue(p.sideDock)
            assertTrue(p.paneWidth>=220);assertTrue(w-p.paneWidth>=220)
            assertEquals(0,p.filmHeight)
            assertFalse(p.ratingVisible)
        }
        assertTrue(MobileWorkspacePlan.forWindow(844,390,true,true,true).ratingVisible)
        assertEquals(58,MobileWorkspacePlan.forWindow(844,390,false,true,null,true).filmHeight)
        assertEquals(0,MobileWorkspacePlan.forWindow(320,330,true,true,null,true).filmHeight)
    }
    @Test fun tabletAndResizableWindowsUseAvailableSpaceNotOrientationFlag() {
        assertTrue(MobileWorkspacePlan.forWindow(800,1280,true,true,null).tablet)
        val tablet=MobileWorkspacePlan.forWindow(1280,800,true,true,null)
        assertTrue(tablet.tablet);assertTrue(tablet.sideDock);assertTrue(tablet.ratingVisible)
        assertFalse(MobileWorkspacePlan.forWindow(599,700,true,true,null).tablet)
        assertFalse(MobileWorkspacePlan.forWindow(700,529,true,true,null).tablet)
        val collapsed=MobileWorkspacePlan.forWindow(360,640,false,true,null)
        assertTrue(collapsed.ratingVisible);assertTrue(collapsed.filmHeight>0)
        val manual=MobileWorkspacePlan.forWindow(360,640,false,false,false)
        assertFalse(manual.ratingVisible);assertEquals(0,manual.filmHeight)
    }
    @Test fun presentationSwitchPreservesEveryRecipeGroupAndSelection() {
        val workshop=MobileTools.list(AdjustmentLayout.Workshop)
        val lr=MobileTools.list(AdjustmentLayout.Lightroom)
        assertEquals(10,workshop.size);assertEquals(11,lr.size)
        assertTrue(lr.map{it.key}.containsAll(workshop.map{it.key}))
        assertEquals(lr.size,lr.map{it.key}.distinct().size)
        for(key in workshop.map{it.key}){
            assertEquals(key,MobileTools.selected(AdjustmentLayout.Workshop,key).key)
            assertEquals(key,MobileTools.selected(AdjustmentLayout.Lightroom,key).key)
        }
        assertEquals("细节",MobileTools.selected(AdjustmentLayout.Workshop,"效果").key)
        assertEquals("蒙版",MobileTools.selected(AdjustmentLayout.Lightroom,"局部").label)
        assertEquals("光线",lr.first().label)
    }
}
