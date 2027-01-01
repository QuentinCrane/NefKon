package io.github.quentincrane.nefkon

import java.nio.FloatBuffer
import org.junit.Assert.*
import org.junit.Test

class SmartMaskInferenceTest {
    @Test fun proportionalDimensions() {
        assertEquals(768 to 512, MaskPostprocess.dimensions(5568,3712))
        assertEquals(512 to 768, MaskPostprocess.dimensions(3712,5568))
        assertEquals(512 to 512, MaskPostprocess.dimensions(200,200))
    }

    private fun inputs(): Pair<FloatArray,FloatArray> {
        val logits=FloatArray(100*251){-20f}
        for(q in 0 until 100) logits[q*251+250]=20f // no object
        return logits to FloatArray(100*4){-20f}
    }

    @Test fun noInventedClassesOrMasks() {
        val (l,m) = inputs()
        l[250]=-20f;l[12]=20f // sparse nonexistent COCO class
        assertTrue(MaskPostprocess.select(FloatBuffer.wrap(l),FloatBuffer.wrap(m),8,8).isEmpty())
    }

    @Test fun realCandidateWinsAndIsSoftAlpha() {
        val (l,m)=inputs()
        l[250]=-20f;l[1]=20f
        for(i in 0..3)m[i]=20f
        val result=MaskPostprocess.select(FloatBuffer.wrap(l),FloatBuffer.wrap(m),8,8)
        assertEquals(1,result.size)
        val r=result.single()
        assertEquals(1,r.categoryId);assertTrue(r.isThing);assertEquals(0,r.instanceIndex)
        assertEquals(64,r.alpha.size);assertTrue(r.alpha.all{(it.toInt() and 255)==255})
    }

    @Test fun separateInstancesAndMergedSceneMasks() {
        val (l,m)=inputs()
        for(q in 0..1){l[q*251+250]=-20f;l[q*251+187]=20f}
        m[0]=20f;m[2]=20f;m[5]=20f;m[7]=20f
        val result=MaskPostprocess.select(FloatBuffer.wrap(l),FloatBuffer.wrap(m),8,8)
        assertEquals(1,result.size);assertEquals(187,result[0].categoryId)
        assertFalse(result[0].isThing);assertNull(result[0].instanceIndex)
        assertEquals(listOf(0,1),result[0].queries)
    }

    @Test(expected=IllegalArgumentException::class) fun nonFiniteRejectedEvenInUnusedQuery(){
        val(l,m)=inputs();m[m.lastIndex]=Float.NaN
        MaskPostprocess.select(FloatBuffer.wrap(l),FloatBuffer.wrap(m),8,8)
    }
}