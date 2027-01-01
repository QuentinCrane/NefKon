package io.github.quentincrane.nefkon

import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.io.ByteArrayOutputStream
import java.io.InputStream

/** At most one scanning job may be inside the provider/catalog pipeline. A blocked stale
 * query can only signal its own cancellation token, and the next scan enters after it exits. */
internal class GalleryScanOwner {
    private val gate=Mutex()
    suspend fun <T> run(work:suspend ()->T):T=gate.withLock {
        currentCoroutineContext().ensureActive()
        work()
    }
    suspend fun <T> run(cancel:()->Unit,work:()->T):T=run { scopedGalleryScanRun(cancel,work) }
}

internal suspend fun <T> scopedGalleryScanRun(cancel:()->Unit,work:()->T):T=scopedNativeRun(1L,{cancel()},work)

/** Reads at most max+1 bytes even when a provider omits/understates the advertised size. */
internal fun readBoundedScanPayload(input:InputStream,max:Int,checkActive:()->Unit={}):ByteArray? {
    require(max in 1 until Int.MAX_VALUE)
    val output=ByteArrayOutputStream(minOf(8192,max))
    val block=ByteArray(minOf(8192,max+1))
    var remaining=max+1
    while(remaining>0){
        checkActive()
        val n=input.read(block,0,minOf(block.size,remaining))
        if(n<0)break
        if(n==0){
            val byte=input.read()
            if(byte<0)break
            if(output.size()==max){checkActive();return null}
            output.write(byte);remaining--
        }else{
            if(n>max-output.size()){checkActive();return null}
            output.write(block,0,n);remaining-=n
        }
    }
    checkActive()
    return if(output.size() in 1..max)output.toByteArray() else null
}