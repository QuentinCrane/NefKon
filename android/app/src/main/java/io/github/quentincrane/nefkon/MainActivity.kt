package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.*
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlin.math.abs

private val gold = Color(0xFFFFCE56)
private val ink = Color(0xff101114)
private val panel = Color(0xff1C1E23)
private val muted = Color(0xffadb1bc)

class MainActivity : ComponentActivity() {
    private val library by viewModels<Library>()
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme(colorScheme = darkColorScheme(primary = gold, onPrimary = ink,
                background = ink, surface = panel)) {
                Surface(Modifier.fillMaxSize(), color = ink) {
                    val album by library.state.collectAsState()
                    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) {
                        it?.let(library::open)
                    }
                    Box(Modifier.safeDrawingPadding()) {
                        if (album.selected == null) Gallery(album, library) { picker.launch(null) }
                        album.selected?.let { photo ->
                            BackHandler { library.select(null) }
                            key(photo.key) { Viewer(photo, album, library) }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Gallery(album: Album, library: Library, choose: () -> Unit) {
    Column(Modifier.fillMaxSize().padding(horizontal = 20.dp)) {
        Row(Modifier.fillMaxWidth().height(76.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("NefKon", fontWeight = FontWeight.Black, fontSize = 25.sp, letterSpacing = (-1).sp)
            Text("  /  审片", color = muted, fontSize = 15.sp, modifier = Modifier.weight(1f))
            if (album.photos.isNotEmpty()) OutlinedButton(onClick = choose) { Text("切换目录") }
        }
        HorizontalDivider(color = Color(0xff32353b))
        if (album.photos.isEmpty()) {
            Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally) {
                Canvas(Modifier.size(104.dp).padding(8.dp)) {
                    val r = size.minDimension / 2f
                    drawCircle(panel)
                    repeat(6) { i ->
                        val a = Math.PI * i / 3
                        fun point(angle: Double, d: Float) = center + Offset(
                            kotlin.math.cos(angle).toFloat(),kotlin.math.sin(angle).toFloat()) * (r*d)
                        drawLine(if (i == 0) gold else muted, point(a, .36f),
                            point(a + 1.07, .76f), 5.dp.toPx(), StrokeCap.Round)
                    }
                }
                Spacer(Modifier.height(18.dp))
                Text(if (album.scanning) album.message else "从存储设备打开照片", fontSize = 22.sp,
                    fontWeight = FontWeight.SemiBold)
                Text(if (album.message.startsWith("无法") || album.message.startsWith("未找到")) album.message
                    else "SD 卡、移动硬盘或本机目录", color = muted,
                    modifier = Modifier.padding(vertical = 12.dp))
                if (album.scanning) CircularProgressIndicator()
                else Button(onClick = choose, modifier = Modifier.padding(12.dp).height(52.dp)) {
                    Text("选择照片文件夹", fontWeight = FontWeight.Bold)
                }
            }
            Text("NEF   /   JPEG     ·     只读浏览，星级保存在本机", color = muted, fontSize = 12.sp,
                modifier = Modifier.align(Alignment.CenterHorizontally).padding(vertical = 20.dp))
        } else {
            Text("${album.photos.size} 张照片    ·    ${album.message}", color = muted,
                modifier = Modifier.padding(vertical = 14.dp))
            LazyVerticalGrid(GridCells.Adaptive(148.dp), state = library.grid,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp)) {
                items(album.photos, key = { it.key }) { photo ->
                    Column(Modifier.clip(RoundedCornerShape(8.dp)).background(panel).clickable { library.select(photo) }) {
                        Box(Modifier.fillMaxWidth().aspectRatio(1.5f), contentAlignment = Alignment.Center) {
                            Picture(library, photo, 0)
                        }
                        Row(Modifier.padding(8.dp)) {
                            Text(photo.name, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis,
                                fontSize = 12.sp)
                            album.stars[photo.key]?.takeIf { it > 0 }?.let { Text("★ $it", color = gold, fontSize = 12.sp) }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Picture(library: Library, photo: Photo, mode: Int, modifier: Modifier = Modifier) {
    var bitmap by remember(photo.key) { mutableStateOf<Bitmap?>(null) }
    var error by remember(photo.key) { mutableStateOf(false) }
    LaunchedEffect(photo.key, mode) {
        error = false
        val result = library.load(photo,mode)
        if (result != null) bitmap = result else error = true
    }
    bitmap?.let {
        Image(it.asImageBitmap(),photo.name,modifier.fillMaxSize(),contentScale = ContentScale.Fit)
    }
    if (error) Text("预览不可用", color = muted, fontSize = 13.sp, modifier = Modifier.background(ink))
    else if (bitmap == null) CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.dp)
}

@Composable
private fun Viewer(photo: Photo, album: Album, library: Library) {
    val index = remember(album.photos) { album.photos.indexOf(photo) }
    val stars = album.stars[photo.key] ?: 0
    var scale by remember { mutableFloatStateOf(1f) }
    var pan by remember { mutableStateOf(Offset.Zero) }
    fun next(step: Int) { album.photos.getOrNull(index+step)?.let(library::select) }
    Column(Modifier.fillMaxSize().background(ink)) {
        Row(Modifier.fillMaxWidth().padding(8.dp), verticalAlignment = Alignment.CenterVertically) {
            TextButton(onClick = { library.select(null) }) { Text("‹  返回") }
            Text(photo.name,Modifier.weight(1f),maxLines=1,overflow=TextOverflow.Ellipsis)
            Text("${index+1} / ${album.photos.size}  ",color=muted)
        }
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
            val wide = maxWidth >= 840.dp && maxHeight >= 420.dp && maxWidth > maxHeight
            val actions: @Composable () -> Unit = {
                ReviewActions(index, album.photos.size, stars, ::next) { library.rate(photo, it) }
            }
            Row(Modifier.fillMaxSize()) {
                Column(Modifier.weight(1f)) {
                    PhotoCanvas(photo, library, scale, pan,
                        { zoom, offset -> scale = zoom; pan = offset }, ::next)
                    if (!wide) Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.Center,verticalAlignment = Alignment.CenterVertically) {
                        actions()
                    }
                }
                if (wide) Column(Modifier.width(76.dp).fillMaxHeight().background(panel),
                    verticalArrangement = Arrangement.SpaceEvenly, horizontalAlignment = Alignment.CenterHorizontally) {
                    actions()
                }
            }
        }
    }
}

@Composable
private fun ColumnScope.PhotoCanvas(photo: Photo, library: Library, scale: Float, pan: Offset,
    onTransform: (Float, Offset) -> Unit, next: (Int) -> Unit) {
        val movePhoto by rememberUpdatedState(next)
        val currentScale by rememberUpdatedState(scale)
        val currentPan by rememberUpdatedState(pan)
        Box(Modifier.weight(1f).fillMaxWidth().background(Color.Black).clipToBounds()
            .pointerInput(Unit) {
                detectTapGestures(onDoubleTap = { tap ->
                    val zoom = if (currentScale > 1f) 1f else 2f
                    onTransform(zoom,(Offset(size.width/2f,size.height/2f) - tap) * (zoom - 1))
                })
            }.pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    var scale = currentScale
                    var pan = currentPan
                    var transform = scale > 1f
                    var drag = Offset.Zero
                    do {
                        val event = awaitPointerEvent()
                        if (event.changes.size > 1) transform = true
                        val move = event.calculatePan()
                        drag += move
                        if (transform) {
                            val focus = event.calculateCentroid(useCurrent = false)
                            if (focus.isSpecified) {
                                val updated = (scale * event.calculateZoom()).coerceIn(1f, 6f)
                                val relative = focus - Offset(size.width/2f,size.height/2f)
                                val offset = relative + (pan-relative) * (updated / scale) + move
                                val dx = size.width * (updated-1) / 2
                                val dy = size.height * (updated-1) / 2
                                pan = Offset(offset.x.coerceIn(-dx,dx),offset.y.coerceIn(-dy,dy))
                                scale = updated
                                onTransform(scale, pan)
                            }
                        }
                        if (event.changes.size > 1 || drag.getDistance() > viewConfiguration.touchSlop)
                            event.changes.forEach { if (it.positionChanged()) it.consume() }
                    } while (event.changes.any { it.pressed })
                    if (!transform && abs(drag.x) > maxOf(56.dp.toPx(),abs(drag.y)*1.4f))
                        movePhoto(if (drag.x < 0) 1 else -1)
                }
            },contentAlignment=Alignment.Center) {
            Picture(library,photo,if (scale > 1.2f) 2 else 1,Modifier.graphicsLayer {
                scaleX=scale
                scaleY=scale
                translationX=pan.x
                translationY=pan.y
            })
        }
        Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), horizontalArrangement = Arrangement.Center) {
            Text(if (photo.raw) "NEF 内嵌预览" else "JPEG",color=muted,fontSize=12.sp)
            Text(if (scale > 1f) "   ·   ${(scale * 100).toInt()}%   双击适屏" else "   ·   双击缩放，左右滑动翻片",color=muted,fontSize=12.sp)
        }
}

@Composable
private fun ReviewActions(index: Int, count: Int, stars: Int, next: (Int) -> Unit, rate: (Int) -> Unit) {
            IconButton(onClick = {next(-1)},enabled=index > 0,
                modifier = Modifier.semantics { contentDescription = "上一张" }) { Text("‹",fontSize=28.sp) }
            for (n in 1..5) {
                IconButton(onClick = {rate(if (stars==n) 0 else n)},
                    modifier = Modifier.semantics { contentDescription = if (stars == n) "清除 $n 星" else "评为 $n 星" }) {
                    Text(if (stars>=n) "★" else "☆",color=if (stars>=n) gold else muted,fontSize=26.sp)
                }
            }
            IconButton(onClick = {next(1)},enabled=index < count-1,
                modifier = Modifier.semantics { contentDescription = "下一张" }) { Text("›",fontSize=28.sp) }
}
