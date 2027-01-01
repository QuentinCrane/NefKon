package io.github.quentincrane.nefkon

import java.nio.FloatBuffer
import java.security.MessageDigest
import kotlin.math.exp
import kotlin.math.floor
import kotlin.math.round
import org.junit.Assert.*
import org.junit.Test

/** Deterministic dense, sparse and odd-size panoptic map regression/diagnostic timing. */
class SmartMaskCompetitionRegressionTest {
    private fun fixture(w: Int, h: Int, count: Int): Pair<FloatArray, FloatArray> {
        val logits=FloatArray(100*251){-18f}
        for(q in 0 until 100) logits[q*251+250]=18f
        val cats=intArrayOf(1,1,187,184,193,187,192,18,148,191,64,198)
        val mw=(w+3)/4; val mh=(h+3)/4
        val masks=FloatArray(100*mw*mh){-12f}
        for(q in 0 until count){
            logits[q*251+250]=-18f; logits[q*251+cats[q%cats.size]]=4f + q%3
            for(y in 0 until mh) for(x in 0 until mw){
                val center=(q + .5f)*mw/count
                val stripe=mw.toFloat()/count
                val ripple=(((x*13+y*7+q*31)%29)-14)*.032f
                masks[q*mw*mh+y*mw+x]=4f*(1f-kotlin.math.abs(x+.5f-center)/(stripe*.58f))+ripple
            }
        }
        return logits to masks
    }
    private fun digest(candidates: List<MobileMaskCandidate>): String {
        val sha=MessageDigest.getInstance("SHA-256")
        for(c in candidates){
            sha.update("${c.categoryId}|${c.name}|${c.isThing}|${c.instanceIndex}|${c.confidence.toRawBits()}|${c.queries}|${c.width}|${c.height}\n".toByteArray(Charsets.UTF_8));sha.update(c.alpha)
        }
        return sha.digest().joinToString(""){"%02x".format(it.toInt() and 255)}
    }
    @Test fun singleQueryDirectOutputMatchesReferenceAcceptanceAndRejection() {
        val w=9;val h=7;val mw=(w+3)/4;val mh=(h+3)/4
        for(category in listOf(1,187))for(rejected in listOf(false,true)){
            val logits=FloatArray(100*251){-18f};val masks=FloatArray(100*mw*mh){-88f}
            for(q in 0 until 100)logits[q*251+250]=18f
            logits[99*251+250]=-18f;logits[99*251+category]=18f
            val values=floatArrayOf(-88f,-.001f,0f,.001f,2f,88f)
            for(i in 0 until mw*mh)masks[99*mw*mh+i]=if(rejected)-12f else values[i%values.size]
            val expected=ReferenceMaskPostprocess.select(FloatBuffer.wrap(logits),FloatBuffer.wrap(masks),w,h)
            val actual=MaskPostprocess.select(FloatBuffer.wrap(logits),FloatBuffer.wrap(masks),w,h)
            assertEquals(digest(expected),digest(actual));assertEquals(rejected,actual.isEmpty())
            if(!rejected){assertEquals(category,actual.single().categoryId);assertEquals(if(category==1)99 else null,actual.single().instanceIndex)}
        }
    }
    @Test fun horizontalRowReuseMatchesClampedEdgesAndOddDimensions() {
        for((w,h,count) in listOf(1 to 17,17 to 1,5 to 3,683 to 512,512 to 683).map { (w,h)->Triple(w,h,3) }) {
            val (logits,masks)=fixture(w,h,count)
            val actual=MaskPostprocess.select(FloatBuffer.wrap(logits),FloatBuffer.wrap(masks),w,h)
            val expected=ReferenceMaskPostprocess.select(FloatBuffer.wrap(logits),FloatBuffer.wrap(masks),w,h)
            assertEquals("row interpolation $w x $h",digest(expected),digest(actual))
        }
    }
    @Test fun compactWinnerSupportsLastQueryAndEmptySentinel() {
        val logits=FloatArray(100*251){-18f}
        val masks=FloatArray(100){-12f}
        for(q in 0 until 100) logits[q*251+250]=18f
        assertTrue(MaskPostprocess.select(FloatBuffer.wrap(logits),FloatBuffer.wrap(masks),1,1).isEmpty())
        logits[99*251+250]=-18f;logits[99*251+1]=18f;masks[99]=12f
        val only=MaskPostprocess.select(FloatBuffer.wrap(logits),FloatBuffer.wrap(masks),1,1).single()
        assertEquals(99,only.instanceIndex);assertEquals(listOf(99),only.queries)
        assertEquals(255,only.alpha.single().toInt() and 255)
    }
    @Test fun cancellationDuringCompetitionCannotReturnPartialCandidates(){
        val (l,m)=fixture(768,512,12)
        var checks=0
        try {
            MaskPostprocess.select(FloatBuffer.wrap(l),FloatBuffer.wrap(m),768,512){
                if(++checks==60)throw java.util.concurrent.CancellationException()
            }
            fail("Cancelled postprocess returned candidates")
        } catch (_:java.util.concurrent.CancellationException) {
            assertEquals(60,checks)
        }
    }
    @Test fun competitionFingerprintsAndDiagnosticTiming(){
        val cases=listOf(Triple(8,8,2),Triple(137,89,5),Triple(768,512,12),Triple(512,768,24))
        val expected=listOf(
            "cd7cd204f46ab723cb8add2b7ee09ce749b039b21776a7b4309b9c59f009b75b",
            "19846446dcd7670af6233e051fe2554451d34148a8274c98e4b68a84a2348221",
            "6a83329346f9f543d4c88fa3b48dcf4245d0830cba7c957a2fc2c3f3aadbcc72",
            "bce9d955e5b4f7e1a56ed79346a7494c4e6b0799b9af12f3e44925f1a4adc8fa"
        )
        for((index,case) in cases.withIndex()){
            val (w,h,count)=case
            val (logits,masks)=fixture(w,h,count)
            fun select()=MaskPostprocess.select(FloatBuffer.wrap(logits),FloatBuffer.wrap(masks),w,h)
            val first=select();assertFalse("empty case $w x $h / $count",first.isEmpty())
            val fingerprint=digest(first)
            assertEquals("Original selector fingerprint $w x $h / $count",expected[index],fingerprint)
            fun reference()=ReferenceMaskPostprocess.select(FloatBuffer.wrap(logits),FloatBuffer.wrap(masks),w,h)
            assertEquals(fingerprint,digest(reference()))
            // The regular regression suite verifies exact output; longer JVM
            // timing is opt-in to avoid delaying the normal test cycle.
            if(System.getenv("NEFKON_MASK_BENCHMARK")!="1")continue
            repeat(6){assertEquals(fingerprint,digest(reference()));assertEquals(fingerprint,digest(select()))}
            val oldDurations=LongArray(7);val newDurations=LongArray(7)
            fun measured(run:()->List<MobileMaskCandidate>):Long {
                val t=System.nanoTime();val out=run();val elapsed=System.nanoTime()-t
                assertEquals(fingerprint,digest(out));return elapsed
            }
            for(i in oldDurations.indices){
                if(i%2==0){oldDurations[i]=measured(::reference);newDurations[i]=measured(::select)}
                else{newDurations[i]=measured(::select);oldDurations[i]=measured(::reference)}
            }
            println("MASK_COMPETITION $w x $h count=$count candidates=${first.size} sha=$fingerprint old_median_ns=${oldDurations.sorted()[3]} new_median_ns=${newDurations.sorted()[3]}")
        }
    }
}


// Frozen r44 scalar-reference selector: test-only differential oracle.
private object ReferenceMaskPostprocess {
    private val names = "1:person|2:bicycle|3:car|4:motorcycle|5:airplane|6:bus|7:train|8:truck|9:boat|10:traffic light|11:fire hydrant|13:stop sign|14:parking meter|15:bench|16:bird|17:cat|18:dog|19:horse|20:sheep|21:cow|22:elephant|23:bear|24:zebra|25:giraffe|27:backpack|28:umbrella|31:handbag|32:tie|33:suitcase|34:frisbee|35:skis|36:snowboard|37:sports ball|38:kite|39:baseball bat|40:baseball glove|41:skateboard|42:surfboard|43:tennis racket|44:bottle|46:wine glass|47:cup|48:fork|49:knife|50:spoon|51:bowl|52:banana|53:apple|54:sandwich|55:orange|56:broccoli|57:carrot|58:hot dog|59:pizza|60:donut|61:cake|62:chair|63:couch|64:potted plant|65:bed|67:dining table|70:toilet|72:tv|73:laptop|74:mouse|75:remote|76:keyboard|77:cell phone|78:microwave|79:oven|80:toaster|81:sink|82:refrigerator|84:book|85:clock|86:vase|87:scissors|88:teddy bear|89:hair drier|90:toothbrush|92:banner|93:blanket|95:bridge|100:cardboard|107:counter|109:curtain|112:door-stuff|118:floor-wood|119:flower|122:fruit|125:gravel|128:house|130:light|133:mirror-stuff|138:net|141:pillow|144:platform|145:playingfield|147:railroad|148:river|149:road|151:roof|154:sand|155:sea|156:shelf|159:snow|161:stairs|166:tent|168:towel|171:wall-brick|175:wall-stone|176:wall-tile|177:wall-wood|178:water-other|180:window-blind|181:window-other|184:tree-merged|185:fence-merged|186:ceiling-merged|187:sky-other-merged|188:cabinet-merged|189:table-merged|190:floor-other-merged|191:pavement-merged|192:mountain-merged|193:grass-merged|194:dirt-merged|195:paper-merged|196:food-other-merged|197:building-other-merged|198:rock-merged|199:wall-other-merged|200:rug-merged".split('|').associate { it.substringBefore(':').toInt() to it.substringAfter(':') }
    fun dimensions(w:Int,h:Int): Pair<Int,Int> {
        require(w>0 && h>0 && w<=16384 && h<=16384 && w.toLong()*h<=100_000_000)
        val factor = minOf(512.0/minOf(w,h),768.0/maxOf(w,h))
        return maxOf(1,round(w*factor).toInt()) to maxOf(1,round(h*factor).toInt())
    }
    private fun probability(x:Float):Float = (1.0/(1.0+exp(-x.coerceIn(-88f,88f).toDouble()))).toFloat()
    internal fun select(logits:FloatBuffer,masks:FloatBuffer,w:Int,h:Int,check:()->Unit={}):List<MobileMaskCandidate> {
        require(w in 1..768 && h in 1..768)
        val mw=(w+3)/4; val mh=(h+3)/4
        require(logits.remaining()==100*251 && masks.remaining()==100*mw*mh)
        for(i in 0 until masks.remaining()) { if(i%65536==0)check();require(masks.get(i).isFinite()) }
        val labels=IntArray(100); val scores=FloatArray(100)
        for(q in 0 until 100) {
            var best=Float.NEGATIVE_INFINITY
            for(c in 0..250){val v=logits.get(q*251+c);require(v.isFinite());if(v>best){best=v;labels[q]=c}}
            var denominator=0.0
            for(c in 0..250) denominator+=exp((logits.get(q*251+c)-best).toDouble())
            scores[q]=(1.0/denominator).toFloat()
        }
        val candidates=(0 until 100).filter { scores[it]>.5f && labels[it] in names }
        if(candidates.isEmpty())return emptyList()
        val best=FloatArray(w*h);val winner=IntArray(w*h){-1}
        val probabilities=FloatArray(mw*mh)
        // Pixel-center bilinear enlargement with edge clamp (Pillow F-mode resize).
        val x0=IntArray(w);val x1=IntArray(w);val ax=FloatArray(w)
        val y0=IntArray(h);val y1=IntArray(h);val ay=FloatArray(h)
        for(x in 0 until w){val f=(x+.5)*mw/w-.5;val i=floor(f).toInt();x0[x]=i.coerceIn(0,mw-1);x1[x]=(i+1).coerceIn(0,mw-1);ax[x]=(f-i).toFloat()}
        for(y in 0 until h){val f=(y+.5)*mh/h-.5;val i=floor(f).toInt();y0[y]=i.coerceIn(0,mh-1)*mw;y1[y]=(i+1).coerceIn(0,mh-1)*mw;ay[y]=(f-i).toFloat()}
        fun prepare(q:Int){for(i in probabilities.indices)probabilities[i]=probability(masks.get(q*probabilities.size+i))}
        fun sample(x:Int,y:Int):Float{
            val a=probabilities[y0[y]+x0[x]]*(1-ax[x])+probabilities[y0[y]+x1[x]]*ax[x]
            val b=probabilities[y1[y]+x0[x]]*(1-ax[x])+probabilities[y1[y]+x1[x]]*ax[x]
            return a*(1-ay[y])+b*ay[y]
        }
        for(q in candidates){check();prepare(q);for(y in 0 until h){if(y%32==0)check();for(x in 0 until w){
            val i=y*w+x;val p=sample(x,y)*scores[q];if(p>best[i]){best[i]=p;winner[i]=q}
        }}}
        val objects=mutableListOf<MobileMaskCandidate>();val stuff=mutableMapOf<Int,MobileMaskCandidate>()
        for(q in candidates){
            check();prepare(q);val alpha=ByteArray(w*h);var support=0;var won=0;var nonzero=false
            for(y in 0 until h){if(y%32==0)check();for(x in 0 until w){
                val i=y*w+x;val p=sample(x,y)
                if(p*scores[q]>=.5f)support++
                if(winner[i]==q){won++;if(p>.5f){val v=round(((p-.5f)*2f).coerceIn(0f,1f)*255f).toInt();alpha[i]=v.toByte();nonzero=nonzero || v!=0}}
            }}
            if(won==0||support==0||won.toDouble()/support<=.8||!nonzero)continue
            val c=labels[q];val thing=c<=90
            val item=MobileMaskCandidate(c,names.getValue(c),thing,if(thing)q else null,scores[q],listOf(q),alpha,w,h)
            if(thing)objects+=item else{
                val old=stuff[c]
                if(old==null)stuff[c]=item else{
                    for(i in alpha.indices)if((alpha[i].toInt() and 255)>(old.alpha[i].toInt() and 255))old.alpha[i]=alpha[i]
                    stuff[c]=old.copy(confidence=maxOf(old.confidence,item.confidence),queries=old.queries+q)
                }
            }
        }
        return (objects+stuff.values).sortedWith(compareBy<MobileMaskCandidate>{it.isThing}.thenBy{it.categoryId}.thenBy{it.instanceIndex?:-1})
    }
}
