package io.github.quentincrane.nefkon

import kotlinx.coroutines.*
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import org.junit.Assert.*
import org.junit.Test

class ScopedNativeRunTest {
    @Test fun blockingWorkCancellationSignalsOnlyItsOwnToken()=runBlocking {
        val active=AtomicLong(7)
        val started=CountDownLatch(1)
        val signal=CountDownLatch(1)
        val release=CountDownLatch(1)
        val job=async(Dispatchers.Default){
            scopedNativeRun(7,{token->active.compareAndSet(token,token+1);signal.countDown()}) {
                started.countDown();check(release.await(5,TimeUnit.SECONDS));"old result"
            }
        }
        try {
            assertTrue(started.await(3,TimeUnit.SECONDS))
            active.set(8) // a newer render was requested while old work was blocking
            job.cancel()
            assertTrue(signal.await(3,TimeUnit.SECONDS))
            assertEquals(8L,active.get())
        }finally{release.countDown();job.cancelAndJoin()}
        assertTrue(job.isCancelled)
    }
    @Test fun successfulWorkHasNoCancelSignal()=runBlocking {
        val result=scopedNativeRun(4,{error("unexpected cancellation")}){17}
        assertEquals(17,result)
    }
}
