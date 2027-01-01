package io.github.quentincrane.nefkon

import java.util.concurrent.CountDownLatch
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.*
import org.junit.Assert.*
import org.junit.Test

class MaskWorkQueueTest {
    private fun executor()=ScheduledThreadPoolExecutor(1).apply{removeOnCancelPolicy=true}
    @Test fun canceledWaitingWorkLeavesNoQueuedRgbPayload(){
        val pool=executor()
        val entered=CountDownLatch(1);val release=CountDownLatch(1);val consumed=AtomicInteger()
        try{
            pool.submit{entered.countDown();release.await(10,TimeUnit.SECONDS)}
            assertTrue(entered.await(5,TimeUnit.SECONDS))
            repeat(64){
                val rgb=IntArray(768*512){it}
                val work=MaskWorkSubmission()
                work.submit(pool){consumed.addAndGet(rgb[0]+1)}
                assertEquals(1,pool.queue.size)
                work.cancel()
                assertEquals(0,pool.queue.size)
            }
            val later=MaskWorkSubmission()
            val done=CountDownLatch(1)
            later.submit(pool){done.countDown()}
            release.countDown()
            assertTrue(done.await(5,TimeUnit.SECONDS))
            assertEquals(0,consumed.get())
        }finally{release.countDown();pool.shutdownNow()}
    }
    @Test fun oldExecuteCancellationRetainedWholeQueueUntilNativeUnblocked(){
        val pool=executor();val entered=CountDownLatch(1);val release=CountDownLatch(1);val consumed=AtomicInteger()
        try{
            pool.submit{entered.countDown();release.await(10,TimeUnit.SECONDS)}
            assertTrue(entered.await(5,TimeUnit.SECONDS))
            repeat(64){
                val rgb=IntArray(768*512)
                val valid=AtomicBoolean(true)
                // Previous implementation captured prepared input in execute
                // and invalidated a flag, but could not remove its runnable.
                pool.execute{if(valid.get())consumed.addAndGet(rgb.size)}
                valid.set(false)
            }
            assertEquals(64,pool.queue.size)
            assertEquals(100663296L,pool.queue.size.toLong()*768*512*4)
            pool.queue.clear()
            assertEquals(0,consumed.get())
        }finally{release.countDown();pool.shutdownNow()}
    }
    @Test fun cancellationBeforeSubmitAndDuringRunDoesNotInterruptOtherWork(){
        val pool=executor()
        val entered=CountDownLatch(1);val release=CountDownLatch(1);val completed=CountDownLatch(1)
        val interrupted=AtomicBoolean(false);val consumed=AtomicBoolean(false)
        try{
            val early=MaskWorkSubmission();early.cancel();early.submit(pool){consumed.set(true)}
            val active=MaskWorkSubmission()
            active.submit(pool){
                entered.countDown()
                try{release.await(10,TimeUnit.SECONDS)}catch(_:InterruptedException){interrupted.set(true)}
                finally{completed.countDown()}
            }
            assertTrue(entered.await(5,TimeUnit.SECONDS))
            active.cancel()
            release.countDown()
            assertTrue(completed.await(5,TimeUnit.SECONDS))
            assertFalse(interrupted.get());assertFalse(consumed.get())
            val next=pool.submit<Int>{42};assertEquals(42,next.get(5,TimeUnit.SECONDS))
        }finally{release.countDown();pool.shutdownNow()}
    }
    @Test fun cancellationCleanupCoalescesWithoutLosingLaterSchedule(){
        val pool=executor();val entered=CountDownLatch(1);val release=CountDownLatch(1)
        val count=AtomicInteger();val clean=MaskCleanupQueue()
        try{
            pool.submit{entered.countDown();release.await(10,TimeUnit.SECONDS)}
            assertTrue(entered.await(5,TimeUnit.SECONDS))
            repeat(100){clean.schedule(pool){count.incrementAndGet()}}
            assertEquals(1,pool.queue.size)
            release.countDown()
            pool.submit{}.get(5,TimeUnit.SECONDS)
            assertEquals(1,count.get())
            clean.schedule(pool){count.incrementAndGet()}
            pool.submit{}.get(5,TimeUnit.SECONDS)
            assertEquals(2,count.get())
        }finally{release.countDown();pool.shutdownNow()}
    }
    @Test fun stalePreparationWaitersNeverAllocateAndNewGenerationWorks()=runBlocking{
        val generation=AtomicLong(1);val gate=MaskPreparationGate(generation::get)
        val entered=CompletableDeferred<Unit>();val release=CompletableDeferred<Unit>();val calls=AtomicInteger()
        val first=launch{
            gate.run(1){calls.incrementAndGet();entered.complete(Unit);release.await()}
        }
        entered.await()
        val stale=(1..12).map{async{runCatching{gate.run(1){calls.incrementAndGet()}}.exceptionOrNull()}}
        yield()
        generation.incrementAndGet()
        release.complete(Unit);first.join()
        assertTrue(stale.awaitAll().all{it is CancellationException})
        assertEquals(1,calls.get())
        assertEquals(2,gate.run(2){calls.incrementAndGet()})
    }
    @Test fun cancelingWaitingPreparationDoesNotBlockNextRequest()=runBlocking{
        val gate=MaskPreparationGate{1L};val entered=CompletableDeferred<Unit>();val release=CompletableDeferred<Unit>()
        val first=launch{gate.run(1){entered.complete(Unit);release.await()}}
        entered.await()
        val waiting=launch{gate.run(1){error("canceled request prepared")}}
        yield();waiting.cancelAndJoin();release.complete(Unit);first.join()
        assertEquals(7,gate.run(1){7})
    }
}
