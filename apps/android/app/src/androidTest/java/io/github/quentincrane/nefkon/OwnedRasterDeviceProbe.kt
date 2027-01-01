package io.github.quentincrane.nefkon

import android.content.Context
import android.graphics.Bitmap
import android.os.ParcelFileDescriptor
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest

/** Optional actual JNI probe on a phone. No user photo, model, or external path. */
internal object OwnedRasterDeviceProbe {
    fun run(context:Context):JSONObject {
        val dir=java.nio.file.Files.createTempDirectory(context.cacheDir.toPath(),"owned-raster-").toFile()
        val source=File(dir,"synthetic.jpg")
        val out=File(dir,"full-edited.tif")
        val w=1600;val h=1000
        val seed=Bitmap.createBitmap(IntArray(w*h){i->
            val x=i%w;val y=i/w
            (0xff000000.toInt() or (((x*3+y*7) and 255) shl 16) or (((x*5+y*11) and 255) shl 8) or ((x xor y) and 255))
        },w,h,Bitmap.Config.ARGB_8888)
        try {
            source.outputStream().use{check(seed.compress(Bitmap.CompressFormat.JPEG,96,it))}
            seed.recycle()
            val sha=source.inputStream().use{digest(it)}
            val hash=sourceDigest(sha)
            val maskRoot=dir.absolutePath.toByteArray(Charsets.UTF_8)
            val full=Bitmap.createBitmap(w,h,Bitmap.Config.ARGB_8888)
            val detail=Bitmap.createBitmap(1280,h,Bitmap.Config.ARGB_8888)
            val a=IntArray(1280*h);val b=IntArray(1280*h)
            fun checkCrop(expectedX:Int) {
                full.getPixels(a,0,1280,expectedX,0,1280,h)
                detail.getPixels(b,0,1280,0,0,1280,h)
                check(a.contentEquals(b)){"native detail output differs from full exact crop"}
            }
            fun hashPixels(p:IntArray):String {
                val md=MessageDigest.getInstance("SHA-256")
                val buf=ByteArray(4096);var pos=0
                for(v in p){buf[pos++]=(v ushr 24).toByte();buf[pos++]=(v ushr 16).toByte();buf[pos++]=(v ushr 8).toByte();buf[pos++]=v.toByte();if(pos==buf.size){md.update(buf);pos=0}}
                if(pos>0)md.update(buf,0,pos)
                return md.digest().joinToString(""){"%02x".format(it.toInt() and 255)}
            }
            ParcelFileDescriptor.open(source,ParcelFileDescriptor.MODE_READ_ONLY).use { fd ->
                val neutral=Recipe().toToml().toByteArray(Charsets.UTF_8)
                val edited=Recipe(ev=.4f,contrast=.2f,saturation=.1f).toToml().toByteArray(Charsets.UTF_8)
                fun capture(recipe:ByteArray,arg:Int,token:Long):Long=
                    Native.developTomlMasks(fd.fd,hash,detail,recipe,-2,arg,0,1280,0,token,maskRoot)
                fun valid(result:Long){val report=checkNotNull(PreviewReport.fromPacked(result));check(report.width==1280&&report.height==h&&!report.needsResize)}
                try {
                    check(Native.decode(fd.fd,full,3)==((w shl 16) or h))
                    val token=Native.cancelDevelop()
                    valid(capture(neutral,(5000 shl 16) or 5000,token));checkCrop(160)
                    val center=hashPixels(b)
                    valid(capture(neutral,(10000 shl 16) or 10000,token));checkCrop(320)
                    val edge=hashPixels(b)
                    val next=Native.cancelDevelop();check(capture(neutral,0,token)==PreviewReport.CANCELLED)
                    ParcelFileDescriptor.open(out,ParcelFileDescriptor.MODE_CREATE or ParcelFileDescriptor.MODE_TRUNCATE or ParcelFileDescriptor.MODE_READ_WRITE).use{dst ->
                        check(Native.exportTomlMasks(fd.fd,dst.fd,edited,null,3,95,0,0,0,0,0,0,null,maskRoot,hash)==1)
                    }
                    ParcelFileDescriptor.open(out,ParcelFileDescriptor.MODE_READ_ONLY).use{tf->check(Native.decode(tf.fd,full,3)==((w shl 16) or h))}
                    valid(capture(edited,(5000 shl 16) or 5000,next));checkCrop(160)
                    val adjusted=hashPixels(b)
                    check(source.inputStream().use{digest(it)}==sha)
                    return JSONObject().put("neutral_center_sha256",center).put("neutral_edge_sha256",edge)
                        .put("edited_detail_sha256",adjusted).put("source_sha256",sha).put("exact_full_crop",true).put("stale_cancel",true)
                }finally{full.recycle();detail.recycle();Native.cancelDevelop()}
            }
        }finally{if(!seed.isRecycled)seed.recycle();source.delete();out.delete();dir.delete()}
    }
}
