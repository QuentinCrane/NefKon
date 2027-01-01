package io.github.quentincrane.nefkon

import android.content.Context
import android.graphics.Bitmap
import android.os.ParcelFileDescriptor
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest
import kotlin.math.floor

/** Opt-in isolated JNI coverage QA; requires no model or user photo. */
internal object MaskLayerOverlayDeviceProbe {
    private fun hash(bytes:ByteArray)=MessageDigest.getInstance("SHA-256").digest(bytes).joinToString(""){"%02x".format(it.toInt() and 255)}
    private fun Bitmap.codes()=IntArray(width*height).also{getPixels(it,0,width,0,0,width,height)}
    fun run(context:Context,raw:String?):JSONObject {
        val dir=File(context.cacheDir,"layer-overlay-probe").apply{mkdirs()}
        val file=File.createTempFile("overlay-",".png",dir)
        val source=Bitmap.createBitmap(IntArray(96*64){ i -> (0xff000000.toInt()) or ((i%96*255/95) shl 16) or ((i/96*255/63) shl 8) or 90 },96,64,Bitmap.Config.ARGB_8888)
        try { file.outputStream().use{check(source.compress(Bitmap.CompressFormat.PNG,100,it))} } finally { source.recycle() }
        val records=JSONArray()
        try {
            val input=mutableListOf(file)
            if(raw!=null) {
                require(raw.matches(Regex("[A-Za-z0-9_-]+\\.(NEF|NRW|nef|nrw)")))
                val fixture=File(context.filesDir,"smart-mask-benchmark/$raw")
                require(fixture.isFile);input+=fixture
            }
            val (layer,first)=DesktopMaskStack().addManual(ManualMaskGeometry(ManualMaskKind.Linear,
                start=MaskPoint(.1f,.5f),end=MaskPoint(.85f,.5f)))
            val (_,stack)=first.addManual(ManualMaskGeometry(ManualMaskKind.Radial,start=MaskPoint(.7f,.55f),radiusX=.2f,radiusY=.25f),layer,MaskCombine.Subtract)
            val recipe=Recipe(maskStack=stack.updateLayer(layer,stack.layers[layer].copy(ev=.75f)))
            val strength=recipe.copy(maskStack=stack.updateLayer(layer,stack.layers[layer].copy(ev=2f,saturation=.4f)))
            val transformed=recipe.copy(turns=1,crop=listOf(.1f,.125f,.15f,.2f))
            for(src in input) {
                val sha=src.inputStream().use{digest(it)}
                val srcHash=sourceDigest(sha)
                val maskRoot=dir.absolutePath.toByteArray(Charsets.UTF_8)
                ParcelFileDescriptor.open(src,ParcelFileDescriptor.MODE_READ_ONLY).use { fd ->
                    fun alpha(edit:Recipe,token:Long):ByteArray?=Native.maskLayerAlpha(fd.fd,srcHash,edit.toToml().toByteArray(Charsets.UTF_8),0,token,1,512,layer,maskRoot)
                    fun capture(edit:Recipe,token:Long):Bitmap {
                        var bmp=Bitmap.createBitmap(512,512,Bitmap.Config.ARGB_8888)
                        fun render()=checkNotNull(PreviewReport.fromPacked(Native.developTomlMasks(fd.fd,srcHash,bmp,
                            edit.toToml().toByteArray(Charsets.UTF_8),-1,1,0,512,0,token,maskRoot)))
                        try {
                            var info=render()
                            if(info.needsResize){bmp.recycle();bmp=Bitmap.createBitmap(info.width,info.height,Bitmap.Config.ARGB_8888);info=render()}
                            check(!info.needsResize)
                            return Bitmap.createBitmap(bmp,0,0,info.width,info.height).also{if(it!==bmp)bmp.recycle()}
                        }catch(t:Throwable){if(!bmp.isRecycled)bmp.recycle();throw t}
                    }
                    val mainToken=Native.cancelDevelop()
                    val bitmap=capture(recipe,mainToken)
                    try {
                        val photoBefore=bitmap.codes()
                        val token=Native.cancelMaskOverlay()
                        val plain=checkNotNull(alpha(recipe,token));val plane=checkNotNull(MaskLayerPlane.parse(plain))
                        check(plane.width==bitmap.width && plane.height==bitmap.height)
                        check(plain.contentEquals(alpha(strength,token)))
                        check(plain.contentEquals(alpha(maskCoverageRecipe(recipe),token)))
                        val disabled=recipe.copy(maskStack=recipe.maskStack.updateLayer(layer,recipe.maskStack.layers[layer].copy(disabled=true)))
                        check(alpha(disabled,token)==null)
                        check(photoBefore.contentEquals(bitmap.codes()))
                        val next=Native.cancelMaskOverlay();check(alpha(recipe,token)==null)
                        check(plain.contentEquals(alpha(recipe,next)))
                        // Overlay cancellation must not invalidate the foreground token.
                        val same=capture(recipe,mainToken)
                        try{check(photoBefore.contentEquals(same.codes()))}finally{same.recycle()}
                        val changed=capture(transformed,Native.cancelDevelop())
                        try {
                            val rotated=checkNotNull(alpha(transformed,Native.cancelMaskOverlay()))
                            val t=checkNotNull(MaskLayerPlane.parse(rotated))
                            check(t.width==changed.width && t.height==changed.height)
                            val rw=plane.height;val rh=plane.width
                            val x=floor((rw*.1f).toDouble()).toInt();val y=floor((rh*.125f).toDouble()).toInt()
                            val w=rw-x-floor((rw*.15f).toDouble()).toInt();val h=rh-y-floor((rh*.2f).toDouble()).toInt()
                            check(t.width==w && t.height==h)
                            for(yy in 0 until h)for(xx in 0 until w) {
                                val sx=y+yy;val sy=plane.height-1-(x+xx)
                                check(rotated[8+yy*w+xx]==plain[8+sy*plane.width+sx]) { "rotated coverage coordinate mismatch" }
                            }
                            records.put(JSONObject().put("fixture",src.name).put("width",plane.width).put("height",plane.height)
                                .put("transformed_width",w).put("transformed_height",h).put("coverage_sha256",hash(plain))
                                .put("transformed_sha256",hash(rotated)).put("strength_reuse_exact",true).put("foreground_token_preserved",true)
                                .put("cancel_rejected",true).put("coordinates_exact",true))
                        }finally{changed.recycle()}
                    }finally{bitmap.recycle()}
                }
                check(src.inputStream().use{digest(it)}==sha)
            }
            return JSONObject().put("runs",records).put("source_unchanged",true)
        }finally {Native.cancelMaskOverlay();Native.cancelDevelop();file.delete()}
    }
}
