package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.coroutines.launch
import kotlin.math.abs

internal val phoneGroups = listOf("光影", "色彩", "曲线", "LCh", "人像", "细节", "局部", "裁切", "镜头", "版本")

// The panel uses the space left by a fitted landscape photo. Keep a useful
// minimum for portrait photos and short windows, and never cover the canvas.
internal fun phonePanelHeight(width: Dp, height: Dp, stripHeight: Dp, aspect: Float, ratingHeight:Dp=48.dp): Dp {
    val available = (height - 96.dp - ratingHeight - stripHeight).coerceAtLeast(0.dp)
    val maximum = (available * .59f).coerceIn(0.dp, 376.dp)
    val minimum = minOf(maximum, if (available >= 410.dp) 222.dp else 166.dp)
    return (available - width / aspect.coerceIn(.6f, 2.1f)).coerceIn(minimum, maximum)
}

@Composable
internal fun PhoneInspector(
    p: Photo,
    mark: Mark,
    image: Bitmap?,
    info: ShootingInfo?,
    lib: Library,
    edit: Recipe,
    group: String,
    pick: (String) -> Unit,
    viewTab:Int,
    onViewTab:(Int)->Unit,
    closePanel:()->Unit,
    change: (Recipe, String?) -> Unit,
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
    onBatchApplyPreset: ((AdjustmentPreset) -> Unit)? = null,
    onCompareRecipe: ((Recipe) -> Unit)? = null,
    displayColor: DisplayColorInfo? = null
) {
    // 0 = tools, 1 = info, 2 = xmp
    val layout by lib.adjustmentLayout.collectAsState()
    var histogramExpanded by rememberSaveable { mutableStateOf(false) }
    var headerMenu by remember { mutableStateOf(false) }
    val developMode by lib.developMode.collectAsState()
    val scope = rememberCoroutineScope()
    val active = !edit.bypass

    BoxWithConstraints(Modifier.fillMaxSize().background(deskPanel)) {
        val rowHeight:Dp?=if(layout==AdjustmentLayout.Lightroom || maxWidth<320.dp)null else 52.dp
        val currentGroup=MobileTools.selected(layout,group).key
        val title=when(viewTab) {
            1->"照片信息"
            2->"XMP"
            3->"显影与风格"
            else->MobileTools.selected(layout,currentGroup).label
        }
        Column(Modifier.fillMaxSize()) {
            Row(Modifier.fillMaxWidth().background(deskBar).padding(start=10.dp,end=2.dp),
                verticalAlignment=Alignment.CenterVertically) {
                Text(title,Modifier.weight(1f),fontSize=14.sp,fontWeight=FontWeight.Medium,maxLines=1,overflow=TextOverflow.Ellipsis)
                if(viewTab==0) {
                    if(this@BoxWithConstraints.maxWidth>=300.dp) {
                        DeskButton("直方图",icon=StudioIcon.Histogram,active=histogramExpanded){histogramExpanded=!histogramExpanded}
                        DeskButton("显影与风格",icon=StudioIcon.Settings){onViewTab(3)}
                        DeskButton("照片信息",icon=StudioIcon.Info){onViewTab(1)}
                    } else Box {
                        DeskButton("检查器选项",icon=StudioIcon.More){headerMenu=true}
                        DropdownMenu(expanded=headerMenu,onDismissRequest={headerMenu=false},shape=menuShape,containerColor=deskBar) {
                            DropdownMenuItem(text={Text(if(histogramExpanded)"隐藏直方图" else "显示直方图")},onClick={headerMenu=false;histogramExpanded=!histogramExpanded})
                            DropdownMenuItem(text={Text("显影与风格")},onClick={headerMenu=false;onViewTab(3)})
                            DropdownMenuItem(text={Text("照片信息 / XMP")},onClick={headerMenu=false;onViewTab(1)})
                        }
                    }
                    DeskButton("收起工具",icon=StudioIcon.RightPanel,click=closePanel)
                } else {
                    DeskButton("返回调整",icon=StudioIcon.Previous,showLabel=this@BoxWithConstraints.maxWidth>=320.dp){onViewTab(0)}
                }
            }
            HorizontalDivider(color=rule)
            key(currentGroup, viewTab) {
                Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState())) {
                    when (viewTab) {
                        1 -> {
                            Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.Center) {
                                DeskTab("照片信息",active=true){}
                                DeskTab("XMP"){onViewTab(2)}
                            }
                            PhotoInfo(p,mark,image,info,lib,displayColor)
                        }
                        2 -> {
                            Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.Center) {
                                DeskTab("照片信息"){onViewTab(1)}
                                DeskTab("XMP",active=true){}
                            }
                            XmpPanel(p,lib)
                        }
                        3 -> Column(Modifier.fillMaxWidth().padding(horizontal=12.dp,vertical=4.dp)) {
                            edit.desktopRenderNotice()?.let{Text(it,color=muted,fontSize=11.sp)}
                            Histogram(image)
                            if(p.raw) {
                                Text("显影引擎",fontSize=12.sp,color=muted)
                                Row(Modifier.horizontalScroll(rememberScrollState())) {
                                    DeskButton("相机校准",active=developMode==DevelopMode.CameraMatched){lib.setDevelopMode(DevelopMode.CameraMatched)}
                                    DeskButton("独立显影",active=developMode==DevelopMode.Independent){lib.setDevelopMode(DevelopMode.Independent)}
                                }
                            }
                            Text("照片风格",fontSize=12.sp,color=muted)
                            DeskMenu(looks[edit.style], looks, edit.style){change(edit.copy(style=it),null)}
                            if(p.raw)NativeParametersCard(edit,active){change(it,null)}
                        }
                        else -> Column(Modifier.padding(start=12.dp,end=8.dp,bottom=8.dp)) {
                            if(histogramExpanded)Histogram(image,compact=true)
                            edit.desktopRenderNotice()?.let{Text(it,color=muted,fontSize=11.sp,maxLines=2,overflow=TextOverflow.Ellipsis)}
                            if(edit.bypass)DeskButton("恢复全部调整",active=true){change(edit.copy(bypass=false),null)}
                            when (currentGroup) {
                                "光影" -> {
                                    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
                                        DeskButton(PhotoEditCapability.of(p.raw).autoToneLabel, enabled = active) {
                                            scope.launch {
                                                val tone = lib.studio.analyzeTone(p, edit, lib.developMode.value)
                                                if (tone != null) {
                                                    change(
                                                        edit.copy(
                                                            ev = (edit.ev + tone.suggestedEv).coerceIn(-5f, 5f),
                                                            highlights = if (tone.suggestedHighlights != 0f) tone.suggestedHighlights else edit.highlights,
                                                            shadows = if (tone.suggestedShadows != 0f) tone.suggestedShadows else edit.shadows
                                                        ).setGroupEnabled(GROUP_EXPOSURE,true),
                                                        null
                                                    )
                                                    lib.notice("已套用自动影调建议")
                                                }
                                            }
                                        }
                                        BuiltinPresets.dynamicLevels.forEach { (label, v) ->
                                            DeskButton("动态:$label", active = abs(edit.dynamicTone - v) < 0.01f, enabled = active) {
                                                change(edit.copy(dynamicTone = v), null)
                                            }
                                        }
                                    }
                                    if (!edit.isGroupEnabled(GROUP_EXPOSURE)) DeskButton(PhotoEditCapability.of(p.raw).exposureEnable, enabled = active) { change(edit.setGroupEnabled(GROUP_EXPOSURE, true), null) }
                                    FloatParam(PhotoEditCapability.of(p.raw).exposureLabel, edit.ev, -5f..5f, 0.01f, 2, PhotoEditCapability.of(p.raw).exposureUnit, rowHeight, enabled = active && edit.isGroupEnabled(GROUP_EXPOSURE)) { change(PhotoEditCapability.of(p.raw).setExposure(edit,it), "ev") }
                                    FloatParam("阴影", edit.shadows * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(shadows = it / 100f), "shadows") }
                                    FloatParam("高光", edit.highlights * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(highlights = it / 100f), "highlights") }
                                    FloatParam("对比度", edit.contrast * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(contrast = it / 100f), "contrast") }
                                    FloatParam("白电平", edit.toneEnds[1] * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) {
                                        change(edit.copy(toneEnds = listOf(edit.toneEnds[0], it / 100f)), "white_end")
                                    }
                                    FloatParam("黑电平", edit.toneEnds[0] * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) {
                                        change(edit.copy(toneEnds = listOf(it / 100f, edit.toneEnds[1])), "black_end")
                                    }
                                    FloatParam("亮度", edit.brightness * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(brightness = it / 100f), "brightness") }
                                    FloatParam("动态范围", edit.dynamicTone * 100f, 0f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(dynamicTone = it / 100f), "dynamic_tone") }
                                }
                                "色彩" -> {
                                    if (!edit.isGroupEnabled(GROUP_WB)) DeskButton(if(p.raw) "启用白平衡" else "启用后期色彩", enabled=active) { change(edit.setGroupEnabled(GROUP_WB,true),null) }
                                    WhiteBalanceControls(edit, active && edit.isGroupEnabled(GROUP_WB), p.raw, canvasTool, onCanvasTool, {
                                        scope.launch {
                                            val est = lib.studio.estimateAwb(p, lib.developMode.value)
                                            if (est != null) change(edit.copy(wbPreset = 1, wbKelvin = est.kelvin, warmth = est.warmth, tint = est.tint), null)
                                            else lib.notice("没有足够中性样本供独立白平衡估计")
                                        }
                                    }, change)
                                    FloatParam("饱和度", edit.saturation * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(saturation = it / 100f), "saturation") }
                                    FloatParam("鲜艳度", edit.colorBoost * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(colorBoost = it / 100f), "color_boost") }
                                    if(layout!=AdjustmentLayout.Lightroom)FloatParam("去雾", edit.dehaze * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(dehaze = it / 100f), "dehaze") }
                                }
                                "曲线" -> {
                                    CurveEditorPanel(edit, compact = true, change = { change(it, "curve") }, image = image)
                                }
                                "LCh" -> {
                                    ColorGradingPanel(edit, enabled = active, compact = true) { change(it, "grading") }
                                    HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 4.dp))
                                    FloatParam("色相旋转", edit.hue, -180f..180f, 1f, 0, "°", rowHeight, enabled = active) { change(edit.copy(hue = it), "hue") }
                                    FloatParam("L · 明度", edit.lch[0] * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) {
                                        change(edit.copy(lch = listOf(it / 100f, edit.lch[1], edit.lch[2])), "lch_l")
                                    }
                                    FloatParam("C · 色度", edit.lch[1] * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) {
                                        change(edit.copy(lch = listOf(edit.lch[0], it / 100f, edit.lch[2])), "lch_c")
                                    }
                                    FloatParam("h · 色相", edit.lch[2] * 180f, -180f..180f, 1f, 0, "°", rowHeight, enabled = active) {
                                        change(edit.copy(lch = listOf(edit.lch[0], edit.lch[1], it / 180f)), "lch_h")
                                    }
                                }
                                "人像" -> {
                                    FloatParam("肤色柔化", edit.skinSoftness * 100f, 0f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(skinSoftness = it / 100f), "skin_soft") }
                                    FloatParam("肤色色调", edit.skinTone * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(skinTone = it / 100f), "skin_tone") }
                                    Text("独立肤色色域平滑与色调混合，保护眉眼唇缘细节，非人脸识别。", fontSize = 11.sp, color = muted)
                                }
                                "细节" -> {
                                    DenoiseControlPanel(
                                        p = p, info = info, lib = lib, edit = edit, enabled = active,
                                        compactHeight = rowHeight, denoiseBusy = denoiseBusy, onCancelDenoise = onCancelDenoise
                                    ) { change(it, "denoise") }
                                    FloatParam("快锐化", edit.quickSharp * 2f, -2f..2f, 0.1f, 1, "", rowHeight, enabled = active) { change(edit.copy(quickSharp = it / 2f), "quick_sharp") }
                                    FloatParam("锐化", edit.sharpness.coerceIn(-1f, 1f) * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(sharpness = it / 100f), "sharpness") }
                                    FloatParam("纹理", edit.midSharp * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(midSharp = it / 100f), "mid_sharp") }
                                    if(layout!=AdjustmentLayout.Lightroom){
                                    FloatParam("清晰度", edit.clarity * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(clarity = it / 100f), "clarity") }
                                    FloatParam("颗粒", edit.grain * 100f, 0f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(grain = it / 100f), "grain") }
                                    if (edit.grain > 0f) DeskButton("重新生成颗粒") {
                                        change(edit.copy(grainSeed = (edit.grainSeed + 1L) and 0xffffffffL), null)
                                    }
                                    }
                                }
                                "效果" -> {
                                    FloatParam("去雾",edit.dehaze*100f,-100f..100f,1f,0,"%",rowHeight,enabled=active){change(edit.copy(dehaze=it/100f),"dehaze")}
                                    FloatParam("清晰度", edit.clarity * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(clarity = it / 100f), "clarity") }
                                    FloatParam("颗粒", edit.grain * 100f, 0f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(grain = it / 100f), "grain") }
                                    if (edit.grain > 0f) DeskButton("重新生成颗粒") {
                                        change(edit.copy(grainSeed = (edit.grainSeed + 1L) and 0xffffffffL), null)
                                    }
                                }
                                "局部" -> {
                                    SmartMaskPanel(p, lib, edit, change, maskOverlayLayer, onLayerOverlay)
                                    LocalRetouchPanel(
                                        edit, p.raw, canvasTool, onCanvasTool, activeLocal, onSelectLocal,
                                        activePatch, onSelectPatch, showLocalMask, onToggleLocalMask
                                    ) { change(it, null) }
                                }
                                "裁切" -> {
                                    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
                                        DeskButton("顺时针90°") { change(edit.rotate(1), null) }
                                        DeskButton("逆时针90°") { change(edit.rotate(3), null) }
                                        val fullAspect = image?.let { it.width.toFloat() / it.height.coerceAtLeast(1) } ?: 1.5f
                                        listOf("1:1" to 1f, "4:3" to 4f / 3f, "3:2" to 1.5f, "16:9" to 16f / 9f).forEach { (n, r) ->
                                            DeskButton(n) { change(edit.cropWithAspect(fullAspect, r), null) }
                                        }
                                    }
                                    listOf("裁左", "裁上", "裁右", "裁下").forEachIndexed { idx, name ->
                                        val hi = minOf(95f, (96f - edit.crop[(idx + 2) % 4] * 100f).coerceAtLeast(0f))
                                        FloatParam(name, edit.crop[idx] * 100f, 0f..hi.coerceAtLeast(1f), 1f, 0, "%", rowHeight, enabled = active) {
                                            change(edit.setCropEdge(idx, it / 100f), "crop_$idx")
                                        }
                                    }
                                    FloatParam("矫正", edit.straighten, -15f..15f, 0.1f, 1, "°", rowHeight, enabled = active) { change(edit.copy(straighten = it), "straighten") }
                                    FloatParam("垂直透视", edit.perspective[1] * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) {
                                        change(edit.copy(perspective = listOf(edit.perspective[0], it / 100f)), "persp_y")
                                    }
                                    FloatParam("水平透视", edit.perspective[0] * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) {
                                        change(edit.copy(perspective = listOf(it / 100f, edit.perspective[1])), "persp_x")
                                    }
                                }
                                "镜头" -> {
                                    CameraFitPanel(p, lib, edit) { change(it, null) }
                                    FloatParam("畸变", edit.distortion * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(distortion = it / 100f), "distortion") }
                                    FloatParam("暗角", edit.vignette * 100f, -100f..100f, 1f, 0, "%", rowHeight, enabled = active) { change(edit.copy(vignette = it / 100f), "vignette") }
                                    CheckRow("启用独立负片转换", edit.negative, active) { change(edit.copy(negative = it), null) }
                                }
                                "版本" -> {
                                    PresetsPanel(p, lib, edit, { change(it, null) }, onBatchApplyPreset)
                                    HorizontalDivider(color = rule, modifier = Modifier.padding(vertical = 6.dp))
                                    VersionsPanel(p, lib, edit, { change(it, null) }, onCompareRecipe)
                                }
                            }
                        }
                    }
                }
            }
            HorizontalDivider(color=rule)
            MobileToolRail(layout,currentGroup,viewTab==0,{ key -> onViewTab(0);pick(key) })
        }
    }
}

internal data class PhoneCommand(val title: String, val enabled: Boolean = true, val run: () -> Unit)

@Composable
internal fun PhoneHeader(
    p: Photo?,
    index: Int,
    count: Int,
    selected: Int,
    wide: Boolean,
    dirty: Boolean,
    canSave: Boolean,
    save: () -> Unit,
    open: () -> Unit,
    export: () -> Unit,
    menu: List<PhoneCommand>,
    modes: @Composable () -> Unit
) {
    var expanded by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().background(deskDark), verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier.weight(1f).heightIn(min = 48.dp).clickable(onClickLabel = "更多操作") { expanded = true }
                    .padding(start = 10.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Image(painterResource(R.drawable.nefkon_mark), null, Modifier.size(24.dp))
                Spacer(Modifier.width(8.dp))
                Column {
                    Text(
                        p?.name ?: "NefKon",
                        fontSize = if (p == null) 18.sp else 14.sp,
                        fontWeight = FontWeight.Medium,
                        lineHeight = 19.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    if (p != null) Text(
                        "${index + 1} / $count   ·   " + when {
                            dirty -> "未保存"
                            p.raw -> "RAW"
                            else -> p.ext.uppercase()
                        },
                        fontSize = 11.sp,
                        lineHeight = 15.sp,
                        maxLines = 1,
                        color = if (dirty) deskOrange else muted
                    )
                }
            }
            if (wide) modes()
            if (p == null) DeskButton("打开", icon = StudioIcon.Open, showLabel = true, click = open)
            if (dirty) DeskButton("保存", active = true, enabled = canSave, click = save)
            DeskButton(
                if (p == null && selected > 0) "批量" else "导出",
                icon = StudioIcon.Export,
                showLabel = !wide,
                enabled = count > 0,
                click = export
            )
            Box {
                DeskButton("更多操作", icon = StudioIcon.More) { expanded = true }
                DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }, shape = menuShape, containerColor = deskBar) {
                    menu.forEach { action ->
                        DropdownMenuItem(
                            text = { Text(action.title, color = if (action.enabled) Color.White else muted) },
                            enabled = action.enabled,
                            onClick = { expanded = false; action.run() }
                        )
                    }
                }
            }
        }
        if (!wide) Row(
            Modifier.fillMaxWidth().background(deskBar).horizontalScroll(rememberScrollState()),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceEvenly
        ) { modes() }
    }
}
