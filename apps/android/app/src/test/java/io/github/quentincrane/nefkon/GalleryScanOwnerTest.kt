package io.github.quentincrane.nefkon

import kotlinx.coroutines.*
import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.InputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

class GalleryScanOwnerTest {
    @Test fun rapidSwitchWaitsForBlockingOldOwnerAndNeverRunsCancelledMiddle()=runBlocking {
        val gate=GalleryScanOwner()
        val oldEntered=CountDownLatch(1);val oldRelease=CountDownLatch(1);val oldSignal=CountDownLatch(1)
        val newEntered=CountDownLatch(1);val oldExited=CountDownLatch(1)
        val middleCalls=AtomicInteger();val newSignals=AtomicInteger()
        val old=async(Dispatchers.Default){
            gate.run({oldSignal.countDown()}){
                oldEntered.countDown()
                try{check(oldRelease.await(5,TimeUnit.SECONDS));"old"}finally{oldExited.countDown()}
            }
        }
        try{
            assertTrue(oldEntered.await(3,TimeUnit.SECONDS))
            old.cancel();assertTrue(oldSignal.await(3,TimeUnit.SECONDS))
            val middle=async(start=CoroutineStart.UNDISPATCHED){gate.run({error("unstarted cancellation callback")}){middleCalls.incrementAndGet()}}
            middle.cancelAndJoin()
            val next=async(Dispatchers.Default){gate.run({newSignals.incrementAndGet()}){check(oldExited.count==0L);newEntered.countDown();"latest"}}
            try{
                assertFalse(newEntered.await(100,TimeUnit.MILLISECONDS))
                oldRelease.countDown();old.join()
                assertEquals("latest",withTimeout(3000){next.await()})
                assertEquals(0,middleCalls.get());assertEquals(0,newSignals.get());assertTrue(old.isCancelled)
            }finally{oldRelease.countDown();next.cancelAndJoin()}
        }finally{oldRelease.countDown();old.cancelAndJoin()}
    }
    @Test fun thrownOwnerReleasesGateForRetry()=runBlocking {
        val gate=GalleryScanOwner()
        val failure=runCatching{gate.run({}){error("failed provider")}}.exceptionOrNull()
        assertEquals("failed provider",failure?.message)
        assertEquals(7,gate.run({error("unexpected cancellation")}){7})
    }
    @Test fun metadataReadStopsAfterLimitPlusOneEvenForUnendingProvider(){
        val source=object:InputStream(){
            var count=0
            override fun read():Int{count++;return 1}
            override fun read(b:ByteArray,off:Int,len:Int):Int{count+=len;b.fill(1,off,off+len);return len}
        }
        assertNull(readBoundedScanPayload(source,4*1024*1024))
        assertEquals(4*1024*1024+1,source.count)
        val fixture=ByteArray(65536){it.toByte()}
        assertArrayEquals(fixture,readBoundedScanPayload(ByteArrayInputStream(fixture),fixture.size))
        assertNull(readBoundedScanPayload(ByteArrayInputStream(byteArrayOf()),1))
    }
    @Test fun cancellationStopsBoundedReadBeforeMoreIo(){
        val source=object:InputStream(){
            var count=0
            override fun read():Int{count++;return 7}
            override fun read(b:ByteArray,off:Int,len:Int):Int{count+=len;return len}
        }
        var checks=0
        val result=runCatching{readBoundedScanPayload(source,65536){if(++checks==3)throw CancellationException("cancel")}}
        assertTrue(result.exceptionOrNull() is CancellationException);assertEquals(16384,source.count)
    }
}