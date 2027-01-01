package io.github.quentincrane.nefkon

import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.util.zip.ZipInputStream

/** Read every entry through the same decompressed-byte budget, even entries skipped
 * due to directories or invalid paths. No entry is extracted to a filesystem. */
internal fun readBundleZipEntries(input:InputStream,maxEntries:Int=4096,maxBytes:Long=128L*1024*1024,checkActive:()->Unit={}):Map<String,ByteArray> {
    require(maxEntries in 1..4096 && maxBytes in 1..128L*1024*1024)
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
            val limit=if(name=="manifest.json")8*1024*1024 else if(name.endsWith(".nkmask"))MaskEnvelope.MAX_BYTES else 4*1024*1024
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