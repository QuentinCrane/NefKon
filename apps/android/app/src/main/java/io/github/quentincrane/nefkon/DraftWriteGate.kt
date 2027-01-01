package io.github.quentincrane.nefkon

/**
 * Debounced draft serialization can outlive coroutine cancellation. Assign a
 * generation to each intended state before starting that work; only the latest
 * generation may publish. Encoding stays outside this short publication lock.
 */
internal class DraftWriteGate {
    private val lock=Any()
    private var generation=0L
    private var published=Long.MIN_VALUE

    fun advance():Long=synchronized(lock){++generation}
    fun isCurrent(token:Long):Boolean=synchronized(lock){token==generation && token!=published}

    /** Serializes only the final preference mutation, never expensive encoding.
     * A newer clear/flush waits for a publication already underway, then wins. */
    fun publish(token:Long,write:()->Unit):Boolean=synchronized(lock){
        if(token!=generation || token==published)return@synchronized false
        write()
        published=token
        true
    }
}
