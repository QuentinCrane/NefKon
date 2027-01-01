package io.github.quentincrane.nefkon

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

// Compound multi-criteria filter matching crates/core/src/catalog.rs::Filter + favorite.
data class CompoundFilter(
    val ratings: Set<Int> = emptySet(),       // -1 (reject), 0 (unrated), 1..5
    val labels: Set<Int> = emptySet(),        // 0..9
    val protected: Boolean? = null,           // null=all, true=only protected, false=unprotected
    val favorite: Boolean? = null,            // null=all, true=only favorites, false=non-favorites
    val format: Int = 0,                      // 0=all, 1=RAW, 2=JPEG, 3=TIFF, 4=PNG
    val editedOnly: Boolean? = null           // null=all, true=edited, false=unedited
) {
    fun active() = ratings.isNotEmpty() || labels.isNotEmpty() || protected != null ||
        favorite != null || format != 0 || editedOnly != null

    fun matches(p: Photo, mark: Mark): Boolean {
        if (ratings.isNotEmpty() && mark.stars !in ratings) return false
        if (labels.isNotEmpty() && mark.label !in labels) return false
        if (protected != null && mark.protected != protected) return false
        if (favorite != null && mark.favorite != favorite) return false
        if (editedOnly != null && mark.edited != editedOnly) return false
        return when (format) {
            1 -> p.raw
            2 -> p.jpeg
            3 -> p.tiff
            4 -> p.png
            else -> true
        }
    }

    fun summary(): String {
        if (!active()) return "筛选"
        val parts = mutableListOf<String>()
        if (favorite == true) parts += "收藏"
        if (ratings.isNotEmpty()) parts += "评级(${ratings.size})"
        if (labels.isNotEmpty()) parts += "标签(${labels.size})"
        if (protected == true) parts += "已保护"
        if (protected == false) parts += "未保护"
        if (format > 0) parts += formatLabels[format]
        if (editedOnly == true) parts += "已调"
        if (editedOnly == false) parts += "未调"
        return parts.joinToString("·")
    }

    companion object {
        val formatLabels = listOf("全部格式", "NEF / NRW", "JPEG", "TIFF", "PNG")
        val ratingItems = listOf(-1 to "待删除", 0 to "未评级", 1 to "1★", 2 to "2★", 3 to "3★", 4 to "4★", 5 to "5★")
    }
}

@Composable
internal fun CompoundFilterDialog(
    initial: CompoundFilter,
    pairRawJpeg: Boolean,
    onPairChange: (Boolean) -> Unit,
    onDismiss: () -> Unit,
    onApply: (CompoundFilter) -> Unit
) {
    var f by remember { mutableStateOf(initial) }
    AlertDialog(
        shape = menuShape,
        onDismissRequest = onDismiss,
        title = { Text("组合筛选") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("同组条件任一匹配，跨组条件同时匹配。", fontSize = 12.sp, color = muted)
                Text("格式", fontSize = 13.sp, color = deskOrange)
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
                    CompoundFilter.formatLabels.forEachIndexed { idx, name ->
                        DeskButton(name, active = f.format == idx) { f = f.copy(format = idx) }
                    }
                }
                Text("评级（可多选）", fontSize = 13.sp, color = deskOrange)
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
                    CompoundFilter.ratingItems.forEach { (r, label) ->
                        val on = r in f.ratings
                        DeskButton(label, active = on) {
                            f = f.copy(ratings = if (on) f.ratings - r else f.ratings + r)
                        }
                    }
                }
                Text("颜色标签（可多选）", fontSize = 13.sp, color = deskOrange)
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    (0..9).chunked(5).forEach { row ->
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                            row.forEach { idx ->
                                val on = idx in f.labels
                                Box(
                                    Modifier.weight(1f).height(42.dp).padding(2.dp)
                                        .clip(controlShape)
                                        .background(if (on) studioSelected else deskDark)
                                        .border(1.dp, if (on) deskOrange else rule, controlShape)
                                        .clickable {
                                            f = f.copy(labels = if (on) f.labels - idx else f.labels + idx)
                                        },
                                    contentAlignment = Alignment.Center
                                ) {
                                    Text(
                                        if (idx == 0) "无" else "● $idx",
                                        color = if (idx == 0) muted else colors[idx],
                                        fontSize = 12.sp
                                    )
                                }
                            }
                        }
                    }
                }
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
                    Text("收藏：", fontSize = 12.sp, color = muted)
                    listOf(null to "全部", true to "已收藏", false to "未收藏").forEach { (v, label) ->
                        DeskButton(label, active = f.favorite == v) { f = f.copy(favorite = v) }
                    }
                }
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
                    Text("保护：", fontSize = 12.sp, color = muted)
                    listOf(null to "全部", true to "已保护", false to "未保护").forEach { (v, label) ->
                        DeskButton(label, active = f.protected == v) { f = f.copy(protected = v) }
                    }
                }
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
                    Text("调整：", fontSize = 12.sp, color = muted)
                    listOf(null to "全部", true to "已调整", false to "未调整").forEach { (v, label) ->
                        DeskButton(label, active = f.editedOnly == v) { f = f.copy(editedOnly = v) }
                    }
                }
                HorizontalDivider(color = rule)
                CheckRow("合并同名 RAW + JPEG 对", pairRawJpeg, onChange = onPairChange)
            }
        },
        dismissButton = {
            Row {
                TextButton({ f = CompoundFilter() }) { Text("重置") }
                TextButton(onDismiss) { Text("取消") }
            }
        },
        confirmButton = { TextButton({ onApply(f) }) { Text("应用") } }
    )
}

@Composable
internal fun BatchGradeDialog(
    a: Album,
    lib: Library,
    currentPhoto: Photo,
    currentRecipe: Recipe,
    visiblePhotos: List<Photo>,
    selectedKeys: Set<String>,
    onDismiss: () -> Unit
) {
    val pinned by lib.pinnedGrade.collectAsState()
    val canUndo by lib.canUndoBatchGrade.collectAsState()
    var usePinned by remember { mutableStateOf(pinned != null) }
    val sample = if (usePinned && pinned != null) pinned!! else GradeSample(currentPhoto, currentRecipe)
    val selectedTargets = remember(visiblePhotos, selectedKeys, sample.photo.key) {
        visiblePhotos.filter { it.key in selectedKeys && it.key != sample.photo.key }
    }
    var allVisible by remember { mutableStateOf(selectedTargets.isEmpty()) }
    var fields by remember { mutableStateOf(PasteFields.tone()) }

    val targets = remember(allVisible, visiblePhotos, selectedTargets, sample.photo.key) {
        if (allVisible) visiblePhotos.filter { it.key != sample.photo.key } else selectedTargets
    }
    val protectedCount = remember(targets, a.marks) { targets.count { a.mark(it).protected } }
    val applicable = (targets.size - protectedCount).coerceAtLeast(0)

    AlertDialog(
        shape = menuShape,
        onDismissRequest = onDismiss,
        title = { Text("批量调色") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                if (pinned != null) {
                    Row {
                        DeskButton("已记录样片", active = usePinned) { usePinned = true }
                        DeskButton("当前照片", active = !usePinned) { usePinned = false }
                    }
                }
                Text("样片：${sample.photo.name}   ${PhotoEditCapability.of(sample.photo.raw).exposureLabel} ${formatSignedDecimal(sample.recipe.ev)}${PhotoEditCapability.of(sample.photo.raw).exposureUnit}", fontSize = 13.sp, color = deskOrange)
                Row {
                    DeskButton("仅选中照片 (${selectedTargets.size})", active = !allVisible, enabled = selectedTargets.isNotEmpty()) { allVisible = false }
                    DeskButton("当前筛选结果", active = allVisible) { allVisible = true }
                }
                Text("目标 $applicable 张 · 跳过受保护 $protectedCount 张", fontSize = 12.sp, color = muted)
                HorizontalDivider(color = rule)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    DeskButton("常用调色") { fields = PasteFields.tone() }
                    DeskButton("全选参数") { fields = PasteFields.all() }
                    DeskButton("清空参数") { fields = PasteFields() }
                }
                CheckRow("RAW 曝光 / 后期亮度", fields.exposure) { fields = fields.copy(exposure = it) }
                CheckRow("白平衡与色温", fields.whiteBalance) { fields = fields.copy(whiteBalance = it) }
                CheckRow("色阶与曲线", fields.curves) { fields = fields.copy(curves = it) }
                CheckRow("色彩、人像与负片", fields.color) { fields = fields.copy(color = it) }
                CheckRow("风格、明暗、降噪与锐化", fields.style) { fields = fields.copy(style = it) }
                CheckRow("旋转、裁剪与镜头校正", fields.geometry) { fields = fields.copy(geometry = it) }
                CheckRow("控制点与克隆补丁", fields.local) { fields = fields.copy(local = it) }
                if (sample.recipe.maskStack.rasterIds.isNotEmpty()) Text("照片专属智能蒙版不参与跨图套用。", fontSize = 11.sp, color = muted)
                Text("保留评级、标签、保护、收藏、机内观感估算与总开关。样片本身不参与套用。", fontSize = 11.sp, color = muted)
            }
        },
        dismissButton = {
            Row {
                if (canUndo) TextButton({ lib.undoBatchGrade(); onDismiss() }) { Text("撤销上次") }
                TextButton(onDismiss) { Text("取消") }
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    lib.applyBatchGrade(sample, fields, targets)
                    onDismiss()
                },
                enabled = applicable > 0 && fields.any()
            ) { Text("套用到 $applicable 张") }
        }
    )
}

@Composable
internal fun BurstDialog(
    a: Album,
    lib: Library,
    visiblePhotos: List<Photo>,
    selectedKeys: Set<String>,
    onCompareGroup: (group: List<Photo>, pinned: Photo?) -> Unit,
    onDismiss: () -> Unit
) {
    val rawPhotos = remember(visiblePhotos) { visiblePhotos.filter { it.raw } }
    val manualSelection = remember(rawPhotos, selectedKeys) { rawPhotos.filter { it.key in selectedKeys } }
    var manual by remember { mutableStateOf(manualSelection.size > 1) }
    var gap by rememberSaveable { mutableIntStateOf(2) }
    var loading by remember { mutableStateOf(true) }
    var shots by remember { mutableStateOf<List<BurstShot>>(emptyList()) }
    var groupIdx by remember { mutableIntStateOf(0) }
    var pinned by remember { mutableStateOf<Photo?>(null) }

    var relative by remember { mutableStateOf(true) }
    var fields by remember { mutableStateOf(listOf(true, false, false, false, false, false)) }
    var values by remember { mutableStateOf(listOf(0f, 0f, 0f, 0f, 0f, 0f)) }
    val canUndo by lib.canUndoGroupTweak.collectAsState()
    val canRedo by lib.canRedoGroupTweak.collectAsState()

    LaunchedEffect(rawPhotos) {
        loading = true
        shots = withContext(Dispatchers.IO) {
            rawPhotos.map { p ->
                val meta = lib.inspect(p)
                val cam = listOf(meta?.make.orEmpty(), meta?.model.orEmpty()).filter { it.isNotEmpty() }.joinToString(" ")
                BurstShot(p, cam, meta?.captureTicksMs())
            }
        }
        loading = false
    }

    val groups = remember(manual, manualSelection, shots, gap) {
        if (manual && manualSelection.size > 1) listOf(manualSelection)
        else BurstLogic.groupByTime(shots, gap)
    }
    val safeGroupIdx = groupIdx.coerceIn(0, (groups.size - 1).coerceAtLeast(0))
    val currentGroup = groups.getOrNull(safeGroupIdx).orEmpty()

    AlertDialog(
        shape = menuShape,
        onDismissRequest = onDismiss,
        title = { Text("连拍审片 · 独立工作台") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text("先统一微调，再逐张比较与标记；不会删除任何原片。", fontSize = 12.sp, color = muted)
                if (loading) Row(verticalAlignment = Alignment.CenterVertically) {
                    CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                    Spacer(Modifier.width(8.dp))
                    Text("读取拍摄时间…", fontSize = 12.sp)
                }
                Row {
                    DeskButton("拍摄时间分组", active = !manual) { manual = false; groupIdx = 0; pinned = null }
                    DeskButton("手选组 (${manualSelection.size})", active = manual, enabled = manualSelection.size > 1) {
                        manual = true; groupIdx = 0; pinned = null
                    }
                }
                if (!manual) {
                    FloatParam("相邻间隔", gap.toFloat(), 1f..30f, 1f, 0, " 秒", resetValue = 2f) {
                        gap = it.toInt().coerceIn(1, 30); groupIdx = 0; pinned = null
                    }
                }
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                    DeskButton("上一组", enabled = safeGroupIdx > 0) { groupIdx = safeGroupIdx - 1; pinned = null }
                    Text("组 ${if (groups.isEmpty()) 0 else safeGroupIdx + 1} / ${groups.size}", fontSize = 13.sp)
                    DeskButton("下一组", enabled = safeGroupIdx + 1 < groups.size) { groupIdx = safeGroupIdx + 1; pinned = null }
                }
                if (currentGroup.isEmpty()) {
                    Text("当前筛选结果中没有可用的 RAW 照片。", fontSize = 12.sp, color = muted)
                } else {
                    val kept = currentGroup.count { a.mark(it).stars > 0 }
                    val rej = currentGroup.count { a.mark(it).stars < 0 }
                    val undecided = currentGroup.size - kept - rej
                    Text("本组 ${currentGroup.size} 张 · 保留 $kept · 待删除 $rej · 未决定 $undecided", fontSize = 12.sp, color = deskOrange)
                    Row(Modifier.horizontalScroll(rememberScrollState())) {
                        DeskButton("进入对比本组", active = true, enabled = currentGroup.size >= 2) {
                            onCompareGroup(currentGroup, pinned?.takeIf { it in currentGroup })
                            onDismiss()
                        }
                        val sel = a.selected?.takeIf { it in currentGroup }
                        if (pinned != null) {
                            DeskButton("取消固定 (${pinned!!.name.take(12)})") { pinned = null }
                        } else if (sel != null) {
                            DeskButton("跨批固定当前照片") { pinned = sel }
                        }
                    }
                    HorizontalDivider(color = rule)
                    Text("整组统一微调", fontSize = 13.sp, color = Color.White)
                    Row {
                        DeskButton("相对增量", active = relative) { relative = true }
                        DeskButton("同一绝对值", active = !relative) { relative = false }
                    }
                    val names = listOf("曝光 EV", "阴影", "亮部", "对比度", "冷暖", "色调")
                    names.forEachIndexed { idx, label ->
                        CheckRow(label, fields[idx]) { on ->
                            fields = fields.toMutableList().apply { set(idx, on) }
                        }
                        if (fields[idx]) {
                            val range = if (idx == 0) -2f..2f else -100f..100f
                            val step = if (idx == 0) 0.05f else 1f
                            val dec = if (idx == 0) 2 else 0
                            FloatParam(label, values[idx], range, step, dec, if (idx == 0) " EV" else "%") { v ->
                                values = values.toMutableList().apply { set(idx, v) }
                            }
                        }
                    }
                    val canApply = fields.any { it } && (!relative || fields.indices.any { fields[it] && kotlin.math.abs(values[it]) > 1e-4f })
                    Row(Modifier.horizontalScroll(rememberScrollState())) {
                        DeskButton("应用整组微调", active = canApply, enabled = canApply) {
                            lib.applyGroupTweak(currentGroup, fields, values, relative)
                            if (relative) values = listOf(0f, 0f, 0f, 0f, 0f, 0f)
                        }
                        DeskButton("撤销整组", enabled = canUndo) { lib.undoGroupTweak() }
                        DeskButton("重做整组", enabled = canRedo) { lib.redoGroupTweak() }
                    }
                }
            }
        },
        confirmButton = { TextButton(onDismiss) { Text("关闭") } }
    )
}

@Composable
internal fun AdvancedExportDialog(
    lib: Library,
    list: List<Photo>,
    busy: Progress,
    onExportGallery: (ExportOptions) -> Unit,
    onExportFolder: (ExportOptions) -> Unit,
    onCopyOffline: () -> Unit,
    onExportBundle: () -> Unit,
    onExportSidecars: () -> Unit,
    onImportBundle: () -> Unit,
    onDismiss: () -> Unit
) {
    val defaultSpace by lib.defaultExportColorSpace.collectAsState()
    var format by rememberSaveable { mutableIntStateOf(0) }
    var quality by rememberSaveable { mutableIntStateOf(95) }
    var sizeChoice by rememberSaveable { mutableIntStateOf(0) }
    var colorSpaceWire by rememberSaveable { mutableIntStateOf(defaultSpace.wire) }
    var embedIcc by rememberSaveable { mutableStateOf(true) }
    var customIccUri by rememberSaveable { mutableStateOf("") }
    var customIccValidation by remember { mutableStateOf<IccValidation?>(null) }
    var keepExif by rememberSaveable { mutableStateOf(true) }
    var embedXmp by rememberSaveable { mutableStateOf(true) }
    var naming by rememberSaveable { mutableIntStateOf(0) }
    var prefix by rememberSaveable { mutableStateOf("") }
    var suffix by rememberSaveable { mutableStateOf("") }

    val scope = rememberCoroutineScope()
    val iccPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            customIccUri = uri.toString()
            colorSpaceWire = OutputColorSpace.CustomIcc.wire
            embedIcc = true
            scope.launch {
                customIccValidation = lib.studio.validateIcc(OutputColorSpace.CustomIcc, uri)
            }
        }
    }

    val formats = listOf("JPEG", "TIFF 16 位 (LZW)", "TIFF 8 位 (LZW)", "TIFF 16 位 (无压缩)", "TIFF 8 位 (无压缩)")
    val sizes = listOf("原尺寸", "长边 2048 px", "长边 2000 px", "短边 2000 px", "长边 4096 px")
    val namingLabels = listOf("原名 + _export", "原名 + _NK_任务号", "原名")
    val selectedSpace = OutputColorSpace.fromWire(colorSpaceWire)
    val customIccReady = selectedSpace != OutputColorSpace.CustomIcc || (customIccValidation?.ok == true && customIccUri.isNotEmpty())

    fun buildOptions(): ExportOptions {
        val (edge, short) = when (sizeChoice) {
            1 -> 2048 to false
            2 -> 2000 to false
            3 -> 2000 to true
            4 -> 4096 to false
            else -> 0 to false
        }
        return ExportOptions(
            format = format,
            quality = quality,
            limitEdge = edge,
            shortEdge = short,
            keepExif = keepExif,
            embedXmp = embedXmp,
            naming = naming,
            prefix = prefix,
            suffix = suffix,
            colorSpace = selectedSpace.wire,
            embedIcc = if (selectedSpace != OutputColorSpace.Srgb) true else embedIcc,
            iccUri = if (selectedSpace == OutputColorSpace.CustomIcc) customIccUri else "",
            iccSha256 = if (selectedSpace == OutputColorSpace.CustomIcc) customIccValidation?.sha256.orEmpty() else ""
        )
    }

    AlertDialog(
        shape = menuShape,
        onDismissRequest = onDismiss,
        title = { Text("导出与三端交接 · ${list.size} 张照片") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text("按已保存的调整生成成片，原片保持只读不变。", fontSize = 12.sp, color = muted)
                Text("格式", fontSize = 12.sp, color = deskOrange)
                DeskMenu(formats[format], formats, format, field = true) { format = it }
                if (format == 0) {
                    FloatParam("JPEG 质量", quality.toFloat(), 60f..100f, 1f, 0, "", resetValue = 95f) {
                        quality = it.toInt().coerceIn(60, 100)
                    }
                }
                Text("输出色彩空间与 ICC 色彩管理", fontSize = 12.sp, color = deskOrange)
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
                    OutputColorSpace.entries.forEach { sp ->
                        DeskButton(sp.shortTitle, active = selectedSpace == sp) {
                            colorSpaceWire = sp.wire
                            if (sp != OutputColorSpace.Srgb) embedIcc = true
                            if (sp == OutputColorSpace.CustomIcc && customIccUri.isEmpty()) {
                                iccPicker.launch(arrayOf("*/*"))
                            }
                        }
                    }
                }
                Text(selectedSpace.summary, fontSize = 11.sp, color = muted)
                if (selectedSpace == OutputColorSpace.Srgb) {
                    CheckRow("嵌入标准 sRGB ICC 配置", embedIcc) { embedIcc = it }
                } else if (selectedSpace == OutputColorSpace.CustomIcc) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        DeskButton("选择 ICC/ICM 文件…", active = !customIccReady) { iccPicker.launch(arrayOf("*/*")) }
                        val v = customIccValidation
                        if (v != null) {
                            Text(
                                if (v.ok) "已校验 · ${v.sha256.take(10)}…" else v.error,
                                fontSize = 11.sp,
                                color = if (v.ok) deskOrange else Color(0xffff6e6e)
                            )
                        }
                    }
                }
                Text("尺寸（Lanczos3 高质量缩放）", fontSize = 12.sp, color = deskOrange)
                DeskMenu(sizes[sizeChoice], sizes, sizeChoice, field = true) { sizeChoice = it }
                Text("命名规则", fontSize = 12.sp, color = deskOrange)
                DeskMenu(namingLabels[naming], namingLabels, naming, field = true) { naming = it }
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    OutlinedTextField(prefix, { prefix = it }, Modifier.weight(1f), shape = controlShape, singleLine = true, placeholder = { Text("前缀", fontSize = 12.sp) })
                    OutlinedTextField(suffix, { suffix = it }, Modifier.weight(1f), shape = controlShape, singleLine = true, placeholder = { Text("后缀", fontSize = 12.sp) })
                }
                CheckRow("保留拍摄 EXIF（不含定位与机身序列号）", keepExif) { keepExif = it }
                CheckRow("嵌入已保存的本地 XMP / IPTC", embedXmp) { embedXmp = it }
                HorizontalDivider(color = rule)
                Button(
                    onClick = { onExportGallery(buildOptions()) },
                    modifier = Modifier.fillMaxWidth(),
                    shape = controlShape,
                    enabled = !busy.busy && customIccReady
                ) { Text(if (format == 0) "导出 ${selectedSpace.shortTitle} JPEG 到相册" else "导出 ${selectedSpace.shortTitle} TIFF 到相册") }
                OutlinedButton(
                    onClick = { onExportFolder(buildOptions()) },
                    modifier = Modifier.fillMaxWidth(),
                    shape = controlShape,
                    enabled = !busy.busy && customIccReady
                ) { Text("导出到自选目录…") }
                HorizontalDivider(color = rule)
                Text("离线与跨端无损交接", fontSize = 12.sp, color = deskOrange)
                OutlinedButton(
                    onClick = onCopyOffline,
                    modifier = Modifier.fillMaxWidth(),
                    shape = controlShape,
                    enabled = !busy.busy
                ) { Text("带走离线原片（约 ${list.sumOf { it.bytes } / 1048576} MB）") }
                OutlinedButton(
                    onClick = onExportBundle,
                    modifier = Modifier.fillMaxWidth(),
                    shape = controlShape,
                    enabled = !busy.busy && busy.pending == 0
                ) { Text("导出三端配方包 ZIP（含版本、收藏与 XMP）") }
                OutlinedButton(
                    onClick = onExportSidecars,
                    modifier = Modifier.fillMaxWidth(),
                    shape = controlShape,
                    enabled = !busy.busy
                ) { Text("直接写入桌面侧车目录（NefKon Edits/Versions/Metadata）…") }
                OutlinedButton(
                    onClick = onImportBundle,
                    modifier = Modifier.fillMaxWidth(),
                    shape = controlShape,
                    enabled = !busy.busy
                ) { Text("从配方包 ZIP 导入到当前目录…") }
                Text("所有交接均经 SHA-256 原片核对，不修改原片像素，不覆盖本地已改照片。", fontSize = 11.sp, color = muted)
            }
        },
        confirmButton = { TextButton(onDismiss) { Text("关闭") } }
    )
}
