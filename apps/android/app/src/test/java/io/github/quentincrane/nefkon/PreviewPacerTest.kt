package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class PreviewPacerTest {
    @Test fun firstEditAndIdleEditStartNow() {
        val p=PreviewPacer()
        assertEquals(0L,p.waitMs(1000L,60L))
        p.started(1000)
        assertEquals(60L,p.waitMs(1000,60))
        assertEquals(44L,p.waitMs(1016,60))
        assertEquals(0L,p.waitMs(1060,60))
        assertEquals(0L,p.waitMs(5000,60))
    }
    @Test fun continuousInputCannotPushDeadlineBack() {
        val pacer=PreviewPacer()
        pacer.started(0)
        val arrivals=listOf(16L,32L,48L,64L,80L)
        assertEquals(listOf(44L,28L,12L,0L,0L),arrivals.map { pacer.waitMs(it,60) })
        pacer.started(64)
        assertEquals(44L,pacer.waitMs(80,60))
        assertEquals(94L,pacer.waitMs(80,110))
    }
}
