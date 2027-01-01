package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.*
import kotlinx.coroutines.launch
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlin.math.hypot
import kotlin.math.roundToInt

private val curveChannelNames = listOf("RGB", "红色", "绿色", "蓝色")
private val curveChannelColors = listOf(Color(0xffd6d6d6), Color(0xffff8585), Color(0xff9be49a), Color(0xff9dbbff))

@Composable
internal fun CurveEditorPanel(
    edit: Recipe,
    compact: Boolean,
    change: (Recipe) -> Unit,
    image: Bitmap? = null
) {
    var channel by rememberSaveable { mutableIntStateOf(0) }
    var selectedNode by rememberSaveable { mutableIntStateOf(0) }
    var presetsOpen by rememberSaveable { mutableStateOf(false) }
    val currentEdit by rememberUpdatedState(edit)
    val currentChange by rememberUpdatedState(change)
    val free = edit.freeCurves[channel]
    val strokeColor = curveChannelColors[channel]
    val generation=BitmapPreviewStatistics.generation(image)
    var curveBins by remember(image,generation) { mutableStateOf(image?.let{BitmapPreviewStatistics.cachedCurves(it,generation)}) }
    LaunchedEffect(image,generation) {
        if(curveBins==null)curveBins=image?.let{BitmapPreviewStatistics.curves(it,generation)}
    }
    val bgHist=curveBins?.get(channel)

    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
        DeskMenu(curveChannelNames[channel], curveChannelNames, channel) { channel = it; selectedNode = 0 }
        Row(horizontalArrangement=Arrangement.End,verticalAlignment=Alignment.CenterVertically) {
            if(channel==0)DeskButton("曲线预设",icon=StudioIcon.Presets,active=presetsOpen){presetsOpen=!presetsOpen}
            DeskButton("重设当前曲线",icon=StudioIcon.Reset) { change(edit.resetChannelCurve(channel)) }
        }
    }
    // Quick tonal curve presets for RGB master channel.
    if (channel == 0 && presetsOpen) {
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            DeskButton("线性") { change(edit.resetChannelCurve(0)) }
            DeskButton("轻 S") {
                val fc = FreeCurveState(true, listOf(0.25f to 0.21f, 0.75f to 0.79f))
                change(edit.setFreeCurve(0, fc).copy(smoothCurves = true))
            }
            DeskButton("强 S") {
                val fc = FreeCurveState(true, listOf(0.22f to 0.14f, 0.78f to 0.86f))
                change(edit.setFreeCurve(0, fc).copy(smoothCurves = true))
            }
            DeskButton("胶片褪色") {
                val fc = FreeCurveState(true, listOf(0.08f to 0.14f, 0.50f to 0.50f, 0.88f to 0.86f))
                change(edit.setFreeCurve(0, fc).copy(smoothCurves = true))
            }
            DeskButton("柔和高光") {
                val fc = FreeCurveState(true, listOf(0.55f to 0.55f, 0.82f to 0.77f))
                change(edit.setFreeCurve(0, fc).copy(smoothCurves = true))
            }
        }
    }
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.clickable {
            change(edit.toggleFreeCurve(channel, !free.active))
        }) {
            Checkbox(checked = free.active, onCheckedChange = { change(edit.toggleFreeCurve(channel, it)) })
            Text("自由节点曲线", fontSize = 13.sp)
        }
        if (edit.freeCurves.any { it.active }) {
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.clickable {
                change(edit.copy(smoothCurves = !edit.smoothCurves))
            }) {
                Checkbox(checked = edit.smoothCurves, onCheckedChange = { change(edit.copy(smoothCurves = it)) })
                Text("平滑曲线", fontSize = 13.sp)
            }
        }
    }

    var dragIndex by remember { mutableStateOf<Int?>(null) }
    var dragHud by remember { mutableStateOf<String?>(null) }

    BoxWithConstraints(Modifier.fillMaxWidth().padding(vertical=8.dp),contentAlignment=Alignment.Center) {
        Box(Modifier.size(EditorRhythm.curveSide(maxWidth,compact))) {
            Canvas(
                Modifier.fillMaxSize()
                    .semantics { contentDescription = "曲线图 ${curveChannelNames[channel]}" }
                    .clip(frameShape)
                    .background(Color(0xff101010))
                    .border(1.dp, rule, frameShape)
                    .pointerInput(channel, free.active) {
                        val hitPx = 28.dp.toPx()
                        detectTapGestures(
                            onDoubleTap = { tap ->
                                val latest = currentEdit
                                val fc = latest.freeCurves[channel]
                                if (fc.active) {
                                    val nearest = fc.nodes.indexOfFirst { (x, y) ->
                                        hypot(x * size.width - tap.x, (1f - y) * size.height - tap.y) < hitPx
                                    }
                                    if (nearest >= 0) {
                                        val next = fc.remove(nearest)
                                        selectedNode = nearest.coerceAtMost((next.nodes.size - 1).coerceAtLeast(0))
                                        currentChange(latest.setFreeCurve(channel, next))
                                    }
                                }
                            },
                            onTap = { tap ->
                                val nx = (tap.x / size.width).coerceIn(0.005f, 0.995f)
                                val ny = (1f - tap.y / size.height).coerceIn(0f, 1f)
                                val latest = currentEdit
                                val fc = latest.freeCurves[channel]
                                if (fc.active) {
                                    val nearest = fc.nodes.indexOfFirst { (x, y) ->
                                        hypot(x * size.width - tap.x, (1f - y) * size.height - tap.y) < hitPx
                                    }
                                    if (nearest >= 0) {
                                        selectedNode = nearest
                                    } else {
                                        val (nextFc, idx) = fc.insert(nx, ny)
                                        if (idx != null) {
                                            selectedNode = idx
                                            currentChange(latest.setFreeCurve(channel, nextFc))
                                        }
                                    }
                                } else {
                                    val slot = (nx * 4f).roundToInt().coerceIn(1, 3) - 1
                                    val delta = (ny - (slot + 1) / 4f).coerceIn(-0.25f, 0.25f)
                                    currentChange(latest.setCurvePoint(channel, slot, delta))
                                }
                            }
                        )
                    }
                    .pointerInput(channel, free.active) {
                        val hitPx = 30.dp.toPx()
                        detectDragGestures(
                            onDragStart = { start ->
                                val latest = currentEdit
                                val fc = latest.freeCurves[channel]
                                if (fc.active) {
                                    val nx = (start.x / size.width).coerceIn(0.005f, 0.995f)
                                    val ny = (1f - start.y / size.height).coerceIn(0f, 1f)
                                    val nearest = fc.nodes.indexOfFirst { (x, y) ->
                                        hypot(x * size.width - start.x, (1f - y) * size.height - start.y) < hitPx
                                    }
                                    if (nearest >= 0) {
                                        dragIndex = nearest
                                        selectedNode = nearest
                                    } else {
                                        val (nextFc, idx) = fc.insert(nx, ny)
                                        if (idx != null) {
                                            dragIndex = idx
                                            selectedNode = idx
                                            currentChange(latest.setFreeCurve(channel, nextFc))
                                        }
                                    }
                                } else {
                                    val slot = ((start.x / size.width) * 4f).roundToInt().coerceIn(1, 3) - 1
                                    dragIndex = slot
                                }
                            },
                            onDragEnd = { dragIndex = null; dragHud = null },
                            onDragCancel = { dragIndex = null; dragHud = null },
                            onDrag = { ptr, _ ->
                                val idx = dragIndex ?: return@detectDragGestures
                                val nx = (ptr.position.x / size.width).coerceIn(0.005f, 0.995f)
                                val ny = (1f - ptr.position.y / size.height).coerceIn(0f, 1f)
                                val latest = currentEdit
                                if (latest.freeCurves[channel].active) {
                                    val moved = latest.freeCurves[channel].moveNode(idx, nx, ny)
                                    currentChange(latest.setFreeCurve(channel, moved))
                                    moved.nodes.getOrNull(idx)?.let { (ix, iy) ->
                                        dragHud = "入 ${(ix * 255).roundToInt()} → 出 ${(iy * 255).roundToInt()}"
                                    }
                                } else {
                                    val base = (idx + 1) / 4f
                                    val delta = (ny - base).coerceIn(-0.25f, 0.25f)
                                    currentChange(latest.setCurvePoint(channel, idx, delta))
                                    dragHud = "${(base * 100).toInt()}% → ${((base + delta) * 100).roundToInt()}%"
                                }
                            }
                        )
                    }
            ) {
                // Background channel histogram for accurate shadow/midtone/highlight targeting.
                bgHist?.let { bins ->
                    val histPath = Path()
                    bins.forEachIndexed { i, v ->
                        val x = i * size.width / bins.lastIndex
                        val y = (1f - v * 0.85f) * size.height
                        if (i == 0) histPath.moveTo(x, y) else histPath.lineTo(x, y)
                    }
                    histPath.lineTo(size.width, size.height)
                    histPath.lineTo(0f, size.height)
                    histPath.close()
                    drawPath(histPath, strokeColor.copy(alpha = 0.14f))
                }
                for (i in 1..3) {
                    val x = size.width * i / 4f
                    val y = size.height * i / 4f
                    drawLine(Color(0xff34363a), Offset(x, 0f), Offset(x, size.height))
                    drawLine(Color(0xff34363a), Offset(0f, y), Offset(size.width, y))
                }
                // Visualize black & white input level insets.
                if (edit.levels[0] > 0.005f) {
                    val lx = edit.levels[0] * size.width
                    drawLine(deskOrange.copy(alpha = 0.55f), Offset(lx, 0f), Offset(lx, size.height), 1.dp.toPx())
                }
                if (edit.levels[1] > 0.005f) {
                    val rx = (1f - edit.levels[1]) * size.width
                    drawLine(deskOrange.copy(alpha = 0.55f), Offset(rx, 0f), Offset(rx, size.height), 1.dp.toPx())
                }
                drawLine(Color(0xff2a2a2a), Offset(0f, size.height), Offset(size.width, 0f))

                fun pt(x: Float, y: Float) = Offset(x * size.width, (1f - y) * size.height)

                val path = Path()
                if (free.active) {
                    val steps = if (edit.smoothCurves) 64 else 0
                    if (steps > 0) {
                        for (s in 0..steps) {
                            val x = s / steps.toFloat()
                            val p = pt(x, free.evaluateNatural(x))
                            if (s == 0) path.moveTo(p.x, p.y) else path.lineTo(p.x, p.y)
                        }
                    } else {
                        val pts = listOf(0f to 0f) + free.nodes + listOf(1f to 1f)
                        pts.forEachIndexed { idx, (x, y) ->
                            val p = pt(x, y)
                            if (idx == 0) path.moveTo(p.x, p.y) else path.lineTo(p.x, p.y)
                        }
                    }
                    drawPath(path, strokeColor, style = Stroke(2.dp.toPx()))
                    free.nodes.forEachIndexed { i, (x, y) ->
                        val sel = i == selectedNode
                        drawCircle(
                            color = if (sel) deskOrange else strokeColor,
                            radius = (if (sel) 6f else 4.5f).dp.toPx(),
                            center = pt(x, y)
                        )
                    }
                } else {
                    val c = edit.curves[channel]
                    val pts = listOf(
                        pt(0f, 0f),
                        pt(0.25f, (0.25f + c[0]).coerceIn(0f, 1f)),
                        pt(0.50f, (0.50f + c[1]).coerceIn(0f, 1f)),
                        pt(0.75f, (0.75f + c[2]).coerceIn(0f, 1f)),
                        pt(1f, 1f)
                    )
                    pts.forEachIndexed { idx, p ->
                        if (idx == 0) path.moveTo(p.x, p.y) else path.lineTo(p.x, p.y)
                    }
                    drawPath(path, strokeColor, style = Stroke(2.dp.toPx()))
                    for (i in 1..3) {
                        drawCircle(strokeColor, 4.5.dp.toPx(), pts[i])
                    }
                }
            }
            dragHud?.let { hud ->
                Text(
                    hud,
                    Modifier.align(Alignment.TopStart).padding(6.dp)
                        .clip(controlShape).background(Color(0xdc141517)).padding(horizontal = 6.dp, vertical = 2.dp),
                    fontSize = 11.sp,
                    color = deskOrange
                )
            }
        }
    }

    if (free.active) {
        Text("轻点曲线添加节点，拖动微调，双击节点删除（最多 8 个）。", fontSize = 11.sp, color = muted)
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            DeskButton("添加节点", enabled = free.nodes.size < 8) {
                for (x in listOf(0.5f, 0.25f, 0.75f, 0.125f, 0.375f, 0.625f, 0.875f, 0.95f)) {
                    val (next, idx) = free.insert(x, x)
                    if (idx != null) {
                        selectedNode = idx
                        change(edit.setFreeCurve(channel, next))
                        break
                    }
                }
            }
            DeskButton("删除节点", enabled = free.nodes.isNotEmpty()) {
                val idx = selectedNode.coerceIn(0, free.nodes.lastIndex)
                val next = free.remove(idx)
                selectedNode = idx.coerceAtMost((next.nodes.size - 1).coerceAtLeast(0))
                change(edit.setFreeCurve(channel, next))
            }
        }
        if (free.nodes.isNotEmpty()) {
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
                free.nodes.indices.forEach { i ->
                    DeskTab("点 ${i + 1}", active = i == selectedNode) { selectedNode = i }
                }
            }
            val idx = selectedNode.coerceIn(0, free.nodes.lastIndex)
            val node = free.nodes[idx]
            FloatParam("节点输入", node.first * 100f, 0.5f..99.5f, 0.5f, 1, "%", null, resetValue = ((idx + 1f) / (free.nodes.size + 1f) * 100f)) {
                change(edit.setFreeCurve(channel, free.moveNode(idx, it / 100f, node.second)))
            }
            FloatParam("节点输出", node.second * 100f, 0f..100f, 0.5f, 1, "%", null, resetValue = node.first * 100f) {
                change(edit.setFreeCurve(channel, free.moveNode(idx, node.first, it / 100f)))
            }
        }
    } else {
        val c = edit.curves[channel]
        FloatParam("曲线 25%", c[0] * 100f, -25f..25f, 1f, 0, "%", null) { change(edit.setCurvePoint(channel, 0, it / 100f)) }
        FloatParam("曲线 50%", c[1] * 100f, -25f..25f, 1f, 0, "%", null) { change(edit.setCurvePoint(channel, 1, it / 100f)) }
        FloatParam("曲线 75%", c[2] * 100f, -25f..25f, 1f, 0, "%", null) { change(edit.setCurvePoint(channel, 2, it / 100f)) }
    }

    FloatParam("曲线中点", edit.mid * 100f, -100f..100f, 1f, 0, "%", null) { change(edit.copy(mid = it / 100f)) }
    FloatParam("输入黑电平", edit.levels[0] * 100f, 0f..49f, 1f, 0, "%", null) {
        change(edit.copy(levels = listOf(it / 100f, edit.levels[1])))
    }
    FloatParam("输入白电平内缩", edit.levels[1] * 100f, 0f..49f, 1f, 0, "%", null) {
        change(edit.copy(levels = listOf(edit.levels[0], it / 100f)))
    }
}

@Composable
internal fun DenoiseControlPanel(
    p: Photo,
    info: ShootingInfo?,
    lib: Library,
    edit: Recipe,
    enabled: Boolean,
    compactHeight: Dp? = null,
    denoiseBusy: Boolean = false,
    onCancelDenoise: (() -> Unit)? = null,
    change: (Recipe) -> Unit
) {
    val budget by lib.renderBudget.collectAsState()
    val rec = remember(info?.iso, p.raw, budget.deviceTier, budget.thermalTier) {
        DenoiseAdvisor.recommend(info?.iso, p.raw, budget.deviceTier, budget.thermalTier)
    }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        // Tier, memory & ISO auto-recommendation card
        Column(Modifier.fillMaxWidth().clip(controlShape).background(deskDark).padding(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(rec.headline, fontSize = 12.sp, color = Color.White)
            Text(rec.memoryNote, fontSize = 11.sp, color = muted)
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                DeskButton("一键推荐本机降噪", active = true, enabled = enabled) {
                    change(edit.copy(
                        rawDenoise = if (p.raw) rec.rawDenoise else edit.rawDenoise,
                        aiDenoise = if (p.raw && rec.rawDenoise > 0) 0 else edit.aiDenoise,
                        denoise = rec.chromaDenoise
                    ))
                }
                if (denoiseBusy && onCancelDenoise != null) {
                    DeskButton("取消降噪并还原", active = true, click = onCancelDenoise)
                }
            }
        }
        if (p.raw) {
            FloatParam("Bayer RAW 降噪", edit.rawDenoise.toFloat(), 0f..100f, 1f, 0, "", compactHeight, enabled = enabled) {
                val v = it.toInt().coerceIn(0, 100)
                change(edit.copy(rawDenoise = v, aiDenoise = if (v > 0) 0 else edit.aiDenoise))
            }
        }
        FloatParam("双边与彩噪抑制", edit.denoise.coerceAtLeast(0f) * 100f, 0f..100f, 1f, 0, "%", compactHeight, enabled = enabled) {
            change(edit.copy(denoise = it / 100f))
        }
        // Desktop AI Denoise (RawNIND / Greycard / Nonlocal) recipe staging card
        if (p.raw) {
            var showAiConfig by rememberSaveable { mutableStateOf(edit.aiDenoise > 0) }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                Text(
                    if (edit.aiDenoise > 0) "桌面 AI 配方：${AiDenoiseModel.fromWire(edit.aiModel).title} · ${edit.aiDenoise}"
                    else "桌面 AI 降噪配方（跨端同步）",
                    fontSize = 12.sp,
                    color = if (edit.aiDenoise > 0) deskOrange else muted
                )
                DeskButton(if (showAiConfig) "收起" else "配置") { showAiConfig = !showAiConfig }
            }
            NefKonDisclosure(visible = showAiConfig) {
                Column(Modifier.fillMaxWidth().clip(controlShape).background(deskDark).padding(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("RawNIND / Greycard / Nonlocal 由桌面端 ONNX 运行时执行；Android 端可预设并无损回传桌面，不会虚假宣称本机已推理。", fontSize = 11.sp, color = muted)
                    Row(Modifier.horizontalScroll(rememberScrollState())) {
                        AiDenoiseModel.entries.forEach { m ->
                            DeskButton(m.title, active = edit.aiModel == m.wire, enabled = enabled) {
                                val nextAmt = if (edit.aiDenoise > 0) edit.aiDenoise else rec.desktopAmount.coerceAtLeast(50)
                                change(edit.copy(aiModel = m.wire, aiDenoise = nextAmt, aiLastAmount = nextAmt, rawDenoise = 0))
                            }
                        }
                    }
                    Text(
                        "${AiDenoiseModel.fromWire(edit.aiModel).subtitle} · 推荐 ${AiDenoiseModel.fromWire(edit.aiModel).idealIso}",
                        fontSize = 11.sp,
                        color = muted
                    )
                    FloatParam("桌面 AI 强度", edit.aiDenoise.toFloat(), 0f..100f, 1f, 0, "", compactHeight, enabled = enabled) {
                        val v = it.toInt().coerceIn(0, 100)
                        change(edit.copy(aiDenoise = v, aiLastAmount = if (v > 0) v else edit.aiLastAmount, rawDenoise = if (v > 0) 0 else edit.rawDenoise))
                    }
                    if (edit.aiDenoise > 0) {
                        FloatParam("桌面 AI 细节保留", edit.aiDetail.toFloat(), 0f..100f, 1f, 0, "", compactHeight, enabled = enabled) {
                            change(edit.copy(aiDetail = it.toInt().coerceIn(0, 100)))
                        }
                        DeskButton("清除桌面 AI 标记", enabled = enabled) {
                            change(edit.copy(aiDenoise = 0, aiDetail = 0))
                        }
                    }
                }
            }
        }
    }
}

@Composable
internal fun CameraFitPanel(
    p: Photo,
    lib: Library,
    edit: Recipe,
    change: (Recipe) -> Unit
) {
    if (!p.raw) return
    val scope = rememberCoroutineScope()
    var running by remember(p.key) { mutableStateOf(false) }
    var status by remember(p.key) { mutableStateOf("") }
    Column(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text("机内观感估算", fontSize = 13.sp, color = Color.White)
        Text("从本张 RAW 内嵌预览估算色调、颜色和镜头偏移，输出始终使用传感器数据。", fontSize = 11.sp, color = muted)
        Row(verticalAlignment = Alignment.CenterVertically) {
            DeskButton(if (running) "正在分析…" else "估算机内观感", active = !running && edit.cameraFit == null, enabled = !running && !edit.bypass) {
                running = true
                status = "正在分析内嵌预览与 RAW…"
                scope.launch {
                    try {
                        val res = lib.studio.estimateCameraFit(p)
                        change(edit.copy(cameraFit = res.fit))
                        val tone = if (res.fit.tone) "色调和颜色" else "保留原色调"
                        val geo = if (res.fit.geometry) "已校正径向偏移" else "保留原几何"
                        status = "已估算机内观感 · $tone · $geo · 匹配 ${res.matched} 区"
                    } catch (e: Exception) {
                        status = "无法估算机内观感 · ${e.message ?: "未知错误"}"
                    } finally {
                        running = false
                    }
                }
            }
            if (running) {
                Spacer(Modifier.width(8.dp))
                CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
            }
        }
        if (status.isNotEmpty()) Text(status, fontSize = 11.sp, color = muted)
        edit.cameraFit?.let { fit ->
            CheckRow("应用机内色调估算", fit.tone) { change(edit.copy(cameraFit = fit.copy(tone = it))) }
            fit.colorRefinement?.let { cr ->
                CheckRow("精细颜色校正", cr, enabled = fit.tone) {
                    change(edit.copy(cameraFit = fit.copy(colorRefinement = it)))
                }
            }
            fit.vividFromPortrait?.let { vp ->
                CheckRow("鲜艳风格补偿低对比人像", vp, enabled = fit.tone) {
                    change(edit.copy(cameraFit = fit.copy(vividFromPortrait = it)))
                }
            }
            if (fit.tone && kotlin.math.abs(fit.cornerEv) > 0.005f) {
                Text("边角亮度补偿 ${formatSignedDecimal(fit.cornerEv)} EV", fontSize = 11.sp, color = muted)
            }
            if (fit.hasRadial) {
                CheckRow("应用径向校正估算", fit.geometry) {
                    change(edit.copy(cameraFit = fit.copy(geometry = it)))
                }
            }
            fit.chroma?.let { ch ->
                CheckRow("抑制彩色噪点", ch) {
                    change(edit.copy(cameraFit = fit.copy(chroma = it)))
                }
            }
            DeskButton("移除机内观感估算") {
                status = ""
                change(edit.copy(cameraFit = null))
            }
        }
    }
    HorizontalDivider(color = rule)
}

@Composable
internal fun LocalRetouchPanel(
    edit: Recipe,
    raw: Boolean,
    canvasTool: CanvasTool,
    onCanvasTool: (CanvasTool) -> Unit,
    activeLocal: Int,
    onSelectLocal: (Int) -> Unit,
    activePatch: Int,
    onSelectPatch: (Int) -> Unit,
    showMaskOverlay: Boolean = false,
    onToggleMaskOverlay: ((Boolean) -> Unit)? = null,
    change: (Recipe) -> Unit
) {
    val activeLocals = edit.local.withIndex().filter { it.value.active }
    val activePatches = edit.patches.withIndex().filter { it.value.active }

    CheckRow("启用独立局部调整（${activeLocals.size} 控制点 · ${activePatches.size} 修复）", edit.isGroupEnabled(GROUP_LOCAL)) {
        change(edit.setGroupEnabled(GROUP_LOCAL, it))
    }
    if (onToggleMaskOverlay != null && activeLocals.isNotEmpty()) {
        CheckRow("在画面显示选中控制点羽化蒙版", showMaskOverlay, onChange = onToggleMaskOverlay)
    }
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
        DeskButton(
            if (canvasTool == CanvasTool.LocalPoint) "结束控制点" else "图上点选/拖动点",
            active = canvasTool == CanvasTool.LocalPoint
        ) {
            onCanvasTool(if (canvasTool == CanvasTool.LocalPoint) CanvasTool.None else CanvasTool.LocalPoint)
        }
        DeskButton("添加中心点", enabled = edit.local.any { !it.active }) {
            val added = LocalGeometry.addControl(edit, 0.5f to 0.5f)
            if (added != null) {
                onSelectLocal(added.second)
                change(added.first)
            }
        }
        if (activeLocals.isNotEmpty() || activePatches.isNotEmpty()) {
            DeskButton("清空局部") {
                change(edit.copy(local = List(8) { LocalPointState() }, patches = List(8) { ClonePatchState() }))
            }
        }
    }
    if (activeLocals.isNotEmpty()) {
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
            activeLocals.forEach { (i, _) ->
                DeskTab("点 ${i + 1}", active = i == activeLocal) { onSelectLocal(i) }
            }
        }
        val idx = activeLocals.firstOrNull { it.index == activeLocal }?.index ?: activeLocals.first().index
        val pt = edit.local[idx]
        FloatParam("范围半径", pt.radius * 100f, 1f..50f, 1f, 0, "%", null, resetValue = 15f) {
            change(edit.setLocalPoint(idx, pt.copy(radius = it / 100f)))
        }
        FloatParam(if(raw) "局部曝光" else "局部明暗", pt.ev, -3f..3f, 0.05f, 2, if(raw) " EV" else "", null) {
            change(edit.setLocalPoint(idx, pt.copy(ev = it)))
        }
        FloatParam("局部饱和度", pt.saturation * 100f, -100f..100f, 1f, 0, "%", null) {
            change(edit.setLocalPoint(idx, pt.copy(saturation = it / 100f)))
        }
        FloatParam("源坐标 X", pt.x * 100f, 0f..100f, 1f, 0, "%", null, resetValue = 50f) {
            change(edit.setLocalPoint(idx, pt.copy(x = it / 100f)))
        }
        FloatParam("源坐标 Y", pt.y * 100f, 0f..100f, 1f, 0, "%", null, resetValue = 50f) {
            change(edit.setLocalPoint(idx, pt.copy(y = it / 100f)))
        }
        Row(Modifier.horizontalScroll(rememberScrollState())) {
            DeskButton("复制点 ${idx + 1}", enabled = edit.local.any { !it.active }) {
                val freeIdx = edit.local.indexOfFirst { !it.active }
                if (freeIdx >= 0) {
                    onSelectLocal(freeIdx)
                    change(edit.setLocalPoint(freeIdx, pt.copy(x = (pt.x + 0.06f).coerceAtMost(0.95f), y = (pt.y + 0.06f).coerceAtMost(0.95f))))
                }
            }
            DeskButton("删除点 ${idx + 1}") { change(edit.setLocalPoint(idx, LocalPointState())) }
        }
    }
    HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 4.dp))
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
        DeskButton(
            if (canvasTool == CanvasTool.ClonePatch) "结束修复" else "图上点选/拖动修复",
            active = canvasTool == CanvasTool.ClonePatch
        ) {
            onCanvasTool(if (canvasTool == CanvasTool.ClonePatch) CanvasTool.None else CanvasTool.ClonePatch)
        }
        DeskButton("添加补丁", enabled = edit.patches.any { !it.active }) {
            val added = LocalGeometry.addClone(edit, 0.4f to 0.5f, 0.5f to 0.5f)
            if (added != null) {
                onSelectPatch(added.second)
                change(added.first)
            }
        }
    }
    if (activePatches.isNotEmpty()) {
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
            activePatches.forEach { (i, _) ->
                DeskTab("补丁 ${i + 1}", active = i == activePatch) { onSelectPatch(i) }
            }
        }
        val idx = activePatches.firstOrNull { it.index == activePatch }?.index ?: activePatches.first().index
        val patch = edit.patches[idx]
        FloatParam("羽化半径", patch.radius * 100f, 1f..25f, 1f, 0, "%", null, resetValue = 6f) {
            change(edit.setClonePatch(idx, patch.copy(radius = it / 100f)))
        }
        FloatParam("来源 X", patch.sourceX * 100f, 0f..100f, 1f, 0, "%", null, resetValue = 40f) {
            change(edit.setClonePatch(idx, patch.copy(sourceX = it / 100f)))
        }
        FloatParam("来源 Y", patch.sourceY * 100f, 0f..100f, 1f, 0, "%", null, resetValue = 50f) {
            change(edit.setClonePatch(idx, patch.copy(sourceY = it / 100f)))
        }
        FloatParam("目标 X", patch.targetX * 100f, 0f..100f, 1f, 0, "%", null, resetValue = 50f) {
            change(edit.setClonePatch(idx, patch.copy(targetX = it / 100f)))
        }
        FloatParam("目标 Y", patch.targetY * 100f, 0f..100f, 1f, 0, "%", null, resetValue = 50f) {
            change(edit.setClonePatch(idx, patch.copy(targetY = it / 100f)))
        }
        DeskButton("删除补丁 ${idx + 1}") { change(edit.setClonePatch(idx, ClonePatchState())) }
    }
    Text("支持在画布上直接点选与拖动控制点及修复端；坐标自动跟随旋转、拉直与裁剪。", fontSize = 11.sp, color = muted)
}

private fun recipeBrief(r: Recipe, raw: Boolean): String = buildList {
    if (r.ev != 0f) add("${PhotoEditCapability.of(raw).exposureLabel} ${formatSignedDecimal(r.ev)}${PhotoEditCapability.of(raw).exposureUnit}")
    if (r.style != 0) add(looks.getOrElse(r.style) { "" })
    val localN = r.local.count { it.active }
    val patchN = r.patches.count { it.active }
    if (localN > 0) add("${localN}控制点")
    if (patchN > 0) add("${patchN}修复")
    if (raw && r.rawDenoise > 0) add("降噪${r.rawDenoise}")
    if (r.turns != 0 || r.crop.any { it > 0f }) add("构图")
}.ifEmpty { listOf("默认参数") }.joinToString(" · ")

@Composable
internal fun VersionsPanel(
    p: Photo,
    lib: Library,
    edit: Recipe,
    change: (Recipe) -> Unit,
    onCompareRecipe: ((Recipe) -> Unit)? = null
) {
    val scope = rememberCoroutineScope()
    var list by remember(p.key) { mutableStateOf<List<NamedVersion>>(emptyList()) }
    var name by remember(p.key) { mutableStateOf("") }
    var renaming by remember(p.key) { mutableStateOf<String?>(null) }
    var renameText by remember(p.key) { mutableStateOf("") }
    var status by remember(p.key) { mutableStateOf("") }
    var query by remember(p.key){mutableStateOf("")}
    var limit by remember(p.key,query){mutableIntStateOf(PresetCatalogPolicy.PAGE_SIZE)}
    var pendingDelete by remember(p.key){mutableStateOf<NamedVersion?>(null)}
    val visible=remember(list,query){
        val terms=PresetCatalogPolicy.tokens(query);list.filter{PresetCatalogPolicy.matchesTerms(terms,it.name)}
    }
    val fmt = remember { SimpleDateFormat("MM/dd HH:mm", Locale.US) }

    LaunchedEffect(p.key) { list = lib.versions(p) }
    Column(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        OutlinedTextField(
            value = name,
            onValueChange = { name = it },
            modifier = Modifier.fillMaxWidth(),
            shape = controlShape,
            singleLine = true,
            placeholder = { Text("输入版本名称（如 暖调方案）") }
        )
        DeskButton("保存当前为独立版本", active = name.isNotBlank(), enabled = name.isNotBlank()) {
            val targetName = name.trim()
            scope.launch {
                val res = lib.saveVersion(p, targetName, edit)
                if (res.isSuccess) {
                    name = ""
                    status = "已保存版本「$targetName」"
                    list = lib.versions(p)
                } else {
                    status = "版本保存失败：名称已存在或无效"
                }
            }
        }
        if (status.isNotEmpty()) Text(status, fontSize = 11.sp, color = deskOrange)
        if (list.isEmpty()) {
            Text("暂无具名版本",fontSize=12.sp,color=muted)
        } else {
            if(list.size>4 || query.isNotBlank())OutlinedTextField(query,{query=it},Modifier.fillMaxWidth(),
                shape=controlShape,singleLine=true,label={Text("搜索版本")},leadingIcon={StudioGlyph(StudioIcon.Search,muted)})
            if(visible.isEmpty())Text("没有匹配版本",fontSize=12.sp,color=muted)
            visible.take(limit).forEach { ver ->
                Column(Modifier.fillMaxWidth().clip(controlShape).background(deskDark).padding(horizontal = 8.dp, vertical = 4.dp)) {
                    if (renaming == ver.name) {
                        Column {
                            OutlinedTextField(
                                value = renameText,
                                onValueChange = { renameText = it },
                                modifier = Modifier.fillMaxWidth(),
                                shape = controlShape,
                                singleLine = true
                            )
                            Row{
                            DeskButton("确认", active = renameText.isNotBlank(),enabled=renameText.isNotBlank()) {
                                val nextName = renameText.trim()
                                scope.launch {
                                    if (lib.renameVersion(p, ver.name, nextName).isSuccess) {
                                        renaming = null
                                        list = lib.versions(p)
                                        status = "已重命名为「$nextName」"
                                    } else status = "重命名失败"
                                }
                            }
                            DeskButton("取消") { renaming = null }
                            }
                        }
                    } else {
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(ver.name, fontSize = 13.sp, color = Color.White, maxLines = 1)
                                Text(
                                    "${recipeBrief(ver.recipe,p.raw)} · ${fmt.format(Date(ver.created))}",
                                    fontSize = 10.sp,
                                    color = muted,
                                    maxLines = 1
                                )
                            }
                        }
                        Row(Modifier.horizontalScroll(rememberScrollState())) {
                            DeskButton("载入", active = true) { change(ver.recipe); status = "已载入「${ver.name}」" }
                            if (onCompareRecipe != null) {
                                DeskButton("对照") { onCompareRecipe(ver.recipe); status = "对照版本「${ver.name}」" }
                            }
                            DeskButton("改名") { renaming = ver.name; renameText = ver.name }
                            DeskButton("删除") { pendingDelete=ver }
                        }
                    }
                }
            }
            if(visible.size>limit)DeskButton("显示更多 (${visible.size-limit})",Modifier.fillMaxWidth()){limit+=PresetCatalogPolicy.PAGE_SIZE}
        }
    }
    pendingDelete?.let{ver->
        AlertDialog(onDismissRequest={pendingDelete=null},shape=menuShape,title={Text("删除版本？")},text={Text(ver.name)},
            confirmButton={TextButton(onClick={
                pendingDelete=null
                scope.launch{
                    try{lib.deleteVersion(p,ver.name);list=lib.versions(p);status="已删除「${ver.name}」"}
                    catch(e:kotlinx.coroutines.CancellationException){throw e}
                    catch(_:Exception){status="删除失败"}
                }
            }){Text("删除")}},dismissButton={TextButton(onClick={pendingDelete=null}){Text("取消")}})
    }
}

@Composable
internal fun XmpPanel(p: Photo, lib: Library) {
    val scope = rememberCoroutineScope()
    var fields by remember(p.key) { mutableStateOf(List(xmpFieldLabels.size) { "" }) }
    var dirty by remember(p.key) { mutableStateOf(false) }
    var loaded by remember(p.key) { mutableStateOf(false) }
    var saving by remember(p.key) { mutableStateOf(false) }
    var retry by remember(p.key) { mutableIntStateOf(0) }
    var status by remember(p.key) { mutableStateOf("") }
    LaunchedEffect(p.key,retry) {
        loaded=false
        status=""
        try{
            fields=lib.loadXmp(p)
            dirty=false
            loaded=true
        }catch(e:kotlinx.coroutines.CancellationException){throw e}
        catch(e:LocalXmpStorage.Invalid){status=e.message.orEmpty()}
        catch(_:Exception){status="无法读取元数据，请重试"}
    }
    Column(Modifier.fillMaxWidth().padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text("XMP / IPTC（非破坏性记录）", fontSize = 13.sp, color = Color.White)
            if(!loaded){
                DeskButton(if(status.isEmpty())"读取中" else "重试",enabled=status.isNotEmpty()){retry++}
            }else{
                DeskButton(if(saving)"保存中" else "保存", active = dirty, enabled = dirty&&!saving) {
                    val pending=fields.toList()
                    saving=true
                    scope.launch {
                        try{
                            lib.saveXmp(p,pending)
                            dirty=false
                            status="已保存本地 XMP 记录"
                        }catch(e:kotlinx.coroutines.CancellationException){throw e}
                        catch(e:LocalXmpStorage.Invalid){status=e.message.orEmpty()}
                        catch(_:Exception){status="保存失败，编辑内容已保留"}
                        finally{saving=false}
                    }
                }
            }
        }
        if (status.isNotEmpty()) Text(status, fontSize = 11.sp, color = deskOrange)
        if(loaded){
            xmpFieldLabels.forEachIndexed { idx, label ->
                val multiline = idx == 1 || idx == 2 || idx == 3 || idx == 14
                OutlinedTextField(
                    value = fields[idx],
                    onValueChange = { v ->
                        fields = fields.toMutableList().apply { set(idx, v) }
                        dirty = true
                    },
                    label = { Text(label, fontSize = 12.sp) },
                    modifier = Modifier.fillMaxWidth(),
                    shape = controlShape,
                    enabled = !saving,
                    singleLine = !multiline,
                    maxLines = if (multiline) 3 else 1
                )
            }
            DeskButton("清空全部 XMP 字段",enabled=!saving) {
                fields = List(xmpFieldLabels.size) { "" }
                dirty = true
            }
        }
    }
}

@Composable
internal fun SelectivePasteDialog(
    source: Recipe,
    isRaw: Boolean,
    sourceRaw:Boolean?=null,
    onDismiss: () -> Unit,
    onApply: (PasteFields) -> Unit
) {
    var fields by remember { mutableStateOf(PasteFields.tone()) }
    AlertDialog(
        shape = menuShape,
        onDismissRequest = onDismiss,
        title = { Text("选择性粘贴调整") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("目标照片的评级、色标、保护、收藏、总开关与机内观感估算保持不变。", fontSize = 12.sp, color = muted)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    DeskButton("常用调色") { fields = PasteFields.tone() }
                    DeskButton("全选") { fields = PasteFields.all() }
                    DeskButton("清空") { fields = PasteFields() }
                }
                HorizontalDivider(color = rule)
                CheckRow("${PhotoEditCapability.of(isRaw).exposureLabel} (${formatSignedDecimal(source.ev)}${PhotoEditCapability.of(isRaw).exposureUnit})", fields.exposure) { fields = fields.copy(exposure = it) }
                CheckRow("白平衡与色温", fields.whiteBalance) { fields = fields.copy(whiteBalance = it) }
                CheckRow("色阶与曲线", fields.curves) { fields = fields.copy(curves = it) }
                CheckRow("色彩、人像与负片", fields.color) { fields = fields.copy(color = it) }
                CheckRow("风格、黑白、明暗与细节", fields.style) { fields = fields.copy(style = it) }
                CheckRow("旋转、裁剪与镜头校正", fields.geometry) { fields = fields.copy(geometry = it) }
                CheckRow("控制点与克隆补丁", fields.local) { fields = fields.copy(local = it) }
                if (source.maskStack.rasterIds.isNotEmpty()) Text("照片专属智能蒙版不参与跨图粘贴。", fontSize = 11.sp, color = muted)
                if(!allowRawAuthoring(isRaw,sourceRaw))Text("通用调整可粘贴，保留目标照片的 RAW 专属参数。",fontSize=11.sp,color=muted)
            }
        },
        dismissButton = { TextButton(onDismiss) { Text("取消") } },
        confirmButton = {
            TextButton({ onApply(fields) }, enabled = fields.any()) { Text("粘贴所选") }
        }
    )
}

@Composable
internal fun CheckRow(label: String, checked: Boolean, enabled: Boolean = true, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 42.dp).clip(controlShape)
            .clickable(enabled = enabled) { onChange(!checked) }.padding(end = 6.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Checkbox(checked = checked, onCheckedChange = onChange, enabled = enabled)
        Text(label, fontSize = 13.sp, color = if (enabled) Color.White else muted)
    }
}
