package io.github.quentincrane.nefkon

import org.json.JSONObject
import java.util.Locale
import kotlin.math.abs
import kotlin.math.roundToLong

// Exact 17 XMP/IPTC fields matching crates/core/src/xmp.rs::FIELDS.
val xmpFieldLabels = listOf(
    "标题",
    "说明",
    "作者（每行一个）",
    "关键词（每行一个）",
    "版权",
    "新闻标题",
    "提供者",
    "来源",
    "城市",
    "省/州",
    "国家",
    "具体地点",
    "国家代码",
    "工作编号",
    "指示",
    "创建日期",
    "知识类别"
)

// Exact 10 color label names and RGB palette matching apps/desktop/src/review.rs.
val labelNames = listOf(
    "无标签", "红色", "橙色", "黄色", "绿色", "青色", "蓝色", "紫色", "品红色", "粉红色"
)

data class ShootingInfo(
    val make: String = "",
    val model: String = "",
    val lens: String = "",
    val time: String = "",
    val subsecond: String = "",
    val orientation: Int = 1,
    val width: Int? = null,
    val height: Int? = null,
    val iso: Int? = null,
    val shutter: Double? = null,
    val aperture: Double? = null,
    val focal: Double? = null,
    val exposureBias: Double? = null,
    val autoWb: Boolean? = null,
    val rawSize: Int? = null,
    val imageArea: Int? = null,
    val shutterMode: Int? = null,
    val wb: String = "",
    val wbFineA: Double? = null,
    val wbFineB: Double? = null,
    val autoKelvin: Int? = null,
    val pcName: String = "",
    val pcContrast: Double? = null,
    val pcBrightness: Double? = null,
    val pcSaturation: Double? = null,
    val pcHue: Double? = null,
    val focusBounds: List<Float>? = null,
    val focusPoint: Pair<Float, Float>? = null
) {
    private fun num(v: Double): String =
        String.format(Locale.US, "%.2f", v).trimEnd('0').trimEnd('.')

    fun timestamp(): String {
        if (time.isEmpty()) return ""
        var out = time
        repeat(2) {
            val idx = out.indexOf(':')
            if (idx >= 0) out = out.replaceRange(idx, idx + 1, "/")
        }
        if (subsecond.isNotEmpty()) out += ".$subsecond"
        return out
    }

    fun imageSize(): String {
        val dims = if (width != null && height != null) {
            when (rawSize) {
                1 -> "L(${width}x${height})"
                2 -> "M(${width}x${height})"
                3 -> "S(${width}x${height})"
                else -> "${width}x${height}"
            }
        } else ""
        val area = when (imageArea) {
            2, 12 -> "DX"
            6 -> "16:9"
            9 -> "DX 16:9"
            11 -> "FX"
            17 -> "FX 1:1"
            18 -> "DX 1:1"
            else -> ""
        }
        return listOf(dims, area).filter { it.isNotEmpty() }.joinToString(", ")
    }

    fun whiteBalance(): String {
        var value = when (wb) {
            "" -> when (autoWb) {
                true -> "自动"
                false -> "手动"
                null -> return ""
            }
            "AUTO" -> "Auto"
            "AUTO0", "AUTO1", "AUTO2" -> wb.replaceFirst("AUTO", "Auto")
            else -> wb
        }
        if (wbFineA != null && wbFineB != null) {
            value += ", ${num(wbFineA)}, ${num(wbFineB)}"
        }
        if (autoKelvin != null && (wb.startsWith("AUTO") || (wb.isEmpty() && autoWb == true))) {
            value += " (${autoKelvin}K)"
        }
        return value
    }

    fun pictureControl(): String {
        if (pcName.isEmpty()) return ""
        val label = when (pcName) {
            "AUTO" -> "[A] 自动"
            "FLAT" -> "[FL] 平面"
            "PORTRAIT" -> "[PT] 人像"
            "VIVID" -> "[VI] 鲜艳"
            "STANDARD" -> "[SD] 标准"
            "NEUTRAL" -> "[NL] 自然"
            else -> pcName
        }
        val lines = mutableListOf(label)
        listOf("对比度" to pcContrast, "亮度" to pcBrightness, "饱和度" to pcSaturation, "色相" to pcHue)
            .forEach { (name, v) -> if (v != null) lines += "$name ${num(v)}" }
        return lines.joinToString("\n")
    }

    fun bias(): String = exposureBias?.let {
        "${if (it > 0) "+" else ""}${num(it)}EV"
    } ?: ""

    fun shutterText(): String {
        val t = shutter?.takeIf { it > 0.0 } ?: return ""
        val speed = if (t <= 0.5) "1/${(1.0 / t).roundToLong()}" else num(t)
        val mode = when (shutterMode) {
            80, 81 -> "(自动)"
            0 -> "(机械快门)"
            16 -> "(电子快门)"
            48 -> "(电子前帘快门)"
            else -> ""
        }
        return "${speed}秒$mode"
    }

    // Exact 6-line source shooting card matching apps/desktop/src/shooting.rs::lines.
    fun cardLines(fileBytes: Long): List<String> {
        val mb = if (fileBytes > 0) String.format(Locale.US, "%.1f MB", fileBytes / 1_048_576.0) else ""
        val focalText = focal?.takeIf { it > 0.0 }?.let { "${num(it)}mm" } ?: ""
        val isoText = iso?.takeIf { it > 0 }?.let { "ISO $it" } ?: ""
        val apertureText = aperture?.let { "f/${num(it)}" } ?: ""
        fun join(parts: List<String>, sep: String) = parts.filter { it.isNotEmpty() }.joinToString(sep)
        return listOf(
            timestamp(),
            model.replaceFirst("NIKON ", "Nikon "),
            lens,
            join(listOf(imageSize(), mb), " - "),
            join(listOf(focalText, isoText), " - "),
            join(listOf(shutterText(), apertureText), "  - "),
            join(listOf(bias(), whiteBalance()), " - ")
        ).filter { it.isNotEmpty() }
    }

    // Exact port of apps/desktop/src/cull.rs::timestamp for burst time grouping.
    fun captureTicksMs(): Long? {
        val parts = time.split(Regex("[^0-9]+")).filter { it.isNotEmpty() }.mapNotNull { it.toLongOrNull() }
        if (parts.size != 6) return null
        val y = parts[0]; val m = parts[1]; val d = parts[2]
        val h = parts[3]; val min = parts[4]; val s = parts[5]
        if (y !in 1900..2200 || m !in 1..12 || d !in 1..31 || h !in 0..23 || min !in 0..59 || s !in 0..59) return null
        fun leap(yr: Long) = yr % 4L == 0L && (yr % 100L != 0L || yr % 400L == 0L)
        val months = longArrayOf(31, if (leap(y)) 29 else 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31)
        if (d > months[m.toInt() - 1]) return null
        var days = 0L
        for (yr in 1900 until y) days += if (leap(yr)) 366L else 365L
        for (mi in 0 until m.toInt() - 1) days += months[mi]
        days += d - 1
        val sub = (subsecond.filter { it.isDigit() } + "000").take(3).toLongOrNull() ?: 0L
        return (((days * 24 + h) * 60 + min) * 60 + s) * 1000 + sub
    }

    companion object {
        fun parseJson(raw: String): ShootingInfo? {
            val obj = runCatching { JSONObject(raw) }.getOrNull() ?: return null
            if (!obj.optBoolean("ok", false)) return null
            fun optInt(k: String) = if (obj.has(k) && !obj.isNull(k)) obj.optInt(k) else null
            fun optDouble(k: String) = if (obj.has(k) && !obj.isNull(k)) obj.optDouble(k).takeIf { it.isFinite() } else null
            fun optBool(k: String) = if (obj.has(k) && !obj.isNull(k)) obj.optBoolean(k) else null
            val bounds = obj.optJSONArray("focus_bounds")?.takeIf { it.length() == 4 }?.let { a ->
                List(4) { a.optDouble(it).toFloat() }
            }
            val point = obj.optJSONArray("focus_point")?.takeIf { it.length() == 2 }?.let { a ->
                a.optDouble(0).toFloat() to a.optDouble(1).toFloat()
            }
            return ShootingInfo(
                make = obj.optString("make", ""),
                model = obj.optString("model", ""),
                lens = obj.optString("lens", ""),
                time = obj.optString("time", ""),
                subsecond = obj.optString("subsecond", ""),
                orientation = obj.optInt("orientation", 1),
                width = optInt("width"),
                height = optInt("height"),
                iso = optInt("iso"),
                shutter = optDouble("shutter"),
                aperture = optDouble("aperture"),
                focal = optDouble("focal"),
                exposureBias = optDouble("exposure_bias"),
                autoWb = optBool("auto_wb"),
                rawSize = optInt("raw_size"),
                imageArea = optInt("image_area"),
                shutterMode = optInt("shutter_mode"),
                wb = obj.optString("wb", ""),
                wbFineA = optDouble("wb_fine_a"),
                wbFineB = optDouble("wb_fine_b"),
                autoKelvin = optInt("auto_kelvin"),
                pcName = obj.optString("pc_name", ""),
                pcContrast = optDouble("pc_contrast"),
                pcBrightness = optDouble("pc_brightness"),
                pcSaturation = optDouble("pc_saturation"),
                pcHue = optDouble("pc_hue"),
                focusBounds = bounds,
                focusPoint = point
            )
        }
    }
}

// Mirror of apps/desktop/src/catalog.rs::visible RAW+JPEG unambiguous pairing.
data class GalleryItem(val photo: Photo, val pairedJpeg: Photo? = null)

fun pairPhotos(photos: List<Photo>, mergePairs: Boolean): List<GalleryItem> {
    if (!mergePairs) return photos.map { GalleryItem(it) }
    val buckets = HashMap<Pair<String, String>, Pair<MutableList<Photo>, MutableList<Photo>>>()
    for (p in photos) {
        val stem = p.name.substringBeforeLast('.').lowercase(Locale.ROOT)
        val bucket = buckets.getOrPut(p.folder to stem) { mutableListOf<Photo>() to mutableListOf() }
        if (p.raw) bucket.first += p
        else if (p.jpeg) bucket.second += p
    }
    val paired = HashMap<String, Photo>()
    val hidden = HashSet<String>()
    for ((raws, jpgs) in buckets.values) {
        if (raws.size == 1 && jpgs.size == 1) {
            paired[raws[0].key] = jpgs[0]
            hidden += jpgs[0].key
        }
    }
    return photos.filter { it.key !in hidden }.map { GalleryItem(it, paired[it.key]) }
}

// Mirror of apps/desktop/src/cull.rs burst grouping and relative/absolute group tweak.
data class BurstShot(val photo: Photo, val camera: String, val ticksMs: Long?)

object BurstLogic {
    fun groupByTime(shots: List<BurstShot>, gapSeconds: Int): List<List<Photo>> {
        val sorted = shots.sortedWith(
            compareBy<BurstShot>({ it.photo.folder }, { it.camera }, { it.ticksMs ?: Long.MAX_VALUE }, { it.photo.name.lowercase(Locale.ROOT) })
        )
        val out = mutableListOf<MutableList<Photo>>()
        var prev: BurstShot? = null
        val limit = gapSeconds.toLong() * 1000L
        for (s in sorted) {
            val adjacent = prev != null &&
                prev.photo.folder == s.photo.folder &&
                prev.camera == s.camera &&
                s.camera.isNotEmpty() &&
                prev.ticksMs != null && s.ticksMs != null &&
                (s.ticksMs - prev.ticksMs) in 0..limit
            if (!adjacent) out += mutableListOf<Photo>()
            out.last() += s.photo
            prev = s
        }
        return out
    }

    fun applyGroupTweak(
        recipe: Recipe,
        fields: List<Boolean>, // [ev, shadows, highlights, contrast, warmth, tint]
        values: List<Float>,   // ev in -2..2, others in -100..100
        relative: Boolean
    ): Recipe {
        fun next(i: Int, cur: Float, limit: Float, scale: Float): Float {
            if (!fields.getOrElse(i) { false }) return cur
            val n = values.getOrElse(i) { 0f } / scale
            return (if (relative) cur + n else n).coerceIn(-limit, limit)
        }
        return recipe.copy(
            ev = next(0, recipe.ev, 5f, 1f),
            shadows = next(1, recipe.shadows, 1f, 100f),
            highlights = next(2, recipe.highlights, 1f, 100f),
            contrast = next(3, recipe.contrast, 1f, 100f),
            warmth = next(4, recipe.warmth, 1f, 100f),
            tint = next(5, recipe.tint, 1f, 100f)
        )
    }

    fun reverseGroupTweak(
        fields: List<Boolean>,
        applied: Recipe,
        original: Recipe,
        now: Recipe
    ): Recipe? {
        fun same(a: Float, b: Float) = abs(a - b) < 1e-4f
        if (fields[0] && !same(now.ev, applied.ev)) return null
        if (fields[1] && !same(now.shadows, applied.shadows)) return null
        if (fields[2] && !same(now.highlights, applied.highlights)) return null
        if (fields[3] && !same(now.contrast, applied.contrast)) return null
        if (fields[4] && !same(now.warmth, applied.warmth)) return null
        if (fields[5] && !same(now.tint, applied.tint)) return null
        return now.copy(
            ev = if (fields[0]) original.ev else now.ev,
            shadows = if (fields[1]) original.shadows else now.shadows,
            highlights = if (fields[2]) original.highlights else now.highlights,
            contrast = if (fields[3]) original.contrast else now.contrast,
            warmth = if (fields[4]) original.warmth else now.warmth,
            tint = if (fields[5]) original.tint else now.tint
        )
    }
}
