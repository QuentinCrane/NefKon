package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.*
import kotlinx.coroutines.*
import kotlin.math.abs

internal data class Viewport(val zoom: Float = 1f, val x: Float = 0f, val y: Float = 0f)

@Composable
internal fun CanvasPhoto(
    modifier: Modifier,
    lib: Library,
    p: Photo,
    view: Viewport,
    change: (Viewport) -> Unit,
    next: (Int) -> Unit,
    tap: () -> Unit,
    title: String,
    recipe: Recipe?,
    bitmap: Bitmap? = null,
    info: ShootingInfo? = null,
    showShootingCard: Boolean = false,
    showFocusBox: Boolean = false,
    showGrid: Boolean = false,
    showHistogram: Boolean = false,
    canvasTool: CanvasTool = CanvasTool.None,
    activeEdit: Recipe? = null,
    pendingCloneSource: Pair<Float, Float>? = null,
    onToolTap: ((nx: Float, ny: Float, sampledRgb: Triple<Int, Int, Int>?) -> Unit)? = null
) {
    val current by rememberUpdatedState(view)
    val update by rememberUpdatedState(change)
    val move by rememberUpdatedState(next)
    val toggle by rememberUpdatedState(tap)
    val currentTool by rememberUpdatedState(canvasTool)
    val currentToolTap by rememberUpdatedState(onToolTap)
    var inspect by remember(p.key) { mutableStateOf<Viewport?>(null) }
    val visible = inspect ?: view

    val developMode by lib.developMode.collectAsState()
    var loadedProof by remember(p.key,recipe,developMode) { mutableStateOf<Bitmap?>(null) }
    var loadedStatus by remember(p.key,recipe,developMode) { mutableStateOf<DevelopStatus?>(null) }
    var proofError by remember(p.key, recipe,developMode) { mutableStateOf(false) }
    if (bitmap == null && recipe != null) {
        LaunchedEffect(p.key, recipe,developMode) {
            proofError = false
            try {
                val frame=lib.proofFrame(p,recipe,developMode)
                ensureActive()
                loadedProof=frame.bitmap
                loadedStatus=frame.status
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                proofError = true
            }
        }
    }
    val activeBitmap = bitmap ?: loadedProof
    val currentBitmap by rememberUpdatedState(activeBitmap)

    Box(
        modifier.fillMaxHeight().background(ink).clipToBounds()
            .pointerInput(p.key, currentTool != CanvasTool.None) {
                fun focus(t: Offset, z: Float) =
                    Viewport(z, (0.5f - t.x / size.width) * (z - 1), (0.5f - t.y / size.height) * (z - 1))
                detectTapGestures(
                    onTap = { tapPos ->
                        if (currentTool != CanvasTool.None && currentToolTap != null) {
                            val bmp = currentBitmap
                            if (bmp != null && bmp.width > 0 && bmp.height > 0) {
                                val fit = minOf(size.width.toFloat() / bmp.width, size.height.toFloat() / bmp.height)
                                val dispW = bmp.width * fit * current.zoom
                                val dispH = bmp.height * fit * current.zoom
                                val left = size.width / 2f + current.x * size.width - dispW / 2f
                                val top = size.height / 2f + current.y * size.height - dispH / 2f
                                val nx = ((tapPos.x - left) / dispW)
                                val ny = ((tapPos.y - top) / dispH)
                                if (nx in 0f..1f && ny in 0f..1f) {
                                    val px = (nx * (bmp.width - 1)).toInt().coerceIn(0, bmp.width - 1)
                                    val py = (ny * (bmp.height - 1)).toInt().coerceIn(0, bmp.height - 1)
                                    val rgb = runCatching {
                                        val c = bmp.getPixel(px, py)
                                        Triple((c shr 16) and 0xff, (c shr 8) and 0xff, c and 0xff)
                                    }.getOrNull()
                                    currentToolTap?.invoke(nx, ny, rgb)
                                }
                            }
                        } else {
                            toggle()
                        }
                    },
                    onDoubleTap = {
                        if (currentTool == CanvasTool.None) {
                            update(if (current.zoom > 1f) Viewport() else focus(it, 2f))
                        }
                    },
                    onLongPress = {
                        if (currentTool == CanvasTool.None) inspect = focus(it, 3f)
                    },
                    onPress = {
                        try {
                            tryAwaitRelease()
                        } finally {
                            inspect = null
                        }
                    }
                )
            }
            .pointerInput(p.key) {
                awaitEachGesture {
                    awaitFirstDown(false)
                    var v = current
                    var lock = v.zoom > 1f
                    var delta = Offset.Zero
                    do {
                        val event = awaitPointerEvent()
                        if (event.changes.size > 1 || inspect != null) lock = true
                        val motion = event.calculatePan()
                        delta += motion
                        if (lock && inspect == null) {
                            val focus = event.calculateCentroid(useCurrent = false)
                            if (focus.isSpecified) {
                                val z = (v.zoom * event.calculateZoom()).coerceIn(1f, 8f)
                                val bound = (z - 1) / 2
                                fun shift(t: Float, pan: Float, d: Float, s: Int): Float {
                                    val rel = t / s - 0.5f
                                    return (rel + (pan - rel) * z / v.zoom + d / s).coerceIn(-bound, bound)
                                }
                                v = Viewport(z, shift(focus.x, v.x, motion.x, size.width), shift(focus.y, v.y, motion.y, size.height))
                                update(v)
                            }
                        }
                        if (lock && event.changes.size > 1 || delta.getDistance() > viewConfiguration.touchSlop)
                            event.changes.forEach { if (it.positionChanged()) it.consume() }
                    } while (event.changes.any { it.pressed })
                    if (!lock && currentTool == CanvasTool.None && abs(delta.x) > maxOf(56.dp.toPx(), abs(delta.y) * 1.4f)) {
                        move(if (delta.x < 0) 1 else -1)
                    }
                }
            },
        contentAlignment = Alignment.Center
    ) {
        val transform = Modifier.graphicsLayer {
            scaleX = visible.zoom
            scaleY = visible.zoom
            translationX = visible.x * size.width
            translationY = visible.y * size.height
        }
        if (bitmap != null) {
            Image(bitmap.asImageBitmap(), p.name, transform.fillMaxSize())
        } else if (recipe == null) {
            Picture(lib, p, if (visible.zoom > 1.2f) 2 else 1, transform)
        } else {
            if (proofError) Text("无法显示调整，请连接原片或切换机内图")
            else loadedProof?.let { Image(it.asImageBitmap(), "调整预览", transform.fillMaxSize()) }
                ?: CircularProgressIndicator()
        }

        if (bitmap==null && recipe!=null && loadedStatus!=null) {
            Text(loadedStatus!!.title,Modifier.align(Alignment.BottomStart).padding(8.dp).background(ink.copy(alpha=.7f)).padding(horizontal=6.dp,vertical=3.dp),fontSize=10.sp,color=Color.White)
        }
        // Photo-aligned overlays: rule-of-thirds grid, Nikon AFInfo2 focus box, local/clone pins.
        val bmpForOverlay = activeBitmap
        if (bmpForOverlay != null && (showGrid || showFocusBox || canvasTool == CanvasTool.LocalPoint || canvasTool == CanvasTool.ClonePatch)) {
            Canvas(transform.fillMaxSize()) {
                val fit = minOf(size.width / bmpForOverlay.width.coerceAtLeast(1), size.height / bmpForOverlay.height.coerceAtLeast(1))
                val imgW = bmpForOverlay.width * fit
                val imgH = bmpForOverlay.height * fit
                val ox = (size.width - imgW) / 2f
                val oy = (size.height - imgH) / 2f
                val invScale = 1f / visible.zoom.coerceAtLeast(1f)

                if (showGrid) {
                    val gridColor = Color.White.copy(alpha = 0.42f)
                    val stroke = 1.dp.toPx() * invScale
                    for (i in 1..2) {
                        val x = ox + imgW * i / 3f
                        val y = oy + imgH * i / 3f
                        drawLine(gridColor, Offset(x, oy), Offset(x, oy + imgH), stroke)
                        drawLine(gridColor, Offset(ox, y), Offset(ox + imgW, y), stroke)
                    }
                }

                if (showFocusBox) {
                    val bounds = info?.focusBounds
                    if (bounds != null && bounds.size == 4) {
                        val x0 = ox + bounds[0] * imgW
                        val y0 = oy + bounds[1] * imgH
                        val x1 = ox + bounds[2] * imgW
                        val y1 = oy + bounds[3] * imgH
                        val stroke = 1.8.dp.toPx() * invScale
                        drawRect(
                            color = Color(0xffe53935),
                            topLeft = Offset(x0, y0),
                            size = Size((x1 - x0).coerceAtLeast(2f), (y1 - y0).coerceAtLeast(2f)),
                            style = Stroke(stroke)
                        )
                        info.focusPoint?.let { (cx, cy) ->
                            val px = ox + cx * imgW
                            val py = oy + cy * imgH
                            val arm = 5.dp.toPx() * invScale
                            drawLine(Color(0xffe53935), Offset(px - arm, py), Offset(px + arm, py), stroke)
                            drawLine(Color(0xffe53935), Offset(px, py - arm), Offset(px, py + arm), stroke)
                        }
                    }
                }

                val e = activeEdit
                if (e != null && canvasTool == CanvasTool.LocalPoint) {
                    val minSide = minOf(imgW, imgH)
                    e.local.forEach { pt ->
                        if (!pt.active) return@forEach
                        val center = Offset(ox + pt.x * imgW, oy + pt.y * imgH)
                        val r = pt.radius * minSide
                        drawCircle(deskOrange.copy(alpha = 0.7f), r, center, style = Stroke(1.5.dp.toPx() * invScale))
                        drawCircle(deskOrange, 4.dp.toPx() * invScale, center)
                    }
                }
                if (e != null && canvasTool == CanvasTool.ClonePatch) {
                    val minSide = minOf(imgW, imgH)
                    e.patches.forEach { patch ->
                        if (!patch.active) return@forEach
                        val src = Offset(ox + patch.sourceX * imgW, oy + patch.sourceY * imgH)
                        val dst = Offset(ox + patch.targetX * imgW, oy + patch.targetY * imgH)
                        val r = patch.radius * minSide
                        drawLine(Color.White.copy(alpha = 0.75f), src, dst, 1.2.dp.toPx() * invScale)
                        drawCircle(Color(0xff70d5ac), r, src, style = Stroke(1.5.dp.toPx() * invScale))
                        drawCircle(deskOrange, r, dst, style = Stroke(1.5.dp.toPx() * invScale))
                    }
                    pendingCloneSource?.let { (sx, sy) ->
                        val src = Offset(ox + sx * imgW, oy + sy * imgH)
                        drawCircle(Color(0xff70d5ac), 6.dp.toPx() * invScale, src)
                    }
                }
            }
        }

        // Source EXIF shooting info card matching apps/desktop/src/shooting.rs.
        if (showShootingCard && info != null) {
            val lines = remember(info, p.bytes) { info.cardLines(p.bytes) }
            if (lines.isNotEmpty()) {
                Column(
                    Modifier.align(Alignment.TopStart).padding(8.dp)
                        .clip(controlShape)
                        .background(Color(0xe8191919))
                        .border(1.dp, Color(0xff343434), controlShape)
                        .padding(horizontal = 10.dp, vertical = 7.dp),
                    verticalArrangement = Arrangement.spacedBy(2.dp)
                ) {
                    lines.forEach { line ->
                        Text(line, color = Color.White, fontSize = 11.sp, lineHeight = 14.sp, fontFamily = FontFamily.SansSerif)
                    }
                }
            }
        } else if (title.isNotEmpty()) {
            Text(
                title,
                Modifier.align(Alignment.TopStart).background(ink.copy(alpha = .82f)).padding(8.dp),
                color = accent,
                fontSize = 12.sp
            )
        }

        if (showHistogram && activeBitmap != null) {
            Box(Modifier.align(Alignment.TopEnd).padding(8.dp)) {
                Histogram(activeBitmap, overlay = true)
            }
        }
    }
}
