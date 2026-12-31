package io.github.quentincrane.nefkon

import java.io.File

/** Only app-private, immutable staged copies. The caller serializes access. */
internal class StageCache(private val capacity:Int,private val byteLimit:Long) {
    private data class Entry(val file:File,val digest:String,val bytes:Long)
    private val entries=LinkedHashMap<String,Entry>(capacity,.75f,true)
    init { require(capacity in 1..3 && byteLimit>0) }
    fun get(key:String,digest:String):File? {
        val entry=entries[key]?:return null
        if(digest!=entry.digest||!entry.file.isFile||entry.file.length()!=entry.bytes){forget(key);return null}
        return entry.file
    }
    fun put(key:String,file:File,digest:String) {
        require(file.isFile && file.length()>0)
        forget(key)
        entries[key]=Entry(file,digest,file.length())
        // One oversized active source is allowed, as before; never retain another with it.
        while(entries.size>1 && (entries.size>capacity||entries.values.sumOf{it.bytes}>byteLimit)) forget(entries.entries.first().key)
    }
    fun forget(key:String){entries.remove(key)?.file?.delete()}
    fun detach(file:File){entries.entries.removeAll{it.value.file==file}}
    fun clear(){entries.values.forEach{it.file.delete()};entries.clear()}
}

/** Exact previously returned bitmap dimensions; no image content or recipe is retained. */
internal data class PreviewLayout(val source:String,val mode:DevelopMode,val turns:Int,val crop:List<Float>,val straighten:Float,
    val perspective:List<Float>,val distortion:Float,val fit:CameraFitState?,val bypass:Boolean,val cropGroup:Boolean) {
    companion object { fun of(hash:String,mode:DevelopMode,r:Recipe)=PreviewLayout(hash,mode,r.turns,r.crop,r.straighten,r.perspective,r.distortion,r.cameraFit,r.bypass,r.isGroupEnabled(GROUP_CROP)) }
}
internal data class PreviewReport(val width:Int,val height:Int,val status:Int,val needsResize:Boolean) {
    companion object {
        fun fromPacked(packed:Long):PreviewReport? {
            val rect=packed.toInt(); val status=(packed ushr 32).toInt(); val w=rect ushr 16; val h=rect and 65535
            if(w !in 1..1280||h !in 1..1280||(status and 0xffff.inv())!=0||(status and 0x7fff) !in 0..2)return null
            return PreviewReport(w,h,status and 0x7fff,status and 0x8000!=0)
        }
    }
}
