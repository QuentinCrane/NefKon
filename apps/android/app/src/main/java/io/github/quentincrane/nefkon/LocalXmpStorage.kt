package io.github.quentincrane.nefkon

/** Local XMP fields may be larger than Android's CursorWindow; project only the flag
 * for catalog rows and read one explicitly bounded value for the metadata editor. */
internal object LocalXmpStorage {
    const val MAX_BYTES=4*1024*1024
    const val SHELF_FLAG="COALESCE(length(CAST(replace(xmp,char(31),'') AS BLOB))>0,0)"
    const val READ="SELECT CASE WHEN xmp IS NULL THEN '0' WHEN length(CAST(xmp AS BLOB))>$MAX_BYTES THEN '2' ELSE '1'||xmp END FROM photos WHERE k=?"
    class Invalid(message:String):IllegalArgumentException(message)

    fun encode(values:List<String>):String? {
        val normalized=List(xmpFieldLabels.size){values.getOrElse(it){""}}
        if(normalized.none{it.isNotEmpty()})return null
        var bytes=normalized.size-1
        for(value in normalized){
            if(value.length>MAX_BYTES)throw Invalid("XMP 元数据超过 4 MiB")
            if('\u001f' in value)throw Invalid("XMP 字段含有不支持的分隔符")
            val n=value.toByteArray(Charsets.UTF_8).size
            if(n>MAX_BYTES-bytes)throw Invalid("XMP 元数据超过 4 MiB")
            bytes+=n
        }
        return normalized.joinToString("\u001f")
    }
    /** Marker distinguishes a null/missing row, exact historical text, and an oversized
     * record which is never truncated or silently replaced. */
    fun decode(result:String?):List<String> {
        if(result==null||result=="0")return List(xmpFieldLabels.size){""}
        if(result=="2")throw Invalid("XMP 元数据超过 4 MiB，原记录已保留")
        check(result.startsWith('1')) { "Invalid metadata query result" }
        val parts=result.substring(1).split('\u001f',limit=xmpFieldLabels.size+1)
        return List(xmpFieldLabels.size){parts.getOrElse(it){""}}
    }
}