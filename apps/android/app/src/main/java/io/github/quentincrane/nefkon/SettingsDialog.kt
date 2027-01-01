package io.github.quentincrane.nefkon

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.*

/**
 * Categorized Settings Dialog mirroring `apps/desktop/src/settings_ui.rs`
 * (Appearance/Motion, Workspace, Viewer/Color, Processing/Export, Shortcuts).
 * Every control maps to a real persisted preference with live apply.
 */
@Composable
internal fun SettingsDialog(
    lib: Library,
    displayColor: DisplayColorInfo,
    onDismiss: () -> Unit
) {
    var page by rememberSaveable { mutableIntStateOf(0) }
    val pages = listOf("界面与动态", "工作区", "查看与色彩", "处理与导出", "快捷键")

    val layout by lib.adjustmentLayout.collectAsState()
    val reducedMotion by lib.reducedMotion.collectAsState()
    val toolHabits by lib.toolHabitsEnabled.collectAsState()
    val pairRawJpeg by lib.pairRawJpeg.collectAsState()
    val listView by lib.listView.collectAsState()
    val showCard by lib.showShootingCard.collectAsState()
    val showFocus by lib.showFocusBox.collectAsState()
    val showGrid by lib.showGridLines.collectAsState()
    val showHist by lib.showCanvasHistogram.collectAsState()
    val showClip by lib.showClippingWarning.collectAsState()
    val wideColor by lib.wideColorPreview.collectAsState()
    val developMode by lib.developMode.collectAsState()
    val defaultExportSpace by lib.defaultExportColorSpace.collectAsState()
    val thermalGuard by lib.thermalGuardEnabled.collectAsState()
    val continueOnError by lib.continueBatchOnError.collectAsState()
    val budget by lib.renderBudget.collectAsState()
    var confirmReset by remember { mutableStateOf(false) }

    AlertDialog(
        shape = menuShape,
        onDismissRequest = onDismiss,
        title = { Text("设置") },
        text = {
            Column(Modifier.fillMaxWidth().heightIn(max = 460.dp)) {
                Row(
                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(2.dp)
                ) {
                    pages.forEachIndexed { idx, title ->
                        DeskTab(title, active = page == idx) { page = idx }
                    }
                }
                HorizontalDivider(color = rule, modifier = Modifier.padding(bottom = 8.dp))
                Column(
                    Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    when (page) {
                        0 -> {
                            Text("调整面板布局", fontSize = 13.sp, color = deskOrange)
                            Row {
                                DeskButton("尼康工坊", active = layout == AdjustmentLayout.Workshop) {
                                    lib.setAdjustmentLayout(AdjustmentLayout.Workshop)
                                }
                                DeskButton("Lightroom", active = layout == AdjustmentLayout.Lightroom) {
                                    lib.setAdjustmentLayout(AdjustmentLayout.Lightroom)
                                }
                            }
                            Text(if(layout==AdjustmentLayout.Lightroom)"光线、颜色、效果、细节与蒙版。手机底部切换，横屏侧栏编辑。" else "光影、色彩、曲线与传统工坊工具。显影引擎不变。",fontSize=12.sp,color=muted)
                            HorizontalDivider(color = rule)
                            Text("动态效果", fontSize = 13.sp, color = deskOrange)
                            CheckRow("减少界面动态效果（系统关闭动画时自动生效）", reducedMotion) {
                                lib.setReducedMotion(it)
                            }
                            Text("动画仅用于面板与折叠视觉过渡，绝不阻塞修图、缩放或保存。", fontSize = 11.sp, color = muted)
                            HorizontalDivider(color = rule)
                            Text("工具习惯", fontSize = 13.sp, color = deskOrange)
                            CheckRow("本地常用工具推荐（仅本机记录）", toolHabits) {
                                lib.setToolHabitsEnabled(it)
                            }
                            if (toolHabits) {
                                DeskButton("清除工具使用记录") { lib.clearToolHabits(); lib.notice("已清除常用工具记录") }
                            }
                        }
                        1 -> {
                            Text("图库与文件", fontSize = 13.sp, color = deskOrange)
                            CheckRow("合并同名 RAW + JPEG 对", pairRawJpeg) { lib.setPairRawJpeg(it) }
                            CheckRow("默认使用列表视图", listView) { lib.setListView(it) }
                            HorizontalDivider(color = rule)
                            Text("批量任务策略", fontSize = 13.sp, color = deskOrange)
                            CheckRow("单张失败时继续处理其余照片", continueOnError) {
                                lib.setContinueBatchOnError(it)
                            }
                            Text("所有失败项均保留在任务队列中，可随时查看原因并一键重试。", fontSize = 11.sp, color = muted)
                        }
                        2 -> {
                            Text("色彩管理", fontSize = 13.sp, color = deskOrange)
                            Column(Modifier.fillMaxWidth().clip(controlShape).background(deskDark).padding(10.dp)) {
                                Text("当前屏幕：${displayColor.displaySpaceName}", fontSize = 12.sp, color = Color.White)
                                Text("预览状态：${displayColor.statusLabel}", fontSize = 12.sp, color = deskOrange)
                                Text("内部显影工作空间：16 位线性 sRGB · 导出支持 sRGB / Display P3 / Adobe RGB / 自选 ICC", fontSize = 11.sp, color = muted)
                            }
                            CheckRow(
                                "启用 Display P3 广色域预览",
                                wideColor && displayColor.wideGamutHardware,
                                enabled = displayColor.wideGamutHardware
                            ) { lib.setWideColorPreview(it) }
                            HorizontalDivider(color = rule)
                            Text("画面叠层", fontSize = 13.sp, color = deskOrange)
                            CheckRow("显示高光/暗部溢出警示（红=高光 · 蓝=暗部）", showClip) { lib.setShowClippingWarning(it) }
                            CheckRow("显示拍摄信息卡（EXIF / MakerNote）", showCard) { lib.setShowShootingCard(it) }
                            CheckRow("显示 Nikon AFInfo2 对焦框", showFocus) { lib.setShowFocusBox(it) }
                            CheckRow("显示 3×3 参考网格", showGrid) { lib.setShowGridLines(it) }
                            CheckRow("显示图上实时直方图", showHist) { lib.setShowCanvasHistogram(it) }
                        }
                        3 -> {
                            Text("RAW 显影默认模式", fontSize = 13.sp, color = deskOrange)
                            Row {
                                DevelopMode.entries.forEach { m ->
                                    DeskButton(m.title, active = developMode == m) { lib.setDevelopMode(m) }
                                }
                            }
                            Text("「机内基准」基于共享 Rust 引擎自动匹配机内色调与色度，无需原厂 SDK。", fontSize = 11.sp, color = muted)
                            HorizontalDivider(color = rule)
                            Text("默认导出色彩空间", fontSize = 13.sp, color = deskOrange)
                            Row(Modifier.horizontalScroll(rememberScrollState())) {
                                listOf(OutputColorSpace.Srgb, OutputColorSpace.DisplayP3, OutputColorSpace.AdobeRgb).forEach { sp ->
                                    DeskButton(sp.shortTitle, active = defaultExportSpace == sp) {
                                        lib.setDefaultExportColorSpace(sp)
                                    }
                                }
                            }
                            HorizontalDivider(color = rule)
                            Text("设备性能与温控", fontSize = 13.sp, color = deskOrange)
                            Column(Modifier.fillMaxWidth().clip(controlShape).background(deskDark).padding(10.dp)) {
                                Text(budget.summary, fontSize = 12.sp, color = Color.White)
                                Text("原生缓存槽位：${budget.nativeLruSlots} · 邻图预读：${budget.prefetchNeighbors} 张", fontSize = 11.sp, color = muted)
                            }
                            CheckRow("温控自适应（发热时降预览分辨率，导出全精度不变）", thermalGuard) {
                                lib.setThermalGuardEnabled(it)
                            }
                            HorizontalDivider(color = rule)
                            if (confirmReset) {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Text("恢复默认界面与查看设置？（保留原片、配方与预设）", Modifier.weight(1f), fontSize = 12.sp, color = deskOrange)
                                    TextButton({ lib.resetPreferences(); confirmReset = false; lib.notice("已恢复默认设置") }) { Text("确认") }
                                    TextButton({ confirmReset = false }) { Text("取消") }
                                }
                            } else {
                                OutlinedButton(
                                    onClick = { confirmReset = true },
                                    modifier = Modifier.fillMaxWidth(),
                                    shape = controlShape
                                ) { Text("恢复默认设置") }
                            }
                        }
                        4 -> {
                            Text("平板外接键盘快捷键", fontSize = 13.sp, color = deskOrange)
                            val rows = listOf(
                                "← / →" to "上一张 / 下一张照片",
                                "1 – 5 / 0" to "评 1–5 星 / 清除星级",
                                "X" to "标记或取消待删除",
                                "P" to "保护 / 取消保护",
                                "L" to "收藏 / 取消收藏",
                                "Ctrl + Z / Y" to "撤销 / 重做（编辑草稿与目录历史）",
                                "Ctrl + S" to "保存当前照片调整",
                                "Ctrl + C / V" to "复制 / 粘贴全部调整",
                                "Ctrl + Shift + V" to "选择性粘贴调整",
                                "Ctrl + E" to "打开导出与交接面板",
                                "Ctrl + O" to "打开照片目录",
                                "G / Enter / C" to "图库 / 单图 / 对比视图",
                                "\\" to "按住或切换调整前后对比",
                                "J" to "开关高光/暗部溢出警示",
                                "F" to "切换全屏沉浸模式",
                                "Esc" to "退出当前工具、全屏或返回图库"
                            )
                            rows.forEach { (k, desc) ->
                                Row(Modifier.fillMaxWidth().padding(vertical = 2.dp)) {
                                    Text(k, Modifier.width(118.dp), fontSize = 12.sp, fontWeight = FontWeight.Medium, color = deskOrange)
                                    Text(desc, Modifier.weight(1f), fontSize = 12.sp, color = Color.White)
                                }
                            }
                        }
                    }
                }
            }
        },
        confirmButton = { TextButton(onDismiss) { Text("完成") } }
    )
}
