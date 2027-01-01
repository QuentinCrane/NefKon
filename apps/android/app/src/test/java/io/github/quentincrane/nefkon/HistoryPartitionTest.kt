package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class HistoryPartitionTest {
    private data class Change(val key:String,val target:Int)
    private fun attempt(items:List<Change>,store:MutableMap<String,Int>,blocked:Set<String>)=
        settleHistory(items){item->
            val before=store[item.key]
            if(before==null)HistoryWrite.Missing
            else if(item.key in blocked)HistoryWrite.Retry
            else {store[item.key]=item.target;HistoryWrite.Applied(Change(item.key,before))}
        }
    @Test fun partialFailureOnlyMovesSuccessfulWritesToOppositeStack(){
        val store=linkedMapOf("a" to 3,"b" to 4,"c" to 5)
        val history=listOf(Change("a",1),Change("b",2),Change("missing",0),Change("c",0))
        val result=attempt(history,store,setOf("b"))
        assertEquals(listOf(Change("a",3),Change("c",5)),result.applied)
        assertEquals(listOf(Change("b",2)),result.retry)
        assertEquals(1,result.missing)
        assertEquals(mapOf("a" to 1,"b" to 4,"c" to 0),store)
        val retry=attempt(result.retry,store,emptySet())
        assertEquals(listOf(Change("b",4)),retry.applied)
        assertEquals(mapOf("a" to 1,"b" to 2,"c" to 0),store)
        val redo=attempt(retry.applied+result.applied,store,emptySet())
        assertEquals(3,redo.applied.size)
        assertEquals(mapOf("a" to 3,"b" to 4,"c" to 5),store)
    }
    @Test fun allFailuresKeepWholeStepRetryable(){
        val store=linkedMapOf("a" to 3,"b" to 4)
        val step=listOf(Change("a",1),Change("b",2))
        val result=attempt(step,store,store.keys)
        assertTrue(result.applied.isEmpty());assertEquals(step,result.retry);assertEquals(0,result.missing)
        assertEquals(mapOf("a" to 3,"b" to 4),store)
    }
    @Test fun missingItemsDoNotBecomeRedoEntries(){
        val store=mutableMapOf<String,Int>()
        val result=attempt(listOf(Change("gone",1)),store,emptySet())
        assertEquals(1,result.missing);assertTrue(result.applied.isEmpty());assertTrue(result.retry.isEmpty())
    }
    @Test fun firstOriginalStateForRepeatedPhotoPreservesOrder(){
        val entries=listOf("a" to Recipe(ev=.25f),"b" to Recipe(ev=.5f),"a" to Recipe(ev=.75f),"c" to Recipe(ev=1f))
        val originals=firstHistoryStates(entries){it.first}
        assertEquals(listOf("a","b","c"),originals.map{it.first})
        assertEquals(.25f,originals[0].second.ev,0f)
        assertEquals(.5f,originals[1].second.ev,0f)
    }
    @Test fun actualMarkPublicationShowsOnlySuccessfulHistoryWrites(){
        val live=linkedMapOf("a" to Mark(stars=5,offline=true),"b" to Mark(stars=4,hasXmp=true),"c" to Mark(stars=3))
        val before=listOf("a" to Mark(stars=1),"b" to Mark(stars=2),"c" to Mark(stars=0))
        val buffer=MarkBatchBuffer()
        val result=settleHistory(before){(key,target)->
            val current=buffer.current(live,key)
            if(current==null)HistoryWrite.Missing
            else if(key=="b")HistoryWrite.Retry
            else {buffer.stage(key,target);HistoryWrite.Applied(key to current)}
        }
        val published=buffer.merge(live)
        assertEquals(1,published.getValue("a").stars);assertTrue(published.getValue("a").offline)
        assertEquals(4,published.getValue("b").stars);assertTrue(published.getValue("b").hasXmp)
        assertEquals(0,published.getValue("c").stars)
        assertEquals(listOf("a","c"),result.applied.map{it.first})
        assertEquals(listOf("b"),result.retry.map{it.first})
    }
}