package io.github.quentincrane.nefkon

import java.lang.ref.WeakReference
import kotlin.math.sqrt

/** Sample positions, thresholds and normalization are the original viewer rules. */
internal object PreviewStatisticsMath {
    fun rgb(width:Int,height:Int,readRow:(Int,IntArray)->Unit,check:()->Unit={}):Array<FloatArray> {
        require(width>0 && height>0)
        val channels=Array(3){FloatArray(128)}
        val row=IntArray(width)
        val step=(maxOf(width,height)/320).coerceAtLeast(1)
        for(y in 0 until height step step) {
            check();readRow(y,row)
            for(x in row.indices step step) {
                val pixel=row[x]
                channels[0][(pixel ushr 17) and 127]++
                channels[1][(pixel ushr 9) and 127]++
                channels[2][(pixel ushr 1) and 127]++
            }
        }
        val peak=channels.maxOf{it.max()}.coerceAtLeast(1f)
        channels.forEach{values->for(i in values.indices)values[i]=sqrt(values[i]/peak)}
        check();return channels
    }

    /** A single sampling pass supplies the four independently normalized curve channels. */
    fun curves(width:Int,height:Int,readRow:(Int,IntArray)->Unit,check:()->Unit={}):Array<FloatArray> {
        require(width>0 && height>0)
        val channels=Array(4){FloatArray(64)}
        val row=IntArray(width)
        val step=(maxOf(width,height)/160).coerceAtLeast(1)
        for(y in 0 until height step step) {
            check();readRow(y,row)
            for(x in row.indices step step) {
                val px=row[x]
                val r=(px ushr 16) and 255;val g=(px ushr 8) and 255;val b=px and 255
                val luma=(.2126f*r+.7152f*g+.0722f*b).toInt()
                channels[0][(luma ushr 2).coerceIn(0,63)]++
                channels[1][r ushr 2]++;channels[2][g ushr 2]++;channels[3][b ushr 2]++
            }
        }
        channels.forEach{bins->val peak=bins.max().coerceAtLeast(1f);for(i in bins.indices)bins[i]=sqrt(bins[i]/peak)}
        check();return channels
    }

    data class Clipping(val width:Int,val height:Int,val pixels:IntArray,val highlightPct:Float,val shadowPct:Float)
    fun clipping(sw:Int,sh:Int,readRow:(Int,IntArray)->Unit,check:()->Unit={}):Clipping {
        require(sw>0 && sh>0)
        val scale=(maxOf(sw,sh)/360).coerceAtLeast(1)
        val ow=(sw/scale).coerceAtLeast(1);val oh=(sh/scale).coerceAtLeast(1)
        val row=IntArray(sw);val out=IntArray(ow*oh)
        var hi=0;var lo=0;var total=0
        for(oy in 0 until oh) {
            check();val sy=(oy*scale).coerceAtMost(sh-1);readRow(sy,row)
            val base=oy*ow
            for(ox in 0 until ow) {
                val px=row[(ox*scale).coerceAtMost(sw-1)]
                val r=(px ushr 16) and 255;val g=(px ushr 8) and 255;val b=px and 255
                total++
                out[base+ox]=when {
                    r>=252 || g>=252 || b>=252->{hi++;0xb8ff3b30.toInt()}
                    r<=3 && g<=3 && b<=3->{lo++;0xb83080ff.toInt()}
                    else->0
                }
            }
        }
        check();return Clipping(ow,oh,out,if(total>0)hi*100f/total else 0f,if(total>0)lo*100f/total else 0f)
    }
}

/** Small derived-value cache. The weak identity key never retains a source Bitmap. */
internal class WeakFrameCache<K:Any,V:Any>(private val capacity:Int=3) {
    private data class Entry<K:Any,V:Any>(val key:WeakReference<K>,val generation:Int,val value:V)
    private val entries=ArrayList<Entry<K,V>>(capacity)
    init { require(capacity in 1..8) }
    @Synchronized fun get(key:K,generation:Int):V? {
        entries.removeAll{val k=it.key.get();k==null || (k===key && it.generation!=generation)}
        val index=entries.indexOfFirst{it.key.get()===key && it.generation==generation}
        if(index<0)return null
        val found=entries.removeAt(index);entries.add(found);return found.value
    }
    @Synchronized fun put(key:K,generation:Int,value:V) {
        entries.removeAll{val k=it.key.get();k==null || k===key}
        entries.add(Entry(WeakReference(key),generation,value))
        while(entries.size>capacity)entries.removeAt(0)
    }
    @Synchronized fun clear(){entries.clear()}
}
