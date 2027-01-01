package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class DetailPreviewPolicyTest {
    @Test fun actualThermalLimitPartOfZoomIdentityAndPruning() {
        val normal=VisualPreviewSpec.of(2,3072)
        val warm=VisualPreviewSpec.of(2,2048)
        val hot=VisualPreviewSpec.of(2,1620)
        val photo="content://test|source-revision"
        assertNotEquals(normal.cacheKey(photo),warm.cacheKey(photo))
        assertNotEquals(warm.cacheKey(photo),hot.cacheKey(photo))
        assertTrue(normal.allowedBy(3072))
        assertFalse(normal.allowedBy(2048))
        assertFalse(warm.allowedBy(1620))
        assertTrue(hot.allowedBy(1620))
        assertTrue(VisualPreviewSpec.exceedsDetailBudget(normal.cacheKey(photo),2048))
        assertTrue(VisualPreviewSpec.exceedsDetailBudget(warm.cacheKey(photo),1620))
        assertFalse(VisualPreviewSpec.exceedsDetailBudget(hot.cacheKey(photo),1620))
        for(mode in listOf(0,1,3)){
            val spec=VisualPreviewSpec.of(mode,3072)
            assertEquals("$photo:$mode",spec.cacheKey(photo))
            assertTrue(spec.allowedBy(1620))
            assertFalse(VisualPreviewSpec.exceedsDetailBudget(spec.cacheKey(photo),1620))
        }
    }
    @Test fun samePointCompareCacheOnlyKeepsOneMatchingBeforeFrame() {
        val key=DetailFrameKey("photo1",71,Recipe(ev=.2f),DevelopMode.Independent,0)
        val frame=DetailFrame(key,Any())
        var retained:DetailFrame<Any>?=null
        var renderCount=0
        repeat(30){
            for(compare in listOf(true,false)){
                retained=matchingDetailFrame(retained,key)
                if(compare && retained==null){retained=frame;renderCount++}
            }
        }
        assertEquals(1,renderCount)
        assertSame(frame,retained)
        assertNull(matchingDetailFrame(frame,key.copy(photoKey="photo2")))
        assertNull(matchingDetailFrame(frame,key.copy(point=72)))
        assertNull(matchingDetailFrame(frame,key.copy(mode=DevelopMode.CameraMatched)))
        assertNull(matchingDetailFrame(frame,key.copy(color=1)))
        assertNull(matchingDetailFrame(frame,key.copy(recipe=Recipe(ev=.3f))))
        assertNull(matchingDetailFrame(frame,null))
    }
}
