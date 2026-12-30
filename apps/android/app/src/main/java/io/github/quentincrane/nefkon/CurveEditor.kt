package io.github.quentincrane.nefkon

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
import androidx.compose.ui.unit.*
import kotlinx.coroutines.launch
import kotlin.math.hypot
import kotlin.math.roundToInt

private val curveChannelNames = listOf("RGB", "红色", "绿色", "蓝色")
private val curveChannelColors = listOf(Color(0xffd6d6d6), Color(0xffff8585), Color(0xff9be49a), Color(0xff9dbbff))

@Composable
internal fun CurveEditorPanel(
    edit: Recipe,
    compact: Boolean,
    change: (Recipe) -> Unit
) {
    var channel by rememberSaveable { mutableIntStateOf(0) }
    var selectedNode by rememberSaveable { mutableIntStateOf(0) }
    val currentEdit by rememberUpdatedState(edit)
    val currentChange by rememberUpdatedState(change)
    val free = edit.freeCurves[channel]
    val strokeColor = curveChannelColors[channel]

    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
        DeskMenu(curveChannelNames[channel], curveChannelNames, channel) { channel = it; selectedNode = 0 }
        DeskButton("重设当前曲线") { change(edit.resetChannelCurve(channel)) }
    }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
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

    val canvasSize = if (compact) 168.dp else 212.dp
    var dragIndex by remember { mutableStateOf<Int?>(null) }

    Box(Modifier.fillMaxWidth().padding(vertical = 4.dp), contentAlignment = Alignment.Center) {
        Canvas(
            Modifier.size(canvasSize)
                .clip(frameShape)
                .background(Color(0xff101010))
                .border(1.dp, rule, frameShape)
                .pointerInput(channel, free.active) {
                    detectTapGestures { tap ->
                        val nx = (tap.x / size.width).coerceIn(0.005f, 0.995f)
                        val ny = (1f - tap.y / size.height).coerceIn(0f, 1f)
                        val latest = currentEdit
                        val fc = latest.freeCurves[channel]
                        if (fc.active) {
                            val nearest = fc.nodes.indexOfFirst { (x, y) ->
                                hypot(x * size.width - tap.x, (1f - y) * size.height - tap.y) < 28f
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
                }
                .pointerInput(channel, free.active) {
                    detectDragGestures(
                        onDragStart = { start ->
                            val latest = currentEdit
                            val fc = latest.freeCurves[channel]
                            if (fc.active) {
                                val nx = (start.x / size.width).coerceIn(0.005f, 0.995f)
                                val ny = (1f - start.y / size.height).coerceIn(0f, 1f)
                                val nearest = fc.nodes.indexOfFirst { (x, y) ->
                                    hypot(x * size.width - start.x, (1f - y) * size.height - start.y) < 32f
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
                        onDragEnd = { dragIndex = null },
                        onDragCancel = { dragIndex = null },
                        onDrag = { ptr, _ ->
                            val idx = dragIndex ?: return@detectDragGestures
                            val nx = (ptr.position.x / size.width).coerceIn(0.005f, 0.995f)
                            val ny = (1f - ptr.position.y / size.height).coerceIn(0f, 1f)
                            val latest = currentEdit
                            if (latest.freeCurves[channel].active) {
                                currentChange(latest.setFreeCurve(channel, latest.freeCurves[channel].moveNode(idx, nx, ny)))
                            } else {
                                val delta = (ny - (idx + 1) / 4f).coerceIn(-0.25f, 0.25f)
                                currentChange(latest.setCurvePoint(channel, idx, delta))
                            }
                        }
                    )
                }
        ) {
            for (i in 1..3) {
                val x = size.width * i / 4f
                val y = size.height * i / 4f
                drawLine(Color(0xff383838), Offset(x, 0f), Offset(x, size.height))
                drawLine(Color(0xff383838), Offset(0f, y), Offset(size.width, y))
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
                        radius = (if (sel) 5.5f else 4f).dp.toPx(),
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
    }

    if (free.active) {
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
    canvasTool: CanvasTool,
    onCanvasTool: (CanvasTool) -> Unit,
    activeLocal: Int,
    onSelectLocal: (Int) -> Unit,
    activePatch: Int,
    onSelectPatch: (Int) -> Unit,
    change: (Recipe) -> Unit
) {
    CheckRow("启用独立局部调整", edit.isGroupEnabled(GROUP_LOCAL)) {
        change(edit.setGroupEnabled(GROUP_LOCAL, it))
    }
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
        DeskButton(
            if (canvasTool == CanvasTool.LocalPoint) "结束点选" else "图上点选控制点",
            active = canvasTool == CanvasTool.LocalPoint
        ) {
            onCanvasTool(if (canvasTool == CanvasTool.LocalPoint) CanvasTool.None else CanvasTool.LocalPoint)
        }
        DeskButton("添加中心点", enabled = edit.local.any { !it.active }) {
            val idx = edit.local.indexOfFirst { !it.active }
            if (idx >= 0) {
                onSelectLocal(idx)
                change(
                    edit.setLocalPoint(idx, LocalPointState(true, 0.5f, 0.5f, 0.15f, 0f, 0f))
                        .setGroupEnabled(GROUP_LOCAL, true)
                )
            }
        }
    }
    val activeLocals = edit.local.withIndex().filter { it.value.active }
    if (activeLocals.isNotEmpty()) {
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
            activeLocals.forEach { (i, _) ->
                DeskTab("点 ${i + 1}", active = i == activeLocal) { onSelectLocal(i) }
            }
        }
        val idx = activeLocals.firstOrNull { it.index == activeLocal }?.index ?: activeLocals.first().index
        val pt = edit.local[idx]
        FloatParam("位置 X", pt.x * 100f, 0f..100f, 1f, 0, "%", null, resetValue = 50f) {
            change(edit.setLocalPoint(idx, pt.copy(x = it / 100f)))
        }
        FloatParam("位置 Y", pt.y * 100f, 0f..100f, 1f, 0, "%", null, resetValue = 50f) {
            change(edit.setLocalPoint(idx, pt.copy(y = it / 100f)))
        }
        FloatParam("范围", pt.radius * 100f, 1f..50f, 1f, 0, "%", null, resetValue = 15f) {
            change(edit.setLocalPoint(idx, pt.copy(radius = it / 100f)))
        }
        FloatParam("局部曝光", pt.ev, -3f..3f, 0.05f, 2, " EV", null) {
            change(edit.setLocalPoint(idx, pt.copy(ev = it)))
        }
        FloatParam("局部饱和度", pt.saturation * 100f, -100f..100f, 1f, 0, "%", null) {
            change(edit.setLocalPoint(idx, pt.copy(saturation = it / 100f)))
        }
        DeskButton("删除控制点 ${idx + 1}") { change(edit.setLocalPoint(idx, LocalPointState())) }
    }
    HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 4.dp))
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
        DeskButton(
            if (canvasTool == CanvasTool.ClonePatch) "结束克隆" else "图上点选克隆补丁",
            active = canvasTool == CanvasTool.ClonePatch
        ) {
            onCanvasTool(if (canvasTool == CanvasTool.ClonePatch) CanvasTool.None else CanvasTool.ClonePatch)
        }
        DeskButton("添加补丁", enabled = edit.patches.any { !it.active }) {
            val idx = edit.patches.indexOfFirst { !it.active }
            if (idx >= 0) {
                onSelectPatch(idx)
                change(edit.setClonePatch(idx, ClonePatchState(true, 0.4f, 0.5f, 0.5f, 0.5f, 0.06f)))
            }
        }
    }
    val activePatches = edit.patches.withIndex().filter { it.value.active }
    if (activePatches.isNotEmpty()) {
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
            activePatches.forEach { (i, _) ->
                DeskTab("补丁 ${i + 1}", active = i == activePatch) { onSelectPatch(i) }
            }
        }
        val idx = activePatches.firstOrNull { it.index == activePatch }?.index ?: activePatches.first().index
        val patch = edit.patches[idx]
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
        FloatParam("羽化半径", patch.radius * 100f, 1f..25f, 1f, 0, "%", null, resetValue = 6f) {
            change(edit.setClonePatch(idx, patch.copy(radius = it / 100f)))
        }
        DeskButton("删除补丁 ${idx + 1}") { change(edit.setClonePatch(idx, ClonePatchState())) }
    }
    Text("独立圆形羽化蒙版与克隆补丁；非原厂 U Point。", fontSize = 11.sp, color = muted)
}

@Composable
internal fun VersionsPanel(p: Photo, lib: Library, edit: Recipe, change: (Recipe) -> Unit) {
    val scope = rememberCoroutineScope()
    var list by remember(p.key) { mutableStateOf<List<NamedVersion>>(emptyList()) }
    var name by remember(p.key) { mutableStateOf("") }
    var status by remember(p.key) { mutableStateOf("") }
    LaunchedEffect(p.key) { list = lib.versions(p) }
    Column(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        OutlinedTextField(
            value = name,
            onValueChange = { name = it },
            modifier = Modifier.fillMaxWidth(),
            shape = controlShape,
            singleLine = true,
            placeholder = { Text("输入版本名称") }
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
        if (status.isNotEmpty()) Text(status, fontSize = 11.sp, color = muted)
        if (list.isEmpty()) {
            Text("暂无具名版本。保存后可随时回溯并随桌面配方包导出。", fontSize = 12.sp, color = muted)
        } else {
            list.forEach { ver ->
                Row(
                    Modifier.fillMaxWidth().clip(controlShape).background(deskDark).padding(horizontal = 8.dp, vertical = 2.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(ver.name, Modifier.weight(1f), fontSize = 13.sp, maxLines = 1)
                    DeskButton("应用", active = true) { change(ver.recipe); status = "已载入「${ver.name}」" }
                    DeskButton("删除") {
                        scope.launch {
                            lib.deleteVersion(p, ver.name)
                            list = lib.versions(p)
                        }
                    }
                }
            }
        }
    }
}

@Composable
internal fun XmpPanel(p: Photo, lib: Library) {
    val scope = rememberCoroutineScope()
    var fields by remember(p.key) { mutableStateOf(List(xmpFieldLabels.size) { "" }) }
    var dirty by remember(p.key) { mutableStateOf(false) }
    var status by remember(p.key) { mutableStateOf("") }
    LaunchedEffect(p.key) {
        fields = lib.loadXmp(p)
        dirty = false
        status = ""
    }
    Column(Modifier.fillMaxWidth().padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text("XMP / IPTC（本地独立记录）", fontSize = 13.sp, color = Color.White)
            DeskButton("保存", active = dirty, enabled = dirty) {
                scope.launch {
                    lib.saveXmp(p, fields)
                    dirty = false
                    status = "已保存本地 XMP 记录"
                }
            }
        }
        if (status.isNotEmpty()) Text(status, fontSize = 11.sp, color = deskOrange)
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
                singleLine = !multiline,
                maxLines = if (multiline) 3 else 1
            )
        }
        DeskButton("清空全部 XMP 字段") {
            fields = List(xmpFieldLabels.size) { "" }
            dirty = true
        }
    }
}

@Composable
internal fun SelectivePasteDialog(
    source: Recipe,
    isRaw: Boolean,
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
                Text("目标照片的评级、色标、保护、总开关与机内观感估算保持不变。", fontSize = 12.sp, color = muted)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    DeskButton("常用调色") { fields = PasteFields.tone() }
                    DeskButton("全选") { fields = PasteFields.all() }
                    DeskButton("清空") { fields = PasteFields() }
                }
                HorizontalDivider(color = rule)
                CheckRow("曝光补偿 (${formatSignedDecimal(source.ev)} EV)", fields.exposure) { fields = fields.copy(exposure = it) }
                CheckRow("白平衡与色温", fields.whiteBalance) { fields = fields.copy(whiteBalance = it) }
                CheckRow("色阶与曲线", fields.curves) { fields = fields.copy(curves = it) }
                CheckRow("色彩、人像与负片", fields.color) { fields = fields.copy(color = it) }
                CheckRow("风格、明暗、降噪与锐化", fields.style) { fields = fields.copy(style = it) }
                CheckRow("旋转、裁剪与镜头校正", fields.geometry) { fields = fields.copy(geometry = it) }
                CheckRow("控制点与克隆补丁", fields.local) { fields = fields.copy(local = it) }
                if (!isRaw && source.rawDenoise > 0) {
                    Text("当前为普通图像，将忽略传统 RAW 降噪强度。", fontSize = 11.sp, color = muted)
                }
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
