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
}
