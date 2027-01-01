package io.github.quentincrane.nefkon

import android.content.Context
import android.graphics.Bitmap
import android.os.ParcelFileDescriptor
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest

/** Explicit, opt-in JNI probe on a test device. Synthetic high-contrast photo
 * plus optional caller-provided cloned RAW; requires no AI model. */
internal object AutoToneDeviceProbe {
    private fun Bitmap.codes()=IntArray(width*height).also{getPixels(it,0,width,0,0,width,height)}
    private fun hash(codes:IntArray):String {
        val md=MessageDigest.getInstance("SHA-256")
        for(code in codes)for(shift in listOf(24,16,8,0))md.update((code ushr shift).toByte())
        return md.digest().joinToString(""){"%02x".format(it.toInt() and 255)}
    }
    fun run(context:Context,raw:String?):JSONObject {
        val dir=File(context.cacheDir,"auto-tone-probe").apply{mkdirs()}
        val fixture=File.createTempFile("tone-",".png",dir)
        val palette=intArrayOf(0xff080808.toInt(),0xff803020.toInt(),0xff207030.toInt(),0xff2050b0.toInt(),
            0xff808080.toInt(),0xffe8c035.toInt(),0xffe0e0e0.toInt(),0xfffafafa.toInt())
        val synthetic=Bitmap.createBitmap(IntArray(256*128){palette[(it%256)/32]},256,128,Bitmap.Config.ARGB_8888)
        try{fixture.outputStream().use{check(synthetic.compress(Bitmap.CompressFormat.PNG,100,it))}}finally{synthetic.recycle()}
        val inputs=mutableListOf(fixture)
        if(raw!=null){
            require(raw.matches(Regex("[A-Za-z0-9_-]+\\.(NEF|NRW|nef|nrw)")))
            val candidate=File(context.filesDir,"smart-mask-benchmark/$raw")
            require(candidate.isFile);inputs+=candidate
        }
        val report=JSONArray()
        try {
            for(src in inputs){
                val sha=src.inputStream().use{digest(it)}
                val digest=sourceDigest(sha)
                val root=dir.absolutePath.toByteArray(Charsets.UTF_8)
                ParcelFileDescriptor.open(src,ParcelFileDescriptor.MODE_READ_ONLY).use { fd ->
                    fun canonical(edit:Recipe)=Recipe.parseDocument(checkNotNull(Native.normalizeRecipe(edit.toToml().toByteArray())).toString(Charsets.UTF_8)).recipe
                    fun recommendation(edit:Recipe):Recipe?{
                        val token=Native.cancelAutoTone()
                        val wire=Native.recommendAutoTone(fd.fd,digest,edit.toToml().toByteArray(),0,token,1,512)?:return null
                        val after=Recipe.parseDocument(wire.toString(Charsets.UTF_8)).recipe
                        return AutoToneMerge.merge(edit,canonical(edit),after)
                    }
                    fun pixels(edit:Recipe):IntArray {
                        val token=Native.cancelDevelop()
                        var bitmap=Bitmap.createBitmap(512,512,Bitmap.Config.ARGB_8888)
                        fun draw()=checkNotNull(PreviewReport.fromPacked(Native.developTomlMasks(fd.fd,digest,bitmap,
                            edit.toToml().toByteArray(),-1,1,0,512,0,token,root)))
                        try{
                            var info=draw()
                            if(info.needsResize){bitmap.recycle();bitmap=Bitmap.createBitmap(info.width,info.height,Bitmap.Config.ARGB_8888);info=draw()}
                            check(!info.needsResize)
                            val cropped=Bitmap.createBitmap(bitmap,0,0,info.width,info.height)
                            try{return cropped.codes()}finally{if(cropped!==bitmap)cropped.recycle()}
                        }finally{if(!bitmap.isRecycled)bitmap.recycle()}
                    }
                    val neutral=Recipe(warmth=.13f)
                    val a=checkNotNull(recommendation(neutral))
                    val b=checkNotNull(recommendation(neutral.copy(ev=.6f,shadows=.7f,highlights=-.4f,contrast=.3f)))
                    check(a==b){"Auto must not accumulate prior slider values"}
                    val blocked=Native.recommendAutoTone(fd.fd,digest,neutral.copy(bypass=true).toToml().toByteArray(),0,Native.cancelAutoTone(),1,512)
                    check(blocked==null)
                    val stale=Native.cancelAutoTone();Native.cancelAutoTone()
                    check(Native.recommendAutoTone(fd.fd,digest,neutral.toToml().toByteArray(),0,stale,1,512)==null)
                    val color=pixels(neutral)
                    val mono=neutral.copy(monochrome=true)
                    val gray=pixels(mono)
                    check(gray.all{(it ushr 16 and 255)==(it ushr 8 and 255) && (it ushr 8 and 255)==(it and 255)})
                    check(!gray.contentEquals(color))
                    val mixed=pixels(mono.setBwMix(0,1f))
                    if(src==fixture)check(!mixed.contentEquals(gray))
                    check(pixels(mono.setBwMix(0,1f).copy(monochrome=false)).contentEquals(color))
                    check(!pixels(neutral.setDynamicTone(1f)).contentEquals(color))
                    check(pixels(neutral.setDynamicTone(0f)).contentEquals(color))
                    if(src!=fixture){
                        val adl=neutral.copy(nativeAdl=3)
                        check(pixels(adl).contentEquals(pixels(adl.copy(dynamicTone=.5f))))
                        check(!pixels(adl.setDynamicTone(.5f)).contentEquals(pixels(adl.setDynamicTone(0f))))
                    }
                    report.put(JSONObject().put("source",if(src==fixture)"synthetic" else "isolated RAW")
                        .put("auto_repeat_exact",true).put("cancel_and_bypass",true).put("color_sha256",hash(color))
                        .put("mono_sha256",hash(gray)).put("mix_sha256",hash(mixed)).put("dynamic_changed",true))
                }
                check(src.inputStream().use{digest(it)}==sha)
            }
        }finally{fixture.delete()}
        return JSONObject().put("checks",report)
    }
}
