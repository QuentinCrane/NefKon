package io.github.quentincrane.nefkon

/** Bounded pending publication, independent of DB and Compose. Stage only
 * successful writes. The live album remains authoritative for transient
 * offline/XMP flags; pending changes are visible to later operations in
 * this same serial batch even before publication. */
internal class MarkBatchBuffer {
    private data class Pending(val mark:Mark,val recipeWritten:Boolean)
    private val pending=LinkedHashMap<String,Pending>()
    val size get()=pending.size
    fun current(live:Map<String,Mark>,key:String):Mark? {
        val stored=live[key]?:return null
        return pending[key]?.let{mergePublishedMark(it.mark,stored,it.recipeWritten)}?:stored
    }
    fun stage(key:String,mark:Mark,recipeWritten:Boolean=true){
        // A later review write in the same pending chunk must not discard
        // an earlier successfully written full recipe.
        pending[key]=Pending(mark,recipeWritten || pending[key]?.recipeWritten==true)
    }
    fun clear(){pending.clear()}
    /** No mutation of old map or buffer, safe if StateFlow CAS retries. */
    fun merge(live:Map<String,Mark>):Map<String,Mark> {
        var changed:LinkedHashMap<String,Mark>?=null
        for((key,staged) in pending){
            val current=live[key]?:continue
            val next=mergePublishedMark(staged.mark,current,staged.recipeWritten)
            if(next==current)continue
            if(changed==null)changed=LinkedHashMap(live)
            changed[key]=next
        }
        return changed?:live
    }
    companion object {
        const val PUBLISH_LIMIT=256
    }
}
