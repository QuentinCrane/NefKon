package io.github.quentincrane.nefkon

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow

/** Foreground visibility is a generation, not just a flag: an old request
 * cannot publish after a hidden/visible cycle even if its pixels are ready. */
internal data class VisualDemand(val visible:Boolean=true,val epoch:Long=0L) {
    fun transition(visible:Boolean):VisualDemand =
        if(this.visible==visible)this else VisualDemand(visible,epoch+1)
    fun accepts(request:VisualDemand):Boolean = visible && this==request
}

/** One monitor covers foreground transition, token reservation and the
 * caller's exclusive-cache publication. Tests exercise this same gate. */
internal class VisualDemandGate(private val monitor:Any=Any()) {
    private val mutableState=MutableStateFlow(VisualDemand())
    val state=mutableState.asStateFlow()
    fun accepts(demand:VisualDemand)=state.value.accepts(demand)
    fun requireCurrent(demand:VisualDemand){if(!accepts(demand))throw CancellationException("visual workspace hidden or superseded")}
    fun transition(visible:Boolean):Boolean=synchronized(monitor){
        val previous=mutableState.value
        val next=previous.transition(visible)
        if(previous==next)false else {mutableState.value=next;true}
    }
    fun request(demand:VisualDemand,startToken:()->Long)=VisualRenderRequest(
        {accepts(demand)},{synchronized(monitor){requireCurrent(demand);startToken()}}
    )
}

internal class VisualRenderRequest(private val wanted:()->Boolean, private val startToken:()->Long) {
    fun ensureCurrent(){if(!wanted())throw CancellationException("visual workspace hidden or superseded")}
    fun begin():Long { ensureCurrent(); return startToken().also{ensureCurrent()} }
}
