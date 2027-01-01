package io.github.quentincrane.nefkon

import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * Exact Kotlin port of `crates/core/src/render.rs::local_position`,
 * `crates/core/src/photo.rs::manual_geometry`, and `crates/core/src/calibration.rs::CameraFit::map`,
 * plus interactive handle hit-testing and drag state mirroring `apps/desktop/src/local_tools.rs`.
 *
 * Persisted local control point and clone patch coordinates live in pre-manual-geometry,
 * EXIF-oriented source space [0..1]x[0..1], so editing on rotated, straightened,
 * perspective-warped, or cropped photos round-trips accurately to desktop and export.
 */
internal sealed class LocalHandle(val index: Int) {
    class Control(index: Int) : LocalHandle(index)
    class CloneSource(index: Int) : LocalHandle(index)
    class CloneTarget(index: Int) : LocalHandle(index)

    fun position(recipe: Recipe): Pair<Float, Float>? = when (this) {
        is Control -> recipe.local.getOrNull(index)?.takeIf { it.active }?.let { it.x to it.y }
        is CloneSource -> recipe.patches.getOrNull(index)?.takeIf { it.active }?.let { it.sourceX to it.sourceY }
        is CloneTarget -> recipe.patches.getOrNull(index)?.takeIf { it.active }?.let { it.targetX to it.targetY }
    }

    fun move(recipe: Recipe, x: Float, y: Float): Recipe {
        val cx = x.coerceIn(0f, 1f)
        val cy = y.coerceIn(0f, 1f)
        return when (this) {
            is Control -> recipe.local.getOrNull(index)?.takeIf { it.active }?.let {
                recipe.setLocalPoint(index, it.copy(x = cx, y = cy))
            } ?: recipe
            is CloneSource -> recipe.patches.getOrNull(index)?.takeIf { it.active }?.let {
                recipe.setClonePatch(index, it.copy(sourceX = cx, sourceY = cy))
            } ?: recipe
            is CloneTarget -> recipe.patches.getOrNull(index)?.takeIf { it.active }?.let {
                recipe.setClonePatch(index, it.copy(targetX = cx, targetY = cy))
            } ?: recipe
        }
    }

    override fun equals(other: Any?): Boolean =
        other != null && this::class == other::class && (other as LocalHandle).index == index

    override fun hashCode(): Int = this::class.hashCode() * 31 + index
}

internal object LocalGeometry {
    private fun cameraFitMap(
        fit: CameraFitState,
        point: Pair<Float, Float>,
        swapped: Boolean,
        inverse: Boolean
    ): Pair<Float, Float> {
        if (!fit.geometry || !fit.hasRadial || fit.radial.size != 3) return point
        val a = fit.radial[0]
        val b = fit.radial[1]
        val c = fit.radial[2]
        fun scale(t: Float): Float = 1f - (a + t * (b + c * t))

        val x = 2f * point.first - 1f
        val y = 2f * point.second - 1f
        val wx = if (swapped) 1f - fit.horizontal else fit.horizontal
        val t = x * x * wx + y * y * (1f - wx)
        var s = scale(minOf(t, 1f))
        if (!inverse && t > 0f) {
            var lo = 0f
            var hi = 1.26f
            repeat(23) {
                val factor = (lo + hi) * 0.5f
                if (factor * scale(minOf(t * factor * factor, 1f)) < 1f) {
                    lo = factor
                } else {
                    hi = factor
                }
            }
            s = (lo + hi) * 0.5f
        }
        return (0.5f + x * s * 0.5f) to (0.5f + y * s * 0.5f)
    }

    fun manualGeometry(
        point: Pair<Float, Float>,
        recipe: Recipe,
        inverse: Boolean
    ): Pair<Float, Float> {
        val fit = recipe.cameraFit
        val swapped = (recipe.turns % 2) == 1
        fun calibrated(p: Pair<Float, Float>) =
            if (fit != null) cameraFitMap(fit, p, swapped, inverse) else p

        val px = recipe.perspective.getOrElse(0) { 0f }
        val py = recipe.perspective.getOrElse(1) { 0f }
        if (px == 0f && py == 0f && recipe.distortion == 0f) {
            return calibrated(point)
        }
        val start = if (inverse) point else calibrated(point)
        val kx = px * 0.30f
        val ky = py * 0.30f
        val k = recipe.distortion * 0.12f
        var x = 2f * start.first - 1f
        var y = 2f * start.second - 1f
        if (inverse) {
            val d = 1f - kx * x - ky * y
            if (d <= 0.001f) return Float.POSITIVE_INFINITY to Float.POSITIVE_INFINITY
            x /= d
            y /= d
            if (k != 0f) {
                val rd = sqrt(x * x + y * y)
                if (rd > 0f) {
                    var lo = 0f
                    var hi = 1.42f
                    if (hi * (1f + k * hi * hi) < rd) {
                        return Float.POSITIVE_INFINITY to Float.POSITIVE_INFINITY
                    }
                    repeat(20) {
                        val r = (lo + hi) * 0.5f
                        if (r * (1f + k * r * r) < rd) lo = r else hi = r
                    }
                    val scale = (lo + hi) * 0.5f / rd
                    x *= scale
                    y *= scale
                }
            }
        } else {
            val d0 = 1f + k * (x * x + y * y)
            x *= d0
            y *= d0
            val d1 = 1f + kx * x + ky * y
            if (d1 <= 0.001f) return Float.POSITIVE_INFINITY to Float.POSITIVE_INFINITY
            x /= d1
            y /= d1
        }
        val mapped = (0.5f + x * 0.5f) to (0.5f + y * 0.5f)
        return if (inverse) calibrated(mapped) else mapped
    }

    /**
     * Maps between normalized display coordinates [0..1] (post-crop, post-rotation)
     * and pre-manual-geometry source coordinates [0..1] used by `crates/core/src/render.rs`.
     */
    fun mapPosition(
        point: Pair<Float, Float>,
        recipe: Recipe,
        displayAspect: Float,
        inverse: Boolean
    ): Pair<Float, Float>? {
        if (!displayAspect.isFinite() || displayAspect <= 0f) return null
        val cropActive = !recipe.bypass && recipe.isGroupEnabled(GROUP_CROP)
        val l = if (cropActive) recipe.crop.getOrElse(0) { 0f } else 0f
        val t = if (cropActive) recipe.crop.getOrElse(1) { 0f } else 0f
        val r = if (cropActive) recipe.crop.getOrElse(2) { 0f } else 0f
        val b = if (cropActive) recipe.crop.getOrElse(3) { 0f } else 0f
        val cw = (1f - l - r).coerceAtLeast(1e-4f)
        val ch = (1f - t - b).coerceAtLeast(1e-4f)
        val fw = displayAspect * ch / cw
        val fh = 1f
        val effective = if (recipe.bypass) Recipe() else recipe
        val rad = Math.toRadians(effective.straighten.toDouble())
        val s = sin(rad).toFloat()
        val c = cos(rad).toFloat()
        var u = point.first
        var v = point.second
        if (inverse) {
            u = l + u * cw
            v = t + v * ch
            val mg = manualGeometry(u to v, effective, true)
            u = mg.first; v = mg.second
            val x = (u - 0.5f) * fw
            val y = (v - 0.5f) * fh
            u = (c * x + s * y) / fw + 0.5f
            v = (-s * x + c * y) / fh + 0.5f
            repeat(effective.turns % 4) {
                val nu = v
                val nv = 1f - u
                u = nu; v = nv
            }
        } else {
            repeat(effective.turns % 4) {
                val nu = 1f - v
                val nv = u
                u = nu; v = nv
            }
            val x = (u - 0.5f) * fw
            val y = (v - 0.5f) * fh
            val mg = manualGeometry(((c * x - s * y) / fw + 0.5f) to ((s * x + c * y) / fh + 0.5f), effective, false)
            u = (mg.first - l) / cw
            v = (mg.second - t) / ch
        }
        return if (u.isFinite() && v.isFinite() && u in 0f..1f && v in 0f..1f) u to v else null
    }

    fun toDisplay(source: Pair<Float, Float>, recipe: Recipe, displayAspect: Float): Pair<Float, Float>? =
        mapPosition(source, recipe, displayAspect, inverse = false)

    fun toSource(display: Pair<Float, Float>, recipe: Recipe, displayAspect: Float): Pair<Float, Float>? =
        mapPosition(display, recipe, displayAspect, inverse = true)

    /**
     * Hit-test existing visible local control points or clone patch source/target handles
     * in displayed screen pixels, matching `apps/desktop/src/local_tools.rs::closest_handle`.
     */
    fun closestHandle(
        recipe: Recipe,
        imgLeft: Float,
        imgTop: Float,
        imgWidth: Float,
        imgHeight: Float,
        touchX: Float,
        touchY: Float,
        hitRadiusPx: Float,
        clones: Boolean
    ): LocalHandle? {
        if (imgWidth <= 1f || imgHeight <= 1f) return null
        val aspect = imgWidth / imgHeight
        var best: LocalHandle? = null
        var bestDist = hitRadiusPx
        fun consider(handle: LocalHandle) {
            val src = handle.position(recipe) ?: return
            val disp = toDisplay(src, recipe, aspect) ?: return
            val sx = imgLeft + disp.first * imgWidth
            val sy = imgTop + disp.second * imgHeight
            val d = hypot(touchX - sx, touchY - sy)
            if (d <= bestDist) {
                bestDist = d
                best = handle
            }
        }
        if (clones) {
            for (i in recipe.patches.indices) {
                consider(LocalHandle.CloneTarget(i))
                consider(LocalHandle.CloneSource(i))
            }
        } else {
            for (i in recipe.local.indices) {
                consider(LocalHandle.Control(i))
            }
        }
        return best
    }

    fun addControl(recipe: Recipe, source: Pair<Float, Float>): Pair<Recipe, Int>? {
        if (source.first !in 0f..1f || source.second !in 0f..1f) return null
        val idx = recipe.local.indexOfFirst { !it.active }
        if (idx < 0) return null
        val next = recipe
            .setLocalPoint(idx, LocalPointState(true, source.first, source.second, 0.15f, 0f, 0f))
            .setGroupEnabled(GROUP_LOCAL, true)
            .copy(bypass = false)
        return next to idx
    }

    fun addClone(recipe: Recipe, source: Pair<Float, Float>, target: Pair<Float, Float>): Pair<Recipe, Int>? {
        if (source.first !in 0f..1f || source.second !in 0f..1f || target.first !in 0f..1f || target.second !in 0f..1f) {
            return null
        }
        val idx = recipe.patches.indexOfFirst { !it.active }
        if (idx < 0) return null
        val next = recipe
            .setClonePatch(idx, ClonePatchState(true, source.first, source.second, target.first, target.second, 0.06f))
            .setGroupEnabled(GROUP_LOCAL, true)
            .copy(bypass = false)
        return next to idx
    }
}
