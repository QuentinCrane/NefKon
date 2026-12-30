package io.github.quentincrane.nefkon

import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PhoneWorkspaceTest {
    @Test fun phoneGroupsCoverAllDesktopEditingCategories() {
        assertEquals(10, phoneGroups.size)
        assertEquals(phoneGroups.distinct(), phoneGroups)
        assertEquals(17, xmpFieldLabels.size)
        assertEquals(10, labelNames.size)
        assertEquals(10, colors.size)
        assertEquals(12, ToolBlock.DEFAULT_ORDER.size)
    }

    @Test fun portraitLayoutLeavesRoomForThePhotoAndTools() {
        // Width and height after insets. A wide photo needs less vertical space.
        for ((width, height) in listOf(320 to 510, 360 to 660, 411 to 858)) {
            val strip = if (height >= 730) 74.dp else 60.dp
            val wide = phonePanelHeight(width.dp, height.dp, strip, 1.6f)
            val tall = phonePanelHeight(width.dp, height.dp, strip, .67f)
            assertTrue(wide >= tall)
            assertTrue(tall >= 166.dp)
            assertTrue(height.dp - 144.dp - strip - wide >= 136.dp)
        }
    }

    @Test fun toolOrderRestoreHandlesUnknownAndMissingEntries() {
        val restored = ToolBlock.restore("Detail,Removed,Curve,Detail")
        assertEquals(ToolBlock.DEFAULT_ORDER.size, restored.size)
        assertEquals(ToolBlock.Detail, restored[0])
        assertEquals(ToolBlock.Curve, restored[1])
    }
}
