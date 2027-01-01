package io.github.quentincrane.nefkon

import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.util.zip.ZipInputStream

internal const val MAX_BUNDLE_ENTRIES=4096
internal const val MAX_BUNDLE_BYTES=128L*1024*1024
internal fun bundleEntryLimit(name:String):Int = when {
    name=="manifest.json" -> 8*1024*1024
    name.endsWith(".nkmask") -> MaskEnvelope.MAX_BYTES
    else -> 4*1024*1024
}

/** A self-authored archive respects the same limits as its reader before publication. */
internal class BundleWriteBudget(private val countLimit:Int=MAX_BUNDLE_ENTRIES,private val bytesLimit:Long=MAX_BUNDLE_BYTES) {
    init { require(countLimit in 1..MAX_BUNDLE_ENTRIES && bytesLimit in 1..MAX_BUNDLE_BYTES) }
    private var count=0
    private var bytes=0L
    fun add(path:String,size:Int) {
        require(count<countLimit){"配方包条目过多，请分批导出"}
        require(size>=0 && size<=bundleEntryLimit(path)){"配方包单个文件超过容量限制"}
        require(size<=bytesLimit-bytes){"配方包超过容量限制，请分批导出"}
        count++
        bytes+=size
    }
}

/** Read every entry through the same decompressed-byte budget, even entries skipped
 * due to directories or invalid paths. No entry is extracted to a filesystem. */
internal fun readBundleZipEntries(input:InputStream,maxEntries:Int=MAX_BUNDLE_ENTRIES,maxBytes:Long=MAX_BUNDLE_BYTES,checkActive:()->Unit={}):Map<String,ByteArray> {
    require(maxEntries in 1..MAX_BUNDLE_ENTRIES && maxBytes in 1..MAX_BUNDLE_BYTES)
    val files=HashMap<String,ByteArray>()
    var packageBytes=0L
    ZipInputStream(input.buffered()).use{zip->
        val buf=ByteArray(8192)
        var count=0
        while(true){
            checkActive()
            val entry=zip.nextEntry?:break
            require(++count<=maxEntries){"配方包条目过多"}
            val name=entry.name.replace('\\','/').trimStart('/')
            val keep=!entry.isDirectory&&name.split('/').none{it==".."||it.isBlank()}
            val out=if(keep)ByteArrayOutputStream() else null
            val limit=bundleEntryLimit(name)
            var total=0L
            while(true){
                checkActive()
                var n=zip.read(buf)
                if(n<0)break
                if(n==0){val byte=zip.read();if(byte<0)break;buf[0]=byte.toByte();n=1}
                require(n<=maxBytes-packageBytes){"配方包解压数据超过容量限制"}
                require(n<=limit-total){"配方包单个文件超过容量限制"}
                total+=n;packageBytes+=n
                out?.write(buf,0,n)
            }
            if(out!=null)check(files.put(name,out.toByteArray())==null){"配方包存在重复条目"}
            zip.closeEntry()
        }
    }
    checkActive()
    return files
}