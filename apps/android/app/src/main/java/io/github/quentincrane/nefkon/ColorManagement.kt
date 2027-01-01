package io.github.quentincrane.nefkon

import android.content.Context
import android.graphics.ColorSpace
import android.os.Build
import org.json.JSONObject

/**
 * Color space options shared by Android export queue, settings, and JNI bridge.
 * Matches crates/core/src/color.rs::BuiltinRgb and desktop utility/color.rs.
 */
enum class OutputColorSpace(
    val wire: Int,
    val title: String,
    val shortTitle: String,
    val summary: String
) {
    Srgb(0, "sRGB（默认）", "sRGB", "网页与通用设备标准，嵌入确定性 sRGB ICC"),
    DisplayP3(1, "Display P3（广色域）", "Display P3", "现代手机/平板广色域屏，16 位转换并嵌入标准 P3 ICC"),
    AdobeRgb(2, "Adobe RGB (1998)", "Adobe RGB", "专业桌面与印刷工作流，16 位转换并嵌入 Adobe RGB ICC"),
    CustomIcc(3, "自选 RGB ICC 文件…", "自选 ICC", "从本机选择矩阵/曲线型 RGB ICC (≤ 4 MiB) 转换并嵌入");

    companion object {
        fun fromWire(wire: Int?): OutputColorSpace =
            entries.firstOrNull { it.wire == wire } ?: Srgb
    }
}

data class DisplayColorInfo(
    val wideGamutHardware: Boolean,
    val wideGamutPreviewEnabled: Boolean,
    val displaySpaceName: String
) {
    val activePreviewColorSpaceWire: Int
        get() = if (wideGamutHardware && wideGamutPreviewEnabled) 1 else 0

    val previewBitmapColorSpace: ColorSpace
        get() = if (activePreviewColorSpaceWire == 1) {
            ColorSpace.get(ColorSpace.Named.DISPLAY_P3)
        } else {
            ColorSpace.get(ColorSpace.Named.SRGB)
        }

    val statusLabel: String
        get() = when {
            activePreviewColorSpaceWire == 1 -> "广色域预览 · Display P3"
            wideGamutHardware -> "标准预览 · sRGB（屏幕支持 P3）"
            else -> "标准色域 · sRGB"
        }

    companion object {
        fun detect(context: Context, wideGamutEnabled: Boolean): DisplayColorInfo {
            val wide = runCatching {
                val cfgWide = context.resources.configuration.isScreenWideColorGamut
                val dispWide = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    context.display.isWideColorGamut
                } else {
                    cfgWide
                }
                cfgWide || dispWide
            }.getOrDefault(false)
            val name = if (wide) "Display P3 广色域屏" else "sRGB 标准屏"
            return DisplayColorInfo(wide, wideGamutEnabled, name)
        }
    }
}

data class IccValidation(
    val ok: Boolean,
    val sha256: String = "",
    val bytes: Int = 0,
    val error: String = ""
) {
    companion object {
        fun parseJson(raw: String?): IccValidation {
            if (raw.isNullOrBlank()) return IccValidation(false, error = "无法校验 ICC 配置文件")
            val obj = runCatching { JSONObject(raw) }.getOrNull()
                ?: return IccValidation(false, error = "ICC 校验结果格式异常")
            return IccValidation(
                ok = obj.optBoolean("ok", false),
                sha256 = obj.optString("sha256", ""),
                bytes = obj.optInt("bytes", 0),
                error = obj.optString("error", "")
            )
        }
    }
}

data class ToneAnalysisResult(
    val highlightClipPct: Float,
    val shadowClipPct: Float,
    val p02: Float,
    val p50: Float,
    val p98: Float,
    val suggestedEv: Float,
    val suggestedHighlights: Float,
    val suggestedShadows: Float
) {
    companion object {
        fun parseJson(raw: String?): ToneAnalysisResult? {
            if (raw.isNullOrBlank()) return null
            val obj = runCatching { JSONObject(raw) }.getOrNull() ?: return null
            if (!obj.optBoolean("ok", false)) return null
            return ToneAnalysisResult(
                highlightClipPct = obj.optDouble("highlight_clip_pct", 0.0).toFloat(),
                shadowClipPct = obj.optDouble("shadow_clip_pct", 0.0).toFloat(),
                p02 = obj.optDouble("p02", 0.0).toFloat(),
                p50 = obj.optDouble("p50", 0.5).toFloat(),
                p98 = obj.optDouble("p98", 1.0).toFloat(),
                suggestedEv = obj.optDouble("suggested_ev", 0.0).toFloat(),
                suggestedHighlights = obj.optDouble("suggested_highlights", 0.0).toFloat(),
                suggestedShadows = obj.optDouble("suggested_shadows", 0.0).toFloat()
            )
        }
    }
}
