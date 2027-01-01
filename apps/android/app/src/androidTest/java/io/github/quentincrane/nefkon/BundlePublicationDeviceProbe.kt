package io.github.quentincrane.nefkon

import android.content.Context
import android.net.Uri
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import java.util.concurrent.CancellationException
import org.json.JSONObject

/** Actual local ContentResolver file URI publication, no external photos or preferences. */
internal object BundlePublicationDeviceProbe {
    fun run(context:Context):JSONObject {
        val src=File.createTempFile("bundle-probe-src-", ".zip",context.cacheDir)
        val dst=File.createTempFile("bundle-probe-dst-", ".zip",context.cacheDir)
        val uri=Uri.fromFile(dst)
        val resolver=context.contentResolver
        try{
            ZipOutputStream(src.outputStream()).use{z->
                z.putNextEntry(ZipEntry("manifest.json"));z.write("""{"version":2,"photos":[]}""".toByteArray());z.closeEntry()
                z.putNextEntry(ZipEntry("README.txt"));z.write(ByteArray(400000){(it*31).toByte()});z.closeEntry()
            }
            val expected=src.inputStream().use{streamSha256(it)}
            val result=publishVerifiedBundle(src,{resolver.openOutputStream(uri,"wt")},{resolver.openInputStream(uri)})
            check(result==expected && dst.length()==src.length())
            check(resolver.openInputStream(uri)!!.use{readBundleZipEntries(it)}.keys==setOf("manifest.json","README.txt"))
            val before=dst.readBytes()
            check(runCatching{publishVerifiedBundle(src,{resolver.openOutputStream(uri,"wt")},{resolver.openInputStream(uri)}){throw CancellationException()}}.exceptionOrNull() is CancellationException)
            check(before.contentEquals(dst.readBytes()))
            return JSONObject().put("sha256",result).put("bytes",src.length()).put("preflight_cancel_preserved",true)
        }finally{src.delete();dst.delete()}
    }
}
