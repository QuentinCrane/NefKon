package io.github.quentincrane.nefkon

import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.*
import androidx.compose.material3.*
import kotlin.math.*

/**
 * Pure luminance-neutral 3-way color grading projection mapped directly onto
 * the independent R/G/B tone curve anchors (`curves[1..3]` at 25%, 50%, 75%).
 * Preserves 100% v2 TOML compatibility across Windows, macOS, and Android.
 */
internal object ColorGradingMath {
    private const val MAX_SHIFT = 0.14f

    /** Convert (hueDeg in 0..360, strength in 0..1) into zero-luma RGB curve deltas. */
    fun toRgbDelta(hueDeg: Float, strength: Float): Triple<Float, Float, Float> {
        val s = strength.coerceIn(0f, 1f) * MAX_SHIFT
        if (s < 1e-5f) return Triple(0f, 0f, 0f)
        val rad = Math.toRadians(hueDeg.toDouble())
        val a = cos(rad).toFloat() * s
        val b = sin(rad).toFloat() * s
        // Opponent color basis (R-G / B-Y) projected to Rec.709 zero-luminance plane.
        var dr = a * 1.0f + b * 0.30f
        var dg = -a * 0.42f + b * 0.55f
        var db = -a * 0.35f - b * 1.0f
        val luma = 0.2126f * dr + 0.7152f * dg + 0.0722f * db
        dr = (dr - luma).coerceIn(-0.25f, 0.25f)
        dg = (dg - luma).coerceIn(-0.25f, 0.25f)
        db = (db - luma).coerceIn(-0.25f, 0.25f)
        return Triple(dr, dg, db)
    }

    /** Recover approximate (hueDeg 0..360, strength 0..1) from RGB curve deltas at a zone slot. */
    fun fromRgbDelta(dr: Float, dg: Float, db: Float): Pair<Float, Float> {
        val luma = 0.2126f * dr + 0.7152f * dg + 0.0722f * db
        val r = dr - luma
        val g = dg - luma
        val b = db - luma
        // Approximate inverse of the opponent basis above.
        val x = 0.72f * r - 0.52f * g - 0.20f * b
        val y = 0.20f * r + 0.58f * g - 0.78f * b
        val mag = hypot(x, y)
        if (mag < 1e-4f) return 0f to 0f
        val deg = ((Math.toDegrees(atan2(y.toDouble(), x.toDouble())).toFloat()) + 360f) % 360f
        val strength = (mag / (MAX_SHIFT * 0.92f)).coerceIn(0f, 1f)
        return deg to strength
    }

    fun applyZone(recipe: Recipe, zone: Int, hueDeg: Float, strength: Float): Recipe {
        val slot = zone.coerceIn(0, 2)
        val (dr, dg, db) = toRgbDelta(hueDeg, strength)
        return recipe
            .setCurvePoint(1, slot, dr)
            .setCurvePoint(2, slot, dg)
            .setCurvePoint(3, slot, db)
            .setGroupEnabled(GROUP_CURVES, true)
    }

    fun readZone(recipe: Recipe, zone: Int): Pair<Float, Float> {
        val slot = zone.coerceIn(0, 2)
        return fromRgbDelta(recipe.curves[1][slot], recipe.curves[2][slot], recipe.curves[3][slot])
    }

    fun resetZone(recipe: Recipe, zone: Int): Recipe = applyZone(recipe, zone, 0f, 0f)

    fun resetAllZones(recipe: Recipe): Recipe =
        resetZone(resetZone(resetZone(recipe, 0), 1), 2)
}

@Composable
internal fun ColorGradingPanel(
    edit: Recipe,
    enabled: Boolean,
    compact: Boolean = false,
    change: (Recipe) -> Unit
) {
    var zone by rememberSaveable { mutableIntStateOf(1) } // 0=阴影, 1=中间调, 2=高光
    val zoneNames = listOf("阴影", "中间调", "高光")
    val (hueDeg, strength) = remember(edit.curves, zone) { ColorGradingMath.readZone(edit, zone) }
    val currentEdit by rememberUpdatedState(edit)
    val currentChange by rememberUpdatedState(change)

    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
            Text("三向色彩分级", fontSize = 13.sp, color = Color.White)
            DeskButton("重置分级", enabled = enabled) {
                change(ColorGradingMath.resetAllZones(edit))
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
            zoneNames.forEachIndexed { idx, name ->
                val (_, s) = ColorGradingMath.readZone(edit, idx)
                val label = if (s > 0.02f) "$name •" else name
                DeskTab(label, Modifier.weight(1f), active = zone == idx) { zone = idx }
            }
        }

        val wheelSize = if (compact) 142.dp else 168.dp
        val sweepColors = remember {
            listOf(
                Color(0xffff5252), Color(0xffffb74d), Color(0xffdce775),
                Color(0xff66bb6a), Color(0xff4dd0e1), Color(0xff5c8cff),
                Color(0xffb388ff), Color(0xffff6ea8), Color(0xffff5252)
            )
        }
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
            Canvas(
                Modifier.size(wheelSize)
                    .clip(androidx.compose.foundation.shape.CircleShape)
                    .pointerInput(zone, enabled) {
                        if (!enabled) return@pointerInput
                        fun updateAt(pos: Offset) {
                            val cx = size.width / 2f
                            val cy = size.height / 2f
                            val r = minOf(cx, cy).coerceAtLeast(1f)
                            val dx = (pos.x - cx) / r
                            val dy = (cy - pos.y) / r
                            val dist = hypot(dx, dy).coerceIn(0f, 1f)
                            val deg = ((Math.toDegrees(atan2(dy.toDouble(), dx.toDouble())).toFloat()) + 360f) % 360f
                            currentChange(ColorGradingMath.applyZone(currentEdit, zone, deg, if (dist < 0.06f) 0f else dist))
                        }
                        detectTapGestures(
                            onDoubleTap = { currentChange(ColorGradingMath.resetZone(currentEdit, zone)) },
                            onTap = { updateAt(it) }
                        )
                    }
                    .pointerInput(zone, enabled) {
                        if (!enabled) return@pointerInput
                        detectDragGestures { ptr, _ ->
                            val cx = size.width / 2f
                            val cy = size.height / 2f
                            val r = minOf(cx, cy).coerceAtLeast(1f)
                            val dx = (ptr.position.x - cx) / r
                            val dy = (cy - ptr.position.y) / r
                            val dist = hypot(dx, dy).coerceIn(0f, 1f)
                            val deg = ((Math.toDegrees(atan2(dy.toDouble(), dx.toDouble())).toFloat()) + 360f) % 360f
                            currentChange(ColorGradingMath.applyZone(currentEdit, zone, deg, dist))
                        }
                    }
            ) {
                val center = Offset(size.width / 2f, size.height / 2f)
                val radius = minOf(size.width, size.height) / 2f
                drawCircle(
                    brush = Brush.sweepGradient(sweepColors, center),
                    radius = radius,
                    center = center,
                    alpha = if (enabled) 0.55f else 0.25f
                )
                drawCircle(
                    brush = Brush.radialGradient(
                        listOf(Color(0xff232528), Color(0x99232528), Color.Transparent),
                        center = center,
                        radius = radius
                    ),
                    radius = radius,
                    center = center
                )
                drawCircle(rule, radius - 1.dp.toPx(), center, style = Stroke(1.2.dp.toPx()))
                drawLine(rule.copy(alpha = 0.6f), Offset(center.x - radius, center.y), Offset(center.x + radius, center.y))
                drawLine(rule.copy(alpha = 0.6f), Offset(center.x, center.y - radius), Offset(center.x, center.y + radius))

                val rad = Math.toRadians(hueDeg.toDouble())
                val px = center.x + (cos(rad) * strength * (radius - 8.dp.toPx())).toFloat()
                val py = center.y - (sin(rad) * strength * (radius - 8.dp.toPx())).toFloat()
                if (strength > 0.01f) {
                    drawLine(deskOrange.copy(alpha = 0.8f), center, Offset(px, py), 1.5.dp.toPx())
                }
                drawCircle(Color.White, 6.5.dp.toPx(), Offset(px, py))
                drawCircle(deskOrange, 4.5.dp.toPx(), Offset(px, py))
            }
        }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
            Text(
                "${zoneNames[zone]}：色相 ${hueDeg.toInt()}° · 强度 ${(strength * 100f).toInt()}%",
                fontSize = 11.sp,
                color = muted
            )
            DeskButton("归零${zoneNames[zone]}", enabled = enabled && strength > 0.01f) {
                change(ColorGradingMath.resetZone(edit, zone))
            }
        }
        Text("基于独立 RGB 通道曲线实现，三端完全一致；双击色轮快速归零。", fontSize = 11.sp, color = muted)
    }
}
