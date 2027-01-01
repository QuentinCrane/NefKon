package io.github.quentincrane.nefkon

import androidx.compose.ui.unit.dp
import org.junit.Assert.*
import org.junit.Test

class EditorRhythmTest {
    @Test fun boundedColumnsKeepTouchTargetsAndSquareCurve() {
        for(width in listOf(220,256,320,360,412,599,600,800,1200)){
            val content=minOf(width.dp,EditorRhythm.controlWidth)
            val inner=content-EditorRhythm.inset(width.dp)*2
            assertTrue(content<=440.dp)
            assertTrue(inner>=144.dp) // three minimum 48dp command targets
            for(compact in listOf(false,true)){
                val side=EditorRhythm.curveSide(inner,compact)
                assertTrue(side<=inner)
                assertEquals(minOf(inner,if(compact)176.dp else 220.dp),side)
            }
        }
        assertEquals(0.dp,EditorRhythm.curveSide((-1).dp,true))
        assertEquals(120.dp,EditorRhythm.curveSide(120.dp,false))
    }
}
