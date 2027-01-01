package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import java.io.File

class MarkBatchBufferTest {
    private fun source(count:Int):Map<String,Mark> {
        val default=shelfDefaultRecipe()
        return (0 until count).associateTo(LinkedHashMap(count)){i->
            "p$i" to Mark(stars=i%5,label=i%10,recipe=default,offline=i%3==0,hasXmp=i%7==0)
        }
    }
    private fun edits(live:Map<String,Mark>,count:Int):List<Pair<String,Mark>> =
        List(count){i->
            val key="p${i*37%live.size}"
            val old=live.getValue(key)
            key to old.copy(stars=(old.stars+1)%6,label=(old.label+1)%10,offline=!old.offline,hasXmp=!old.hasXmp)
        }
    private data class Outcome(val marks:Map<String,Mark>, val publications:Int)
    private fun old(base:Map<String,Mark>,edits:List<Pair<String,Mark>>):Outcome {
        var live=base;var publications=0
        for((k,m) in edits){
            val current=live[k]?:continue
            live=live+(k to m.copy(offline=current.offline,hasXmp=current.hasXmp));publications++
        }
        return Outcome(live,publications)
    }
    private fun candidate(base:Map<String,Mark>,edits:List<Pair<String,Mark>>):Outcome {
        var live=base;var publications=0
        val buffer=MarkBatchBuffer()
        fun flush(){
            val merged=buffer.merge(live)
            if(merged!==live){publications++;live=merged}
            buffer.clear()
        }
        for((k,m) in edits) {
            if(buffer.current(live,k)==null)continue
            buffer.stage(k,m)
            if(buffer.size>=MarkBatchBuffer.PUBLISH_LIMIT)flush()
        }
        flush()
        return Outcome(live,publications)
    }

    @Test fun laterSameBatchEditSeesPendingValueAndCurrentTransientFlags(){
        val buffer=MarkBatchBuffer()
        val base=source(2)
        val before=base.getValue("p0")
        val first=before.copy(stars=3,offline=false,hasXmp=false)
        buffer.stage("p0",first)
        assertEquals(3,buffer.current(base,"p0")!!.stars)
        assertEquals(before.offline,buffer.current(base,"p0")!!.offline)
        val updated=base+("p0" to before.copy(offline=false,hasXmp=true))
        val second=buffer.current(updated,"p0")!!.copy(stars=4)
        buffer.stage("p0",second)
        assertEquals(second,buffer.current(updated,"p0"))
        assertEquals(second,buffer.merge(updated).getValue("p0"))
        assertEquals(1,buffer.size)
    }
    @Test fun noSuccessfulWriteNoMapCopyAndRemovedPhotoNeverResurrects(){
        val buffer=MarkBatchBuffer()
        val base=source(3)
        assertSame(base,buffer.merge(base))
        buffer.stage("p0",base.getValue("p0").copy(stars=5))
        val live=base-"p0"
        assertNull(buffer.current(live,"p0"));assertSame(live,buffer.merge(live))
        buffer.clear();assertSame(base,buffer.merge(base))
    }
    @Test fun failedRowsAreNotPublishedAndPriorMapRemainsImmutable(){
        val live=source(4)
        val buffer=MarkBatchBuffer()
        val success=live.getValue("p1").copy(stars=5)
        val failed=live.getValue("p2")
        buffer.stage("p1",success)
        // p2's DB failure does not call stage.
        val merged=buffer.merge(live)
        assertEquals(success,merged["p1"]);assertEquals(failed,merged["p2"])
        assertNotEquals(success,live["p1"]);assertEquals(live.keys.toList(),merged.keys.toList())
        assertEquals(merged,buffer.merge(live)) // CAS retries must be side-effect free.
    }
    @Test fun exactLargeBatchAndBoundedPublications(){
        val base=source(5000);val changes=edits(base,1000)
        val a=old(base,changes);val b=candidate(base,changes)
        assertEquals(a.marks,b.marks);assertEquals(a.marks.keys.toList(),b.marks.keys.toList())
        assertEquals(1000,a.publications);assertEquals(4,b.publications)
    }
    @Test fun repeatedKeyAndRevertMatchSequentialCopies(){
        val base=source(8)
        val original=base.getValue("p0")
        val changes=listOf("p0" to original.copy(stars=2),"p0" to original,
            "p1" to base.getValue("p1").copy(label=7),"missing" to original)
        val a=old(base,changes);val b=candidate(base,changes)
        assertEquals(a.marks,b.marks);assertEquals(original,b.marks["p0"])
        assertEquals(3,a.publications);assertEquals(1,b.publications)
    }

    /** Optional actual JVM map-allocation/publish stage only. No DB or
     * device FPS/power claim. Compare the entire 50k Mark map each pair. */
    @Test fun actualLargeMarkStageBenchmarkWhenRequested(){
        val dir=System.getenv("NEFKON_MARK_BATCH_BENCH_DIR")?.let(::File)?:return
        dir.mkdirs()
        val base=source(50000)
        val rows=mutableListOf("count,round,variant,elapsed_ms,publications,entries")
        val warm=edits(base,20);assertEquals(old(base,warm).marks,candidate(base,warm).marks)
        for(count in listOf(100,1000)){
            val changes=edits(base,count)
            repeat(3){round->
                fun run(new:Boolean):Outcome{
                    val t=System.nanoTime()
                    val result=if(new)candidate(base,changes)else old(base,changes)
                    val elapsed=(System.nanoTime()-t)/1e6
                    rows+="$count,$round,${if(new)"new"else"old"},$elapsed,${result.publications},${result.marks.size}"
                    assertEquals(if(new)(count+MarkBatchBuffer.PUBLISH_LIMIT-1)/MarkBatchBuffer.PUBLISH_LIMIT else count,result.publications)
                    return result
                }
                val a:Outcome;val b:Outcome
                if(round%2==0){a=run(false);b=run(true)}else{b=run(true);a=run(false)}
                assertEquals(a.marks,b.marks);assertEquals(a.marks.keys.toList(),b.marks.keys.toList())
            }
        }
        File(dir,"mark-batch-stage.csv").writeText(rows.joinToString("\n")+"\n")
    }
}