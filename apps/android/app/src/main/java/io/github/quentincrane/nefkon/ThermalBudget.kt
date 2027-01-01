package io.github.quentincrane.nefkon

import android.app.ActivityManager
import android.content.Context
import android.os.Build
import android.os.PowerManager
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** Hardware performance tier derived from RAM & memory class. */
enum class DeviceTier(val title: String, val maxPreviewEdge: Int, val nativeLruSlots: Int, val stageBytesLimit: Long) {
    Low("轻量档（低内存适配）", 1024, 1, 128L * 1024 * 1024),
    Balanced("标准档", 1280, 2, 192L * 1024 * 1024),
    High("高性能档", 1280, 2, 320L * 1024 * 1024);

    companion object {
        fun classify(totalRamBytes: Long, isLowRam: Boolean): DeviceTier {
            val gib = totalRamBytes / (1024L * 1024L * 1024L)
            return when {
                isLowRam || (totalRamBytes > 0L && gib <= 4L) -> Low
                gib >= 10L -> High
                else -> Balanced
            }
        }

        fun detect(context: Context): DeviceTier {
            val am = context.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager
                ?: return Low
            val info = ActivityManager.MemoryInfo()
            am.getMemoryInfo(info)
            return classify(info.totalMem, am.isLowRamDevice)
        }
    }
}

/** Normalized thermal pressure level mapped from PowerManager.THERMAL_STATUS_*. */
enum class ThermalTier(val title: String, val severity: Int) {
    Normal("正常", 0),
    Warm("偏热 · 降频保护", 1),
    Hot("过热 · 降级预览", 2),
    Critical("高温 · 暂停后台队列", 3);

    companion object {
        fun fromPlatformStatus(status: Int): ThermalTier = when {
            status >= PowerManager.THERMAL_STATUS_CRITICAL -> Critical
            status >= PowerManager.THERMAL_STATUS_SEVERE -> Hot
            status >= PowerManager.THERMAL_STATUS_MODERATE -> Warm
            else -> Normal
        }
    }
}

/**
 * Runtime budget for interactive previews, neighbor prefetching, and batch pacing.
 * Export resolution and output quality are NEVER downgraded by thermal throttling.
 */
data class RenderBudget(
    val deviceTier: DeviceTier,
    val thermalTier: ThermalTier,
    val previewEdge: Int,
    val detailZoomLimit: Int,
    val nativeLruSlots: Int,
    val prefetchNeighbors: Int,
    val debounceMs: Long,
    val pauseBatchForCooling: Boolean
) {
    val summary: String
        get() = "${deviceTier.title} · 温度${thermalTier.title} · 预览 ${previewEdge}px"

    companion object {
        fun compute(
            device: DeviceTier,
            thermal: ThermalTier,
            thermalGuardEnabled: Boolean = true
        ): RenderBudget {
            if (!thermalGuardEnabled) {
                return RenderBudget(
                    deviceTier = device,
                    thermalTier = thermal,
                    previewEdge = device.maxPreviewEdge,
                    detailZoomLimit = if (device == DeviceTier.Low) 2048 else 3072,
                    nativeLruSlots = device.nativeLruSlots,
                    prefetchNeighbors = if (device == DeviceTier.Low) 1 else 2,
                    debounceMs = if (device == DeviceTier.Low) 80L else 60L,
                    pauseBatchForCooling = false
                )
            }
            return when (thermal) {
                ThermalTier.Normal -> RenderBudget(
                    deviceTier = device,
                    thermalTier = thermal,
                    previewEdge = device.maxPreviewEdge,
                    detailZoomLimit = if (device == DeviceTier.Low) 2048 else 3072,
                    nativeLruSlots = device.nativeLruSlots,
                    prefetchNeighbors = if (device == DeviceTier.Low) 1 else 2,
                    debounceMs = if (device == DeviceTier.Low) 80L else 60L,
                    pauseBatchForCooling = false
                )
                ThermalTier.Warm -> RenderBudget(
                    deviceTier = device,
                    thermalTier = thermal,
                    previewEdge = minOf(device.maxPreviewEdge, 1024),
                    detailZoomLimit = 2048,
                    nativeLruSlots = 1,
                    prefetchNeighbors = 0,
                    debounceMs = 80L,
                    pauseBatchForCooling = false
                )
                ThermalTier.Hot -> RenderBudget(
                    deviceTier = device,
                    thermalTier = thermal,
                    previewEdge = 768,
                    detailZoomLimit = 1620,
                    nativeLruSlots = 1,
                    prefetchNeighbors = 0,
                    debounceMs = 100L,
                    pauseBatchForCooling = false
                )
                ThermalTier.Critical -> RenderBudget(
                    deviceTier = device,
                    thermalTier = thermal,
                    previewEdge = 640,
                    detailZoomLimit = 1620,
                    nativeLruSlots = 1,
                    prefetchNeighbors = 0,
                    debounceMs = 120L,
                    pauseBatchForCooling = true
                )
            }
        }
    }
}

internal class ThermalMonitor(context: Context) {
    private val power = context.getSystemService(Context.POWER_SERVICE) as? PowerManager
    private val _tier = MutableStateFlow(
        power?.let { pm ->
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                runCatching { ThermalTier.fromPlatformStatus(pm.currentThermalStatus) }
                    .getOrDefault(ThermalTier.Normal)
            } else ThermalTier.Normal
        } ?: ThermalTier.Normal
    )
    val tier: StateFlow<ThermalTier> = _tier.asStateFlow()

    private val listener = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
        PowerManager.OnThermalStatusChangedListener { status ->
            _tier.value = ThermalTier.fromPlatformStatus(status)
        }
    } else null

    init {
        val pm = power
        val l = listener
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && pm != null && l != null) {
            runCatching { pm.addThermalStatusListener(l) }
        }
    }

    fun close() {
        val pm = power
        val l = listener
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && pm != null && l != null) {
            runCatching { pm.removeThermalStatusListener(l) }
        }
    }
}
