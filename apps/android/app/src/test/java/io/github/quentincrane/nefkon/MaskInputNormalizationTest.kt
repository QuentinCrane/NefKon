package io.github.quentincrane.nefkon

import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.FloatBuffer
import java.util.concurrent.CancellationException
import org.junit.Assert.*
import org.junit.Test

class MaskInputNormalizationTest {
    private fun direct(n:Int)=ByteBuffer.allocateDirect(n*4).order(ByteOrder.nativeOrder()).asFloatBuffer()
    @Test fun allCodesAndOddImageMatchScalarRawBits() {
        val rgb=IntArray(683*512){i->((i and 255) shl 16) or (((i*13) and 255) shl 8) or ((i*31) and 255)}
        val target=direct(rgb.size*3)
        var checks=0
        MaskInputNormalization.fill(rgb,target){checks++}
        assertEquals(3*((rgb.size+65535)/65536),checks)
        assertEquals(0,target.position())
        val mean=floatArrayOf(.485f,.456f,.406f)
        val std=floatArrayOf(.229f,.224f,.225f)
        for(c in 0..2)for(i in rgb.indices) {
            val v=(((rgb[i] shr (16-8*c)) and 255)/255f-mean[c])/std[c]
            assertEquals(v.toRawBits(),target.get(c*rgb.size+i).toRawBits())
        }
    }
    @Test fun cancellationIsNotSwallowed() {
        var calls=0
        try {
            MaskInputNormalization.fill(IntArray(70000),direct(210000)){if(++calls==2)throw CancellationException()}
            fail("cancellation was swallowed")
        } catch(_:CancellationException){assertEquals(2,calls)}
    }
    @Test fun boundedBufferViewsUseTheirOwnRemainingWindowAndPreservePosition() {
        val w=9;val h=7;val mw=(w+3)/4;val mh=(h+3)/4
        val l=FloatArray(25100){-18f};val m=FloatArray(100*mw*mh){-10f}
        for(q in 0 until 100)l[q*251+250]=18f
        l[99*251+250]=-18f;l[99*251+1]=18f
        for(i in 0 until mw*mh)m[99*mw*mh+i]=10f
        val expected=MaskPostprocess.select(FloatBuffer.wrap(l),FloatBuffer.wrap(m),w,h).single()
        fun view(values:FloatArray,kind:Int):FloatBuffer {
            val b=if(kind==2)direct(values.size+11) else FloatBuffer.allocate(values.size+11)
            b.position(7);b.put(values);b.limit(7+values.size);b.position(7)
            return when(kind){0->b;1->b.slice();2->b;else->b.asReadOnlyBuffer()}
        }
        for(kind in 0..3) {
            val logits=view(l,kind);val masks=view(m,kind)
            val lp=logits.position();val mp=masks.position()
            val actual=MaskPostprocess.select(logits,masks,w,h).single()
            assertEquals(expected.copy(alpha=actual.alpha),actual)
            assertArrayEquals(expected.alpha,actual.alpha)
            assertEquals(lp,logits.position());assertEquals(mp,masks.position())
        }
        m[0]=Float.NaN // rejected query still validated
        for(kind in 0..3)try {
            MaskPostprocess.select(view(l,kind),view(m,kind),w,h)
            fail("non-finite rejected query escaped validation")
        } catch(_:IllegalArgumentException){}
    }
}
