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
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.*
import kotlinx.coroutines.*
import kotlin.math.abs
import kotlin.math.roundToInt

internal data class Viewport(val zoom: Float = 1f, val x: Float = 0f, val y: Float = 0f)

private data class ClippingOverlayData(
    val bitmap: Bitmap,
    val highlightPct: Float,
    val shadowPct: Float
)

/** Same sampled clipping values, with cooperative cancellation per row. */
private fun buildClippingOverlay(source: Bitmap,check:()->Unit): ClippingOverlayData? {
    if(source.isRecycled || source.width<=0 || source.height<=0)return null
    val sample=PreviewStatisticsMath.clipping(source.width,source.height,{y,row->
        source.getPixels(row,0,source.width,0,y,source.width,1)
    },check)
    check()
    val bitmap=Bitmap.createBitmap(sample.pixels,sample.width,sample.height,Bitmap.Config.ARGB_8888)
    return ClippingOverlayData(bitmap,sample.highlightPct,sample.shadowPct)
}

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
    showClipping: Boolean = false,
    colorSpaceWire: Int = 0,
    canvasTool: CanvasTool = CanvasTool.None,
    activeEdit: Recipe? = null,
    activeLocal: Int = 0,
    activePatch: Int = 0,
    showLocalMask: Boolean = false,
    pendingCloneSource: Pair<Float, Float>? = null,
    onSelectLocal: ((Int) -> Unit)? = null,
    onSelectPatch: ((Int) -> Unit)? = null,
    onDragCommit: ((Recipe) -> Unit)? = null,
    onToolTap: ((nx: Float, ny: Float, sampledRgb: Triple<Int, Int, Int>?) -> Unit)? = null, tapToZoom: Boolean = false,
    layerMaskOverlay:Bitmap?=null
) {
    val current by rememberUpdatedState(view)
    val update by rememberUpdatedState(change)
    val move by rememberUpdatedState(next)
    val toggle by rememberUpdatedState(tap)
    val currentTool by rememberUpdatedState(canvasTool)
    val currentToolTap by rememberUpdatedState(onToolTap)
    val currentEdit by rememberUpdatedState(activeEdit)
    val currentSelectLocal by rememberUpdatedState(onSelectLocal)
    val currentSelectPatch by rememberUpdatedState(onSelectPatch)
    val currentDragCommit by rememberUpdatedState(onDragCommit)

    var inspect by remember(p.key) { mutableStateOf<Viewport?>(null) }
    var dragPreview by remember(p.key, canvasTool) { mutableStateOf<Pair<LocalHandle, Pair<Float, Float>>?>(null) }
    val visible = inspect ?: view

    val developMode by lib.developMode.collectAsState()
    val demand=lib.visualDemand.collectAsState().value
    var loadedProof by remember(p.key, recipe, developMode, colorSpaceWire) { mutableStateOf<Bitmap?>(null) }
    var loadedStatus by remember(p.key, recipe, developMode, colorSpaceWire) { mutableStateOf<DevelopStatus?>(null) }
    var proofError by remember(p.key, recipe, developMode, colorSpaceWire) { mutableStateOf(false) }
    LaunchedEffect(demand.visible){if(!demand.visible){loadedProof=null;loadedStatus=null}}
    if (bitmap == null && recipe != null) {
        LaunchedEffect(p.key, recipe, developMode, colorSpaceWire,demand) {
            if(!demand.visible){loadedProof=null;loadedStatus=null;return@LaunchedEffect}
            proofError = false
            try {
                val frame = lib.proofFrame(p, recipe, developMode, colorSpaceWire,demand)
                ensureActive();lib.requireVisual(demand)
                loadedProof = frame.bitmap
                loadedStatus = frame.status
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                proofError = true
            }
        }
    }
    val activeBitmap = bitmap ?: loadedProof
    val currentBitmap by rememberUpdatedState(activeBitmap)

    val clippingGeneration=BitmapPreviewStatistics.generation(activeBitmap)
    var clipOverlay by remember(activeBitmap,clippingGeneration,showClipping) { mutableStateOf<ClippingOverlayData?>(null) }
    OnVisualStop{loadedProof=null;loadedStatus=null;clipOverlay=null}
    LaunchedEffect(activeBitmap,clippingGeneration,showClipping,demand) {
        if(!demand.visible){clipOverlay=null;return@LaunchedEffect}
        if(!showClipping || activeBitmap==null || clippingGeneration<0)return@LaunchedEffect
        var unpublished:ClippingOverlayData?=null
        try {
            val built=withContext(Dispatchers.Default) {
                val context=currentCoroutineContext()
                buildClippingOverlay(activeBitmap){context.ensureActive();lib.requireVisual(demand)}.also{unpublished=it}
            }
            ensureActive();lib.requireVisual(demand)
            if(BitmapPreviewStatistics.generation(activeBitmap)!=clippingGeneration)return@LaunchedEffect
            clipOverlay=built;unpublished=null
        } catch(e:CancellationException){throw e}
        catch(_:IllegalStateException){clipOverlay=null}
        catch(_:IllegalArgumentException){clipOverlay=null}
        catch(_:OutOfMemoryError){clipOverlay=null}
        finally {unpublished?.bitmap?.recycle()}
        // Published bitmaps retire with Compose/GPU ownership; only never
        // displayed results may be recycled by the worker on cancellation.
    }

    val isLocalDragTool = canvasTool == CanvasTool.LocalPoint || canvasTool == CanvasTool.ClonePatch

    Box(
        modifier.fillMaxHeight().background(ink).clipToBounds()
            .pointerInput(p.key, isLocalDragTool) {
                if (!isLocalDragTool) return@pointerInput
                val hitPx = 28.dp.toPx()
                awaitEachGesture {
                    val down = awaitFirstDown(false)
                    val bmp = currentBitmap ?: return@awaitEachGesture
                    val edit = currentEdit ?: return@awaitEachGesture
                    if (bmp.width <= 0 || bmp.height <= 0) return@awaitEachGesture
                    val fit = minOf(size.width.toFloat() / bmp.width, size.height.toFloat() / bmp.height)
                    val dispW = bmp.width * fit * current.zoom
                    val dispH = bmp.height * fit * current.zoom
                    val left = size.width / 2f + current.x * size.width - dispW / 2f
                    val top = size.height / 2f + current.y * size.height - dispH / 2f
                    val handle = LocalGeometry.closestHandle(
                        recipe = edit,
                        imgLeft = left,
                        imgTop = top,
                        imgWidth = dispW,
                        imgHeight = dispH,
                        touchX = down.position.x,
                        touchY = down.position.y,
                        hitRadiusPx = hitPx,
                        clones = currentTool == CanvasTool.ClonePatch
                    ) ?: return@awaitEachGesture

                    when (handle) {
                        is LocalHandle.Control -> currentSelectLocal?.invoke(handle.index)
                        is LocalHandle.CloneSource, is LocalHandle.CloneTarget -> currentSelectPatch?.invoke(handle.index)
                    }
                    down.consume()
                    val aspect = dispW / dispH.coerceAtLeast(1f)
                    var moved = false
                    var latestSrc = handle.position(edit)
                    do {
                        val event = awaitPointerEvent()
                        val ptr = event.changes.firstOrNull { it.id == down.id } ?: break
                        if (ptr.positionChanged()) {
                            val nx = ((ptr.position.x - left) / dispW).coerceIn(0f, 1f)
                            val ny = ((ptr.position.y - top) / dispH).coerceIn(0f, 1f)
                            val src = LocalGeometry.toSource(nx to ny, edit, aspect)
                            if (src != null) {
                                latestSrc = src
                                dragPreview = handle to src
                                moved = true
                            }
                            ptr.consume()
                        }
                    } while (event.changes.any { it.pressed })
                    val finalSrc = latestSrc
                    dragPreview = null
                    if (moved && finalSrc != null) {
                        val updated = handle.move(edit, finalSrc.first, finalSrc.second)
                        if (updated != edit) currentDragCommit?.invoke(updated)
                    }
                }
            }
            .pointerInput(p.key, currentTool != CanvasTool.None, tapToZoom) {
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
                        } else if (tapToZoom) {
                            val bmp=currentBitmap
                            if(bmp!=null) comparisonTapZoom(current,tapPos.x,tapPos.y,size.width.toFloat(),size.height.toFloat(),bmp.width,bmp.height)?.let(update)
                        } else {
                            toggle()
                        }
                    },
                    onDoubleTap = {
                        if (currentTool == CanvasTool.None) {
                            if(tapToZoom) {
                                val bmp=currentBitmap
                                if(bmp!=null) comparisonTapZoom(current,it.x,it.y,size.width.toFloat(),size.height.toFloat(),bmp.width,bmp.height)?.let(update)
                            } else update(if (current.zoom > 1f) Viewport() else focus(it, 2f))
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
            .pointerInput(p.key, isLocalDragTool) {
                awaitEachGesture {
                    awaitFirstDown(false)
                    var v = current
                    var lock = v.zoom > 1f
                    var delta = Offset.Zero
                    do {
                        val event = awaitPointerEvent()
                        if (event.changes.any { it.isConsumed }) return@awaitEachGesture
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

        // This is a separate transparent plane. The base photo is untouched,
        // so clipping, histogram, sampled colors and saved edits never see red.
        layerMaskOverlay?.takeIf { activeBitmap!=null && it.width==activeBitmap.width && it.height==activeBitmap.height }?.let {
            Image(it.asImageBitmap(),"选中蒙版覆盖",transform.fillMaxSize())
        }

        // Highlight / Shadow clipping zebra overlay
        if(showClipping && activeBitmap!=null) clipOverlay?.let { ov ->
            val overlayImage=remember(ov.bitmap){ov.bitmap.asImageBitmap()}
            Canvas(transform.fillMaxSize().semantics{contentDescription="溢出警示"}) {
                // The sampled plane may have rounded dimensions. Draw it into
                // the exact photo fit rectangle instead of fitting it separately.
                val fit=minOf(size.width/activeBitmap.width,size.height/activeBitmap.height)
                val w=(activeBitmap.width*fit).roundToInt().coerceAtLeast(1)
                val h=(activeBitmap.height*fit).roundToInt().coerceAtLeast(1)
                val x=((size.width-w)/2f).roundToInt();val y=((size.height-h)/2f).roundToInt()
                drawImage(overlayImage,dstOffset=IntOffset(x,y),dstSize=IntSize(w,h),filterQuality=FilterQuality.Low)
            }
        }

        if (bitmap == null && recipe != null && loadedStatus != null) {
            Text(
                loadedStatus!!.title,
                Modifier.align(Alignment.BottomStart).padding(8.dp).background(ink.copy(alpha = .7f)).padding(horizontal = 6.dp, vertical = 3.dp),
                fontSize = 10.sp,
                color = Color.White
            )
        }

        // Photo-aligned overlays: rule-of-thirds grid, Nikon AFInfo2 focus box, geometry-mapped local/clone pins & mask.
        val bmpForOverlay = activeBitmap
        val showLocalVisuals = canvasTool == CanvasTool.LocalPoint || canvasTool == CanvasTool.ClonePatch || showLocalMask
        if (bmpForOverlay != null && (showGrid || showFocusBox || showLocalVisuals)) {
            val previewEdit = remember(activeEdit, dragPreview) {
                val baseEdit = activeEdit ?: return@remember null
                val dp = dragPreview ?: return@remember baseEdit
                dp.first.move(baseEdit, dp.second.first, dp.second.second)
            }
            Canvas(transform.fillMaxSize()) {
                val fit = minOf(size.width / bmpForOverlay.width.coerceAtLeast(1), size.height / bmpForOverlay.height.coerceAtLeast(1))
                val imgW = bmpForOverlay.width * fit
                val imgH = bmpForOverlay.height * fit
                val ox = (size.width - imgW) / 2f
                val oy = (size.height - imgH) / 2f
                val aspect = imgW / imgH.coerceAtLeast(1f)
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

                val e = previewEdit
                if (e != null && (canvasTool == CanvasTool.LocalPoint || showLocalMask)) {
                    val minSide = minOf(imgW, imgH)
                    e.local.forEachIndexed { idx, pt ->
                        if (!pt.active) return@forEachIndexed
                        val mapped = LocalGeometry.toDisplay(pt.x to pt.y, e, aspect) ?: return@forEachIndexed
                        val center = Offset(ox + mapped.first * imgW, oy + mapped.second * imgH)
                        val r = (pt.radius * minSide).coerceAtLeast(6f * invScale)
                        val isSelected = idx == activeLocal
                        if (showLocalMask && isSelected) {
                            drawCircle(
                                brush = Brush.radialGradient(
                                    listOf(deskOrange.copy(alpha = 0.42f), deskOrange.copy(alpha = 0.18f), Color.Transparent),
                                    center = center,
                                    radius = r
                                ),
                                radius = r,
                                center = center
                            )
                        }
                        if (canvasTool == CanvasTool.LocalPoint || isSelected) {
                            val ringColor = if (isSelected) deskOrange else Color.White.copy(alpha = 0.65f)
                            drawCircle(ringColor.copy(alpha = 0.8f), r, center, style = Stroke((if (isSelected) 2f else 1.2f).dp.toPx() * invScale))
                            drawCircle(Color.Black.copy(alpha = 0.7f), (if (isSelected) 7f else 5f).dp.toPx() * invScale, center)
                            drawCircle(ringColor, (if (isSelected) 5.5f else 3.8f).dp.toPx() * invScale, center)
                        }
                    }
                }
                if (e != null && canvasTool == CanvasTool.ClonePatch) {
                    val minSide = minOf(imgW, imgH)
                    e.patches.forEachIndexed { idx, patch ->
                        if (!patch.active) return@forEachIndexed
                        val mSrc = LocalGeometry.toDisplay(patch.sourceX to patch.sourceY, e, aspect)
                        val mDst = LocalGeometry.toDisplay(patch.targetX to patch.targetY, e, aspect)
                        val isSelected = idx == activePatch
                        val r = (patch.radius * minSide).coerceAtLeast(6f * invScale)
                        val strokeW = (if (isSelected) 2f else 1.2f).dp.toPx() * invScale
                        if (mSrc != null && mDst != null) {
                            val src = Offset(ox + mSrc.first * imgW, oy + mSrc.second * imgH)
                            val dst = Offset(ox + mDst.first * imgW, oy + mDst.second * imgH)
                            drawLine(Color.White.copy(alpha = if (isSelected) 0.9f else 0.55f), src, dst, 1.3.dp.toPx() * invScale)
                        }
                        mSrc?.let { (sx, sy) ->
                            val src = Offset(ox + sx * imgW, oy + sy * imgH)
                            drawCircle(Color(0xff70d5ac), r, src, style = Stroke(strokeW))
                            drawCircle(Color(0xff70d5ac), 4.5.dp.toPx() * invScale, src)
                        }
                        mDst?.let { (tx, ty) ->
                            val dst = Offset(ox + tx * imgW, oy + ty * imgH)
                            drawCircle(if (isSelected) deskOrange else Color.White.copy(alpha = 0.7f), r, dst, style = Stroke(strokeW))
                            drawCircle(if (isSelected) deskOrange else Color.White, 4.5.dp.toPx() * invScale, dst)
                        }
                    }
                    pendingCloneSource?.let { rawSrc ->
                        val mapped = LocalGeometry.toDisplay(rawSrc, e, aspect) ?: rawSrc
                        val src = Offset(ox + mapped.first * imgW, oy + mapped.second * imgH)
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

        if (showClipping && clipOverlay != null) {
            val ov = clipOverlay!!
            Text(
                "高光溢出 %.1f%% · 暗部 %.1f%%".format(ov.highlightPct, ov.shadowPct),
                Modifier.align(Alignment.BottomEnd).padding(8.dp)
                    .clip(controlShape).background(Color(0xd8141517)).padding(horizontal = 8.dp, vertical = 3.dp),
                fontSize = 11.sp,
                color = if (ov.highlightPct > 2f) Color(0xffff6e6e) else Color.White
            )
        }

        if (showHistogram && activeBitmap != null) {
            Box(Modifier.align(Alignment.TopEnd).padding(8.dp)) {
                Histogram(activeBitmap, overlay = true)
            }
        }
    }
}
