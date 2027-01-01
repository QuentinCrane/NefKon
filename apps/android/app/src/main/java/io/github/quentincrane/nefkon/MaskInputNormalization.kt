package io.github.quentincrane.nefkon

import java.nio.FloatBuffer

/** Exact ImageNet normalization for the 256 possible 8-bit channel values.
 * Float operation order is identical to the scalar preprocessing. */
internal object MaskInputNormalization {
    private val tables=Array(3){ channel ->
        val mean=floatArrayOf(.485f,.456f,.406f)[channel]
        val std=floatArrayOf(.229f,.224f,.225f)[channel]
        FloatArray(256){(it/255f-mean)/std}
    }

    fun fill(rgb:IntArray,target:FloatBuffer,check:()->Unit={}) {
        require(target.position()==0 && target.remaining()==rgb.size*3)
        for(channel in 0..2) {
            val shift=16-8*channel
            val table=tables[channel]
            for(i in rgb.indices) {
                if(i%65536==0)check()
                target.put(table[(rgb[i] shr shift) and 255])
            }
        }
        target.rewind()
    }
}
