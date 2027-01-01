package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import kotlin.math.sqrt

class PreviewStatisticsMathTest {
    private fun image(w:Int,h:Int)=IntArray(w*h){i->
        val r=(i*29+i/7) and 255;val g=(i*7+i/11) and 255;val b=(i*131+i/13) and 255
        (255 shl 24) or (r shl 16) or (g shl 8) or b
    }.also { if(it.size>=6){it[0]=0xff000000.toInt();it[1]=0xff030303.toInt();it[2]=0xff040303.toInt();it[3]=0xfffc0101.toInt();it[4]=0xfffb0101.toInt();it[5]=0xffffffff.toInt()} }
    private class Reader(val pixels:IntArray,val width:Int) {
        var rows=0
        fun read(y:Int,row:IntArray){rows++;System.arraycopy(pixels,y*width,row,0,width)}
    }
    // Independent copy of the original per-consumer sampling loops.
    private fun oldRgb(w:Int,h:Int,reader:Reader):Array<FloatArray> {
        val c=Array(3){FloatArray(128)};val row=IntArray(w);val step=(maxOf(w,h)/320).coerceAtLeast(1)
        for(y in 0 until h step step){reader.read(y,row);for(x in row.indices step step){val p=row[x];c[0][(p ushr 17) and 127]++;c[1][(p ushr 9) and 127]++;c[2][(p ushr 1) and 127]++}}
        val peak=c.maxOf{it.max()}.coerceAtLeast(1f);c.forEach{v->for(i in v.indices)v[i]=sqrt(v[i]/peak)};return c
    }
    private fun oldCurve(w:Int,h:Int,reader:Reader,channel:Int):FloatArray {
        val c=FloatArray(64);val row=IntArray(w);val step=(maxOf(w,h)/160).coerceAtLeast(1)
        for(y in 0 until h step step){reader.read(y,row);for(x in row.indices step step){val p=row[x];val r=(p ushr 16) and 255;val g=(p ushr 8) and 255;val b=p and 255
            val v=when(channel){1->r;2->g;3->b;else->(.2126f*r+.7152f*g+.0722f*b).toInt()};c[(v ushr 2).coerceIn(0,63)]++}}
        val peak=c.max().coerceAtLeast(1f);for(i in c.indices)c[i]=sqrt(c[i]/peak);return c
    }
    private fun same(expected:FloatArray,actual:FloatArray){assertArrayEquals(expected.map{it.toRawBits()}.toIntArray(),actual.map{it.toRawBits()}.toIntArray())}
    @Test fun histogramsMatchEveryOriginalBinAndReduceRowReads(){
        for((w,h) in listOf(1 to 1,319 to 201,320 to 240,641 to 359,768 to 512,853 to 1280,1280 to 853)) {
            val data=image(w,h);val old=Reader(data,w);val new=Reader(data,w)
            val rgb=oldRgb(w,h,old);oldRgb(w,h,old);val curves=Array(4){oldCurve(w,h,old,it)}
            val actual=PreviewStatisticsMath.rgb(w,h,new::read);val actualCurves=PreviewStatisticsMath.curves(w,h,new::read)
            for(i in 0..2)same(rgb[i],actual[i]);for(i in 0..3)same(curves[i],actualCurves[i])
            assertTrue(new.rows<old.rows)
        }
    }
    @Test fun clippingPositionsAndThresholdsAreUnchanged(){
        for((w,h) in listOf(3 to 2,641 to 359,768 to 512,1280 to 853)){
            val data=image(w,h);val reader=Reader(data,w);val sample=PreviewStatisticsMath.clipping(w,h,reader::read)
            val scale=(maxOf(w,h)/360).coerceAtLeast(1);val ow=(w/scale).coerceAtLeast(1);val oh=(h/scale).coerceAtLeast(1)
            var hi=0;var lo=0
            val expected=IntArray(ow*oh){i->val x=i%ow*scale;val y=i/ow*scale;val p=data[y*w+x];val r=(p ushr 16) and 255;val g=(p ushr 8) and 255;val b=p and 255
                when{r>=252||g>=252||b>=252->{hi++;0xb8ff3b30.toInt()};r<=3&&g<=3&&b<=3->{lo++;0xb83080ff.toInt()};else->0}}
            assertEquals(ow,sample.width);assertEquals(oh,sample.height);assertArrayEquals(expected,sample.pixels)
            assertEquals((hi*100f/expected.size).toRawBits(),sample.highlightPct.toRawBits());assertEquals((lo*100f/expected.size).toRawBits(),sample.shadowPct.toRawBits());assertEquals(oh,reader.rows)
        }
    }
    @Test fun cancellationStopsRowWorkWithoutPartialFrame(){
        val reader=Reader(image(768,512),768);var checks=0
        for(run in listOf<()->Any>(
            {PreviewStatisticsMath.rgb(768,512,reader::read){if(++checks==4)throw java.util.concurrent.CancellationException()}},
            {PreviewStatisticsMath.curves(768,512,reader::read){if(++checks==4)throw java.util.concurrent.CancellationException()}},
            {PreviewStatisticsMath.clipping(768,512,reader::read){if(++checks==4)throw java.util.concurrent.CancellationException()}}
        )){reader.rows=0;checks=0;try{run();fail("partial result")}catch(_:java.util.concurrent.CancellationException){assertEquals(3,reader.rows)}}
    }
    @Test fun weakCacheUsesReferentialIdentityGenerationAndBoundedLru(){
        data class Key(val same:Int)
        val a=Key(1);val b=Key(1);val c=Key(2);val d=Key(3)
        val cache=WeakFrameCache<Key,String>(2);cache.put(a,10,"a");cache.put(b,10,"b")
        assertEquals("a",cache.get(a,10));assertEquals("b",cache.get(b,10));assertEquals("a",cache.get(a,10))
        cache.put(c,10,"c");assertNull(cache.get(b,10));assertEquals("a",cache.get(a,10))
        assertNull(cache.get(a,11));cache.put(a,11,"fresh");assertNull(cache.get(a,10));cache.put(a,11,"fresh")
        cache.put(d,10,"d");assertNull(cache.get(c,10));assertEquals("fresh",cache.get(a,11));cache.clear();assertNull(cache.get(a,11))
    }
    @Test fun diagnosticTiming(){
        if(System.getenv("NEFKON_STATS_BENCHMARK")!="1")return
        for((w,h) in listOf(768 to 512,1280 to 853)){
            val data=image(w,h)
            fun old():Pair<Int,Int>{val r=Reader(data,w);val rgb=oldRgb(w,h,r);val extra=oldRgb(w,h,r);val curves=Array(4){oldCurve(w,h,r,it)};return r.rows to (rgb[0][0].toRawBits()+extra[1][0].toRawBits()+curves[0][0].toRawBits())}
            fun new():Pair<Int,Int>{val r=Reader(data,w);val rgb=PreviewStatisticsMath.rgb(w,h,r::read);val curves=PreviewStatisticsMath.curves(w,h,r::read);return r.rows to (rgb[0][0].toRawBits()+rgb[1][0].toRawBits()+curves[0][0].toRawBits())}
            val before=old();val after=new();assertEquals(before.second,after.second);repeat(8){old();new()}
            val a=LongArray(21);val b=LongArray(21)
            fun measure(run:()->Pair<Int,Int>):Long{val t=System.nanoTime();val got=run();val elapsed=System.nanoTime()-t;assertEquals(before.second,got.second);return elapsed}
            for(i in a.indices){if(i%2==0){a[i]=measure(::old);b[i]=measure(::new)}else{b[i]=measure(::new);a[i]=measure(::old)}}
            val one=LongArray(21);val all=LongArray(21)
            fun single():FloatArray=oldCurve(w,h,Reader(data,w),0)
            fun allCurve():FloatArray=PreviewStatisticsMath.curves(w,h,Reader(data,w)::read)[0]
            val expected=single();repeat(8){single();allCurve()}
            for(i in one.indices){val t=System.nanoTime();val singleBins=single();one[i]=System.nanoTime()-t;same(expected,singleBins);val u=System.nanoTime();val allBins=allCurve();all[i]=System.nanoTime()-u;same(expected,allBins)}
            println("PREVIEW_STATS ${w}x$h old_rows=${before.first} new_rows=${after.first} old_ns=${a.sorted()[10]} new_ns=${b.sorted()[10]} single_curve_ns=${one.sorted()[10]} all_curve_ns=${all.sorted()[10]}")
        }
    }
}
