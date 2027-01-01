package io.github.quentincrane.nefkon

/** A single-owner resource crossing an awaited dispatcher or UI handoff.
 * Only never-published resources are released, including prompt cancellation.
 * Publication transfers ownership; shared visual/cache resources never enter. */
internal class UnpublishedResource<T:Any>(private val dispose:(T)->Unit) {
    private var pending:T?=null
    fun hold(value:T) { check(pending==null);pending=value }
    fun published(){pending=null}
    fun close(){val value=pending;pending=null;value?.let(dispose)}
}
