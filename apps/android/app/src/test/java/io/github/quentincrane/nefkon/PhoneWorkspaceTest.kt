package io.github.quentincrane.nefkon

import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PhoneWorkspaceTest {
    @Test fun everyToolIsReachableOnce() {
        assertEquals(tools.indices.toList(),phoneGroups.values.flatten().sorted())
    }

    @Test fun portraitLayoutLeavesRoomForThePhotoAndTools() {
        // Width and height after insets. A wide photo needs less vertical space.
        for ((width,height) in listOf(320 to 510,360 to 660,411 to 858)) {
            val strip=if(height>=730) 74.dp else 60.dp
            val wide=phonePanelHeight(width.dp,height.dp,strip,1.6f)
            val tall=phonePanelHeight(width.dp,height.dp,strip,.67f)
            assertTrue(wide>=tall)
            assertTrue(tall>=166.dp)
            assertTrue(height.dp-144.dp-strip-wide>=136.dp)
        }
    }
}
