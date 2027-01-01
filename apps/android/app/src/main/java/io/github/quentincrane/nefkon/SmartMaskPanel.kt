package io.github.quentincrane.nefkon

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.ui.Alignment
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.LifecycleOwner
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.*
import java.io.File
import java.io.FileOutputStream
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.MessageDigest

/** Only the pinned, compatible optional model is accepted; replacement never removes a working old model. */
internal object SmartMaskModels {
    private val lock = kotlinx.coroutines.sync.Mutex()
    fun file(context: Context) = File(context.filesDir, "ai-mask/model.onnx")
    fun available(context: Context) = file(context).let { it.isFile && it.length() == SmartMaskInference.MODEL_BYTES }
    suspend fun install(context: Context, uri: Uri) = withContext(Dispatchers.IO) {
        lock.lock()
        try {
            SmartMaskInference.release()
            val destination = file(context)
            val directory = checkNotNull(destination.parentFile)
            check(directory.isDirectory || directory.mkdirs()) { "无法创建模型目录" }
            check(directory.usableSpace > SmartMaskInference.MODEL_BYTES + 16L * 1024 * 1024) { "剩余空间不足" }
            val temporary = File.createTempFile("import-", ".onnx", directory)
            try {
                val hash = MessageDigest.getInstance("SHA-256")
                val buffer = ByteArray(1024 * 1024)
                var total = 0L
                val input = checkNotNull(context.contentResolver.openInputStream(uri)) { "无法打开模型文件" }
                input.use { stream -> FileOutputStream(temporary).use { output ->
                    while (true) {
                        ensureActive()
                        val n = stream.read(buffer)
                        if (n < 0) break
                        total += n
                        check(total <= SmartMaskInference.MODEL_BYTES) { "不是指定的 DETR 模型" }
                        hash.update(buffer, 0, n)
                        output.write(buffer, 0, n)
                    }
                    output.fd.sync()
                } }
                val digest = hash.digest().joinToString("") { "%02x".format(it.toInt() and 0xff) }
                check(total == SmartMaskInference.MODEL_BYTES && digest == SmartMaskInference.MODEL_SHA256) { "模型校验未通过，请选择兼容的 DETR ONNX 文件" }
                ensureActive()
                Files.move(temporary.toPath(), destination.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
            } finally { temporary.delete() }
        } finally { lock.unlock() }
    }
}

private fun smartLabel(candidate: MobileMaskCandidate): String = when (candidate.categoryId) {
    1 -> "人物"
    187 -> "天空"
    184 -> "树木"
    192 -> "山体"
    193 -> "草地"
    148 -> "河流"
    155 -> "海洋"
    178 -> "水面"
    159 -> "雪地"
    198 -> "岩石"
    197 -> "建筑"
    149 -> "道路"
    191 -> "铺装地面"
    199 -> "墙面"
    3 -> "汽车"
    2 -> "自行车"
    17 -> "猫"
    18 -> "狗"
    77 -> "手机"
    else -> candidate.name.removeSuffix("-merged").replace('-', ' ')
}

internal data class SmartMaskChoice(val title: String, val members: List<MobileMaskCandidate>, val invert: Boolean = false)

internal fun smartMaskChoices(candidates: List<MobileMaskCandidate>): List<Pair<String, List<SmartMaskChoice>>> = buildList {
    val people = candidates.filter { it.categoryId == 1 }.sortedByDescending { it.confidence }
    val things = candidates.filter { it.isThing }.sortedByDescending { it.confidence }
    val objects = things.filter { it.categoryId != 1 }
    val sky = candidates.filter { it.categoryId == 187 }
    val scenes = candidates.filter { !it.isThing && it.categoryId != 187 }
    if (things.isNotEmpty()) add("主体与背景" to listOf(SmartMaskChoice("全部主体", things), SmartMaskChoice("背景（主体反选）", things, true)))
    if (people.isNotEmpty()) add("人物" to buildList {
        if (people.size > 1) add(SmartMaskChoice("全部人物（${people.size}）", people))
        people.forEachIndexed { index, item -> add(SmartMaskChoice("人物 ${index + 1} · ${(item.confidence * 100).toInt()}%", listOf(item))) }
    })
    if (sky.isNotEmpty()) add("天空" to listOf(SmartMaskChoice("天空", sky)))
    if (objects.isNotEmpty()) add("对象" to objects.groupBy { it.categoryId }.values.flatMap { group ->
        group.mapIndexed { i, item -> SmartMaskChoice("${smartLabel(item)}${if (group.size > 1) " ${i + 1}" else ""} · ${(item.confidence * 100).toInt()}%", listOf(item)) }
    })
    if (scenes.isNotEmpty()) add("场景" to scenes.map { SmartMaskChoice(smartLabel(it), listOf(it)) })
}

/** Merge in model lattice; inversion is stored on the layer, not baked into the reusable asset. */
internal fun combineSmartMaskChoice(choice: SmartMaskChoice): MobileMaskCandidate {
    val first = choice.members.first()
    val alpha = first.alpha.copyOf()
    choice.members.drop(1).forEach { item ->
        check(item.width == first.width && item.height == first.height && item.alpha.size == alpha.size)
        for (i in alpha.indices) if ((item.alpha[i].toInt() and 255) > (alpha[i].toInt() and 255)) alpha[i] = item.alpha[i]
    }
    return first.copy(alpha = alpha, confidence = choice.members.maxOf { it.confidence }, queries = choice.members.flatMap { it.queries }.distinct())
}

private fun overlay(source: Bitmap, mask: MobileMaskCandidate, invert: Boolean,check:()->Unit={}): Bitmap {
    val basis = Bitmap.createScaledBitmap(source, mask.width, mask.height, true)
    val pixels = try {
        IntArray(mask.width * mask.height).also { basis.getPixels(it, 0, mask.width, 0, 0, mask.width, mask.height) }
    } finally { if (basis !== source) basis.recycle() }
    for (i in pixels.indices) {
        if(i%65536==0)check()
        val c = pixels[i]; val raw = mask.alpha[i].toInt() and 255
        val a = (if (invert) 255 - raw else raw) * .45f / 255f
        val r = ((c shr 16 and 255) * (1f - a) + 255 * a).toInt()
        val g = ((c shr 8 and 255) * (1f - a) + 68 * a).toInt()
        val b = ((c and 255) * (1f - a) + 50 * a).toInt()
        pixels[i] = (255 shl 24) or (r shl 16) or (g shl 8) or b
    }
    check()
    return Bitmap.createBitmap(pixels, mask.width, mask.height, Bitmap.Config.ARGB_8888)
}

@Composable
internal fun SmartMaskPanel(p: Photo, lib: Library, edit: Recipe, change: (Recipe, String?) -> Unit,
                           overlayLayer:Int?=null, onLayerOverlay:((Int?)->Unit)?=null) {
    var dialog by remember(p.key) { mutableStateOf(false) }
    var manual by remember(p.key) { mutableStateOf<ManualMaskRequest?>(null) }
    var selected by remember(p.key) { mutableIntStateOf(0) }
    val active = edit.maskStack.layers.withIndex().filter { it.value.active }
    val enabled = !edit.bypass && edit.isGroupEnabled(GROUP_LOCAL)
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        DeskButton("智能蒙版", active = dialog, enabled = !edit.bypass && active.size < 4 && edit.maskStack.components.size < 32) { dialog = true }
        DeskButton("手动蒙版", active = manual!=null, enabled = !edit.bypass && active.size<4 && edit.maskStack.components.size<32) { manual=ManualMaskRequest() }
        Text("${active.size}/4 层", Modifier.weight(1f), fontSize = 12.sp, color = muted)
    }
    if (active.isNotEmpty()) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            active.forEach { (index, layer) -> DeskTab("层 ${index + 1}", active = selected == index) {
                selected = index
                if(overlayLayer!=null) onLayerOverlay?.invoke(index.takeIf { !layer.disabled })
            } }
        }
        val index = active.firstOrNull { it.index == selected }?.index ?: active.first().index
        val layer = edit.maskStack.layers[index]
        val raster = edit.maskStack.components.any { it.layer == index && it.rasterId != null }
        Text(if (raster) "照片专属区域 · 跨图粘贴时保留各自蒙版" else "已保存的局部蒙版", color = muted, fontSize = 11.sp)
        if(onLayerOverlay!=null) DeskButton(if(overlayLayer==index) "隐藏蒙版覆盖" else "显示蒙版覆盖",
            active=overlayLayer==index,enabled=enabled && !layer.disabled) { onLayerOverlay(if(overlayLayer==index)null else index) }
        val components = edit.maskStack.components.withIndex().filter { it.value.layer==index }
        Text("蒙版组件 · ${components.size}", color=muted, fontSize=12.sp)
        components.forEach { (componentIndex, component) ->
            val geometry = remember(component,edit.maskStack.strokePool){ManualMaskGeometry.from(component,edit.maskStack.strokePool)}
            val kind = geometry?.kind?.title ?: if(component.rasterId!=null) "智能蒙版" else "导入组件"
            val operation = MaskCombine.entries.firstOrNull { it.wire==component.operation }?.title ?: component.operation
            Row(Modifier.fillMaxWidth(), horizontalArrangement=Arrangement.spacedBy(4.dp), verticalAlignment=androidx.compose.ui.Alignment.CenterVertically) {
                Text("$operation · $kind", Modifier.weight(1f),color=muted,fontSize=12.sp)
                if(geometry!=null) DeskButton("编辑",enabled=enabled && !layer.disabled) { manual=ManualMaskRequest(index,componentIndex) }
                DeskButton("移除",enabled=enabled && !layer.disabled) { change(edit.copy(maskStack=edit.maskStack.removeComponent(componentIndex)),null) }
            }
        }
        DeskButton("添加组合组件",enabled=enabled && !layer.disabled && edit.maskStack.components.size<32) { manual=ManualMaskRequest(index) }
        fun set(next: DesktopMaskLayer, key: String? = null) = change(edit.copy(maskStack = edit.maskStack.updateLayer(index, next)), key)
        CheckRow("启用选中蒙版", !layer.disabled, enabled) { set(layer.copy(disabled = !it)) }
        CheckRow("反选蒙版", layer.invert, enabled && !layer.disabled) { set(layer.copy(invert = it)) }
        FloatParam(if (p.raw) "局部曝光" else "局部明暗", layer.ev, -3f..3f, 0.05f, 2, if (p.raw) " EV" else "", null, enabled = enabled && !layer.disabled) { set(layer.copy(ev = it), "mask_ev_$index") }
        FloatParam("局部对比度", layer.contrast * 100f, -100f..100f, 1f, 0, "%", null, enabled = enabled && !layer.disabled) { set(layer.copy(contrast = it / 100f), "mask_contrast_$index") }
        FloatParam("局部高光", layer.highlights * 100f, -100f..100f, 1f, 0, "%", null, enabled = enabled && !layer.disabled) { set(layer.copy(highlights = it / 100f), "mask_highlights_$index") }
        FloatParam("局部阴影", layer.shadows * 100f, -100f..100f, 1f, 0, "%", null, enabled = enabled && !layer.disabled) { set(layer.copy(shadows = it / 100f), "mask_shadows_$index") }
        FloatParam("局部冷暖", layer.warmth * 100f, -100f..100f, 1f, 0, "%", null, enabled = enabled && !layer.disabled) { set(layer.copy(warmth = it / 100f), "mask_warmth_$index") }
        FloatParam("局部饱和度", layer.saturation * 100f, -100f..100f, 1f, 0, "%", null, enabled = enabled && !layer.disabled) { set(layer.copy(saturation = it / 100f), "mask_sat_$index") }
        DeskButton("删除选中蒙版") {
            if(overlayLayer==index)onLayerOverlay?.invoke(null)
            change(edit.copy(maskStack = edit.maskStack.removeLayer(index)), null)
        }
    }
    HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 5.dp))
    manual?.let { request ->
        val expected=remember(p.key,request){edit.maskStack}
        ManualMaskDialog(p,lib,edit,request,request.component?.let(expected.components::getOrNull),onConfirmed={ geometry, combine ->
            val album=lib.state.value
            val saved=album.mark(p).recipe
            val current=if(lib.liveDraftKey.value==p.key)lib.liveDraft.value ?: saved else saved
            val prepared=if(album.selected?.key==p.key && album.base==null && !current.bypass && current.maskStack==expected)
                runCatching {
                    if(request.component!=null) {
                        val layer=request.layer ?: error("missing layer")
                        require(current.isGroupEnabled(GROUP_LOCAL) && current.maskStack.layers[layer].active &&
                            !current.maskStack.layers[layer].disabled && current.maskStack.components[request.component].layer==layer)
                        layer to current.maskStack.editManual(request.component,geometry,combine)
                    } else {
                        request.layer?.let { layer -> require(current.isGroupEnabled(GROUP_LOCAL) &&
                            current.maskStack.layers[layer].active && !current.maskStack.layers[layer].disabled) }
                        current.maskStack.addManual(geometry,request.layer,combine)
                    }
                }.getOrNull() else null
            if(prepared==null)false else {
                selected=prepared.first
                change(current.copy(maskStack=prepared.second).setGroupEnabled(GROUP_LOCAL,true),null)
                if(overlayLayer!=null)onLayerOverlay?.invoke(selected)
                manual=null
                true
            }
        },onDismiss={ manual=null })
    }
    if (dialog) key(p.key) {
        SmartMaskDialog(p, lib, edit, change, onCreated = { selected = it; if(overlayLayer!=null)onLayerOverlay?.invoke(it); dialog = false }, onDismiss = { dialog = false })
    }
}

@Composable
private fun SmartMaskDialog(p: Photo, lib: Library, edit: Recipe, change: (Recipe, String?) -> Unit, onCreated: (Int) -> Unit, onDismiss: () -> Unit) {
    val uiContext = LocalContext.current
    val context = uiContext.applicationContext
    val lifecycleOwner = uiContext.visualLifecycleOwner()
    val clipboard = context.getSystemService(ClipboardManager::class.java)
    val scope = rememberCoroutineScope()
    val activeAlbum by lib.state.collectAsState()
    val demand=lib.visualDemand.collectAsState().value
    val latestEdit by rememberUpdatedState(edit)
    val latestChange by rememberUpdatedState(change)
    var hasModel by remember { mutableStateOf(SmartMaskModels.available(context)) }
    var busy by remember { mutableStateOf(false) }
    var job by remember { mutableStateOf<Job?>(null) }
    var status by remember { mutableStateOf("") }
    var source by remember { mutableStateOf<SmartMaskSource?>(null) }
    var results by remember { mutableStateOf<List<MobileMaskCandidate>>(emptyList()) }
    var choice by remember { mutableStateOf<SmartMaskChoice?>(null) }
    var preview by remember(source,choice){mutableStateOf<Bitmap?>(null)}
    var previewPending by remember(source,choice){mutableStateOf(false)}
    var previewError by remember(source,choice){mutableStateOf(false)}
    var completed by remember { mutableStateOf(false) }
    val groups = remember(results) { smartMaskChoices(results) }
    fun clearResults() {
        source?.close();source=null;results=emptyList();choice=null;preview=null;completed=false
    }
    fun start(action: suspend () -> Unit) {
        if (busy) return
        busy = true; status = ""
        val launched=scope.launch(start=CoroutineStart.LAZY) {
            try { action() }
            catch (e: CancellationException) { status = "已取消"; throw e }
            catch (e: Exception) { status = e.message ?: "操作未完成" }
            catch (oom: OutOfMemoryError) { status = "内存不足，已停止识别"; SmartMaskInference.release() }
            finally { busy=false;job=null }
        }
        job=launched;launched.start()
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) start {
            status = "正在校验模型…"
            SmartMaskModels.install(context, uri)
            hasModel = true; clearResults()
            status = "模型已就绪"
        }
    }
    // The modal owns the recognition job. Closing it or switching the photo cancels the scope.
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_STOP) {
                job?.cancel()
                // Drop transient UI-only planes on background; committed masks
                // belong to Archive and are intentionally untouched.
                clearResults()
                // MainActivity queues session/result-cache invalidation.
            }
        }
        val memory = object : android.content.ComponentCallbacks2 {
            override fun onConfigurationChanged(config: android.content.res.Configuration) = Unit
            @Suppress("DEPRECATION")
            override fun onTrimMemory(level:Int) { if(level>=android.content.ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW){job?.cancel();clearResults()} }
            @Suppress("OVERRIDE_DEPRECATION", "DEPRECATION")
            override fun onLowMemory() { job?.cancel();clearResults() }
        }
        context.registerComponentCallbacks(memory)
        lifecycleOwner?.lifecycle?.addObserver(observer)
        onDispose {
            context.unregisterComponentCallbacks(memory)
            lifecycleOwner?.lifecycle?.removeObserver(observer)
            job?.cancel();source?.close()
        }
    }
    LaunchedEffect(source,choice,demand) {
        // A displayed overlay is allowed to retire with Compose/GPU ownership;
        // only an unpublished bitmap is recycled immediately on cancellation.
        preview=null;previewError=false
        if(!demand.visible)return@LaunchedEffect
        val s=source ?: return@LaunchedEffect
        val c=choice ?: return@LaunchedEffect
        val lease=s.acquire() ?: run{previewError=true;return@LaunchedEffect}
        previewPending=true
        var unpublished:Bitmap?=null
        try {
            val out=withContext(Dispatchers.Default) {
                val context=currentCoroutineContext()
                val mask=if(c.members.size==1)c.members.single() else combineSmartMaskChoice(c)
                overlay(lease.value,mask,c.invert) { context.ensureActive();lib.requireVisual(demand) }.also { unpublished=it }
            }
            ensureActive();lib.requireVisual(demand);preview=out;unpublished=null
        } catch(e:CancellationException){throw e}
        catch(_:OutOfMemoryError){previewError=true}
        catch(_:Exception){previewError=true}
        finally { previewPending=false;unpublished?.recycle();lease.close() }
    }
    fun currentAuthor():Recipe? {
        val album=lib.state.value
        if(album.selected?.key!=p.key || album.base!=null)return null
        val saved=album.mark(p).recipe
        val current=if(lib.liveDraftKey.value==p.key)lib.liveDraft.value?:saved else saved
        return current.takeIf{SmartMaskApplyPolicy.allowed(p.key,album.selected.key,false,it)}
    }
    val hasResults=completed && results.isNotEmpty()
    SmartMaskPickerScaffold(
        hasResults=hasResults,busy=busy,
        canApply=!busy && choice!=null && SmartMaskApplyPolicy.allowed(p.key,activeAlbum.selected?.key,activeAlbum.base!=null,latestEdit),
        onDismiss={job?.cancel();onDismiss()},
        onCancel={if(busy)job?.cancel() else onDismiss()},
        onApply={
            val input=source
            val pick=choice
            if(input!=null && pick!=null)start {
                check(currentAuthor()!=null){"当前照片或蒙版容量已变化"}
                val merged=withContext(Dispatchers.Default){combineSmartMaskChoice(pick)}
                val id=lib.studio.saveSmartMask(p,input,merged,pick.title)
                currentCoroutineContext().ensureActive()
                val current=checkNotNull(currentAuthor()){"当前照片或蒙版容量已变化"}
                val index=current.maskStack.layers.indexOfFirst{!it.active}
                val updated=current.copy(maskStack=current.maskStack.addRaster(id,invert=pick.invert)).setGroupEnabled(GROUP_LOCAL,true)
                latestChange(updated,null)
                onCreated(index)
            }
        },
        preview={
            val selected=choice
            val bmp=preview
            if(bmp!=null && selected!=null)Column(Modifier.fillMaxSize(),verticalArrangement=Arrangement.spacedBy(4.dp)){
                Text(selected.title,color=deskOrange,fontSize=12.sp,maxLines=1,overflow=TextOverflow.Ellipsis)
                Image(bmp.asImageBitmap(),"选中区域的红色覆盖预览",Modifier.weight(1f).fillMaxWidth(),contentScale=ContentScale.Fit)
            } else Column(Modifier.fillMaxSize(),horizontalAlignment=Alignment.CenterHorizontally,verticalArrangement=Arrangement.Center){
                if(previewPending)CircularProgressIndicator(Modifier.size(22.dp),strokeWidth=2.dp)
                else StudioGlyph(StudioIcon.Mask,muted)
                Spacer(Modifier.height(6.dp))
                Text(when{previewError->"选区预览暂不可用";selected!=null->"更新选区";else->"点击结果预览"},color=muted,fontSize=12.sp)
            }
        }
    ) {
        item("model-status"){
            Column(Modifier.fillMaxWidth(),verticalArrangement=Arrangement.spacedBy(4.dp)){
                if(!hasModel){
                    Text("首次使用，选择对应的 DETR ONNX 模型（172 MB）。",fontSize=13.sp)
                    DeskButton("复制模型下载地址"){
                        clipboard?.setPrimaryClip(ClipData.newPlainText("NefKon DETR ONNX","https://huggingface.co/Xenova/detr-resnet-50-panoptic/resolve/ea24b2d4e0bfae31f0a1299ba3fb892a2df064de/onnx/model.onnx"))
                        status="已复制下载地址"
                    }
                }
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),horizontalArrangement=Arrangement.spacedBy(6.dp)){
                    DeskButton(if(hasModel)"更换模型" else "选择模型",enabled=!busy){picker.launch(arrayOf("application/octet-stream","*/*"))}
                    DeskButton(if(completed)"再次识别" else "识别照片",active=hasModel,enabled=hasModel && !busy){
                        start {
                            status="正在识别";clearResults()
                            lib.requireVisual(demand)
                            val input=lib.studio.smartMaskSource(p,verifyOriginal=true,request=lib.visualRequest(demand))
                            var transferred=false
                            try {
                                val found=SmartMaskInference.recognize(SmartMaskModels.file(context),input)
                                currentCoroutineContext().ensureActive();lib.requireVisual(demand)
                                source=input;transferred=true;results=found.candidates;completed=true
                                val suffix=if(found.cached)" · 已复用" else ""
                                status=if(results.isEmpty())"没有识别结果$suffix" else "识别 ${results.size} 个区域$suffix"
                            } finally{if(!transferred)input.close()}
                        }
                    }
                }
                if(busy)LinearProgressIndicator(Modifier.fillMaxWidth())
                if(status.isNotEmpty())Text(status,color=muted,fontSize=12.sp)
            }
        }
        if(hasResults)groups.forEachIndexed{groupIndex,(heading,entries)->
            item("group-$groupIndex"){Text(heading,Modifier.padding(top=8.dp),color=muted,fontSize=12.sp)}
            itemsIndexed(entries,key={index,_->"choice-$groupIndex-$index"}){_,item ->
                Row(Modifier.fillMaxWidth().heightIn(min=48.dp).clip(controlShape)
                    .background(if(choice===item)studioSelected else Color.Transparent)
                    .selectable(selected=choice===item,enabled=!busy,role=Role.RadioButton){choice=item}
                    .padding(end=8.dp),verticalAlignment=Alignment.CenterVertically){
                    RadioButton(selected=choice===item,onClick=null,enabled=!busy)
                    Text(item.title,Modifier.weight(1f),fontSize=13.sp)
                }
            }
        }
    }
}
