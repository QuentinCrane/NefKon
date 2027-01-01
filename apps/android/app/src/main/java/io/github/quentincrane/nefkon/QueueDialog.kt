package io.github.quentincrane.nefkon

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.coroutines.launch

/**
 * Batch Export & Offline Copy Queue Manager (Phase 3 Task 9).
 * Supports inspecting 100+ queued/failed tasks, retrying failed items,
 * removing individual entries, pausing/resuming, and clearing the queue safely.
 */
@Composable
internal fun QueueDialog(
    lib: Library,
    onDismiss: () -> Unit
) {
    val progress by lib.progress.collectAsState()
    val continueOnError by lib.continueBatchOnError.collectAsState()
    val scope = rememberCoroutineScope()
    var tasks by remember { mutableStateOf<List<Work>>(emptyList()) }

    LaunchedEffect(progress.pending, progress.busy, progress.text) {
        tasks = lib.loadQueueSnapshot()
    }

    val failedCount = remember(tasks) { tasks.count { it.error.isNotEmpty() } }

    AlertDialog(
        shape = menuShape,
        onDismissRequest = onDismiss,
        title = { Text("任务队列 · ${tasks.size} 项") },
        text = {
            Column(Modifier.fillMaxWidth().heightIn(max = 440.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (progress.text.isNotEmpty()) {
                    Row(
                        Modifier.fillMaxWidth().clip(controlShape).background(deskDark).padding(8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        if (progress.busy) {
                            CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                            Spacer(Modifier.width(8.dp))
                        }
                        Text(progress.text, Modifier.weight(1f), fontSize = 12.sp, color = Color.White)
                    }
                }
                CheckRow("单张失败时继续处理其余任务", continueOnError) {
                    lib.setContinueBatchOnError(it)
                }
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    if (progress.busy) {
                        DeskButton("暂停队列", active = true) { lib.pause() }
                    } else if (tasks.isNotEmpty()) {
                        DeskButton(if (failedCount > 0) "继续 / 重试失败" else "继续处理", active = true) {
                            lib.enqueue()
                        }
                    }
                    if (!progress.busy && tasks.isNotEmpty()) {
                        DeskButton("清空队列") {
                            scope.launch {
                                lib.clearQueue()
                                tasks = emptyList()
                            }
                        }
                    }
                }
                HorizontalDivider(color = rule)
                if (tasks.isEmpty()) {
                    Text("当前没有排队或失败的导出任务。", fontSize = 12.sp, color = muted)
                } else {
                    Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        tasks.take(120).forEachIndexed { idx, task ->
                            val kindLabel = when {
                                task.kind == "copy" -> "离线原片"
                                task.kind.startsWith("folder:") -> "导出目录 · ${task.options.outputColorSpace.shortTitle}"
                                else -> "导出相册 · ${task.options.outputColorSpace.shortTitle}"
                            }
                            Row(
                                Modifier.fillMaxWidth().clip(controlShape)
                                    .background(if (task.error.isNotEmpty()) Color(0xff3a2220) else deskDark)
                                    .padding(horizontal = 8.dp, vertical = 6.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Column(Modifier.weight(1f)) {
                                    Text("${idx + 1}. ${task.photo.name}", fontSize = 12.sp, color = Color.White, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Text(kindLabel, fontSize = 11.sp, color = muted, maxLines = 1)
                                    if (task.error.isNotEmpty()) {
                                        Text("失败：${task.error}", fontSize = 11.sp, color = deskOrange, maxLines = 2)
                                    }
                                }
                                if (!progress.busy) {
                                    DeskButton("移除") {
                                        scope.launch {
                                            lib.removeQueuedTask(task.id)
                                            tasks = lib.loadQueueSnapshot()
                                        }
                                    }
                                }
                            }
                        }
                        if (tasks.size > 120) {
                            Text("其余 ${tasks.size - 120} 项排队中…", fontSize = 11.sp, color = muted)
                        }
                    }
                }
            }
        },
        confirmButton = { TextButton(onDismiss) { Text("关闭") } }
    )
}

/**
 * Presets Manager Panel & Dialog: Built-in scene starters + user custom presets
 * with selective module recording and one-tap single or batch apply.
 */
@Composable
internal fun PresetsPanel(
    p: Photo,
    lib: Library,
    edit: Recipe,
    change: (Recipe) -> Unit,
    onBatchApplyPreset: ((AdjustmentPreset) -> Unit)? = null
) {
    val scope = rememberCoroutineScope()
    var customPresets by remember { mutableStateOf<List<AdjustmentPreset>>(emptyList()) }
    var newName by remember { mutableStateOf("") }
    var newCategory by remember { mutableStateOf("自定义") }
    var fields by remember { mutableStateOf(PasteFields.tone()) }
    var showCreate by remember { mutableStateOf(false) }
    var status by remember { mutableStateOf("") }

    LaunchedEffect(Unit) { customPresets = lib.loadPresets() }

    Column(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
            Text("预设与场景起步", fontSize = 13.sp, color = Color.White)
            DeskButton(if (showCreate) "收起新建" else "存为预设", active = showCreate) {
                showCreate = !showCreate
            }
        }
        NefKonDisclosure(visible = showCreate) {
            Column(
                Modifier.fillMaxWidth().clip(controlShape).background(deskDark).padding(8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                OutlinedTextField(
                    value = newName,
                    onValueChange = { newName = it },
                    modifier = Modifier.fillMaxWidth(),
                    shape = controlShape,
                    singleLine = true,
                    placeholder = { Text("输入预设名称（如 日系人像）", fontSize = 12.sp) }
                )
                OutlinedTextField(
                    value = newCategory,
                    onValueChange = { newCategory = it },
                    modifier = Modifier.fillMaxWidth(),
                    shape = controlShape,
                    singleLine = true,
                    placeholder = { Text("分类（如 人像 / 夜景 / 风光）", fontSize = 12.sp) }
                )
                Text("包含模块：", fontSize = 11.sp, color = muted)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    DeskButton("调色", active = fields == PasteFields.tone()) { fields = PasteFields.tone() }
                    DeskButton("全部", active = fields == PasteFields.all()) { fields = PasteFields.all() }
                }
                CheckRow("曝光", fields.exposure) { fields = fields.copy(exposure = it) }
                CheckRow("白平衡", fields.whiteBalance) { fields = fields.copy(whiteBalance = it) }
                CheckRow("曲线与色阶", fields.curves) { fields = fields.copy(curves = it) }
                CheckRow("色彩与肤色", fields.color) { fields = fields.copy(color = it) }
                CheckRow("风格、明暗与降噪", fields.style) { fields = fields.copy(style = it) }
                CheckRow("几何与裁剪", fields.geometry) { fields = fields.copy(geometry = it) }
                CheckRow("局部编辑", fields.local) { fields = fields.copy(local = it) }
                DeskButton("保存预设", active = newName.isNotBlank() && fields.any(), enabled = newName.isNotBlank() && fields.any()) {
                    val clean = newName.trim()
                    scope.launch {
                        val res = lib.savePreset(clean, newCategory.trim().ifEmpty { "自定义" }, edit, fields)
                        if (res.isSuccess) {
                            customPresets = lib.loadPresets()
                            newName = ""
                            showCreate = false
                            status = "已保存预设「$clean」"
                        } else {
                            status = res.exceptionOrNull()?.message ?: "保存失败"
                        }
                    }
                }
            }
        }
        if (status.isNotEmpty()) Text(status, fontSize = 11.sp, color = deskOrange)

        Text("内置独立显影场景预设", fontSize = 12.sp, color = deskOrange)
        BuiltinPresets.all.forEach { preset ->
            PresetRow(
                preset = preset,
                onApply = {
                    change(preset.applyTo(edit, p.raw))
                    status = "已套用「${preset.name}」"
                },
                onBatch = onBatchApplyPreset?.let { cb -> { cb(preset) } },
                onDelete = null
            )
        }

        if (customPresets.isNotEmpty()) {
            HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 2.dp))
            Text("自定义预设 (${customPresets.size})", fontSize = 12.sp, color = deskOrange)
            customPresets.forEach { preset ->
                PresetRow(
                    preset = preset,
                    onApply = {
                        change(preset.applyTo(edit, p.raw))
                        status = "已套用「${preset.name}」"
                    },
                    onBatch = onBatchApplyPreset?.let { cb -> { cb(preset) } },
                    onDelete = {
                        scope.launch {
                            lib.deletePreset(preset.name)
                            customPresets = lib.loadPresets()
                            status = "已删除预设「${preset.name}」"
                        }
                    }
                )
            }
        }
    }
}

@Composable
private fun PresetRow(
    preset: AdjustmentPreset,
    onApply: () -> Unit,
    onBatch: (() -> Unit)?,
    onDelete: (() -> Unit)?
) {
    Row(
        Modifier.fillMaxWidth().clip(controlShape).background(deskDark).padding(horizontal = 8.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(Modifier.weight(1f)) {
            Text(preset.name, fontSize = 13.sp, color = Color.White, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(preset.category, fontSize = 10.sp, color = muted)
        }
        DeskButton("套用", active = true, click = onApply)
        if (onBatch != null) DeskButton("批量", click = onBatch)
        if (onDelete != null) DeskButton("删", click = onDelete)
    }
}
