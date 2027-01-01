package io.github.quentincrane.nefkon

import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest

internal const val MAX_STUDIO_STREAM_BYTES=512L*1024*1024

/** One bounded read loop for both verification and copied bytes. The caller
 * owns both streams and any fsync/publication; the SHA covers exactly the bytes
 * handed to the output, not a separate previous pass over the source. */
internal fun streamSha256(input:InputStream,output:OutputStream?=null,checkActive:()->Unit={}):String {
    val hash=MessageDigest.getInstance("SHA-256")
    val block=ByteArray(131072)
    var size=0L
    while(true) {
        checkActive()
        var n=input.read(block)
        if(n<0)break
        if(n==0) {
            val single=input.read()
            if(single<0)break
            block[0]=single.toByte();n=1
        }
        size+=n
        check(size<=MAX_STUDIO_STREAM_BYTES){"文件不能超过 512 MB"}
        hash.update(block,0,n);output?.write(block,0,n)
    }
    check(size>0){"文件为空"}
    checkActive()
    return hash.digest().joinToString(""){"%02x".format(it)}
}

/** Owned per export attempt. Fresh publication computes the local hash while
 * copying; recovery only reads the source separately when needed. It still
 * verifies the destination by an independent provider read before success. */
internal class ExportStreamVerification(private val openSource:()->InputStream) {
    private var known:String?=null
    fun expectedHash():String=known ?: openSource().use{streamSha256(it)}.also{known=it}
    fun copyTo(output:OutputStream):String {
        val before=known
        val copied=openSource().use{streamSha256(it,output)}
        check(before==null || copied==before){"导出缓存内容已变化"}
        known=copied
        return copied
    }
}