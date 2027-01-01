package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.*
import kotlinx.coroutines.*

@Composable
internal fun BoxScope.DetailCanvas(
    p: Photo,
    lib: Library,
    edit: Recipe,
    image: Bitmap,
    colorSpaceWire: Int = 0
) {
    var focus by remember { mutableStateOf<Int?>(null) }
    var region by remember { mutableStateOf<Bitmap?>(null) }
    val mode by lib.developMode.collectAsState()
    LaunchedEffect(focus, p.key, edit, mode, colorSpaceWire) {
        region = null
        val point = focus ?: return@LaunchedEffect
        try {
            region = lib.studio.preview(p, edit, point, mode, colorSpaceWire = colorSpaceWire)
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            lib.notice("无法读取原尺寸局部")
            focus = null
        }
    }
    val crop = region
    if (focus == null) Image(
        image.asImageBitmap(),
        "选择检焦位置",
        Modifier.fillMaxSize().pointerInput(image) {
            detectTapGestures { tap ->
                val fit = minOf(size.width.toFloat() / image.width, size.height.toFloat() / image.height)
                val x = ((tap.x - size.width / 2f) / (image.width * fit) + .5f)
                val y = ((tap.y - size.height / 2f) / (image.height * fit) + .5f)
                if (x in 0f..1f && y in 0f..1f) focus = ((x * 10000).toInt() shl 16) or (y * 10000).toInt()
            }
        }
    ) else if (crop == null) CircularProgressIndicator()
    else Image(
        crop.asImageBitmap(),
        "原尺寸局部",
        Modifier.fillMaxSize().clickable { focus = null },
        contentScale = ContentScale.None,
        filterQuality = FilterQuality.None
    )
    Text(
        if (focus == null) "点按画面选择检焦位置" else "原尺寸 1:1 · 点按返回",
        Modifier.align(Alignment.BottomCenter).background(ink).padding(10.dp)
    )
}
