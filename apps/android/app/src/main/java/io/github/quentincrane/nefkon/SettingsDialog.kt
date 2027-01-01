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

    SettingsScaffold(page,{next -> page=next},onDismiss) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal=18.dp,vertical=16.dp),
            verticalArrangement=Arrangement.spacedBy(4.dp)) {
            Text(SettingsPage.entries.getOrElse(page){SettingsPage.Appearance}.title,fontSize=18.sp,fontWeight=FontWeight.Medium)
            Spacer(Modifier.height(8.dp))
                    when (page) {
                        0 -> {
                            SettingsSectionTitle("调整面板布局")
                            SettingsLayoutChoices(layout,lib::setAdjustmentLayout)
                            Spacer(Modifier.height(14.dp))
                            SettingsSectionTitle("动态效果")
                            SettingSwitch("减少界面动效", reducedMotion) {
                                lib.setReducedMotion(it)
                            }
                            Text("缩短面板与折叠过渡。", fontSize = 11.sp, color = muted)
                            Spacer(Modifier.height(14.dp))
                            SettingsSectionTitle("工具习惯")
                            SettingSwitch("常用工具推荐（仅本地）", toolHabits) {
                                lib.setToolHabitsEnabled(it)
                            }
                            if (toolHabits) {
                                DeskButton("清除工具使用记录") { lib.clearToolHabits(); lib.notice("已清除常用工具记录") }
                            }
                        }
                        1 -> {
                            SettingsSectionTitle("图库与文件")
                            SettingSwitch("合并同名 RAW + JPEG", pairRawJpeg) { lib.setPairRawJpeg(it) }
                            SettingSwitch("默认列表视图", listView) { lib.setListView(it) }
                            Spacer(Modifier.height(14.dp))
                            SettingsSectionTitle("批量任务策略")
                            SettingSwitch("批量失败时继续下一张", continueOnError) {
                                lib.setContinueBatchOnError(it)
                            }
                            Text("失败任务会保留在队列中，支持重试。", fontSize = 11.sp, color = muted)
                        }
                        2 -> {
                            SettingsSectionTitle("色彩管理")
                            Column(Modifier.fillMaxWidth().clip(controlShape).background(deskDark).padding(10.dp)) {
                                Text("当前屏幕：${displayColor.displaySpaceName}", fontSize = 12.sp, color = Color.White)
                                Text("预览状态：${displayColor.statusLabel}", fontSize = 12.sp, color = deskOrange)
                                Text("内部显影工作空间：16 位线性 sRGB · 导出支持 sRGB / Display P3 / Adobe RGB / 自选 ICC", fontSize = 11.sp, color = muted)
                            }
                            SettingSwitch(
                                "启用 Display P3 广色域预览",
                                wideColor && displayColor.wideGamutHardware,
                                enabled = displayColor.wideGamutHardware
                            ) { lib.setWideColorPreview(it) }
                            Spacer(Modifier.height(14.dp))
                            SettingsSectionTitle("画面叠层")
                            SettingSwitch("高光 / 阴影溢出提示", showClip) { lib.setShowClippingWarning(it) }
                            SettingSwitch("拍摄信息", showCard) { lib.setShowShootingCard(it) }
                            SettingSwitch("对焦框", showFocus) { lib.setShowFocusBox(it) }
                            SettingSwitch("3×3 参考网格", showGrid) { lib.setShowGridLines(it) }
                            SettingSwitch("画布直方图", showHist) { lib.setShowCanvasHistogram(it) }
                        }
                        3 -> {
                            SettingsSectionTitle("RAW 显影默认模式")
                            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
                                DevelopMode.entries.forEach { m ->
                                    DeskButton(m.title, active = developMode == m) { lib.setDevelopMode(m) }
                                }
                            }
                            Text("「机内基准」基于共享 Rust 引擎自动匹配机内色调与色度，无需原厂 SDK。", fontSize = 11.sp, color = muted)
                            Spacer(Modifier.height(14.dp))
                            SettingsSectionTitle("默认导出色彩空间")
                            Row(Modifier.horizontalScroll(rememberScrollState())) {
                                listOf(OutputColorSpace.Srgb, OutputColorSpace.DisplayP3, OutputColorSpace.AdobeRgb).forEach { sp ->
                                    DeskButton(sp.shortTitle, active = defaultExportSpace == sp) {
                                        lib.setDefaultExportColorSpace(sp)
                                    }
                                }
                            }
                            Spacer(Modifier.height(14.dp))
                            SettingsSectionTitle("设备性能与温控")
                            Column(Modifier.fillMaxWidth().clip(controlShape).background(deskDark).padding(10.dp)) {
                                Text(budget.summary, fontSize = 12.sp, color = Color.White)
                                Text("原生缓存槽位：${budget.nativeLruSlots} · 邻图预读：${budget.prefetchNeighbors} 张", fontSize = 11.sp, color = muted)
                            }
                            SettingSwitch("温控时降低预览负载", thermalGuard) {
                                lib.setThermalGuardEnabled(it)
                            }
                            Spacer(Modifier.height(14.dp))
                            if (confirmReset) {
                                Column(verticalArrangement=Arrangement.spacedBy(4.dp)) {
                                    Text("恢复默认界面与查看设置？（保留原片、配方与预设）",fontSize=12.sp,color=deskOrange)
                                    Row(horizontalArrangement=Arrangement.spacedBy(8.dp)) {
                                        TextButton({lib.resetPreferences();confirmReset=false;lib.notice("已恢复默认设置")}){Text("确认")}
                                        TextButton({confirmReset=false}){Text("取消")}
                                    }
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
                            SettingsSectionTitle("平板外接键盘快捷键")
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
                            BoxWithConstraints(Modifier.fillMaxWidth()) {
                                val keyWidth=minOf(126.dp,maxWidth*.44f)
                                Column(verticalArrangement=Arrangement.spacedBy(8.dp)) {
                                    rows.forEach { (k,desc) ->
                                        Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.spacedBy(10.dp)) {
                                            Text(k,Modifier.width(keyWidth),fontSize=12.sp,fontWeight=FontWeight.Medium,color=deskOrange)
                                            Text(desc,Modifier.weight(1f),fontSize=12.sp,color=Color.White)
                                        }
                                    }
                                }
                            }
                        }
                        5 -> SettingsModelPanel()
                    }
        }
    }
}

@Composable
private fun SettingsSectionTitle(title:String) {
    Text(title,fontSize=13.sp,fontWeight=FontWeight.Medium,color=Color(0xffc5c7ca))
}
