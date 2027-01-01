package io.github.quentincrane.nefkon

/** The embedded preview prefetch is optional: only a fully ready, idle
 * single-photo editor can schedule it. */
internal object NeighborPrefetchPolicy {
    fun eligible(ready:Boolean,dirty:Boolean,single:Boolean,detail:Boolean,coolingCount:Int):Boolean =
        ready && !dirty && single && !detail && coolingCount>0
    fun <T> targets(sequence:List<T>,index:Int,count:Int):List<T> {
        if(index !in sequence.indices || count<=0)return emptyList()
        return buildList {
            sequence.getOrNull(index+1)?.let(::add)
            if(size<count)sequence.getOrNull(index-1)?.let(::add)
        }
    }
}

internal data class NeighborPrefetchDemand(val generation:Long,val photoKey:String) {
    fun allows(currentGeneration:Long,currentKey:String?,baseKey:String?,count:Int,ordinal:Int,visible:Boolean):Boolean =
        generation==currentGeneration && photoKey==currentKey && baseKey==null &&
            ordinal in 0 until count && visible
}

/** A freshly decoded resource belongs to its caller until the cache/publication
 * check succeeds. A rejected/throwing publish must release exactly once. */
internal inline fun <T:Any> publishExclusiveVisual(value:T,dispose:(T)->Unit,publish:(T)->Boolean):T? {
    var published=false
    try {
        published=publish(value)
        return value.takeIf{published}
    }finally{if(!published)dispose(value)}
}
