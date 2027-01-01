package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import androidx.compose.foundation.*
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.coroutines.*
import kotlin.math.abs
import kotlin.math.sqrt

internal val deskBar = Color(0xff25272a)
internal val deskPanel = Color(0xff202225)
internal val deskDark = Color(0xff181a1c)
internal val deskOrange = Color(0xffff8b3c)
internal val rule = Color(0xff383a3d)

internal val studioFill = Color(0xff34373b)
internal val studioLine = Color(0xff3e4145)
internal val studioSelected = Color(0xff4c3325)
internal val controlShape = RoundedCornerShape(7.dp)
internal val frameShape = RoundedCornerShape(9.dp)
internal val menuShape = RoundedCornerShape(10.dp)

internal enum class Control { Action, Tab, Menu, Field }
internal enum class CanvasTool { None, GrayPipette, LocalPoint, ClonePatch }
internal enum class SliderRail { Neutral, Temperature, Tint }

@Composable
internal fun DeskButton(
    title: String,
    modifier: Modifier = Modifier,
    active: Boolean = false,
    enabled: Boolean = true,
    kind: Control = Control.Action,
    icon: StudioIcon? = null,
    showLabel: Boolean = icon == null,
    click: () -> Unit
) {
    val input = remember { MutableInteractionSource() }
    val pressed by input.collectIsPressedAsState()
    val tab = kind == Control.Tab
    val field = kind == Control.Field
    val panel = icon == StudioIcon.LeftPanel || icon == StudioIcon.RightPanel
    val foreground = when {
        !enabled -> Color(0xff747679)
        pressed -> Color.White
        panel -> if (active) Color(0xffe0e0e0) else Color.Gray
        active -> deskOrange
        tab -> muted
        else -> Color(0xffdadada)
    }
    val fill = when {
        pressed -> Color(0xff434343)
        field -> studioFill
        else -> Color.Transparent
    }
    Box(
        modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp)
            .semantics {
                if (tab || panel || active) selected = active
                if (!showLabel) contentDescription = title
            }
            .clickable(
                enabled = enabled,
                role = if (tab) Role.Tab else Role.Button,
                interactionSource = input,
                indication = null,
                onClick = click
            ),
        contentAlignment = Alignment.Center
    ) {
        val face = if (field) Modifier.fillMaxWidth().border(1.dp, studioLine, controlShape)
        else Modifier.widthIn(min = 34.dp)
        Row(
            face.heightIn(min = 32.dp).background(fill, controlShape)
                .padding(horizontal = if (field) 10.dp else 6.dp, vertical = 3.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.Center
        ) {
            if (icon != null) {
                StudioGlyph(icon, foreground)
                if (showLabel) Spacer(Modifier.width(5.dp))
            }
            if (showLabel) Text(
                title,
                if (field) Modifier.weight(1f) else Modifier,
                color = foreground,
                fontSize = 13.sp,
                lineHeight = 18.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            if (kind == Control.Menu || field) {
                Spacer(Modifier.width(7.dp))
                Canvas(Modifier.size(9.dp, 6.dp)) {
                    drawPath(
                        Path().apply {
                            moveTo(0f, 0f)
                            lineTo(size.width, 0f)
                            lineTo(size.width / 2, size.height)
                            close()
                        },
                        foreground
                    )
                }
            }
        }
        if (tab && active) Spacer(
            Modifier.align(Alignment.BottomCenter).width(32.dp).height(2.dp)
                .background(deskOrange, CircleShape)
        )
    }
}

@Composable
internal fun DeskTab(
    title: String,
    modifier: Modifier = Modifier,
    active: Boolean = false,
    enabled: Boolean = true,
    click: () -> Unit
) = DeskButton(title, modifier, active, enabled, Control.Tab, click = click)

@Composable
internal fun DeskMenu(title: String, names: List<String>, current: Int, field: Boolean = false, choose: (Int) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        DeskButton(title, active = open, kind = if (field) Control.Field else Control.Menu) { open = true }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }, shape = menuShape, containerColor = deskBar) {
            names.forEachIndexed { i, name ->
                DropdownMenuItem(
                    modifier = Modifier.padding(horizontal = 5.dp).clip(controlShape)
                        .background(if (current == i) studioSelected else Color.Transparent),
                    text = { Text(name, color = if (current == i) deskOrange else Color.White) },
                    onClick = { open = false; choose(i) }
                )
            }
        }
    }
}

// Sample the same preview the user is viewing. No extra file read or full RAW decode.
private fun distribution(image: Bitmap): Array<FloatArray> {
    val channels = Array(3) { FloatArray(128) }
    val row = IntArray(image.width)
    val step = (maxOf(image.width, image.height) / 320).coerceAtLeast(1)
    for (y in 0 until image.height step step) {
        image.getPixels(row, 0, image.width, 0, y, image.width, 1)
        for (x in row.indices step step) {
            val pixel = row[x]
            channels[0][(pixel ushr 17) and 127]++
            channels[1][(pixel ushr 9) and 127]++
            channels[2][(pixel ushr 1) and 127]++
        }
    }
    val peak = channels.maxOf { it.max() }.coerceAtLeast(1f)
    channels.forEach { values -> for (i in values.indices) values[i] = sqrt(values[i] / peak) }
    return channels
}

@Composable
internal fun Histogram(image: Bitmap?, compact: Boolean = false, overlay: Boolean = false) {
    var bins by remember { mutableStateOf<Array<FloatArray>?>(null) }
    var channel by rememberSaveable { mutableIntStateOf(0) }
    val names = listOf("RGB", "红色", "绿色", "蓝色")
    LaunchedEffect(image) {
        bins = image?.let { withContext(Dispatchers.Default) { distribution(it) } }
    }
    if (!compact && !overlay) Row(Modifier.fillMaxWidth().padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Text("直方图", Modifier.weight(1f), fontSize = 14.sp)
        DeskMenu(names[channel], names, channel) { channel = it }
    }
    val chart = when {
        overlay -> Modifier.width(156.dp).height(64.dp)
            .clip(frameShape).clickable(onClickLabel = "切换通道") { channel = (channel + 1) % names.size }
        compact -> Modifier.height(60.dp).padding(vertical = 4.dp)
            .clip(frameShape).clickable(onClickLabel = "切换通道") { channel = (channel + 1) % names.size }
        else -> Modifier.height(104.dp).padding(start = 9.dp, end = 9.dp, bottom = 10.dp)
    }
    Canvas(
        chart.let { if (overlay) it else it.fillMaxWidth() }
            .clip(frameShape)
            .background(Color(if (overlay) 0xd8101010 else 0xff101010))
            .padding(6.dp)
            .semantics { contentDescription = "预览直方图 ${names[channel]}" }
    ) {
        repeat(3) { i ->
            val x = size.width * (i + 1) / 4
            drawLine(rule, Offset(x, 0f), Offset(x, size.height))
        }
        val inks = listOf(Color(0xffff8585), Color(0xff9be49a), Color(0xff9dbbff))
        bins?.forEachIndexed { n, values ->
            if (channel != 0 && channel != n + 1) return@forEachIndexed
            val path = Path()
            values.forEachIndexed { i, v ->
                val x = i * size.width / values.lastIndex
                val y = (1f - v) * size.height
                if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
            }
            drawPath(path, inks[n], style = Stroke(1.dp.toPx()))
            path.lineTo(size.width, size.height)
            path.lineTo(0f, size.height)
            path.close()
            drawPath(path, inks[n].copy(alpha = .21f))
        }
    }
}

@Composable
internal fun FloatParam(
    label: String,
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    step: Float,
    decimals: Int = 0,
    suffix: String = "",
    compactHeight: Dp? = null,
    rail: SliderRail = SliderRail.Neutral,
    enabled: Boolean = true,
    resetValue: Float = 0f.coerceIn(range.start, range.endInclusive),
    onChange: (Float) -> Unit
) {
    val clamped = value.coerceIn(range.start, range.endInclusive)
    val modified = abs(clamped - resetValue) > step * 0.1f
    val text = "${formatDecimal(clamped, decimals)}$suffix"
    val number: @Composable () -> Unit = {
        Box(
            Modifier.width(72.dp).heightIn(min = 24.dp).background(deskDark, controlShape)
                .padding(horizontal = 3.dp, vertical = 2.dp),
            contentAlignment = Alignment.Center
        ) {
            Text(
                text,
                fontSize = 12.sp,
                lineHeight = 16.sp,
                maxLines = 1,
                color = if (enabled) Color(0xffdadada) else Color(0xff747679),
                fontFamily = FontFamily.Monospace
            )
        }
    }
    fun nudge(dir: Int) {
        if (!enabled) return
        onChange(roundStep((clamped + dir * step).coerceIn(range.start, range.endInclusive), step))
    }
    if (compactHeight != null) {
        Row(Modifier.fillMaxWidth().heightIn(min = compactHeight), verticalAlignment = Alignment.CenterVertically) {
            Column(
                Modifier.width(78.dp).heightIn(min = 48.dp).clip(controlShape)
                    .clickable(enabled = enabled, onClickLabel = "归零") { onChange(resetValue) },
                verticalArrangement = Arrangement.Center
            ) {
                Text(
                    label,
                    Modifier.padding(start = 3.dp, bottom = 2.dp),
                    fontSize = 13.sp,
                    lineHeight = 18.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    color = if (!enabled) Color(0xff747679) else if (modified) Color.White else muted
                )
                number()
            }
            DeskButton("减小$label", icon = StudioIcon.Minus, enabled = enabled) { nudge(-1) }
            Box(Modifier.weight(1f)) { StyledSlider(label, clamped, range, step, resetValue, rail, enabled, onChange) }
            DeskButton("增大$label", icon = StudioIcon.Plus, enabled = enabled) { nudge(1) }
        }
        return
    }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val showReset = maxWidth >= 288.dp
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(
                if (modified) "• $label" else label,
                Modifier.weight(1f),
                maxLines = 1,
                fontSize = 13.sp,
                overflow = TextOverflow.Ellipsis,
                color = if (!enabled) Color(0xff747679) else if (modified) Color.White else muted
            )
            DeskButton("减小$label", icon = StudioIcon.Minus, enabled = enabled) { nudge(-1) }
            Box(
                Modifier.width(72.dp).height(48.dp).clip(controlShape)
                    .clickable(enabled = enabled, onClickLabel = "归零") { onChange(resetValue) },
                contentAlignment = Alignment.Center
            ) { number() }
            DeskButton("增大$label", icon = StudioIcon.Plus, enabled = enabled) { nudge(1) }
            if (showReset) DeskButton("复位$label", icon = StudioIcon.Reset, enabled = enabled && modified) { onChange(resetValue) }
        }
    }
    StyledSlider(label, clamped, range, step, resetValue, rail, enabled, onChange)
}

@Composable
private fun StyledSlider(
    label: String,
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    step: Float,
    resetValue: Float,
    rail: SliderRail,
    enabled: Boolean,
    onChange: (Float) -> Unit
) {
    val span = (range.endInclusive - range.start).coerceAtLeast(1e-4f)
    val state = remember(label, range) { SliderState() }
    state.value = ((value - range.start) / span).coerceIn(0f, 1f)
    val input = remember { MutableInteractionSource() }
    val dragged by input.collectIsDraggedAsState()
    val modified = abs(value - resetValue) > step * 0.1f
    Slider(
        state = state,
        enabled = enabled,
        interactionSource = input,
        onValueChange = { frac ->
            val v = roundStep((range.start + span * frac).coerceIn(range.start, range.endInclusive), step)
            onChange(v)
        },
        onValueChangeFinished = {},
        modifier = Modifier.fillMaxWidth().semantics { contentDescription = label },
        thumb = {
            Box(
                Modifier.size(18.dp).border(1.dp, if (dragged && enabled) deskOrange else Color.Transparent, CircleShape),
                contentAlignment = Alignment.Center
            ) {
                Box(
                    Modifier.size(if (dragged) 12.dp else 10.dp).background(
                        when {
                            !enabled -> Color(0xff747679)
                            modified -> deskOrange
                            else -> Color(0xffdadada)
                        },
                        CircleShape
                    )
                )
            }
        },
        track = {
            Canvas(Modifier.fillMaxWidth().height(18.dp)) {
                val y = size.height / 2
                val zero = ((resetValue - range.start) / span).coerceIn(0f, 1f)
                val brush = when (rail) {
                    SliderRail.Temperature -> Brush.horizontalGradient(listOf(Color(0xff418ef6), Color(0xff6d6d6d), Color(0xfff8c94e)))
                    SliderRail.Tint -> Brush.horizontalGradient(listOf(Color(0xff46bb75), Color(0xff6d6d6d), Color(0xffda6ad2)))
                    SliderRail.Neutral -> SolidColor(Color(0xff4a4a4a))
                }
                drawLine(brush, Offset(0f, y), Offset(size.width, y), 3.dp.toPx(), cap = StrokeCap.Round)
                val x = zero * size.width
                drawLine(Color(0xff848484), Offset(x, y - 5.dp.toPx()), Offset(x, y + 5.dp.toPx()), 1.dp.toPx())
                if (modified && rail == SliderRail.Neutral) {
                    val curX = ((value - range.start) / span).coerceIn(0f, 1f) * size.width
                    drawLine(
                        if (enabled) deskOrange else Color.Gray,
                        Offset(x, y),
                        Offset(curX, y),
                        3.dp.toPx(),
                        cap = StrokeCap.Round
                    )
                }
            }
        }
    )
}

@Composable
internal fun NativeParametersCard(edit: Recipe, enabled: Boolean, change: (Recipe) -> Unit) {
    if (!edit.hasNativeControls()) return
    var expanded by rememberSaveable { mutableStateOf(false) }
    val lines = remember(edit) { edit.nativeSummaryLines() }
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 4.dp)
            .clip(controlShape).background(deskDark).border(1.dp, rule, controlShape).padding(8.dp)
    ) {
        Row(
            Modifier.fillMaxWidth().clickable { expanded = !expanded },
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(if (expanded) "▾ " else "▸ ", color = deskOrange, fontSize = 12.sp)
            Text("原厂参数层（桌面同步 · ${lines.size} 项）", Modifier.weight(1f), fontSize = 12.sp, color = deskOrange)
        }
        NefKonDisclosure(visible = expanded) {
            Column(Modifier.padding(top = 6.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                lines.forEach { line ->
                    Text(line, fontSize = 11.sp, color = Color.White)
                }
                Text("Android 不含原厂 SDK：可近似的参数由独立引擎显示，其余字段无损保留回传桌面。", fontSize = 10.sp, color = muted)
                DeskButton("清除原厂参数覆盖", enabled = enabled) { change(edit.clearNativeControls()) }
            }
        }
    }
}

@Composable
internal fun Inspector(
    p: Photo?,
    mark: Mark,
    image: Bitmap?,
    info: ShootingInfo?,
    lib: Library,
    edit: Recipe,
    editing: Boolean,
    openPhoto: () -> Unit,
    change: (Recipe, String?) -> Unit,
    previousRecipe: Recipe?,
    clipboard: Recipe?,
    copy: () -> Unit,
    onSelectivePaste: () -> Unit,
    onPinGrade: () -> Unit,
    onOpenBatchGrade: () -> Unit,
    onBatchApplyPreset: ((AdjustmentPreset) -> Unit)? = null,
    onCompareRecipe: ((Recipe) -> Unit)? = null,
    canvasTool: CanvasTool,
    onCanvasTool: (CanvasTool) -> Unit,
    activeLocal: Int,
    onSelectLocal: (Int) -> Unit,
    activePatch: Int,
    onSelectPatch: (Int) -> Unit,
    showLocalMask: Boolean = false,
    onToggleLocalMask: ((Boolean) -> Unit)? = null,
    maskOverlayLayer:Int?=null,
    onLayerOverlay:((Int?)->Unit)?=null,
    denoiseBusy: Boolean = false,
    onCancelDenoise: (() -> Unit)? = null,
    displayColor: DisplayColorInfo? = null,
    horizontal: Boolean
) {
    var tab by rememberSaveable(editing) { mutableIntStateOf(if (editing) 0 else 1) }
    var toolQuery by rememberSaveable { mutableStateOf("") }
    var advancedTools by rememberSaveable { mutableStateOf(false) } // Default to clean 常用 tier
    var sortingTools by rememberSaveable { mutableStateOf(false) }
    val layout by lib.adjustmentLayout.collectAsState()
    val developMode by lib.developMode.collectAsState()
    val toolOrder by lib.toolOrder.collectAsState()
    val habitsEnabled by lib.toolHabitsEnabled.collectAsState()
    val recommended by lib.recommendedTools.collectAsState()
    val scope = rememberCoroutineScope()

    val header: @Composable () -> Unit = {
        Histogram(image)
        HorizontalDivider(color = rule)
        Row(Modifier.fillMaxWidth()) {
            DeskTab("调整", Modifier.weight(1f), tab == 0, p != null) { if (editing) tab = 0 else openPhoto() }
            DeskTab("信息", Modifier.weight(1f), tab == 1) { tab = 1 }
            DeskTab("XMP", Modifier.weight(1f), tab == 2, p != null) { tab = 2 }
        }
        HorizontalDivider(color = rule)
    }

    val controls: @Composable () -> Unit = {
        if (p == null) {
            Text("尚未选择照片", Modifier.padding(14.dp), fontSize = 13.sp, color = muted)
        } else when (tab) {
            1 -> PhotoInfo(p, mark, image, info, lib, displayColor)
            2 -> XmpPanel(p, lib)
            else -> {
                edit.desktopRenderNotice()?.let { Text(it, Modifier.padding(horizontal = 8.dp, vertical = 3.dp), color = muted, fontSize = 11.sp) }
                if (p.raw) NativeParametersCard(edit, !edit.bypass) { change(it, null) }
                val compact = layout == AdjustmentLayout.Lightroom
                val searching = toolQuery.isNotBlank()
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.SpaceEvenly) {
                    DeskButton("逆时针旋转 90°", icon = StudioIcon.RotateLeft) {
                        lib.recordToolUse(ToolBlock.Crop); change(edit.rotate(3), null)
                    }
                    DeskButton("顺时针旋转 90°", icon = StudioIcon.Rotate) {
                        lib.recordToolUse(ToolBlock.Crop); change(edit.rotate(1), null)
                    }
                    DeskButton("重置全部参数", icon = StudioIcon.Reset) { change(Recipe(), null) }
                    DeskButton("复制调整", icon = StudioIcon.Copy, click = copy)
                    DeskButton("粘贴调整", icon = StudioIcon.Paste, enabled = clipboard != null) {
                        clipboard?.let { src -> change(PasteFields.all().apply(edit, src, p.raw), null) }
                    }
                    DeskButton("选择性粘贴", enabled = clipboard != null, click = onSelectivePaste)
                }
                HorizontalDivider(color = rule)
                Row(Modifier.fillMaxWidth().padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    DeskTab("尼康工坊", active = !compact) { lib.setAdjustmentLayout(AdjustmentLayout.Workshop) }
                    DeskTab("Lightroom", active = compact) { lib.setAdjustmentLayout(AdjustmentLayout.Lightroom) }
                    if (p.raw) DeskMenu(developMode.title, DevelopMode.entries.map { it.title }, developMode.ordinal) {
                        lib.setDevelopMode(DevelopMode.entries[it])
                    }
                    Spacer(Modifier.weight(1f))
                    DeskButton(if (advancedTools) "全部参数" else "常用参数", active = advancedTools) { advancedTools = !advancedTools }
                    DeskButton("排序", icon = StudioIcon.Sort, active = sortingTools) { sortingTools = !sortingTools }
                }
                Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                    Row(Modifier.clickable { change(edit.copy(bypass = !edit.bypass), null) }, verticalAlignment = Alignment.CenterVertically) {
                        Checkbox(checked = !edit.bypass, onCheckedChange = { change(edit.copy(bypass = !it), null) })
                        Text(if (edit.bypass) "已暂停全部调整" else "启用调整", fontSize = 12.sp, color = if (edit.bypass) deskOrange else muted)
                    }
                    Spacer(Modifier.weight(1f))
                    DeskButton("设为样片", click = onPinGrade)
                    DeskButton("批量调色", click = onOpenBatchGrade)
                }
                OutlinedTextField(
                    value = toolQuery,
                    onValueChange = { toolQuery = it },
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 4.dp),
                    shape = controlShape,
                    singleLine = true,
                    placeholder = { Text("搜索工具（如 曝光 / 分级 / 降噪 / 预设）", fontSize = 12.sp) },
                    trailingIcon = if (searching) {
                        { TextButton({ toolQuery = "" }) { Text("清除", fontSize = 11.sp) } }
                    } else null
                )

                NefKonDisclosure(visible = sortingTools) {
                    Column(Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 4.dp).clip(frameShape).background(deskDark).padding(8.dp)) {
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Text("工具排序与推荐", Modifier.weight(1f), fontSize = 13.sp, color = deskOrange)
                            DeskButton("恢复默认") { lib.setToolOrder(ToolBlock.DEFAULT_ORDER) }
                        }
                        CheckRow("常用工具推荐（仅本机记录）", habitsEnabled) { lib.setToolHabitsEnabled(it) }
                        if (habitsEnabled) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                DeskButton("更新推荐") { lib.refreshToolRecommendations() }
                                DeskButton("清除记录") { lib.clearToolHabits() }
                            }
                            if (recommended.isNotEmpty()) {
                                Text("已推荐：${recommended.joinToString(" · ") { it.shortTitle }}", fontSize = 11.sp, color = muted)
                            }
                        }
                        HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 4.dp))
                        val shownOrder = toolOrder.filter { !compact || it != ToolBlock.Color }
                        shownOrder.forEachIndexed { idx, block ->
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Text("≡ ${block.title}", Modifier.weight(1f), fontSize = 12.sp)
                                DeskButton("上移", enabled = idx > 0) {
                                    val next = toolOrder.toMutableList()
                                    val fromIdx = next.indexOf(block)
                                    val toIdx = next.indexOf(shownOrder[idx - 1])
                                    next.removeAt(fromIdx); next.add(toIdx, block)
                                    lib.setToolOrder(next)
                                }
                                DeskButton("下移", enabled = idx + 1 < shownOrder.size) {
                                    val next = toolOrder.toMutableList()
                                    val fromIdx = next.indexOf(block)
                                    val toIdx = next.indexOf(shownOrder[idx + 1])
                                    next.removeAt(fromIdx); next.add(toIdx, block)
                                    lib.setToolOrder(next)
                                }
                            }
                        }
                    }
                }

                val blocks = if (sortingTools) toolOrder else lib.orderedToolBlocks()
                blocks.forEach { block ->
                    if (compact && block == ToolBlock.Color) return@forEach
                    if (!block.matches(toolQuery)) return@forEach
                    val basicSet = setOf(ToolBlock.Basic, ToolBlock.Curve, ToolBlock.Detail, ToolBlock.Local, ToolBlock.Crop, ToolBlock.Version)
                    val workshopBasic = if (!compact) setOf(ToolBlock.Picture, ToolBlock.Color) else emptySet()
                    if (!advancedTools && !searching && block !in basicSet && block !in workshopBasic && block !in recommended) {
                        return@forEach
                    }
                    val updateBlock: (Recipe, String?) -> Unit = { next, key ->
                        if (next != edit) {
                            lib.recordToolUse(block)
                            change(next, key)
                        }
                    }
                    val defaultOpen = block == ToolBlock.Basic
                    var expanded by rememberSaveable(block.name, compact) { mutableStateOf(defaultOpen) }
                    val isOpen = expanded || searching
                    val hasChanges = blockHasChanges(block, edit)
                    HorizontalDivider(color = rule)
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 48.dp)
                            .clickable { expanded = !expanded }
                            .padding(horizontal = 12.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(if (isOpen) "▾   " else "▸   ", color = muted)
                        Text(block.title, Modifier.weight(1f), fontSize = 14.sp)
                        if (hasChanges) Text("●", color = deskOrange, fontSize = 11.sp)
                    }
                    NefKonDisclosure(visible = isOpen) {
                        Column(Modifier.padding(horizontal = 12.dp, vertical = 4.dp)) {
                            ToolBlockBody(
                                block = block,
                                compact = compact,
                                p = p,
                                info = info,
                                lib = lib,
                                image = image,
                                edit = edit,
                                change = updateBlock,
                                canvasTool = canvasTool,
                                onCanvasTool = onCanvasTool,
                                activeLocal = activeLocal,
                                onSelectLocal = onSelectLocal,
                                activePatch = activePatch,
                                onSelectPatch = onSelectPatch,
                                showLocalMask = showLocalMask,
                                onToggleLocalMask = onToggleLocalMask,
                                maskOverlayLayer=maskOverlayLayer,
                                onLayerOverlay=onLayerOverlay,
                                denoiseBusy = denoiseBusy,
                                onCancelDenoise = onCancelDenoise,
                                onBatchApplyPreset = onBatchApplyPreset,
                                onCompareRecipe = onCompareRecipe,
                                onAutoWb = {
                                    scope.launch {
                                        val est = lib.studio.estimateAwb(p, lib.developMode.value)
                                        if (est != null) {
                                            updateBlock(
                                                edit.copy(
                                                    wbPreset = 1,
                                                    wbKelvin = est.kelvin,
                                                    warmth = est.warmth,
                                                    tint = est.tint
                                                ),
                                                null
                                            )
                                        } else {
                                            lib.notice("没有足够中性样本供独立白平衡估计")
                                        }
                                    }
                                },
                                onAutoTone = {
                                    scope.launch {
                                        val tone = lib.studio.analyzeTone(p, edit, lib.developMode.value)
                                        if (tone != null) {
                                            updateBlock(
                                                edit.copy(
                                                    ev = (edit.ev + tone.suggestedEv).coerceIn(-5f, 5f),
                                                    highlights = if (tone.suggestedHighlights != 0f) tone.suggestedHighlights else edit.highlights,
                                                    shadows = if (tone.suggestedShadows != 0f) tone.suggestedShadows else edit.shadows
                                                ).setGroupEnabled(GROUP_EXPOSURE, true).copy(bypass = false),
                                                null
                                            )
                                            lib.notice(
                                                (if (p.raw) "自动影调：EV %+.2f · 高光 %.0f%% · 阴影 %.0f%%（高光剪切 %.1f%%）" else "自动亮度：调整 %+.2f · 高光 %.0f%% · 阴影 %.0f%%（高光剪切 %.1f%%）").format(
                                                    tone.suggestedEv, tone.suggestedHighlights * 100f, tone.suggestedShadows * 100f, tone.highlightClipPct
                                                )
                                            )
                                        } else {
                                            lib.notice("无法分析当前照片影调")
                                        }
                                    }
                                }
                            )
                        }
                    }
                }

                HorizontalDivider(color = rule, modifier = Modifier.padding(top = 8.dp))
                Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(
                        onClick = { previousRecipe?.let { prev -> change(PasteFields.all().apply(edit, prev, p.raw), null) } },
                        enabled = previousRecipe != null,
                        modifier = Modifier.weight(1f),
                        shape = controlShape
                    ) { Text("上一张设置", fontSize = 12.sp) }
                    OutlinedButton(
                        onClick = { change(Recipe(), null) },
                        modifier = Modifier.weight(1f),
                        shape = controlShape
                    ) { Text("复位", fontSize = 12.sp) }
                }
            }
        }
    }

    if (horizontal) Row(Modifier.fillMaxSize().background(deskPanel)) {
        Column(Modifier.fillMaxWidth(.36f).verticalScroll(rememberScrollState())) { header() }
        VerticalDivider(color = rule)
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) { controls() }
    } else BoxWithConstraints(Modifier.fillMaxSize().background(deskPanel)) {
        if (maxHeight >= 440.dp) Column {
            header()
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) { controls() }
        } else Column(Modifier.verticalScroll(rememberScrollState())) {
            header()
            controls()
        }
    }
}

internal fun blockHasChanges(block: ToolBlock, e: Recipe): Boolean = when (block) {
    ToolBlock.Basic -> e.ev != 0f || e.warmth != 0f || e.tint != 0f || e.wbPreset != 0 || e.wbKelvin != 0 ||
        (e.disabledGroups and (GROUP_EXPOSURE or GROUP_WB)) != 0
    ToolBlock.Picture -> e.style != 0 || e.quickSharp != 0f || e.midSharp != 0f || e.sharpness != 0f ||
        e.clarity != 0f || e.contrast != 0f || e.highlights != 0f || e.shadows != 0f ||
        e.toneEnds.any { it != 0f } || (e.disabledGroups and GROUP_STYLE) != 0
    ToolBlock.Dynamic -> e.dynamicTone != 0f || e.brightness != 0f
    ToolBlock.Color -> e.brightness != 0f || e.shadows != 0f || e.highlights != 0f || e.contrast != 0f ||
        e.saturation != 0f || e.dehaze != 0f
    ToolBlock.Curve -> e.mid != 0f || e.levels.any { it != 0f } ||
        e.curves.any { row -> row.any { it != 0f } } || e.freeCurves.any { it.active && it.nodes.isNotEmpty() } ||
        (e.disabledGroups and GROUP_CURVES) != 0
    ToolBlock.Lch -> e.hue != 0f || e.colorBoost != 0f || e.lch.any { it != 0f } ||
        (1..3).any { ch -> e.curves[ch].any { it != 0f } }
    ToolBlock.Portrait -> e.skinSoftness != 0f || e.skinTone != 0f
    ToolBlock.Detail -> e.rawDenoise > 0 || e.aiDenoise > 0 || e.denoise != 0f || e.sharpness != 0f || e.clarity != 0f || e.grain != 0f
    ToolBlock.Local -> e.maskStack.layers.any { it.active } || e.local.any { it.active } || e.patches.any { it.active } || (e.disabledGroups and GROUP_LOCAL) != 0
    ToolBlock.Crop -> e.turns != 0 || e.straighten != 0f || e.crop.any { it != 0f } ||
        e.perspective.any { it != 0f } || (e.disabledGroups and GROUP_CROP) != 0
    ToolBlock.Lens -> e.cameraFit != null || e.distortion != 0f || e.vignette != 0f || e.negative
    ToolBlock.Version -> false
}

@Composable
internal fun ToolBlockBody(
    block: ToolBlock,
    compact: Boolean,
    p: Photo,
    info: ShootingInfo?,
    lib: Library,
    image: Bitmap?,
    edit: Recipe,
    change: (Recipe, String?) -> Unit,
    canvasTool: CanvasTool,
    onCanvasTool: (CanvasTool) -> Unit,
    activeLocal: Int,
    onSelectLocal: (Int) -> Unit,
    activePatch: Int,
    onSelectPatch: (Int) -> Unit,
    showLocalMask: Boolean,
    onToggleLocalMask: ((Boolean) -> Unit)?,
    maskOverlayLayer:Int?,
    onLayerOverlay:((Int?)->Unit)?,
    denoiseBusy: Boolean,
    onCancelDenoise: (() -> Unit)?,
    onBatchApplyPreset: ((AdjustmentPreset) -> Unit)?,
    onCompareRecipe: ((Recipe) -> Unit)?,
    onAutoWb: () -> Unit,
    onAutoTone: () -> Unit
) {
    val active = !edit.bypass
    val capability = PhotoEditCapability.of(p.raw)
    when (block) {
        ToolBlock.Basic -> {
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                DeskButton(capability.autoToneLabel, active = false, enabled = active, click = onAutoTone)
                if (capability.rawControls) DeskButton("自动白平衡", active = false, enabled = active, click = onAutoWb)
            }
            if (compact) {
                val styleEnabled = active && edit.isGroupEnabled(GROUP_STYLE)
                val wbEnabled = active && edit.isGroupEnabled(GROUP_WB)
                val evEnabled = active && edit.isGroupEnabled(GROUP_EXPOSURE)
                if (!edit.isGroupEnabled(GROUP_STYLE)) DeskButton("启用独立优化") { change(edit.setGroupEnabled(GROUP_STYLE, true), null) }
                if (!edit.isGroupEnabled(GROUP_WB)) DeskButton("启用白平衡") { change(edit.setGroupEnabled(GROUP_WB, true), null) }
                if (!edit.isGroupEnabled(GROUP_EXPOSURE)) DeskButton(capability.exposureEnable) { change(edit.setGroupEnabled(GROUP_EXPOSURE, true), null) }
                Text("色彩风格", fontSize = 12.sp, color = muted)
                DeskMenu(looks[edit.style], looks, edit.style, field = true) { change(edit.copy(style = it), null) }
                HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 4.dp))
                WhiteBalanceControls(edit, wbEnabled, p.raw, canvasTool, onCanvasTool, onAutoWb) { r, k -> change(r, k) }
                HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 4.dp))
                FloatParam(capability.exposureLabel, edit.ev, -5f..5f, 0.01f, 2, capability.exposureUnit, enabled = evEnabled) { change(capability.setExposure(edit, it), "ev") }
                FloatParam("对比度", edit.contrast * 100f, -100f..100f, 1f, 0, "%", enabled = styleEnabled) { change(edit.copy(contrast = it / 100f), "contrast") }
                FloatParam("高光", edit.highlights * 100f, -100f..100f, 1f, 0, "%", enabled = styleEnabled) { change(edit.copy(highlights = it / 100f), "highlights") }
                FloatParam("阴影", edit.shadows * 100f, -100f..100f, 1f, 0, "%", enabled = styleEnabled) { change(edit.copy(shadows = it / 100f), "shadows") }
                FloatParam("白色色阶", edit.toneEnds[1] * 100f, -100f..100f, 1f, 0, "%", enabled = styleEnabled) {
                    change(edit.copy(toneEnds = listOf(edit.toneEnds[0], it / 100f)), "white_end")
                }
                FloatParam("黑色色阶", edit.toneEnds[0] * 100f, -100f..100f, 1f, 0, "%", enabled = styleEnabled) {
                    change(edit.copy(toneEnds = listOf(it / 100f, edit.toneEnds[1])), "black_end")
                }
                HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 4.dp))
                FloatParam("纹理", edit.midSharp * 100f, -100f..100f, 1f, 0, "%", enabled = styleEnabled) { change(edit.copy(midSharp = it / 100f), "mid_sharp") }
                FloatParam("清晰度", edit.clarity * 100f, -100f..100f, 1f, 0, "%", enabled = styleEnabled) { change(edit.copy(clarity = it / 100f), "clarity") }
                FloatParam("去朦胧", edit.dehaze * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(dehaze = it / 100f), "dehaze") }
                FloatParam("鲜艳度", edit.colorBoost * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(colorBoost = it / 100f), "color_boost") }
                FloatParam("饱和度", edit.saturation * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(saturation = it / 100f), "saturation") }
            } else {
                CheckRow(capability.exposureToggle, edit.isGroupEnabled(GROUP_EXPOSURE), active) {
                    change(edit.setGroupEnabled(GROUP_EXPOSURE, it), null)
                }
                FloatParam(capability.exposureLabel, edit.ev, -5f..5f, 0.01f, 2, capability.exposureUnit, enabled = active && edit.isGroupEnabled(GROUP_EXPOSURE)) {
                    change(capability.setExposure(edit, it), "ev")
                }
                HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 4.dp))
                CheckRow("启用白平衡", edit.isGroupEnabled(GROUP_WB), active) {
                    change(edit.setGroupEnabled(GROUP_WB, it), null)
                }
                WhiteBalanceControls(edit, active && edit.isGroupEnabled(GROUP_WB), p.raw, canvasTool, onCanvasTool, onAutoWb) { r, k -> change(r, k) }
            }
        }
        ToolBlock.Picture -> {
            CheckRow("启用色彩风格与高级优化", edit.isGroupEnabled(GROUP_STYLE), active) {
                change(edit.setGroupEnabled(GROUP_STYLE, it), null)
            }
            val en = active && edit.isGroupEnabled(GROUP_STYLE)
            DeskMenu(looks[edit.style], looks, edit.style, field = true) { change(edit.copy(style = it), null) }
            FloatParam("快速锐化", edit.quickSharp * 2f, -2f..2f, 0.1f, 1, "", enabled = en) { change(edit.copy(quickSharp = it / 2f), "quick_sharp") }
            FloatParam("锐化", edit.sharpness * 3f, -3f..9f, 0.1f, 1, "", enabled = en) { change(edit.copy(sharpness = it / 3f), "sharpness") }
            FloatParam("中等锐化", edit.midSharp * 5f, -5f..5f, 0.1f, 1, "", enabled = en) { change(edit.copy(midSharp = it / 5f), "mid_sharp") }
            FloatParam("清晰度", edit.clarity * 5f, -5f..5f, 0.1f, 1, "", enabled = en) { change(edit.copy(clarity = it / 5f), "clarity") }
            FloatParam("对比度", edit.contrast * 100f, -100f..100f, 1f, 0, "%", enabled = en) { change(edit.copy(contrast = it / 100f), "contrast") }
            FloatParam("亮部", edit.highlights * 100f, -100f..100f, 1f, 0, "%", enabled = en) { change(edit.copy(highlights = it / 100f), "highlights") }
            FloatParam("阴影", edit.shadows * 100f, -100f..100f, 1f, 0, "%", enabled = en) { change(edit.copy(shadows = it / 100f), "shadows") }
            FloatParam("白电平", edit.toneEnds[1] * 100f, -100f..100f, 1f, 0, "%", enabled = en) {
                change(edit.copy(toneEnds = listOf(edit.toneEnds[0], it / 100f)), "white_end")
            }
            FloatParam("黑电平", edit.toneEnds[0] * 100f, -100f..100f, 1f, 0, "%", enabled = en) {
                change(edit.copy(toneEnds = listOf(it / 100f, edit.toneEnds[1])), "black_end")
            }
            DeskButton("重设独立优化") {
                change(
                    edit.copy(
                        style = 0, quickSharp = 0f, sharpness = 0f, midSharp = 0f, clarity = 0f,
                        contrast = 0f, highlights = 0f, shadows = 0f, toneEnds = listOf(0f, 0f)
                    ),
                    null
                )
            }
        }
        ToolBlock.Dynamic -> {
            if (compact) {
                FloatParam("亮度", edit.brightness * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(brightness = it / 100f), "brightness") }
            }
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
                BuiltinPresets.dynamicLevels.forEach { (label, v) ->
                    DeskButton(label, active = abs(edit.dynamicTone - v) < 0.01f, enabled = active) {
                        change(edit.copy(dynamicTone = v), null)
                    }
                }
            }
            FloatParam("独立动态范围", edit.dynamicTone * 100f, 0f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(dynamicTone = it / 100f), "dynamic_tone") }
        }
        ToolBlock.Color -> {
            FloatParam("亮度", edit.brightness * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(brightness = it / 100f), "brightness") }
            FloatParam("阴影", edit.shadows * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(shadows = it / 100f), "shadows") }
            FloatParam("高光", edit.highlights * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(highlights = it / 100f), "highlights") }
            FloatParam("对比度", edit.contrast * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(contrast = it / 100f), "contrast") }
            FloatParam("饱和度", edit.saturation * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(saturation = it / 100f), "saturation") }
            FloatParam("去雾", edit.dehaze * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(dehaze = it / 100f), "dehaze") }
            DeskButton("重置亮度与色彩") {
                change(edit.copy(brightness = 0f, shadows = 0f, highlights = 0f, contrast = 0f, saturation = 0f, dehaze = 0f), null)
            }
        }
        ToolBlock.Curve -> {
            CheckRow("启用色调曲线", edit.isGroupEnabled(GROUP_CURVES), active) {
                change(edit.setGroupEnabled(GROUP_CURVES, it), null)
            }
            CurveEditorPanel(edit, compact = false, change = { change(it, "curve") }, image = image)
        }
        ToolBlock.Lch -> {
            ColorGradingPanel(edit, enabled = active, compact = false) { change(it, "grading") }
            HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 6.dp))
            FloatParam("色相旋转", edit.hue, -180f..180f, 1f, 0, "°", enabled = active) { change(edit.copy(hue = it), "hue") }
            FloatParam("颜色增强", edit.colorBoost * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(colorBoost = it / 100f), "color_boost") }
            FloatParam("L · 明度", edit.lch[0] * 100f, -100f..100f, 1f, 0, "%", enabled = active) {
                change(edit.copy(lch = listOf(it / 100f, edit.lch[1], edit.lch[2])), "lch_l")
            }
            FloatParam("C · 色度", edit.lch[1] * 100f, -100f..100f, 1f, 0, "%", enabled = active) {
                change(edit.copy(lch = listOf(edit.lch[0], it / 100f, edit.lch[2])), "lch_c")
            }
            FloatParam("h · 色相", edit.lch[2] * 180f, -180f..180f, 1f, 0, "°", enabled = active) {
                change(edit.copy(lch = listOf(edit.lch[0], edit.lch[1], it / 180f)), "lch_h")
            }
        }
        ToolBlock.Portrait -> {
            FloatParam("肤色色域柔化", edit.skinSoftness * 100f, 0f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(skinSoftness = it / 100f), "skin_soft") }
            FloatParam("肤色色域色调", edit.skinTone * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(skinTone = it / 100f), "skin_tone") }
            Text("独立肤色色域平滑与色调混合，保护眉眼唇缘细节，非人脸识别。", fontSize = 11.sp, color = muted)
        }
        ToolBlock.Detail -> {
            DenoiseControlPanel(
                p = p, info = info, lib = lib, edit = edit, enabled = active,
                denoiseBusy = denoiseBusy, onCancelDenoise = onCancelDenoise
            ) { change(it, "denoise") }
            HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 4.dp))
            FloatParam("锐化", edit.sharpness.coerceIn(-1f, 1f) * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(sharpness = it / 100f), "sharpness") }
            FloatParam("清晰度", edit.clarity * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(clarity = it / 100f), "clarity") }
            FloatParam("独立颗粒", edit.grain * 100f, 0f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(grain = it / 100f), "grain") }
            DeskButton("重新生成独立颗粒", enabled = active && edit.grain > 0f) {
                change(edit.copy(grainSeed = (edit.grainSeed + 1L) and 0xffffffffL), null)
            }
        }
        ToolBlock.Local -> {
            SmartMaskPanel(p, lib, edit, change, maskOverlayLayer, onLayerOverlay)
            LocalRetouchPanel(
                edit, p.raw, canvasTool, onCanvasTool, activeLocal, onSelectLocal,
                activePatch, onSelectPatch, showLocalMask, onToggleLocalMask
            ) { change(it, null) }
        }
        ToolBlock.Crop -> {
            CheckRow("启用裁剪", edit.isGroupEnabled(GROUP_CROP), active) {
                change(edit.setGroupEnabled(GROUP_CROP, it), null)
            }
            val fullAspect = image?.let { img ->
                val l = edit.crop[0]; val t = edit.crop[1]; val r = edit.crop[2]; val b = edit.crop[3]
                val w = (1f - l - r).coerceAtLeast(0.04f)
                val h = (1f - t - b).coerceAtLeast(0.04f)
                (img.width.toFloat() / img.height.coerceAtLeast(1)) * (h / w)
            } ?: 1.5f
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
                listOf("1:1" to 1f, "4:3" to 4f / 3f, "3:2" to 1.5f, "16:9" to 16f / 9f).forEach { (name, ratio) ->
                    DeskButton(name) { change(edit.cropWithAspect(fullAspect, ratio), null) }
                }
                DeskButton("取消裁剪") { change(edit.copy(crop = listOf(0f, 0f, 0f, 0f)).setGroupEnabled(GROUP_CROP, true), null) }
            }
            val edges = listOf("裁左", "裁上", "裁右", "裁下")
            edges.forEachIndexed { idx, name ->
                val hi = minOf(95f, (96f - edit.crop[(idx + 2) % 4] * 100f).coerceAtLeast(0f))
                FloatParam(name, edit.crop[idx] * 100f, 0f..hi.coerceAtLeast(1f), 1f, 0, "%", enabled = active && edit.isGroupEnabled(GROUP_CROP)) {
                    change(edit.setCropEdge(idx, it / 100f), "crop_$idx")
                }
            }
            HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 4.dp))
            Row(Modifier.fillMaxWidth()) {
                DeskButton("顺时针 90°", icon = StudioIcon.Rotate, showLabel = true) { change(edit.rotate(1), null) }
                DeskButton("逆时针 90°", icon = StudioIcon.RotateLeft, showLabel = true) { change(edit.rotate(3), null) }
            }
            FloatParam("矫正角度", edit.straighten, -15f..15f, 0.1f, 1, "°", enabled = active) { change(edit.copy(straighten = it), "straighten") }
            FloatParam("垂直透视", edit.perspective[1] * 100f, -100f..100f, 1f, 0, "%", enabled = active) {
                change(edit.copy(perspective = listOf(edit.perspective[0], it / 100f)), "persp_y")
            }
            FloatParam("水平透视", edit.perspective[0] * 100f, -100f..100f, 1f, 0, "%", enabled = active) {
                change(edit.copy(perspective = listOf(it / 100f, edit.perspective[1])), "persp_x")
            }
            DeskButton("恢复方向与透视") {
                change(edit.rotate((4 - edit.turns) % 4).copy(straighten = 0f, perspective = listOf(0f, 0f), crop = listOf(0f, 0f, 0f, 0f)), null)
            }
        }
        ToolBlock.Lens -> {
            CameraFitPanel(p, lib, edit) { change(it, null) }
            FloatParam("畸变校正", edit.distortion * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(distortion = it / 100f), "distortion") }
            FloatParam("暗角校正", edit.vignette * 100f, -100f..100f, 1f, 0, "%", enabled = active) { change(edit.copy(vignette = it / 100f), "vignette") }
            HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 4.dp))
            CheckRow("启用独立负片转换", edit.negative, active) { change(edit.copy(negative = it), null) }
        }
        ToolBlock.Version -> {
            PresetsPanel(p, lib, edit, { change(it, null) }, onBatchApplyPreset)
            HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 6.dp))
            VersionsPanel(p, lib, edit, { change(it, null) }, onCompareRecipe)
        }
    }
}

@Composable
internal fun WhiteBalanceControls(
    edit: Recipe,
    enabled: Boolean,
    raw: Boolean,
    canvasTool: CanvasTool,
    onCanvasTool: (CanvasTool) -> Unit,
    onAutoWb: () -> Unit,
    change: (Recipe, String?) -> Unit
) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        DeskButton(
            "白平衡吸管",
            icon = StudioIcon.Pipette,
            active = canvasTool == CanvasTool.GrayPipette,
            enabled = enabled
        ) {
            onCanvasTool(if (canvasTool == CanvasTool.GrayPipette) CanvasTool.None else CanvasTool.GrayPipette)
        }
        if (raw && enabled) Box(Modifier.weight(1f)) {
            DeskMenu(wbPresets[edit.wbPreset.coerceIn(0, 7)].first, wbPresets.map { it.first }, edit.wbPreset, field = true) { idx ->
                if (idx == 1) {
                    onAutoWb()
                } else {
                    change(edit.copy(wbPreset = idx, wbKelvin = wbPresets[idx].second, warmth = 0f, tint = 0f), null)
                }
            }
        }
    }
    if (raw && edit.wbKelvin > 0) {
        FloatParam("色温 K", edit.wbKelvin.toFloat(), 2500f..10000f, 50f, 0, "K", enabled = enabled, resetValue = 5500f) {
            change(edit.copy(wbKelvin = it.toInt().coerceIn(2500, 10000)), "wb_kelvin")
        }
    }
    FloatParam(if(raw) "色温" else "后期色温", edit.warmth * 100f, -100f..100f, 1f, 0, "%", rail = SliderRail.Temperature, enabled = enabled) {
        change(edit.copy(warmth = it / 100f), "warmth")
    }
    FloatParam(if(raw) "色调" else "后期色调", edit.tint * 100f, -100f..100f, 1f, 0, "%", rail = SliderRail.Tint, enabled = enabled) {
        change(edit.copy(tint = it / 100f), "tint")
    }
    DeskButton("重设白平衡", enabled = enabled) {
        change(edit.copy(wbPreset = 0, wbKelvin = 0, warmth = 0f, tint = 0f), null)
    }
}

@Composable
internal fun PhotoInfo(
    p: Photo,
    mark: Mark,
    image: Bitmap?,
    info: ShootingInfo?,
    lib: Library? = null,
    displayColor: DisplayColorInfo? = null
) {
    val budget = lib?.renderBudget?.collectAsState()?.value
    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(p.name, fontSize = 15.sp, color = Color.White)
        val fields = buildList {
            info?.let { s ->
                s.timestamp().takeIf { it.isNotEmpty() }?.let { add("拍摄时间" to it) }
                s.model.takeIf { it.isNotEmpty() }?.let { add("相机" to it.replaceFirst("NIKON ", "Nikon ")) }
                s.lens.takeIf { it.isNotEmpty() }?.let { add("镜头" to it) }
                s.imageSize().takeIf { it.isNotEmpty() }?.let { add("记录尺寸" to it) }
                s.focal?.takeIf { it > 0.0 }?.let { add("焦距" to "${formatDecimal(it.toFloat(), 1).trimEnd('0').trimEnd('.')} mm") }
                s.iso?.takeIf { it > 0 }?.let { add("ISO" to "ISO $it") }
                s.shutterText().takeIf { it.isNotEmpty() }?.let { add("快门" to it) }
                s.aperture?.let { add("光圈" to "f/${formatDecimal(it.toFloat(), 1).trimEnd('0').trimEnd('.')}") }
                s.bias().takeIf { it.isNotEmpty() }?.let { add("曝光补偿" to it) }
                s.whiteBalance().takeIf { it.isNotEmpty() }?.let { add("机内白平衡" to it) }
                s.pictureControl().takeIf { it.isNotEmpty() }?.let { add("优化校准" to it) }
            }
            add("文件夹" to p.folder.ifEmpty { "当前目录" })
            add("格式" to p.ext.uppercase())
            add("文件大小" to "%.2f MB".format(p.bytes / 1048576f))
            add("预览尺寸" to (image?.let { "${it.width} × ${it.height}" } ?: "—"))
            add("评级" to if (mark.stars < 0) "待删除" else "${mark.stars} 星")
            add("收藏" to if (mark.favorite) "已收藏" else "未收藏")
            add("色标" to if (mark.label == 0) "无标签" else "${mark.label} · ${labelNames[mark.label.coerceIn(0, 9)]}")
            add("保护" to if (mark.protected) "已保护" else "未保护")
            add("来源" to if (mark.offline) "离线原片" else "授权目录")
            add("调整" to if (mark.edited) "已保存" else "未调整")
            add("XMP" to if (mark.hasXmp) "已保存" else "无")
            displayColor?.let { add("色彩管理" to it.statusLabel) }
            budget?.let { add("运行状态" to it.summary) }
        }
        fields.forEach { (label, value) ->
            Row {
                Text(label, Modifier.width(82.dp), color = muted, fontSize = 13.sp)
                Text(value, fontSize = 13.sp)
            }
        }
    }
}
