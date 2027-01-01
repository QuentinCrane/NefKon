package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class SettingsViewportTest {
    @Test fun verticalPhonesHaveFullWidthScrollableContent() {
        for((w,h) in listOf(304 to 494,344 to 624,395 to 842,240 to 320)){
            val plan=SettingsViewport.plan(w,h)
            assertFalse(plan.side)
            assertEquals(w,plan.width)
            assertTrue(plan.height<=h)
            assertEquals(0,plan.navWidth)
            assertTrue(plan.height>=320)
        }
    }
    @Test fun shortLandscapeAndTabletsUseTwoPanesNotAClippedModal() {
        for((w,h) in listOf(568 to 320,744 to 360,784 to 1264,1264 to 784)){
            val plan=SettingsViewport.plan(w,h)
            assertTrue(plan.side);assertTrue(plan.width<=w);assertTrue(plan.height<=h)
            assertTrue(plan.width-plan.navWidth>=412)
            assertTrue(plan.navWidth>=140)
            assertTrue(plan.height>=300)
        }
    }
    @Test fun allRealSettingsCategoriesAreStableAndReachable() {
        assertEquals(6,SettingsPage.entries.size)
        assertEquals(listOf(SettingsPage.Appearance,SettingsPage.Workspace,SettingsPage.Viewer,
            SettingsPage.Processing,SettingsPage.Shortcuts,SettingsPage.Models),SettingsPage.entries.toList())
        assertEquals(6,SettingsPage.entries.map{it.title}.distinct().size)
        assertEquals(6,SettingsPage.entries.map{it.short}.distinct().size)
        assertFalse(SettingsPage.entries.any{it.title.isBlank() || it.short.isBlank()})
    }

    @Test fun readingColumnAndStyleChoiceRespondToSpaceAndFontScale(){
        for(w in listOf(180,220,320,412,560,780,1200)){
            val actual=SettingsReadingPlan.contentWidth(w)
            assertEquals(minOf(w,500),actual)
        }
        assertFalse(SettingsReadingPlan.twoStyleChoices(280f,1f))
        assertTrue(SettingsReadingPlan.twoStyleChoices(320f,1f))
        assertFalse(SettingsReadingPlan.twoStyleChoices(320f,1.5f))
        assertTrue(SettingsReadingPlan.twoStyleChoices(480f,1.5f))
        assertFalse(SettingsReadingPlan.twoStyleChoices(440f,2f))
        assertEquals(MobileTools.list(AdjustmentLayout.Lightroom).take(3),SettingsReadingPlan.previewTools(AdjustmentLayout.Lightroom))
        assertEquals(MobileTools.list(AdjustmentLayout.Workshop).take(3),SettingsReadingPlan.previewTools(AdjustmentLayout.Workshop))
        assertNotEquals(SettingsReadingPlan.previewTools(AdjustmentLayout.Lightroom),SettingsReadingPlan.previewTools(AdjustmentLayout.Workshop))
    }
}
