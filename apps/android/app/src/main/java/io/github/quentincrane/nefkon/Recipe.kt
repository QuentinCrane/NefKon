package io.github.quentincrane.nefkon

import java.util.Locale
import kotlin.math.abs
import kotlin.math.roundToInt

// Keep tool styles and presets aligned with Windows apps/desktop/src/main.rs & lightroom.rs.
val looks = listOf("标准", "柔和", "鲜艳", "单色", "自然", "人像", "风景", "平坦", "丰富色调人像", "平坦单色", "深色调单色")

val wbPresets = listOf(
    "默认" to 0,
    "自动灰样估计（独立）" to 0,
    "白炽灯（独立）" to 3000,
    "晴天（独立）" to 5200,
    "阴天（独立）" to 6000,
    "背阴（独立）" to 7500,
    "闪光灯（独立）" to 5600,
    "手动色温（独立）" to 5500
)

const val GROUP_STYLE = 1
const val GROUP_WB = 2
const val GROUP_EXPOSURE = 4
const val GROUP_CURVES = 8
const val GROUP_CROP = 16
const val GROUP_LOCAL = 32

data class FreeCurveState(
    val active: Boolean = false,
    val nodes: List<Pair<Float, Float>> = emptyList()
) {
    fun insert(x: Float, y: Float): Pair<FreeCurveState, Int?> {
        if (nodes.size >= 8 || !x.isFinite() || !y.isFinite()) return this to null
        if (x < 0.005f || x > 0.995f || y < 0f || y > 1f) return this to null
        val sorted = nodes.toMutableList()
        val idx = sorted.indexOfFirst { it.first >= x }.let { if (it < 0) sorted.size else it }
        if (idx > 0 && x - sorted[idx - 1].first < 0.005f) return this to null
        if (idx < sorted.size && sorted[idx].first - x < 0.005f) return this to null
        sorted.add(idx, x to y)
        return copy(active = true, nodes = sorted) to idx
    }

    fun moveNode(i: Int, x: Float, y: Float): FreeCurveState {
        if (i !in nodes.indices || !x.isFinite() || !y.isFinite()) return this
        val lo = if (i == 0) 0.005f else nodes[i - 1].first + 0.005f
        val hi = if (i == nodes.lastIndex) 0.995f else nodes[i + 1].first - 0.005f
        if (lo > hi) return this
        val next = nodes.toMutableList()
        next[i] = x.coerceIn(lo, hi) to y.coerceIn(0f, 1f)
        return copy(nodes = next)
    }

    fun remove(i: Int): FreeCurveState {
        if (i !in nodes.indices) return this
        val next = nodes.toMutableList()
        next.removeAt(i)
        return copy(nodes = next)
    }

    fun evaluateLinear(x: Float): Float {
        val cx = x.coerceIn(0f, 1f)
        val pts = buildList {
            add(0f to 0f)
            addAll(nodes)
            add(1f to 1f)
        }
        for (i in 1 until pts.size) {
            if (cx <= pts[i].first) {
                val (x0, y0) = pts[i - 1]
                val (x1, y1) = pts[i]
                val t = if (x1 > x0) (cx - x0) / (x1 - x0) else 0f
                return (y0 + (y1 - y0) * t).coerceIn(0f, 1f)
            }
        }
        return 1f
    }

    // Exact port of crates/core/src/render/spline.rs NaturalCurve.
    fun evaluateNatural(x: Float): Float {
        val last = nodes.size + 1
        val px = DoubleArray(last + 1)
        val py = DoubleArray(last + 1)
        px[0] = 0.0; py[0] = 0.0
        for (i in nodes.indices) {
            px[i + 1] = nodes[i].first.toDouble()
            py[i + 1] = nodes[i].second.toDouble()
        }
        px[last] = 1.0; py[last] = 1.0
        val upper = DoubleArray(last + 1)
        val second = DoubleArray(last + 1)
        for (i in 1 until last) {
            val h = px[i] - px[i - 1]
            val k = px[i + 1] - px[i]
            if (h <= 1e-9 || k <= 1e-9) return evaluateLinear(x)
            val slopes = (py[i + 1] - py[i]) / k - (py[i] - py[i - 1]) / h
            val pivot = 2.0 * (h + k) - h * upper[i - 1]
            upper[i] = k / pivot
            second[i] = (6.0 * slopes - h * second[i - 1]) / pivot
        }
        for (i in last - 1 downTo 1) {
            second[i] -= upper[i] * second[i + 1]
        }
        val cx = x.toDouble().coerceIn(0.0, 1.0)
        var j = 1
        while (j < last && px[j] < cx) j++
        val i = j - 1
        val h = px[j] - px[i]
        if (h <= 1e-9) return py[i].toFloat().coerceIn(0f, 1f)
        val b = (cx - px[i]) / h
        val a = 1.0 - b
        val linear = a * py[i] + b * py[j]
        val bend = a * (a * a - 1.0) * second[i] + b * (b * b - 1.0) * second[j]
        return (linear + bend * h * h / 6.0).coerceIn(0.0, 1.0).toFloat()
    }
}

data class LocalPointState(
    val active: Boolean = false,
    val x: Float = 0f,
    val y: Float = 0f,
    val radius: Float = 0f,
    val ev: Float = 0f,
    val saturation: Float = 0f
)

data class ClonePatchState(
    val active: Boolean = false,
    val sourceX: Float = 0f,
    val sourceY: Float = 0f,
    val targetX: Float = 0f,
    val targetY: Float = 0f,
    val radius: Float = 0f
)

data class CameraFitState(
    val tomlSection: String,
    val tone: Boolean = true,
    val geometry: Boolean = false,
    val cornerEv: Float = 0f,
    val hasRadial: Boolean = false,
    val colorRefinement: Boolean? = null,
    val vividFromPortrait: Boolean? = null,
    val chroma: Boolean? = null, val radial: List<Float> = listOf(0f, 0f, 0f), val horizontal: Float = 0.5f
) {
    fun renderSection(): String {
        val out = StringBuilder()
        var currentTable = ""
        for (rawLine in tomlSection.lines()) {
            val trimmed = rawLine.trim()
            if (trimmed.startsWith("[") && trimmed.endsWith("]")) {
                currentTable = trimmed
                out.appendLine(rawLine)
                continue
            }
            val eq = trimmed.indexOf('=')
            if (eq > 0) {
                val key = trimmed.substring(0, eq).trim()
                val updated = when {
                    currentTable == "[edits.camera_fit]" && key == "tone" -> "tone = $tone"
                    currentTable == "[edits.camera_fit]" && key == "geometry" -> "geometry = $geometry"
                    currentTable == "[edits.camera_fit]" && key == "vivid_from_portrait" && vividFromPortrait != null ->
                        "vivid_from_portrait = $vividFromPortrait"
                    currentTable == "[edits.camera_fit.color_refinement]" && key == "enabled" && colorRefinement != null ->
                        "enabled = $colorRefinement"
                    currentTable == "[edits.camera_fit.chroma]" && key == "enabled" && chroma != null ->
                        "enabled = $chroma"
                    else -> rawLine
                }
                out.appendLine(updated)
            } else {
                out.appendLine(rawLine)
            }
        }
        return out.toString().trim()
    }
}

data class PasteFields(
    val exposure: Boolean = false,
    val whiteBalance: Boolean = false,
    val curves: Boolean = false,
    val geometry: Boolean = false,
    val local: Boolean = false,
    val color: Boolean = false,
    val style: Boolean = false
) {
    fun any() = exposure || whiteBalance || curves || geometry || local || color || style

    internal fun apply(target: Recipe, transfer: AdjustmentTransfer, isRaw:Boolean=true):Recipe =
        apply(target,transfer.recipe,isRaw,transfer.sourceRaw)

    fun apply(target: Recipe, source: Recipe, isRaw: Boolean = true,sourceRaw:Boolean?=null): Recipe {
        var r = target
        var mask = target.disabledGroups
        fun copyMask(bit: Int) {
            mask = (mask and bit.inv()) or (source.disabledGroups and bit)
        }
        if (exposure) {
            r = r.copy(ev = source.ev)
            copyMask(GROUP_EXPOSURE)
        }
        if (whiteBalance) {
            r = r.copy(
                wbPreset = source.wbPreset,
                wbKelvin = source.wbKelvin,
                nativeWb = source.nativeWb,
                nativeKelvin = source.nativeKelvin,
                nativeTint = source.nativeTint,
                warmth = source.warmth,
                tint = source.tint
            )
            copyMask(GROUP_WB)
        }
        if (curves) {
            r = r.copy(
                levels = source.levels,
                curves = source.curves,
                freeCurves = source.freeCurves,
                smoothCurves = source.smoothCurves
            )
            copyMask(GROUP_CURVES)
        }
        if (geometry) {
            r = r.copy(
                turns = source.turns,
                crop = source.crop,
                straighten = source.straighten,
                perspective = source.perspective,
                distortion = source.distortion,
                vignette = source.vignette
            )
            copyMask(GROUP_CROP)
        }
        if (local) {
            // Raster masks are source-bound; never assign image-specific references.
            r = r.copy(local = source.local, patches = source.patches,
                maskStack = if (source.maskStack.rasterIds.isEmpty() && target.maskStack.rasterIds.isEmpty())
                    source.maskStack else target.maskStack)
            copyMask(GROUP_LOCAL)
        }
        if (color) {
            r = r.copy(
                mid = source.mid,
                saturation = source.saturation,
                brightness = source.brightness,
                dehaze = source.dehaze,
                hue = source.hue,
                colorBoost = source.colorBoost,
                lch = source.lch,
                skinSoftness = source.skinSoftness,
                skinTone = source.skinTone,
                dynamicTone = source.dynamicTone,
                dynamicToneExplicit = source.dynamicToneExplicit,
                nativeAdl = source.nativeAdl,
                nativeDehaze = source.nativeDehaze,
                nativePortrait = source.nativePortrait,
                negative = source.negative
            )
        }
        if (style) {
            r = r.copy(
                style = source.style,
                monochrome = source.monochrome,
                bwMix = source.bwMix,
                nativePicture = source.nativePicture,
                nativeProcess = source.nativeProcess,
                nativePcContrast = source.nativePcContrast,
                nativePcSaturation = source.nativePcSaturation,
                nativePcBrightness = source.nativePcBrightness,
                nativePcHue = source.nativePcHue,
                nativePcSharpness = source.nativePcSharpness,
                nativePcClarity = source.nativePcClarity,
                nativePcMidSharp = source.nativePcMidSharp,
                nativeFlexTone = source.nativeFlexTone,
                nativeFlexMixer = source.nativeFlexMixer,
                nativeFlexGrading = source.nativeFlexGrading,
                nativeFlexShared = source.nativeFlexShared,
                nativeNr = source.nativeNr,
                nativeGrain = source.nativeGrain,


                quickSharp = source.quickSharp,
                sharpness = source.sharpness,
                midSharp = source.midSharp,
                clarity = source.clarity,
                contrast = source.contrast,
                highlights = source.highlights,
                shadows = source.shadows,
                toneEnds = source.toneEnds,
                rawDenoise = source.rawDenoise,
                aiDenoise = source.aiDenoise,
                aiModel = source.aiModel,
                aiDetail = source.aiDetail,
                aiLastAmount = source.aiLastAmount,
                denoise = source.denoise,
                grain = source.grain,
                grainSeed = source.grainSeed
            )
            copyMask(GROUP_STYLE)
        }
        return preserveRawAuthoring(target,r.copy(disabledGroups = mask),allowRawAuthoring(isRaw,sourceRaw))
    }

    companion object {
        fun all() = PasteFields(
            exposure = true,
            whiteBalance = true,
            curves = true,
            geometry = true,
            local = true,
            color = true,
            style = true
        )

        fun tone() = all().copy(geometry = false, local = false)

        // Exact mirror of apps/desktop/src/grade.rs::reverse.
        fun reverseBatchGrade(
            fields: PasteFields,
            applied: Recipe,
            original: Recipe,
            now: Recipe,
            isRaw: Boolean,sourceRaw:Boolean?=null
        ): Recipe? {
            if (fields.apply(now, applied, isRaw,sourceRaw) != now) return null
            return fields.apply(now, original, isRaw,sourceRaw)
        }
    }
}

data class ParsedRecipeDoc(
    val rating: Int,
    val label: Int,
    val protected: Boolean,
    val recipe: Recipe
)

data class Recipe(
    val ev: Float = 0f,
    val warmth: Float = 0f,
    val wbPreset: Int = 0,
    val wbKelvin: Int = 0,
    val tint: Float = 0f,
    val mid: Float = 0f,
    val shadows: Float = 0f,
    val highlights: Float = 0f,
    val contrast: Float = 0f,
    val saturation: Float = 0f,
    val bypass: Boolean = false,
    val disabledGroups: Int = 0,
    val style: Int = 0,
    val nativeWb: Int = 0,
    val nativeKelvin: Int = 0,
    val nativePicture: Int = 0,
    val nativeAdl: Int = 0,
    val nativeProcess: Int = 0,
    val nativeTint: Float? = null,
    val nativePcContrast: Float? = null,
    val nativePcSaturation: Float? = null,
    val nativePcBrightness: Float? = null,
    val nativePcHue: Float? = null,
    val nativePcSharpness: Float? = null,
    val nativePcClarity: Float? = null,
    val nativePcMidSharp: Float? = null,
    val nativeFlexTone: List<Int>? = null,
    val nativeFlexMixer: List<Int>? = null,
    val nativeFlexGrading: List<Int>? = null,
    val nativeFlexShared: List<Int>? = null,
    val nativeNr:Int = 0,
    val nativeDehaze:Int? = null,
    val nativePortrait:List<Float>? = null,
    val nativeGrain:List<Int>? = null,


    val brightness: Float = 0f,
    val dehaze: Float = 0f,
    val hue: Float = 0f,
    val colorBoost: Float = 0f,
    val lch: List<Float> = listOf(0f, 0f, 0f),
    val skinSoftness: Float = 0f,
    val skinTone: Float = 0f,
    val rawDenoise: Int = 0,
    val aiDenoise: Int = 0,
    val aiModel: Int = 0,
    val aiDetail: Int = 0,
    val aiLastAmount: Int = 0,
    val denoise: Float = 0f,
    val sharpness: Float = 0f,
    val quickSharp: Float = 0f,
    val midSharp: Float = 0f,
    val clarity: Float = 0f,
    val dynamicTone: Float = 0f,
    val dynamicToneExplicit:Boolean=false,
    val monochrome:Boolean=false,
    val bwMix:List<Float> = List(8){0f},
    val grain: Float = 0f,
    val grainSeed: Long = 0L,
    val negative: Boolean = false,
    val turns: Int = 0,
    val straighten: Float = 0f,
    val perspective: List<Float> = listOf(0f, 0f),
    val cameraFit: CameraFitState? = null,
    val distortion: Float = 0f,
    val vignette: Float = 0f,
    val levels: List<Float> = listOf(0f, 0f),
    val toneEnds: List<Float> = listOf(0f, 0f),
    val curves: List<List<Float>> = List(4) { listOf(0f, 0f, 0f) },
    val freeCurves: List<FreeCurveState> = List(4) { FreeCurveState() },
    val smoothCurves: Boolean = false,
    val crop: List<Float> = listOf(0f, 0f, 0f, 0f),
    val local: List<LocalPointState> = List(8) { LocalPointState() },
    val patches: List<ClonePatchState> = List(8) { ClonePatchState() },
    val maskStack: DesktopMaskStack = DesktopMaskStack()
) {
    fun isGroupEnabled(bit: Int) = (disabledGroups and bit) == 0
    fun setDynamicTone(value:Float)=copy(dynamicTone=value.coerceIn(0f,1f),dynamicToneExplicit=true)
    fun setNativeAdl(value:Int)=copy(nativeAdl=value.coerceIn(0,6),dynamicToneExplicit=dynamicToneExplicit || dynamicTone!=0f)
    fun setBwMix(channel:Int,value:Float):Recipe {
        require(channel in 0..7 && value.isFinite())
        return copy(bwMix=List(8){if(it==channel)value.coerceIn(-1f,1f) else bwMix.getOrElse(it){0f}})
    }

    fun setGroupEnabled(bit: Int, enabled: Boolean) = copy(
        disabledGroups = if (enabled) disabledGroups and bit.inv() else disabledGroups or bit
    )

    // Matches crates/core/src/catalog.rs::Edits::rotate(clockwise_quarters).
    fun rotate(clockwiseQuarters: Int = 1): Recipe {
        val n = ((clockwiseQuarters % 4) + 4) % 4
        if (n == 0) return this
        val nextCrop = List(4) { i -> crop[(i - n + 4) % 4] }
        return copy(turns = (turns + n) % 4, crop = nextCrop)
    }

    fun setCropEdge(edge: Int, value: Float): Recipe {
        val opposite = crop[(edge + 2) % 4]
        val hi = minOf(0.95f, (0.96f - opposite).coerceAtLeast(0f))
        val clamped = value.coerceIn(0f, hi)
        val next = crop.toMutableList()
        next[edge] = clamped
        return copy(crop = next)
    }

    fun cropWithAspect(fullAspect: Float, targetAspect: Float): Recipe {
        if (!fullAspect.isFinite() || fullAspect <= 0f || !targetAspect.isFinite() || targetAspect <= 0f) return this
        val x = if (fullAspect > targetAspect) ((1f - targetAspect / fullAspect) / 2f).coerceIn(0f, 0.47f) else 0f
        val y = if (fullAspect < targetAspect) ((1f - fullAspect / targetAspect) / 2f).coerceIn(0f, 0.47f) else 0f
        return copy(crop = listOf(x, y, x, y), disabledGroups = disabledGroups and GROUP_CROP.inv())
    }

    fun setCurvePoint(channel: Int, index: Int, value: Float): Recipe {
        val ch = channel.coerceIn(0, 3)
        val idx = index.coerceIn(0, 2)
        val next = curves.toMutableList()
        val row = next[ch].toMutableList()
        row[idx] = value.coerceIn(-0.25f, 0.25f)
        next[ch] = row
        return copy(curves = next)
    }

    fun setFreeCurve(channel: Int, state: FreeCurveState): Recipe {
        val ch = channel.coerceIn(0, 3)
        val next = freeCurves.toMutableList()
        next[ch] = state
        return copy(freeCurves = next)
    }

    fun toggleFreeCurve(channel: Int, enabled: Boolean): Recipe {
        val ch = channel.coerceIn(0, 3)
        val fresh = freeCurves.all { !it.active && it.nodes.isEmpty() } &&
            curves.all { row -> row.all { it == 0f } }
        var fc = freeCurves[ch].copy(active = enabled)
        var smooth = smoothCurves
        if (enabled && fc.nodes.isEmpty()) {
            if (fresh) {
                smooth = true
            } else if (curves[ch].any { it != 0f }) {
                for (i in 0..2) {
                    val x = (i + 1) / 4f
                    val y = (x + curves[ch][i]).coerceIn(0f, 1f)
                    fc = fc.insert(x, y).first
                }
            }
        }
        return setFreeCurve(ch, fc).copy(smoothCurves = smooth)
    }

    fun resetChannelCurve(channel: Int): Recipe {
        val ch = channel.coerceIn(0, 3)
        val nextCurves = curves.toMutableList().apply { set(ch, listOf(0f, 0f, 0f)) }
        val nextFree = freeCurves.toMutableList().apply { set(ch, FreeCurveState()) }
        val smooth = if (nextFree.all { !it.active && it.nodes.isEmpty() }) false else smoothCurves
        return copy(curves = nextCurves, freeCurves = nextFree, smoothCurves = smooth)
    }

    fun hasNativeControls(): Boolean =
        nativeWb > 0 || nativeKelvin > 0 || nativePicture > 0 || nativeAdl > 0 || nativeProcess > 0 ||
            listOf(
                nativeTint, nativePcContrast, nativePcSaturation, nativePcBrightness,
                nativePcHue, nativePcSharpness, nativePcClarity, nativePcMidSharp
            ).any { it != null } ||
            nativeFlexTone != null || nativeFlexMixer != null || nativeFlexGrading != null ||
            nativeFlexShared != null || nativeNr > 0 || nativeDehaze != null ||
            nativePortrait != null || nativeGrain != null

    fun clearNativeControls(): Recipe = copy(
        nativeWb = 0, nativeKelvin = 0, nativePicture = 0, nativeAdl = 0, nativeProcess = 0,
        nativeTint = null, nativePcContrast = null, nativePcSaturation = null,
        nativePcBrightness = null, nativePcHue = null, nativePcSharpness = null,
        nativePcClarity = null, nativePcMidSharp = null, nativeFlexTone = null,
        nativeFlexMixer = null, nativeFlexGrading = null, nativeFlexShared = null,
        nativeNr = 0, nativeDehaze = null, nativePortrait = null, nativeGrain = null
    )

    fun nativeSummaryLines(): List<String> = buildList {
        val wbNames = listOf("拍摄时", "自动/色温", "白炽灯", "晴天", "阴天", "背阴", "闪光灯", "荧光灯")
        val pcNames = listOf("拍摄时", "标准", "自然", "鲜艳", "单色", "人像", "风景", "平坦", "自动", "丰富色调人像", "平坦单色", "深色调单色", "灵活颜色")
        val adlNames = listOf("拍摄时", "关闭", "低", "标准", "高", "极高", "极高 2")
        if (nativeWb > 0) {
            val k = if (nativeKelvin > 0) " · ${nativeKelvin}K" else ""
            val t = nativeTint?.let { " · 色调 ${formatSignedDecimal(it, 1)}" } ?: ""
            add("原厂白平衡：${wbNames.getOrElse(nativeWb) { "#$nativeWb" }}$k$t")
        }
        if (nativePicture > 0) add("原厂优化校准：${pcNames.getOrElse(nativePicture) { "#$nativePicture" }}")
        if (nativeAdl > 0) add("动态 D-Lighting：${adlNames.getOrElse(nativeAdl) { "#$nativeAdl" }}")
        if (nativeProcess > 0) add("处理版本：${if (nativeProcess == 1) "最新" else "机内"}")
        val pcDetails = listOfNotNull(
            nativePcContrast?.let { "对比 ${formatSignedDecimal(it, 2)}" },
            nativePcSaturation?.let { "饱和 ${formatSignedDecimal(it, 2)}" },
            nativePcBrightness?.let { "亮度 ${formatSignedDecimal(it, 2)}" },
            nativePcHue?.let { "色相 ${formatSignedDecimal(it, 2)}" },
            nativePcSharpness?.let { "锐化 ${formatSignedDecimal(it, 2)}" },
            nativePcClarity?.let { "清晰 ${formatSignedDecimal(it, 2)}" },
            nativePcMidSharp?.let { "中锐 ${formatSignedDecimal(it, 2)}" }
        )
        if (pcDetails.isNotEmpty()) add("优化微调：${pcDetails.joinToString(" · ")}")
        if (nativeFlexTone != null) add("灵活色调：已同步 6 项（独立近似显示）")
        if (nativeFlexMixer != null) add("灵活八色混合器：已无损保留 24 项（回传桌面生效）")
        if (nativeFlexGrading != null) add("灵活三向分级：已无损保留 9 项（回传桌面生效）")
        if (nativeFlexShared != null) add("灵活混合/平衡：${nativeFlexShared[0]} / ${nativeFlexShared[1]}")
        if (nativeNr > 0) add("原厂降噪档位：$nativeNr")
        if (nativeDehaze != null) add("原厂去朦胧：$nativeDehaze")
        if (nativePortrait != null) add("原厂人像印象平衡：已保留")
        if (nativeGrain != null) add("原厂胶片颗粒：已保留")
    }

    fun setLocalPoint(index: Int, point: LocalPointState): Recipe {
        if (index !in 0..7) return this
        val next = local.toMutableList()
        next[index] = point
        return copy(local = next)
    }

    fun setClonePatch(index: Int, patch: ClonePatchState): Recipe {
        if (index !in 0..7) return this
        val next = patches.toMutableList()
        next[index] = patch
        return copy(patches = next)
    }

    fun sanitized(): Recipe {
        fun clean(v: Float, lo: Float, hi: Float) = if (v.isFinite()) v.coerceIn(lo, hi) else 0f
        val c0 = clean(crop.getOrElse(0) { 0f }, 0f, 0.95f)
        val c2 = clean(crop.getOrElse(2) { 0f }, 0f, minOf(0.95f, (0.96f - c0).coerceAtLeast(0f)))
        val c1 = clean(crop.getOrElse(1) { 0f }, 0f, 0.95f)
        val c3 = clean(crop.getOrElse(3) { 0f }, 0f, minOf(0.95f, (0.96f - c1).coerceAtLeast(0f)))
        val rd = rawDenoise.coerceIn(0, 100)
        val ad = if (rd > 0) 0 else aiDenoise.coerceIn(0, 100)
        return copy(
            ev = clean(ev, -5f, 5f),
            warmth = clean(warmth, -1f, 1f),
            wbPreset = wbPreset.coerceIn(0, 7),
            wbKelvin = if (wbKelvin == 0) 0 else wbKelvin.coerceIn(2500, 10000),
            tint = clean(tint, -1f, 1f),
            mid = clean(mid, -1f, 1f),
            shadows = clean(shadows, -1f, 1f),
            highlights = clean(highlights, -1f, 1f),
            contrast = clean(contrast, -1f, 1f),
            saturation = clean(saturation, -1f, 1f),
            disabledGroups = disabledGroups and 63,
            style = style.coerceIn(0, looks.lastIndex),
            nativeWb = nativeWb.coerceIn(0, 7),
            nativeKelvin = if (nativeWb.coerceIn(0, 7) == 0 || nativeKelvin == 0) 0 else nativeKelvin.coerceIn(2500, 10000),
            nativePicture = nativePicture.coerceIn(0, 12),
            nativeProcess = nativeProcess.coerceIn(0, 2),
            nativeTint = nativeTint?.takeIf { it.isFinite() }?.coerceIn(-12.0f,12.0f)?.takeIf { nativeWb.coerceIn(0, 7) != 0 },
            nativePcContrast = nativePcContrast?.takeIf { it.isFinite() }?.coerceIn(-3.0f,3.0f),
            nativePcSaturation = nativePcSaturation?.takeIf { it.isFinite() }?.coerceIn(-3.0f,3.0f),
            nativePcBrightness = nativePcBrightness?.takeIf { it.isFinite() }?.coerceIn(-1.5f,1.5f),
            nativePcHue = nativePcHue?.takeIf { it.isFinite() }?.coerceIn(-3.0f,3.0f),
            nativePcSharpness = nativePcSharpness?.takeIf { it.isFinite() }?.coerceIn(-3.0f,9.0f),
            nativePcClarity = nativePcClarity?.takeIf { it.isFinite() }?.coerceIn(-5.0f,5.0f),
            nativePcMidSharp = nativePcMidSharp?.takeIf { it.isFinite() }?.coerceIn(-5.0f,5.0f),
            nativeFlexTone = nativeFlexTone?.takeIf { it.size == 6 && it.all { value -> value in -100..100 } },
            nativeFlexMixer = nativeFlexMixer?.takeIf { it.size == 24 && it.all { value -> value in -100..100 } },
            nativeFlexGrading = nativeFlexGrading?.takeIf { it.size == 9 && it.chunked(3).all { channel -> channel[0] in 0..359 && channel[1] in 0..100 && channel[2] in -100..100 } },
            nativeFlexShared = nativeFlexShared?.takeIf { it.size == 2 && it[0] in 0..100 && it[1] in -100..100 },
            nativeNr = nativeNr.coerceIn(0,4),
            nativeDehaze = nativeDehaze?.coerceIn(0,9),
            nativePortrait = nativePortrait?.takeIf { it.size==2 && it.all { v -> v.isFinite() && v >= -3f && v <= 3f && kotlin.math.abs(v*4f-kotlin.math.round(v*4f)) < 0.001f } },
            nativeGrain = nativeGrain?.takeIf { it.size==2 && it[0] in 0..6 && it[1] in 0..2 },


            nativeAdl = nativeAdl.coerceIn(0, 6),
            brightness = clean(brightness, -1f, 1f),
            dehaze = clean(dehaze, -1f, 1f),
            hue = clean(hue, -180f, 180f),
            colorBoost = clean(colorBoost, -1f, 1f),
            lch = List(3) { clean(lch.getOrElse(it) { 0f }, -1f, 1f) },
            skinSoftness = clean(skinSoftness, 0f, 1f),
            skinTone = clean(skinTone, -1f, 1f),
            rawDenoise = rd,
            aiDenoise = ad,
            aiModel = aiModel.coerceIn(0, 2),
            aiDetail = aiDetail.coerceIn(0, 100),
            aiLastAmount = aiLastAmount.coerceIn(0, 100),
            denoise = clean(denoise, -1f, 1f),
            sharpness = clean(sharpness, -1f, 3f),
            quickSharp = clean(quickSharp, -1f, 1f),
            midSharp = clean(midSharp, -1f, 1f),
            clarity = clean(clarity, -1f, 1f),
            dynamicTone = clean(dynamicTone, 0f, 1f),
            bwMix = List(8){clean(bwMix.getOrElse(it){0f},-1f,1f)},
            grain = clean(grain, 0f, 1f),
            grainSeed = grainSeed.coerceIn(0L, 4294967295L),
            turns = ((turns % 4) + 4) % 4,
            straighten = clean(straighten, -15f, 15f),
            perspective = List(2) { clean(perspective.getOrElse(it) { 0f }, -1f, 1f) },
            distortion = clean(distortion, -1f, 1f),
            vignette = clean(vignette, -1f, 1f),
            levels = List(2) { clean(levels.getOrElse(it) { 0f }, 0f, 0.49f) },
            toneEnds = List(2) { clean(toneEnds.getOrElse(it) { 0f }, -1f, 1f) },
            curves = List(4) { ch -> List(3) { idx -> clean(curves.getOrElse(ch) { listOf(0f, 0f, 0f) }.getOrElse(idx) { 0f }, -0.25f, 0.25f) } },
            crop = listOf(c0, c1, c2, c3)
        )
    }

    fun encode(): String = toToml()

    // Desktop v2 TOML matching crates/core/src/recipe.rs (deny_unknown_fields).
    fun toToml(rating: Int = 0, label: Int = 0, protected: Boolean = false): String =
        encodeToml(rating, label, protected, RecipeDecimalFormatter()::format)

    internal fun encodeToml(rating: Int, label: Int, protected: Boolean, number: (Float) -> String): String {
        val r = sanitized()
        fun f(v: Float): String = number(v)
        fun arr(vals: List<Float>) = vals.joinToString(", ", "[", "]") { f(it) }
        return buildString {
            appendLine("version = 2")
            appendLine()
            appendLine("[edits]")
            appendLine("rating = ${rating.coerceIn(-1, 5)}")
            appendLine("label = ${label.coerceIn(0, 9)}")
            appendLine("protected = $protected")
            appendLine("ev = ${f(r.ev)}")
            appendLine("warmth = ${f(r.warmth)}")
            appendLine("wb_preset = ${r.wbPreset}")
            appendLine("wb_kelvin = ${r.wbKelvin}")
            appendLine("tint = ${f(r.tint)}")
            appendLine("mid = ${f(r.mid)}")
            appendLine("shadows = ${f(r.shadows)}")
            appendLine("highlights = ${f(r.highlights)}")
            appendLine("contrast = ${f(r.contrast)}")
            appendLine("saturation = ${f(r.saturation)}")
            appendLine("bypass = ${r.bypass}")
            appendLine("disabled_groups = ${r.disabledGroups}")
            appendLine("style = ${r.style}")
            if (r.nativeWb != 0) appendLine("native_wb = ${r.nativeWb}")
            if (r.nativeKelvin != 0) appendLine("native_kelvin = ${r.nativeKelvin}")
            if (r.nativePicture != 0) appendLine("native_picture = ${r.nativePicture}")
            if (r.nativeAdl != 0) appendLine("native_adl = ${r.nativeAdl}")
            if (r.nativeProcess != 0) appendLine("native_process = ${r.nativeProcess}")
            r.nativeTint?.let { appendLine("native_tint = ${f(it)}") }
            r.nativePcContrast?.let { appendLine("native_pc_contrast = ${f(it)}") }
            r.nativePcSaturation?.let { appendLine("native_pc_saturation = ${f(it)}") }
            r.nativePcBrightness?.let { appendLine("native_pc_brightness = ${f(it)}") }
            r.nativePcHue?.let { appendLine("native_pc_hue = ${f(it)}") }
            r.nativePcSharpness?.let { appendLine("native_pc_sharpness = ${f(it)}") }
            r.nativePcClarity?.let { appendLine("native_pc_clarity = ${f(it)}") }
            r.nativePcMidSharp?.let { appendLine("native_pc_mid_sharp = ${f(it)}") }
            r.nativeFlexTone?.let { appendLine("native_flex_tone = ${it.joinToString(", ", "[", "]")}") }
            r.nativeFlexMixer?.let { appendLine("native_flex_mixer = ${it.joinToString(", ", "[", "]")}") }
            r.nativeFlexGrading?.let { appendLine("native_flex_grading = ${it.joinToString(", ", "[", "]")}") }
            r.nativeFlexShared?.let { appendLine("native_flex_shared = ${it.joinToString(", ", "[", "]")}") }
            if(r.nativeNr!=0) appendLine("native_nr = ${r.nativeNr}")
            r.nativeDehaze?.let { appendLine("native_dehaze = $it") }
            r.nativePortrait?.let { appendLine("native_portrait = ${it.joinToString(", ", "[", "]") { v -> f(v) }}") }
            r.nativeGrain?.let { appendLine("native_grain = ${it.joinToString(", ", "[", "]")}") }



            appendLine("brightness = ${f(r.brightness)}")
            appendLine("dehaze = ${f(r.dehaze)}")
            appendLine("hue = ${f(r.hue)}")
            appendLine("color_boost = ${f(r.colorBoost)}")
            appendLine("lch = ${arr(r.lch)}")
            appendLine("skin_softness = ${f(r.skinSoftness)}")
            appendLine("skin_tone = ${f(r.skinTone)}")
            if (r.rawDenoise > 0) appendLine("raw_denoise = ${r.rawDenoise}")
            if (r.aiDenoise > 0) appendLine("ai_denoise = ${r.aiDenoise}")
            if (r.aiModel > 0) appendLine("ai_model = ${r.aiModel}")
            if (r.aiDetail > 0) appendLine("ai_detail = ${r.aiDetail}")
            if (r.aiLastAmount > 0) appendLine("ai_last_amount = ${r.aiLastAmount}")
            appendLine("denoise = ${f(r.denoise)}")
            appendLine("sharpness = ${f(r.sharpness)}")
            appendLine("quick_sharp = ${f(r.quickSharp)}")
            appendLine("mid_sharp = ${f(r.midSharp)}")
            appendLine("clarity = ${f(r.clarity)}")
            appendLine("dynamic_tone = ${f(r.dynamicTone)}")
            if(r.dynamicToneExplicit)appendLine("dynamic_tone_explicit = true")
            if(r.monochrome)appendLine("monochrome = true")
            if(r.bwMix.any{it!=0f})appendLine("bw_mix = ${r.bwMix.joinToString(", ","[","]"){f(it)}}")
            appendLine("grain = ${f(r.grain)}")
            appendLine("grain_seed = ${r.grainSeed}")
            appendLine("negative = ${r.negative}")
            appendLine("turns = ${r.turns}")
            appendLine("straighten = ${f(r.straighten)}")
            appendLine("perspective = ${arr(r.perspective)}")
            appendLine("distortion = ${f(r.distortion)}")
            appendLine("vignette = ${f(r.vignette)}")
            appendLine("levels = ${arr(r.levels)}")
            appendLine("tone_ends = ${arr(r.toneEnds)}")
            appendLine("curves = [${r.curves.joinToString(", ") { arr(it) }}]")
            if (r.smoothCurves) appendLine("smooth_curves = true")
            appendLine("crop = ${arr(r.crop)}")
            for (p in r.patches) {
                appendLine()
                appendLine("[[edits.patches]]")
                appendLine("active = ${p.active}")
                appendLine("source = [${f(p.sourceX)}, ${f(p.sourceY)}]")
                appendLine("target = [${f(p.targetX)}, ${f(p.targetY)}]")
                appendLine("radius = ${f(p.radius)}")
            }
            for (p in r.local) {
                appendLine()
                appendLine("[[edits.local]]")
                appendLine("active = ${p.active}")
                appendLine("position = [${f(p.x)}, ${f(p.y)}]")
                appendLine("radius = ${f(p.radius)}")
                appendLine("ev = ${f(p.ev)}")
                appendLine("saturation = ${f(p.saturation)}")
            }
            for (c in r.freeCurves) {
                appendLine()
                appendLine("[[edits.free_curves]]")
                appendLine("active = ${c.active}")
                appendLine("count = ${c.nodes.size}")
                val padded = List(8) { i -> c.nodes.getOrNull(i) ?: (0f to 0f) }
                appendLine("nodes = [${padded.joinToString(", ") { "[${f(it.first)}, ${f(it.second)}]" }}]")
            }
            if (!r.maskStack.isEmpty) {
                appendLine()
                appendLine(r.maskStack.toml(number))
            }
            r.cameraFit?.let { fit ->
                appendLine()
                appendLine(fit.renderSection())
            }
        }
    }

    companion object {
        fun parse(data: String): Recipe {
            val trimmed = data.trim()
            if (trimmed.isEmpty()) return Recipe()
            if (trimmed.startsWith("version") || trimmed.contains("[edits]")) {
                return parseDocument(trimmed).recipe
            }
            return parseLegacyCsv(trimmed)
        }

        // Backward-compatible migration for Android 1.0.x (16 ints) and 1.1/1.2.x (32 ints).
        private fun parseLegacyCsv(data: String): Recipe {
            val nums = data.split(",").map { it.trim().toInt() }
            val values = nums.dropLast(2)
            require(values.size == 14 || values.size == 30) { "Invalid legacy recipe length ${values.size}" }
            val v = (values + List(30 - values.size) { 0 }).map { it / 100f }
            val turns = nums[nums.lastIndex - 1]
            val style = nums.last()
            return Recipe(
                ev = v[0],
                warmth = v[1],
                tint = v[2],
                shadows = v[3],
                highlights = v[4],
                contrast = v[5],
                saturation = v[6],
                clarity = v[7],
                sharpness = v[8],
                denoise = v[9],
                crop = listOf(v[10], v[11], v[12], v[13]),
                mid = v[14],
                brightness = v[15],
                dehaze = v[16],
                colorBoost = v[17],
                dynamicTone = v[18],
                grain = v[19],
                distortion = v[20],
                vignette = v[21],
                toneEnds = listOf(v[22], v[23]),
                lch = listOf(v[24], v[25], v[26]),
                curves = listOf(listOf(v[27], v[28], v[29]), listOf(0f, 0f, 0f), listOf(0f, 0f, 0f), listOf(0f, 0f, 0f)),
                turns = turns,
                style = style
            ).sanitized()
        }

        fun parseDocument(toml: String): ParsedRecipeDoc {
            var rating = 0
            var label = 0
            var protected = false
            var ev = 0f; var warmth = 0f; var wbPreset = 0; var wbKelvin = 0; var tint = 0f
            var mid = 0f; var shadows = 0f; var highlights = 0f; var contrast = 0f; var saturation = 0f
            var bypass = false; var disabledGroups = 0; var style = 0
            var nativeWb = 0; var nativeKelvin = 0; var nativePicture = 0; var nativeAdl = 0; var nativeProcess = 0
            var nativeTint: Float? = null
            var nativePcContrast: Float? = null
            var nativePcSaturation: Float? = null
            var nativePcBrightness: Float? = null
            var nativePcHue: Float? = null
            var nativePcSharpness: Float? = null
            var nativePcClarity: Float? = null
            var nativePcMidSharp: Float? = null
            var nativeFlexTone: List<Int>? = null
            var nativeFlexMixer: List<Int>? = null
            var nativeFlexGrading: List<Int>? = null
            var nativeFlexShared: List<Int>? = null
            var nativeNr=0; var nativeDehaze:Int?=null; var nativePortrait:List<Float>?=null; var nativeGrain:List<Int>?=null


            var brightness = 0f; var dehaze = 0f; var hue = 0f; var colorBoost = 0f
            var lch = listOf(0f, 0f, 0f)
            var skinSoftness = 0f; var skinTone = 0f
            var rawDenoise = 0; var aiDenoise = 0; var aiModel = 0; var aiDetail = 0; var aiLastAmount = 0
            var denoise = 0f; var sharpness = 0f; var quickSharp = 0f; var midSharp = 0f; var clarity = 0f
            var dynamicTone = 0f; var dynamicToneExplicit = false; var monochrome = false; var bwMix=List(8){0f}; var grain = 0f; var grainSeed = 0L; var negative = false
            var turns = 0; var straighten = 0f; var perspective = listOf(0f, 0f)
            var distortion = 0f; var vignette = 0f
            var levels = listOf(0f, 0f); var toneEnds = listOf(0f, 0f)
            var curves = List(4) { listOf(0f, 0f, 0f) }
            var smoothCurves = false
            var crop = listOf(0f, 0f, 0f, 0f)

            val localList = mutableListOf<LocalPointState>()
            val patchList = mutableListOf<ClonePatchState>()
            val freeList = mutableListOf<FreeCurveState>()
            val fitLines = mutableListOf<String>()
            val maskLines = mutableListOf<String>()
            var fitTone = true; var fitGeom = false; var fitCorner = 0f; var fitRadial = false; var fitRadialCoeffs = listOf(0f, 0f, 0f); var fitHorizontal = 0.5f
            var fitColorRef: Boolean? = null; var fitVivid: Boolean? = null; var fitChroma: Boolean? = null

            // Collapse multiline bracket arrays so both pretty-printed and single-line TOML parse cleanly.
            val logicalLines = mutableListOf<String>()
            val buffer = StringBuilder()
            var bracketDepth = 0
            for (raw in toml.lines()) {
                val cleaned = stripTomlComment(raw)
                if (buffer.isEmpty()) {
                    buffer.append(cleaned)
                } else {
                    buffer.append(' ').append(cleaned.trim())
                }
                for (ch in cleaned) {
                    if (ch == '[') bracketDepth++ else if (ch == ']') bracketDepth = (bracketDepth - 1).coerceAtLeast(0)
                }
                if (bracketDepth == 0) {
                    logicalLines += buffer.toString()
                    buffer.clear()
                }
            }
            if (buffer.isNotEmpty()) logicalLines += buffer.toString()

            var section = ""
            var curLocal = LocalPointState(); var inLocal = false
            var curPatch = ClonePatchState(); var inPatch = false
            var curFreeActive = false; var curFreeCount = 0; var curFreeNodes = emptyList<Pair<Float, Float>>(); var inFree = false

            fun flushArrayItem() {
                if (inLocal) { localList += curLocal; curLocal = LocalPointState(); inLocal = false }
                if (inPatch) { patchList += curPatch; curPatch = ClonePatchState(); inPatch = false }
                if (inFree) {
                    freeList += FreeCurveState(curFreeActive, curFreeNodes.take(curFreeCount.coerceIn(0, 8)))
                    curFreeActive = false; curFreeCount = 0; curFreeNodes = emptyList(); inFree = false
                }
            }

            var inCameraFit = false
            var inMasks = false
            for (line in logicalLines) {
                val t = line.trim()
                if (t.isEmpty()) {
                    if (inCameraFit) fitLines += ""
                    continue
                }
                if (t.startsWith("[edits.masks") || t.startsWith("[[edits.masks")) {
                    flushArrayItem()
                    inMasks = true
                    inCameraFit = false
                    maskLines += t
                    continue
                }
                if (t.startsWith("[")) inMasks = false
                if (inMasks) {
                    maskLines += t
                    continue
                }
                if (t.startsWith("[[") && t.endsWith("]]")) {
                    flushArrayItem()
                    inCameraFit = false
                    section = t
                    when (section) {
                        "[[edits.local]]" -> inLocal = true
                        "[[edits.patches]]" -> inPatch = true
                        "[[edits.free_curves]]" -> inFree = true
                    }
                    continue
                }
                if (t.startsWith("[") && t.endsWith("]")) {
                    flushArrayItem()
                    section = t
                    inCameraFit = section.startsWith("[edits.camera_fit")
                    if (inCameraFit) fitLines += t
                    continue
                }
                if (inCameraFit) {
                    fitLines += t
                    val eq = t.indexOf('=')
                    if (eq > 0) {
                        val k = t.substring(0, eq).trim()
                        val v = t.substring(eq + 1).trim()
                        when {
                            section == "[edits.camera_fit]" && k == "tone" -> fitTone = v == "true"
                            section == "[edits.camera_fit]" && k == "geometry" -> fitGeom = v == "true"
                            section == "[edits.camera_fit]" && k == "corner_ev" -> fitCorner = v.toFloatOrNull() ?: 0f
                            section == "[edits.camera_fit]" && k == "radial" -> {
                                val r = parseFloatList(v)
                                fitRadial = r.any { abs(it) > 1e-7f }; if (r.size == 3) fitRadialCoeffs = r
                            }
                            section == "[edits.camera_fit]" && k == "horizontal" -> fitHorizontal = v.toFloatOrNull() ?: 0.5f
                            section == "[edits.camera_fit]" && k == "vivid_from_portrait" -> fitVivid = v == "true"
                            section == "[edits.camera_fit.color_refinement]" && k == "enabled" -> fitColorRef = v == "true"
                            section == "[edits.camera_fit.chroma]" && k == "enabled" -> fitChroma = v == "true"
                        }
                    }
                    continue
                }
                val eq = t.indexOf('=')
                if (eq <= 0) continue
                val key = t.substring(0, eq).trim()
                val value = t.substring(eq + 1).trim()
                when (section) {
                    "[edits]" -> when (key) {
                        "rating" -> rating = value.toIntOrNull() ?: 0
                        "label" -> label = value.toIntOrNull() ?: 0
                        "red" -> if (value == "true" && label == 0) label = 1
                        "protected" -> protected = value == "true"
                        "ev" -> ev = value.toFloatOrNull() ?: 0f
                        "warmth" -> warmth = value.toFloatOrNull() ?: 0f
                        "wb_preset" -> wbPreset = value.toIntOrNull() ?: 0
                        "wb_kelvin" -> wbKelvin = value.toIntOrNull() ?: 0
                        "tint" -> tint = value.toFloatOrNull() ?: 0f
                        "mid" -> mid = value.toFloatOrNull() ?: 0f
                        "shadows" -> shadows = value.toFloatOrNull() ?: 0f
                        "highlights" -> highlights = value.toFloatOrNull() ?: 0f
                        "contrast" -> contrast = value.toFloatOrNull() ?: 0f
                        "saturation" -> saturation = value.toFloatOrNull() ?: 0f
                        "bypass" -> bypass = value == "true"
                        "disabled_groups" -> disabledGroups = value.toIntOrNull() ?: 0
                        "style" -> style = value.toIntOrNull() ?: 0
                        "native_wb" -> nativeWb = value.toIntOrNull() ?: 0
                        "native_kelvin" -> nativeKelvin = value.toIntOrNull() ?: 0
                        "native_picture" -> nativePicture = value.toIntOrNull() ?: 0
                        "native_adl" -> nativeAdl = value.toIntOrNull() ?: 0
                        "native_process" -> nativeProcess = value.toIntOrNull() ?: 0
                        "native_tint" -> nativeTint = value.toFloatOrNull()
                        "native_pc_contrast" -> nativePcContrast = value.toFloatOrNull()
                        "native_pc_saturation" -> nativePcSaturation = value.toFloatOrNull()
                        "native_pc_brightness" -> nativePcBrightness = value.toFloatOrNull()
                        "native_pc_hue" -> nativePcHue = value.toFloatOrNull()
                        "native_pc_sharpness" -> nativePcSharpness = value.toFloatOrNull()
                        "native_pc_clarity" -> nativePcClarity = value.toFloatOrNull()
                        "native_pc_mid_sharp" -> nativePcMidSharp = value.toFloatOrNull()
                        "native_flex_tone" -> nativeFlexTone = value.removeSurrounding("[","]").split(",").mapNotNull { it.trim().toIntOrNull() }.takeIf { it.size == 6 }
                        "native_flex_mixer" -> nativeFlexMixer = value.removeSurrounding("[","]").split(",").mapNotNull { it.trim().toIntOrNull() }.takeIf { it.size == 24 }
                        "native_flex_grading" -> nativeFlexGrading = value.removeSurrounding("[","]").split(",").mapNotNull { it.trim().toIntOrNull() }.takeIf { it.size == 9 }
                        "native_flex_shared" -> nativeFlexShared = value.removeSurrounding("[","]").split(",").mapNotNull { it.trim().toIntOrNull() }.takeIf { it.size == 2 }
                        "native_nr" -> nativeNr = value.toIntOrNull() ?: 0
                        "native_dehaze" -> nativeDehaze = value.toIntOrNull()
                        "native_portrait" -> nativePortrait = parseFloatList(value).takeIf { it.size==2 }
                        "native_grain" -> nativeGrain = value.removeSurrounding("[","]").split(",").mapNotNull { it.trim().toIntOrNull() }.takeIf { it.size==2 }



                        "brightness" -> brightness = value.toFloatOrNull() ?: 0f
                        "dehaze" -> dehaze = value.toFloatOrNull() ?: 0f
                        "hue" -> hue = value.toFloatOrNull() ?: 0f
                        "color_boost" -> colorBoost = value.toFloatOrNull() ?: 0f
                        "lch" -> parseFloatList(value).takeIf { it.size == 3 }?.let { lch = it }
                        "skin_softness" -> skinSoftness = value.toFloatOrNull() ?: 0f
                        "skin_tone" -> skinTone = value.toFloatOrNull() ?: 0f
                        "raw_denoise" -> rawDenoise = value.toIntOrNull() ?: 0
                        "ai_denoise" -> aiDenoise = value.toIntOrNull() ?: 0
                        "ai_model" -> aiModel = value.toIntOrNull() ?: 0
                        "ai_detail" -> aiDetail = value.toIntOrNull() ?: 0
                        "ai_last_amount" -> aiLastAmount = value.toIntOrNull() ?: 0
                        "denoise" -> denoise = value.toFloatOrNull() ?: 0f
                        "sharpness" -> sharpness = value.toFloatOrNull() ?: 0f
                        "quick_sharp" -> quickSharp = value.toFloatOrNull() ?: 0f
                        "mid_sharp" -> midSharp = value.toFloatOrNull() ?: 0f
                        "clarity" -> clarity = value.toFloatOrNull() ?: 0f
                        "dynamic_tone" -> dynamicTone = value.toFloatOrNull() ?: 0f
                        "dynamic_tone_explicit" -> dynamicToneExplicit = value == "true"
                        "monochrome" -> monochrome = value == "true"
                        "bw_mix" -> parseFloatList(value).takeIf{it.size==8}?.let{bwMix=it}
                        "grain" -> grain = value.toFloatOrNull() ?: 0f
                        "grain_seed" -> grainSeed = value.toLongOrNull() ?: 0L
                        "negative" -> negative = value == "true"
                        "turns" -> turns = value.toIntOrNull() ?: 0
                        "straighten" -> straighten = value.toFloatOrNull() ?: 0f
                        "perspective" -> parseFloatList(value).takeIf { it.size == 2 }?.let { perspective = it }
                        "distortion" -> distortion = value.toFloatOrNull() ?: 0f
                        "vignette" -> vignette = value.toFloatOrNull() ?: 0f
                        "levels" -> parseFloatList(value).takeIf { it.size == 2 }?.let { levels = it }
                        "tone_ends" -> parseFloatList(value).takeIf { it.size == 2 }?.let { toneEnds = it }
                        "curves" -> parseNestedFloatLists(value).takeIf { it.size == 4 && it.all { r -> r.size == 3 } }?.let { curves = it }
                        "smooth_curves" -> smoothCurves = value == "true"
                        "crop" -> parseFloatList(value).takeIf { it.size == 4 }?.let { crop = it }
                    }
                    "[[edits.local]]" -> when (key) {
                        "active" -> curLocal = curLocal.copy(active = value == "true")
                        "position" -> parseFloatList(value).takeIf { it.size == 2 }?.let {
                            curLocal = curLocal.copy(x = it[0], y = it[1])
                        }
                        "radius" -> curLocal = curLocal.copy(radius = value.toFloatOrNull() ?: 0f)
                        "ev" -> curLocal = curLocal.copy(ev = value.toFloatOrNull() ?: 0f)
                        "saturation" -> curLocal = curLocal.copy(saturation = value.toFloatOrNull() ?: 0f)
                    }
                    "[[edits.patches]]" -> when (key) {
                        "active" -> curPatch = curPatch.copy(active = value == "true")
                        "source" -> parseFloatList(value).takeIf { it.size == 2 }?.let {
                            curPatch = curPatch.copy(sourceX = it[0], sourceY = it[1])
                        }
                        "target" -> parseFloatList(value).takeIf { it.size == 2 }?.let {
                            curPatch = curPatch.copy(targetX = it[0], targetY = it[1])
                        }
                        "radius" -> curPatch = curPatch.copy(radius = value.toFloatOrNull() ?: 0f)
                    }
                    "[[edits.free_curves]]" -> when (key) {
                        "active" -> curFreeActive = value == "true"
                        "count" -> curFreeCount = value.toIntOrNull() ?: 0
                        "nodes" -> curFreeNodes = parseNestedFloatLists(value)
                            .filter { it.size == 2 }
                            .map { it[0] to it[1] }
                    }
                }
            }
            flushArrayItem()

            val cameraFit = fitLines.joinToString("\n").trim().takeIf { it.isNotEmpty() }?.let {
                CameraFitState(
                    tomlSection = it,
                    tone = fitTone,
                    geometry = fitGeom,
                    cornerEv = fitCorner,
                    hasRadial = fitRadial,
                    colorRefinement = fitColorRef,
                    vividFromPortrait = fitVivid,
                    chroma = fitChroma, radial = fitRadialCoeffs, horizontal = fitHorizontal
                )
            }
            val recipe = Recipe(
                ev = ev, warmth = warmth, wbPreset = wbPreset, wbKelvin = wbKelvin, tint = tint,
                mid = mid, shadows = shadows, highlights = highlights, contrast = contrast, saturation = saturation,
                bypass = bypass, disabledGroups = disabledGroups, style = style,
                nativeWb = nativeWb, nativeKelvin = nativeKelvin, nativePicture = nativePicture, nativeAdl = nativeAdl, nativeProcess = nativeProcess,
                nativeTint = nativeTint,
                nativePcContrast = nativePcContrast,
                nativePcSaturation = nativePcSaturation,
                nativePcBrightness = nativePcBrightness,
                nativePcHue = nativePcHue,
                nativePcSharpness = nativePcSharpness,
                nativePcClarity = nativePcClarity,
                nativePcMidSharp = nativePcMidSharp,
                nativeFlexTone = nativeFlexTone,
                nativeFlexMixer = nativeFlexMixer,
                nativeFlexGrading = nativeFlexGrading,
                nativeFlexShared = nativeFlexShared,
                nativeNr = nativeNr,
                nativeDehaze = nativeDehaze,
                nativePortrait = nativePortrait,
                nativeGrain = nativeGrain,


                brightness = brightness, dehaze = dehaze, hue = hue, colorBoost = colorBoost,
                lch = lch, skinSoftness = skinSoftness, skinTone = skinTone,
                rawDenoise = rawDenoise, aiDenoise = aiDenoise, aiModel = aiModel,
                aiDetail = aiDetail, aiLastAmount = aiLastAmount,
                denoise = denoise, sharpness = sharpness, quickSharp = quickSharp,
                midSharp = midSharp, clarity = clarity, dynamicTone = dynamicTone,
                dynamicToneExplicit=dynamicToneExplicit,monochrome=monochrome,bwMix=bwMix,
                grain = grain, grainSeed = grainSeed, negative = negative,
                turns = turns, straighten = straighten, perspective = perspective,
                cameraFit = cameraFit, distortion = distortion, vignette = vignette,
                levels = levels, toneEnds = toneEnds, curves = curves,
                freeCurves = List(4) { freeList.getOrElse(it) { FreeCurveState() } },
                smoothCurves = smoothCurves, crop = crop,
                local = List(8) { localList.getOrElse(it) { LocalPointState() } },
                patches = List(8) { patchList.getOrElse(it) { ClonePatchState() } },
                maskStack = DesktopMaskStack.parse(maskLines)
            ).sanitized()
            return ParsedRecipeDoc(
                rating = rating.coerceIn(-1, 5),
                label = label.coerceIn(0, 9),
                protected = protected,
                recipe = recipe
            )
        }

        private fun stripTomlComment(line: String): String {
            var inQuote = false
            var escaped = false
            for (i in line.indices) {
                val c = line[i]
                if (escaped) { escaped = false; continue }
                if (c == '\\' && inQuote) { escaped = true; continue }
                if (c == '"') { inQuote = !inQuote; continue }
                if (c == '#' && !inQuote) return line.substring(0, i)
            }
            return line
        }

        private fun parseFloatList(raw: String): List<Float> {
            val inner = raw.trim().removePrefix("[").removeSuffix("]").trim()
            if (inner.isEmpty()) return emptyList()
            return inner.split(",").mapNotNull { it.trim().toFloatOrNull() }
        }

        private fun parseNestedFloatLists(raw: String): List<List<Float>> {
            val trimmed = raw.trim()
            if (!trimmed.startsWith("[") || !trimmed.endsWith("]")) return emptyList()
            val inner = trimmed.substring(1, trimmed.length - 1)
            val result = mutableListOf<List<Float>>()
            var start = -1
            for (i in inner.indices) {
                if (inner[i] == '[') start = i
                else if (inner[i] == ']' && start >= 0) {
                    result += parseFloatList(inner.substring(start, i + 1))
                    start = -1
                }
            }
            return result
        }
    }
}

// Helper for crisp display of float parameters matching Windows formatting.
fun formatDecimal(v: Float, decimals: Int = 2): String {
    val clean = if (abs(v) < 1e-6f) 0f else v
    return String.format(Locale.US, "%.${decimals}f", clean)
}

fun formatSignedDecimal(v: Float, decimals: Int = 2): String {
    val clean = if (abs(v) < 1e-6f) 0f else v
    return String.format(Locale.US, "%+.${decimals}f", clean)
}

fun roundStep(v: Float, step: Float): Float = (v / step).roundToInt() * step
