package io.github.quentincrane.nefkon

/** Bounded pending publication, independent of DB and Compose. Stage only
 * successful writes. The live album remains authoritative for transient
 * offline/XMP flags; pending changes are visible to later operations in
 * this same serial batch even before publication. */
internal class MarkBatchBuffer {
    private val pending=LinkedHashMap<String,Mark>()
    val size get()=pending.size
    fun current(live:Map<String,Mark>,key:String):Mark? {
        val stored=live[key]?:return null
        return pending[key]?.withTransientFlags(stored)?:stored
    }
    fun stage(key:String,mark:Mark){pending[key]=mark}
    fun clear(){pending.clear()}
    /** No mutation of old map or buffer, safe if StateFlow CAS retries. */
    fun merge(live:Map<String,Mark>):Map<String,Mark> {
        var changed:LinkedHashMap<String,Mark>?=null
        for((key,mark) in pending){
            val current=live[key]?:continue
            val next=mark.withTransientFlags(current)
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
private fun Mark.withTransientFlags(current:Mark)=
    if(offline==current.offline && hasXmp==current.hasXmp)this else copy(offline=current.offline,hasXmp=current.hasXmp)