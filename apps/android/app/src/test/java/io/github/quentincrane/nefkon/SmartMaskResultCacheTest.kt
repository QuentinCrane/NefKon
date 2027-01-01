package io.github.quentincrane.nefkon

import java.security.MessageDigest
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.*
import org.junit.Test

class SmartMaskResultCacheTest {
    private fun key(source:Char='a',rgb:Char='b',model:Char='c',policy:String="v1",w:Int=2,h:Int=2)=
        SmartMaskCacheKey(source.toString().repeat(64),rgb.toString().repeat(64),model.toString().repeat(64),20,20,w,h,policy)
    private fun candidate(w:Int=2,h:Int=2)=MobileMaskCandidate(1,"person",true,0,.99f,listOf(0),ByteArray(w*h){it.toByte()},w,h)
    @Test fun contentIdentityAndPolicyCannotCollide() {
        val cache=SmartMaskResultCache();val k=key();val expected=listOf(candidate())
        assertTrue(cache.put(k,expected,AtomicBoolean(true)))
        expected.single().alpha[0]=99
        val result=cache.get(k)!!;assertEquals(0,result.single().alpha[0].toInt());result.single().alpha[0]=66
        assertEquals(0,cache.get(k)!!.single().alpha[0].toInt())
        for(other in listOf(key('d'),key(rgb='d'),key(model='d'),key(policy="v2"),key(w=3),k.copy(sourceHeight=21)))assertNull(cache.get(other))
    }
    @Test fun emptyIsAHitAndLruByteCapIsStrict() {
        val cache=SmartMaskResultCache(2,8)
        assertTrue(cache.put(key(),emptyList(),AtomicBoolean(true)))
        assertEquals(emptyList<MobileMaskCandidate>(),cache.get(key()))
        assertTrue(cache.put(key('d'),listOf(candidate()),AtomicBoolean(true)))
        assertNotNull(cache.get(key()))
        assertTrue(cache.put(key('e'),listOf(candidate()),AtomicBoolean(true)))
        assertNull(cache.get(key('d')));assertEquals(4L,cache.retainedBytes)
        assertFalse(cache.put(key('f',w=3,h=3),listOf(candidate(3,3)),AtomicBoolean(true)))
        assertNotNull(cache.get(key('e')));cache.clear();assertEquals(0L,cache.retainedBytes);assertNull(cache.get(key('e')))
    }
    @Test fun cancellationInvalidatesImmediatelyWithoutDeletingCommittedData() {
        val cache=SmartMaskResultCache();val token=AtomicBoolean(true);val saved=candidate()
        assertTrue(cache.put(key(),listOf(saved),token));token.set(false)
        assertNull(cache.get(key()));assertEquals(0L,cache.retainedBytes);assertArrayEquals(byteArrayOf(0,1,2,3),saved.alpha)
        assertFalse(cache.put(key(),listOf(saved),token))
    }
    @Test fun rgbDigestMatchesExactChannelsAndIgnoresUnusedAlpha() {
        val pixels=intArrayOf(0x00123456,0x78112233)
        val expected=MessageDigest.getInstance("SHA-256").digest(byteArrayOf(0x12,0x34,0x56,0x11,0x22,0x33)).joinToString(""){"%02x".format(it.toInt() and 255)}
        assertEquals(expected,smartMaskRgbDigest(pixels));assertEquals(expected,smartMaskRgbDigest(intArrayOf(0xff123456.toInt(),0x00112233)))
        assertNotEquals(expected,smartMaskRgbDigest(intArrayOf(0x00123457,0x78112233)))
        var checks=0;try{smartMaskRgbDigest(IntArray(20_000)){if(++checks==2)throw java.util.concurrent.CancellationException()};fail("cancel")}
        catch(_:java.util.concurrent.CancellationException){assertEquals(2,checks)}
    }
    @Test fun ownerCloseWaitsForEveryReaderAndIsIdempotent() {
        val disposed=AtomicInteger();val owner=MaskResource("bitmap"){disposed.incrementAndGet()}
        val one=owner.acquire()!!;val two=owner.acquire()!!;owner.close();assertNull(owner.acquire());assertEquals(0,disposed.get());one.close();one.close();assertEquals(0,disposed.get());two.close();owner.close();assertEquals(1,disposed.get())
    }
    @Test fun concurrentWorkerBorrowProtectsResourceDuringUiDisposal() {
        val disposed=AtomicInteger();val owner=MaskResource("bitmap"){disposed.incrementAndGet()}
        val entered=CountDownLatch(1);val leave=CountDownLatch(1)
        val worker=Thread { owner.acquire()!!.use { entered.countDown();leave.await();assertEquals(0,disposed.get()) } }
        worker.start();assertTrue(entered.await(2,java.util.concurrent.TimeUnit.SECONDS));owner.close();assertEquals(0,disposed.get());leave.countDown();worker.join(2000);assertFalse(worker.isAlive);assertEquals(1,disposed.get())
    }
}
