package io.github.quentincrane.nefkon

import android.content.Context
import android.graphics.Bitmap
import android.os.ParcelFileDescriptor
import org.json.JSONObject
import java.io.File

/** Compare actual JNI decode and cached neutral preview on a synthetic small JPEG. */
internal object NeutralRasterPreviewDeviceProbe {
    fun run(context:Context):JSONObject {
        val dir=java.nio.file.Files.createTempDirectory(context.cacheDir.toPath(),"neutral-raster-").toFile()
        val source=File(dir,"synthetic.jpg")
        val w=771;val h=513
        val seed=Bitmap.createBitmap(IntArray(w*h){i->
            val x=i%w;val y=i/w
            0xff000000.toInt() or (((x*3+y*7) and 255) shl 16) or (((x*5+y*11) and 255) shl 8) or ((x xor y) and 255)
        },w,h,Bitmap.Config.ARGB_8888)
        val reference=Bitmap.createBitmap(w,h,Bitmap.Config.ARGB_8888)
        val preview=Bitmap.createBitmap(w,h,Bitmap.Config.ARGB_8888)
        try {
            source.outputStream().use{check(seed.compress(Bitmap.CompressFormat.JPEG,96,it))}
            val sha=source.inputStream().use{digest(it)}
            val hash=sourceDigest(sha)
            val root=dir.absolutePath.toByteArray(Charsets.UTF_8)
            val expected=IntArray(w*h);val actual=IntArray(w*h)
            // Fresh descriptor for the direct raster decoder and actual prepared source.
            ParcelFileDescriptor.open(source,ParcelFileDescriptor.MODE_READ_ONLY).use{fd->
                check(Native.decode(fd.fd,reference,3)==((w shl 16) or h))
            }
            reference.getPixels(expected,0,w,0,0,w,h)
            ParcelFileDescriptor.open(source,ParcelFileDescriptor.MODE_READ_ONLY).use{fd->
                val token=Native.cancelDevelop()
                fun render(recipe:Recipe,tk:Long):Long=Native.developTomlMasks(fd.fd,hash,preview,recipe.toToml().toByteArray(),-1,2,0,1280,0,tk,root)
                repeat(3) {
                    for(recipe in listOf(Recipe(),Recipe(bypass=true,ev=.7f,turns=1))) {
                        val report=checkNotNull(PreviewReport.fromPacked(render(recipe,token)))
                        check(report.width==w && report.height==h && !report.needsResize)
                        preview.getPixels(actual,0,w,0,0,w,h)
                        check(expected.contentEquals(actual))
                    }
                }
                val fresh=Native.cancelDevelop()
                check(render(Recipe(),token)==PreviewReport.CANCELLED)
                check(PreviewReport.fromPacked(render(Recipe(),fresh))?.width==w)
                check(source.inputStream().use{digest(it)}==sha)
                return JSONObject().put("neutral_exact",true).put("bypass_exact",true).put("repeated_frames",6).put("stale_cancel",true).put("source_sha256",sha)
            }
        }finally{seed.recycle();reference.recycle();preview.recycle();Native.cancelDevelop();source.delete();dir.delete()}
    }
}
