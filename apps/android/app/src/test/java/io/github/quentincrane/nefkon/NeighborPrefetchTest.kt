package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import kotlinx.coroutines.CancellationException

class NeighborPrefetchTest {
    @Test fun readyIdleSingleEditorOnly() {
        assertTrue(NeighborPrefetchPolicy.eligible(true,false,true,false,2))
        assertFalse(NeighborPrefetchPolicy.eligible(false,false,true,false,2))
        assertFalse(NeighborPrefetchPolicy.eligible(true,true,true,false,2))
        assertFalse(NeighborPrefetchPolicy.eligible(true,false,false,false,2))
        assertFalse(NeighborPrefetchPolicy.eligible(true,false,true,true,2))
        assertFalse(NeighborPrefetchPolicy.eligible(true,false,true,false,0))
    }
    @Test fun sequenceBoundedAndCanPrefetchPreviousAtEnd() {
        val values=listOf("a","b","c")
        assertEquals(listOf("c","a"),NeighborPrefetchPolicy.targets(values,1,2))
        assertEquals(listOf("c"),NeighborPrefetchPolicy.targets(values,1,1))
        assertEquals(listOf("b"),NeighborPrefetchPolicy.targets(values,2,1))
        assertTrue(NeighborPrefetchPolicy.targets(values,-1,2).isEmpty())
        assertTrue(NeighborPrefetchPolicy.targets(values,1,0).isEmpty())
        assertEquals(listOf("b"),NeighborPrefetchPolicy.targets(values,0,2))
    }
    @Test fun oldPhotoAlbumCompareCoolingAndBackgroundCancelDemand() {
        val ticket=NeighborPrefetchDemand(7,"a")
        assertTrue(ticket.allows(7,"a",null,2,0,true))
        assertTrue(ticket.allows(7,"a",null,2,1,true))
        assertFalse(ticket.allows(7,"a",null,1,1,true))
        assertFalse(ticket.allows(7,"a",null,0,0,true))
        assertFalse(ticket.allows(7,"a","b",2,0,true))
        assertFalse(ticket.allows(7,null,null,2,0,true))
        assertFalse(ticket.allows(7,"b",null,2,0,true))
        assertFalse(ticket.allows(8,"a",null,2,0,true))
        assertFalse(ticket.allows(7,"a",null,2,0,false))
    }
    @Test fun hundredsOfSupersededDemandsDoNotEnterDecode() {
        var started=0
        repeat(1000){i->
            val old=NeighborPrefetchDemand(i.toLong(),"a-$i")
            if(old.allows(i.toLong()+1,"a-${i+1}",null,2,0,true))started++
        }
        assertEquals(0,started)
    }
    @Test fun unpublishedGenerationRejectedOrThrowingReleasedExactlyOnce() {
        val fresh=Any();var released=0
        assertNull(publishExclusiveVisual(fresh,{assertSame(fresh,it);released++}){false})
        assertEquals(1,released)
        assertSame(fresh,publishExclusiveVisual(fresh,{released++}){true})
        assertEquals(1,released)
        try {
            publishExclusiveVisual(fresh,{released++}){throw CancellationException("stale")}
            fail("expected cancellation")
        }catch(_:CancellationException){}
        assertEquals(2,released)
    }
}
