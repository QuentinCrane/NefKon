package io.github.quentincrane.nefkon

import java.util.Base64

/** A per-photo export metadata snapshot stored as an optional append-only
 * field in the existing task options. A null snapshot means a historical
 * queue entry; an empty snapshot intentionally has no XMP. */
internal object QueuedXmpSnapshot {
    private const val INDEX=14
    private const val PREFIX="xmp64-v1:"
    private const val MAX_BYTES=512*1024 // native export JNI boundary
    private const val MAX_ENCODED=((MAX_BYTES+2)/3)*4

    fun capture(values:List<String>):String {
        val normalized=List(xmpFieldLabels.size){values.getOrElse(it){""}}
        val payload=if(normalized.any{it.isNotEmpty()})normalized.joinToString("\u001f") else ""
        checkedBytes(payload)
        return payload
    }

    private fun checkedBytes(payload:String):ByteArray {
        require(payload.isEmpty() || payload.count{it=='\u001f'}==xmpFieldLabels.size-1){"IPTC 元数据格式无效"}
        val bytes=payload.toByteArray(Charsets.UTF_8)
        require(bytes.size<=MAX_BYTES){"IPTC 元数据超过 512 KB"}
        return bytes
    }

    fun append(base:String,payload:String):String {
        require(base.split('\t').size==INDEX)
        return base+"\t"+PREFIX+Base64.getUrlEncoder().withoutPadding().encodeToString(checkedBytes(payload))
    }

    fun decode(raw:String?):String? {
        val stored=raw?.split('\t',limit=INDEX+2)?.getOrNull(INDEX)?.takeIf{it.isNotEmpty()} ?: return null
        require(stored.startsWith(PREFIX)){"不支持的导出任务元数据"}
        val encoded=stored.removePrefix(PREFIX)
        require(encoded.length<=MAX_ENCODED){"IPTC 元数据超过 512 KB"}
        val bytes=Base64.getUrlDecoder().decode(encoded)
        require(bytes.size<=MAX_BYTES){"IPTC 元数据超过 512 KB"}
        val payload=bytes.decodeToString(throwOnInvalidSequence=true)
        checkedBytes(payload)
        return payload
    }

    data class Read(val value:String?,val error:String?=null)
    fun read(raw:String?):Read = try {Read(decode(raw))}
        catch(e:Exception){Read(null,"导出任务的元数据快照损坏，请重新添加该任务")}

    fun resolve(embed:Boolean,snapshot:String?,live:()->List<String>):ByteArray? {
        if(!embed)return null
        val payload=snapshot ?: capture(live())
        return if(payload.isEmpty())null else checkedBytes(payload)
    }
}