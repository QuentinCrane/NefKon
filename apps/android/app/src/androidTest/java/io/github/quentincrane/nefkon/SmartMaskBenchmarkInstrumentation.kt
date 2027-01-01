package io.github.quentincrane.nefkon

import android.app.Activity
import android.app.Instrumentation
import android.graphics.BitmapFactory
import android.os.Bundle
import android.os.SystemClock
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.cancelAndJoin
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest

/** Explicit isolated debug instrumentation; no test entry point in the production APK. */
class SmartMaskBenchmarkInstrumentation : Instrumentation() {
    private lateinit var args: Bundle
    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        args = arguments ?: Bundle()
        start()
    }

    private fun hash(bytes:ByteArray):String =
        MessageDigest.getInstance("SHA-256").digest(bytes).joinToString(""){"%02x".format(it.toInt() and 255)}

    private fun memoryKb(field:String):Long? =
        runCatching {
            File("/proc/self/status").useLines { lines ->
                lines.firstOrNull { it.startsWith("$field:") }?.substringAfter(':')?.trim()?.substringBefore(' ')?.toLong()
            }
        }.getOrNull()

    override fun onStart() {
        val bundle = Bundle()
        try {
            if(args.getString("mode")=="preset_page") {
                val result=PresetPageDeviceProbe.run(this)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="handoff_rows") {
                val result=HandoffRowsDeviceProbe.run(targetContext)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="bundle_zip_index") {
                val result=BundleIndexDeviceProbe.run()
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="xmp_projection") {
                val result=XmpProjectionDeviceProbe.run(targetContext)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="incremental_gallery") {
                val result=IncrementalGalleryDeviceProbe.run(targetContext)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="scoped_mark_write") {
                val result=ScopedMarkWriteDeviceProbe.run(targetContext)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="history_partial") {
                val result=HistoryPartitionDeviceProbe.run(targetContext)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="queue_xmp_snapshot") {
                val result=QueuedXmpDeviceProbe.run(targetContext)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="preset_write") {
                val result=PresetWriteDeviceProbe.run(targetContext)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="export_dialog") {
                val result=ExportDialogDeviceProbe.run(this)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="neutral_raster_preview") {
                val result=NeutralRasterPreviewDeviceProbe.run(targetContext)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="visual_crop") {
                val result=VisualCropDeviceProbe.run(this)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="detail_pan") {
                val result=DetailPanDeviceProbe.run(this)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="draft_persistence") {
                val result=DraftPersistenceDeviceProbe.run(targetContext)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="owned_raster") {
                val result=OwnedRasterDeviceProbe.run(targetContext)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="freehand_stroke") {
                val result=FreehandStrokeDeviceProbe.run(this)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="smart_mask_picker") {
                val result=SmartMaskPickerDeviceProbe.run(this)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="parameter_input") {
                val result=ParameterInputDeviceProbe.run(this)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="gallery_bitmap") {
                val result=GalleryBitmapDeviceProbe.run()
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="settings") {
                val result=SettingsDeviceProbe.run(this)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="auto_tone") {
                val result=AutoToneDeviceProbe.run(targetContext,args.getString("raw"))
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="settings_rhythm") {
                val result=SettingsRhythmDeviceProbe.run(this)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="bundle_stream") {
                val result=BundlePublicationDeviceProbe.run(targetContext)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="editor_rhythm") {
                val result=EditorRhythmDeviceProbe.run(this)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="mobile_dock") {
                val result=MobileDockDeviceProbe.run(this)
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            if(args.getString("mode")=="layer_overlay") {
                val result=MaskLayerOverlayDeviceProbe.run(targetContext,args.getString("raw"))
                bundle.putString("report",result.toString())
                finish(Activity.RESULT_OK,bundle)
                return
            }
            val result=runBlocking {
                val directory=File(targetContext.filesDir,"smart-mask-benchmark")
                val model=File(directory,"model.onnx")
                require(model.isFile) { "Missing isolated filesDir/smart-mask-benchmark/model.onnx" }
                val files=(args.getString("images") ?: "portrait.png,group.png,landscape.png").split(',')
                require(files.size in 3..8 && files.all { it.matches(Regex("[A-Za-z0-9_-]+\\.(png|jpg|jpeg)")) })
                val report=JSONArray()
                val cold=mutableListOf<Long>();val warm=mutableListOf<Long>()
                for(name in files){
                    val file=File(directory,name)
                    // Caller supplies public/isolated oriented images, already limited to <=768 long edge.
                    val b=BitmapFactory.decodeFile(file.absolutePath) ?: error("Cannot decode fixture $name")
                    try {
                        require(maxOf(b.width,b.height)<=768)
                        SmartMaskInference.release()
                        suspend fun run(kind:String):List<MobileMaskCandidate>{
                            val t=SystemClock.elapsedRealtime()
                            val chosen=SmartMaskInference.recognize(model,b)
                            val ms=SystemClock.elapsedRealtime()-t
                            if(kind=="cold")cold+=ms else warm+=ms
                            val candidates=JSONArray()
                            chosen.forEach {
                                candidates.put(JSONObject().put("category_id",it.categoryId).put("name",it.name)
                                    .put("instance_index",it.instanceIndex ?: JSONObject.NULL).put("confidence",it.confidence.toDouble())
                                    .put("width",it.width).put("height",it.height)
                                    .put("alpha_sha256",hash(it.alpha)).put("coverage",it.alpha.count{x->x.toInt()!=0}.toDouble()/it.alpha.size))
                            }
                            report.put(JSONObject().put("name",name).put("kind",kind).put("ms",ms)
                                .put("source_width",b.width).put("source_height",b.height).put("rss_kib",memoryKb("VmRSS") ?: JSONObject.NULL)
                                .put("peak_rss_kib",memoryKb("VmHWM") ?: JSONObject.NULL).put("candidates",candidates))
                            return chosen
                        }
                        val c=run("cold");val w=run("warm")
                        fun identity(v:List<MobileMaskCandidate>)=v.map{listOf(it.categoryId,it.name,it.isThing,it.instanceIndex,it.confidence.toRawBits(),it.queries,it.width,it.height,hash(it.alpha))}
                        require(identity(c)==identity(w)){"Warm/cold mask mismatch"}
                        val source=SmartMaskSource(b,hash(file.readBytes()),b.width,b.height)
                        val t=SystemClock.elapsedRealtime()
                        val first=SmartMaskInference.recognize(model,source)
                        val firstMs=SystemClock.elapsedRealtime()-t
                        val hitT=SystemClock.elapsedRealtime()
                        val hit=SmartMaskInference.recognize(model,source)
                        val hitMs=SystemClock.elapsedRealtime()-hitT
                        val eligible=first.candidates.sumOf { it.alpha.size.toLong() }<=SmartMaskResultCache.DEFAULT_MAX_BYTES
                        require(!first.cached && hit.cached==eligible && identity(first.candidates)==identity(hit.candidates) && identity(c)==identity(hit.candidates)) { "Result cache mismatch" }
                        report.put(JSONObject().put("name",name).put("kind","result_cache").put("populate_ms",firstMs).put("second_ms",hitMs).put("cache_eligible",eligible).put("cache_hit",hit.cached).put("exact",true))
                        source.close()
                    }finally{SmartMaskInference.release();if(!b.isRecycled)b.recycle()}
                }
                // Explicitly cancel ongoing work and drain executor before freeing the bitmap.
                val bitmap=BitmapFactory.decodeFile(File(directory,files.first()).absolutePath)
                try {
                    val job=launch { SmartMaskInference.recognize(model,bitmap) }
                    delay(100)
                    job.cancelAndJoin()
                    val t=SystemClock.elapsedRealtime()
                    SmartMaskInference.release()
                    fun quantile(v:List<Long>,q:Double)=v.sorted()[(kotlin.math.ceil(v.size*q).toInt()-1).coerceIn(0,v.lastIndex)]
                    JSONObject().put("runs",report).put("cold_p50_ms",quantile(cold,.5)).put("cold_p95_ms",quantile(cold,.95))
                        .put("warm_p50_ms",quantile(warm,.5)).put("warm_p95_ms",quantile(warm,.95))
                        .put("cancelled",job.isCancelled).put("release_after_cancel_ms",SystemClock.elapsedRealtime()-t)
                        .put("final_rss_kib",memoryKb("VmRSS") ?: JSONObject.NULL)
                } finally { SmartMaskInference.release();bitmap.recycle() }
            }
            bundle.putString("report",result.toString())
            finish(Activity.RESULT_OK,bundle)
        } catch(t:Throwable) {
            bundle.putString("error",t.stackTraceToString())
            finish(Activity.RESULT_CANCELED,bundle)
        }
    }
}