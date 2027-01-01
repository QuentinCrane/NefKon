package io.github.quentincrane.nefkon

import kotlinx.coroutines.CancellationException
import org.junit.Assert.*
import org.junit.Test

class VisualDemandTest {
    @Test fun oldForegroundCannotPublishAcrossHiddenVisibleCycle() {
        val started=VisualDemand()
        val hidden=started.transition(false)
        val resumed=hidden.transition(true)
        assertTrue(started.accepts(started));assertFalse(hidden.accepts(started))
        assertFalse(hidden.accepts(hidden));assertFalse(resumed.accepts(started));assertTrue(resumed.accepts(resumed))
        assertEquals(2L,resumed.epoch)
    }
    @Test fun duplicateLifecycleCallbacksDoNotInvalidateWork() {
        var current=VisualDemand()
        repeat(1000){
            assertSame(current,current.transition(current.visible))
            val previous=current
            current=current.transition(!current.visible)
            assertFalse(current.accepts(previous))
        }
        assertEquals(1000L,current.epoch);assertTrue(current.visible)
    }
    @Test fun staleRequestCannotReserveOrAdvanceNativeGeneration() {
        var demand=VisualDemand()
        val captured=demand;var tokens=0L
        val old=VisualRenderRequest({demand.accepts(captured)},{++tokens})
        assertEquals(1L,old.begin())
        demand=demand.transition(false).transition(true)
        assertTrue(runCatching{old.begin()}.exceptionOrNull() is CancellationException)
        assertEquals(1L,tokens)
        val next=demand
        val fresh=VisualRenderRequest({demand.accepts(next)},{++tokens})
        assertEquals(2L,fresh.begin())
    }
    @Test fun hiddenDuringTokenReservationRejectsPublication() {
        var demand=VisualDemand();val captured=demand
        val request=VisualRenderRequest({demand.accepts(captured)},{
            demand=demand.transition(false);12L
        })
        assertTrue(runCatching{request.begin()}.exceptionOrNull() is CancellationException)
        assertTrue(runCatching{request.ensureCurrent()}.exceptionOrNull() is CancellationException)
    }
    @Test fun staleExclusiveVisualReleasedExactlyOnce() {
        var demand=VisualDemand();val captured=demand
        var released=0;var published=0
        demand=demand.transition(false).transition(true)
        val result=publishExclusiveVisual(Any(),{released++}){
            if(!demand.accepts(captured))false else {published++;true}
        }
        assertNull(result);assertEquals(1,released);assertEquals(0,published)
    }
    @Test fun actualGateRejectsQueuedOldTokenAfterNewForeground() {
        val gate=VisualDemandGate()
        val captured=gate.state.value
        var tokens=0L
        val old=gate.request(captured){++tokens}
        val ready=java.util.concurrent.CountDownLatch(1)
        val release=java.util.concurrent.CountDownLatch(1)
        val worker=java.util.concurrent.Executors.newSingleThreadExecutor()
        try{
            val result=worker.submit<Boolean>{
                ready.countDown();check(release.await(5,java.util.concurrent.TimeUnit.SECONDS))
                runCatching{old.begin()}.exceptionOrNull() is CancellationException
            }
            assertTrue(ready.await(5,java.util.concurrent.TimeUnit.SECONDS))
            assertTrue(gate.transition(false));assertFalse(gate.transition(false));assertTrue(gate.transition(true))
            assertEquals(1L,gate.request(gate.state.value){++tokens}.begin())
            release.countDown();assertTrue(result.get(5,java.util.concurrent.TimeUnit.SECONDS));assertEquals(1L,tokens)
        }finally{release.countDown();worker.shutdownNow()}
    }
}
