package io.github.quentincrane.nefkon

import kotlinx.coroutines.CancellationException
import org.junit.Assert.*
import org.junit.Test

class GalleryPreviewPolicyTest {
    @Test fun visibleLargePreviewNeverDowngradesForScrolling() {
        assertEquals(3,GalleryPreviewPolicy.requested(3,false,null))
        assertEquals(0,GalleryPreviewPolicy.requested(3,true,null))
        assertEquals(0,GalleryPreviewPolicy.requested(3,true,0))
        assertEquals(3,GalleryPreviewPolicy.requested(3,true,3))
        assertEquals(0,GalleryPreviewPolicy.requested(0,true,3))
        assertEquals(2,GalleryPreviewPolicy.requested(2,true,3))
    }
    @Test fun stableVisibleTilesAvoidRepeatedModeRequests() {
        // A deterministic mode-event simulation, not Android FPS or I/O timings.
        // Twelve still-visible tiles, initial high-quality preview, then thirty scroll/idle cycles.
        var oldRequests=12
        var newRequests=12
        var old=3
        var current=3
        repeat(30){
            for(scrolling in listOf(true,false)){
                val oldTarget=if(scrolling)0 else 3
                if(oldTarget!=old){oldRequests+=12;old=oldTarget}
                val next=GalleryPreviewPolicy.requested(3,scrolling,current)
                if(next!=current){newRequests+=12;current=next}
            }
        }
        assertEquals(732,oldRequests)
        assertEquals(12,newRequests)
        assertEquals(3,current)
    }
    @Test fun pinchAccumulatesBeforeRecompositionAndRejectsInvalid() {
        var size=164f
        repeat(3){size=GalleryPreviewPolicy.accumulatePinch(size,1.1f)}
        assertEquals(164f*1.1f*1.1f*1.1f,size,0.0001f)
        assertEquals(316f,GalleryPreviewPolicy.accumulatePinch(size,50f))
        assertEquals(112f,GalleryPreviewPolicy.accumulatePinch(size,.001f))
        for(invalid in listOf(Float.NaN,Float.POSITIVE_INFINITY,0f,-3f)){
            assertEquals(size,GalleryPreviewPolicy.accumulatePinch(size,invalid))
        }
    }
    @Test fun exclusivePendingBufferDisposedExactlyOnce() {
        val buffer=Any()
        val crop=Any()
        val disposed=mutableListOf<Any>()
        assertSame(buffer,renderExclusiveBuffer(buffer,{disposed+=it}){it})
        assertTrue(disposed.isEmpty())
        assertSame(crop,renderExclusiveBuffer(buffer,{disposed+=it}){crop})
        assertEquals(listOf(buffer),disposed)
        disposed.clear()
        assertNull(renderExclusiveBuffer(buffer,{disposed+=it}){null})
        assertEquals(listOf(buffer),disposed)
        disposed.clear()
        val failure=IllegalStateException("decode failed")
        try { renderExclusiveBuffer(buffer,{disposed+=it}){throw failure};fail() }
        catch(e:IllegalStateException){assertSame(failure,e)}
        assertEquals(listOf(buffer),disposed)
        disposed.clear()
        val cancelled=CancellationException("obsolete")
        try{checkExclusiveResult(crop,{throw cancelled},{disposed+=it});fail()}
        catch(e:CancellationException){assertSame(cancelled,e)}
        assertEquals(listOf(crop),disposed)
        disposed.clear()
        assertSame(crop,checkExclusiveResult(crop,{}, {disposed+=it}))
        assertTrue(disposed.isEmpty())
    }
}
