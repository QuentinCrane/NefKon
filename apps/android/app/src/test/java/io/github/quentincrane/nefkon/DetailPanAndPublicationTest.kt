package io.github.quentincrane.nefkon

import kotlinx.coroutines.*
import org.junit.Assert.*
import org.junit.Test

class DetailPanAndPublicationTest {
    @Test fun physicalPixelPanCentersAndClampsWithoutScaling(){
        val center=DetailPan()
        assertEquals(-340 to -100,DetailPanPolicy.offset(center,1280,1000,600,800))
        val edge=DetailPanPolicy.drag(center,900f,-900f,1280,1000,600,800)
        assertEquals(DetailPan(1f,-1f),edge)
        assertEquals(0 to -200,DetailPanPolicy.offset(edge,1280,1000,600,800))
        val reverse=DetailPanPolicy.drag(edge,-8000f,8000f,1280,1000,600,800)
        assertEquals(-680 to 0,DetailPanPolicy.offset(reverse,1280,1000,600,800))
        // A crop smaller than the pane stays centered regardless of pan.
        assertEquals(100 to 100,DetailPanPolicy.offset(edge,400,300,600,500))
        assertEquals(edge,DetailPanPolicy.drag(edge,Float.NaN,4f,1280,1000,600,800))
    }

    @Test fun linkedPanesUseSameIntegerPhysicalOffsetAndRetainAcrossResize(){
        val pan=DetailPanPolicy.drag(DetailPan(),123f,-42f,1280,1000,640,640)
        assertEquals(-197 to -222,DetailPanPolicy.offset(pan,1280,1000,640,640))
        assertEquals(DetailPanPolicy.offset(pan,1280,1000,640,640),DetailPanPolicy.offset(pan,1280,1000,640,640))
        val wide=DetailPanPolicy.offset(pan,1280,1000,1600,1300)
        assertEquals(160 to 150,wide)
        assertEquals(-197 to -222,DetailPanPolicy.offset(pan,1280,1000,640,640))
    }

    @Test fun currentCropCannotBeSupersededByCompareToggleAndIdenticalCropNeedsNoBaseline(){
        val neutral=Recipe()
        val desired=DetailFrameKey("photo:v1",327680000,neutral.copy(ev=.3f),DevelopMode.Independent,0)
        val baseline=desired.copy(recipe=neutral)
        repeat(30){i->
            assertFalse(needsDetailBaseline<String>(i%2==0,null,desired,null,baseline))
        }
        val after=DetailFrame(desired,"after")
        assertTrue(needsDetailBaseline(true,after,desired,null,baseline))
        assertFalse(needsDetailBaseline(false,after,desired,null,baseline))
        val before=DetailFrame(baseline,"one")
        assertFalse(needsDetailBaseline(true,after,desired,before,baseline))
        assertSame(before,currentDetailCandidate(null,before,baseline))
        assertFalse(needsDetailBaseline(true,before,baseline,null,baseline))
        assertNull(currentDetailCandidate(after,before,baseline.copy(photoKey="photo:v2")))
        assertFalse(needsDetailBaseline(true,after,desired.copy(color=1),null,baseline.copy(color=1)))
        assertNull(currentDetailCandidate(after,before,baseline.copy(point=1)))
    }

    @Test fun neverPublishedResourceReleasedOnceButPublishedResourceNotTouched(){
        val released=mutableListOf<String>()
        val pending=UnpublishedResource<String>{released.add(it)}
        pending.hold("unpublished");pending.close();pending.close()
        assertEquals(listOf("unpublished"),released)
        pending.hold("visible");pending.published();pending.close()
        assertEquals(listOf("unpublished"),released)
        pending.hold("first")
        assertTrue(runCatching{pending.hold("second")}.isFailure)
        pending.close();assertEquals(listOf("unpublished","first"),released)
    }

    @Test fun cancellationAfterDispatcherProducedResourceDisposesItNotTheSharedFrame()=runBlocking {
        val acquired=CompletableDeferred<Unit>()
        val released=mutableListOf<String>()
        val task=launch {
            val pending=UnpublishedResource<String>{released.add(it)}
            try {
                withContext(Dispatchers.Default){pending.hold("native frame");acquired.complete(Unit);awaitCancellation()}
                @Suppress("UNREACHABLE_CODE") pending.published()
            }finally{pending.close()}
        }
        acquired.await();task.cancelAndJoin()
        assertEquals(listOf("native frame"),released)
    }
}
