package io.github.quentincrane.nefkon

/**
 * Denoise tiering, ISO-aware auto-recommendation, and cancel-safe rollback.
 * Clearly separates on-device pure-Rust RAW/bilateral denoise (runs immediately
 * on Android) from desktop ONNX AI denoise metadata (RawNIND / Greycard / Nonlocal),
 * which is preserved losslessly across platforms and never falsely claimed executed.
 */
enum class AiDenoiseModel(
    val wire: Int,
    val title: String,
    val subtitle: String,
    val idealIso: String
) {
    RawNind(0, "RawNIND", "均衡保留纹理与细节", "ISO 800–6400"),
    Greycard(1, "Greycard v20", "高 ISO 夜景与暗部彩噪", "ISO 3200–12800"),
    Nonlocal(2, "Nonlocal", "极高感光度传感器域去噪", "ISO 6400+");

    companion object {
        fun fromWire(wire: Int): AiDenoiseModel =
            entries.firstOrNull { it.wire == wire } ?: RawNind
    }
}

data class DenoiseRecommendation(
    val rawDenoise: Int,
    val chromaDenoise: Float,
    val desktopModel: AiDenoiseModel,
    val desktopAmount: Int,
    val desktopDetail: Int,
    val headline: String,
    val memoryNote: String
)

internal object DenoiseAdvisor {
    fun recommend(
        iso: Int?,
        isRaw: Boolean,
        deviceTier: DeviceTier,
        thermalTier: ThermalTier = ThermalTier.Normal
    ): DenoiseRecommendation {
        val effectiveIso = iso ?: 800
        val memoryNote = when {
            thermalTier.severity >= ThermalTier.Hot.severity ->
                "设备温度偏高，已自动降低预览分辨率；导出仍为原尺寸全精度。"
            deviceTier == DeviceTier.Low ->
                "低内存设备：开启 RAW 降噪时自动串行释放缓存，保障稳定输出。"
            deviceTier == DeviceTier.High ->
                "高性能设备：支持全速双槽预览缓存与即时参数回放。"
            else ->
                "标准内存档：传感器降噪后自动缓存预览，微调滑杆无需重复解马赛克。"
        }
        if (!isRaw) {
            val chroma = when {
                effectiveIso >= 6400 -> 0.45f
                effectiveIso >= 1600 -> 0.25f
                effectiveIso >= 800 -> 0.12f
                else -> 0f
            }
            return DenoiseRecommendation(
                rawDenoise = 0,
                chromaDenoise = chroma,
                desktopModel = AiDenoiseModel.RawNind,
                desktopAmount = 0,
                desktopDetail = 0,
                headline = "普通图像（ISO $effectiveIso）：建议独立双边降噪 ${(chroma * 100).toInt()}%",
                memoryNote = memoryNote
            )
        }
        return when {
            effectiveIso <= 400 -> DenoiseRecommendation(
                rawDenoise = 0,
                chromaDenoise = 0f,
                desktopModel = AiDenoiseModel.RawNind,
                desktopAmount = 0,
                desktopDetail = 20,
                headline = "低感光度（ISO $effectiveIso）：建议保持 0 降噪以保留最大纹理",
                memoryNote = memoryNote
            )
            effectiveIso <= 1600 -> DenoiseRecommendation(
                rawDenoise = 28,
                chromaDenoise = 0.15f,
                desktopModel = AiDenoiseModel.RawNind,
                desktopAmount = 35,
                desktopDetail = 30,
                headline = "中感光度（ISO $effectiveIso）：推荐本机 RAW 降噪 28 + 彩噪 15%（桌面 RawNIND 35）",
                memoryNote = memoryNote
            )
            effectiveIso <= 6400 -> DenoiseRecommendation(
                rawDenoise = 52,
                chromaDenoise = 0.30f,
                desktopModel = AiDenoiseModel.Greycard,
                desktopAmount = 55,
                desktopDetail = 25,
                headline = "高感光度（ISO $effectiveIso）：推荐本机 RAW 降噪 52 + 彩噪 30%（桌面 Greycard 55）",
                memoryNote = memoryNote
            )
            else -> DenoiseRecommendation(
                rawDenoise = 72,
                chromaDenoise = 0.45f,
                desktopModel = AiDenoiseModel.Nonlocal,
                desktopAmount = 70,
                desktopDetail = 20,
                headline = "极高感夜景（ISO $effectiveIso）：推荐本机 RAW 降噪 72 + 彩噪 45%（桌面 Nonlocal 70）",
                memoryNote = memoryNote
            )
        }
    }
}

/**
 * Atomic denoise transaction: ensures cancelling or failing a heavy denoise
 * render rolls back cleanly to the exact pre-change recipe with zero residue.
 */
internal class DenoiseTransaction {
    private var snapshot: Recipe? = null
    private var activeId: Long = 0L

    val inProgress: Boolean get() = snapshot != null

    fun begin(id: Long, before: Recipe) {
        snapshot = before
        activeId = id
    }

    fun commit(id: Long): Boolean {
        if (snapshot == null || activeId != id) return false
        snapshot = null
        activeId = 0L
        return true
    }

    fun cancel(id: Long = activeId): Recipe? {
        val prev = snapshot ?: return null
        if (id != 0L && activeId != id) return null
        snapshot = null
        activeId = 0L
        return prev
    }
}
