package io.github.quentincrane.nefkon

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.dp

// Draw in a common 24-unit viewport. The parent button owns the label and hit area.
internal enum class StudioIcon(data: String) {
    LeftPanel("M4 4H20Q22 4 22 6V18Q22 20 20 20H4Q2 20 2 18V6Q2 4 4 4Z M7 8V16"),
    RightPanel("M4 4H20Q22 4 22 6V18Q22 20 20 20H4Q2 20 2 18V6Q2 4 4 4Z M17 8V16"),
    Open("M3 15V20H21V15 M12 3V15 M6 9L12 15L18 9"),
    Export("M3 15V20H21V15 M12 3V16 M6 9L12 3L18 9"),
    Save("M4 3H16L21 8V21H3V3Z M8 3V9H15V3 M8 21V14H16V21"),
    Undo("M8 4L3 9L8 14 M4 9H14Q21 9 21 16V19"),
    Redo("M16 4L21 9L16 14 M20 9H10Q3 9 3 16V19"),
    Rotate("M20 3V9H14 M20 9C18 3 10 2 6 7C2 12 5 20 12 20 M13 13H21V21H13Z"),
    Reset("M3 4V10H9 M3 10C5 2 17 1 20 10C23 20 9 25 4 16"),
    Copy("M9 9H21V21H9Z M5 15H3V3H15V5"),
    Paste("M8 5H4V21H20V5H16 M8 3H16V8H8Z M8 12H16 M8 16H14"),
    Fullscreen("M4 10V4H10 M14 4H20V10 M20 14V20H14 M10 20H4V14 M4 4L10 10 M14 14L20 20 M4 20L10 14 M14 10L20 4"),
    Film("M2 5H22V19H2Z M2 8H22 M2 16H22 M9 8V16 M16 8V16"),
    Previous("M15 5L8 12L15 19"),
    Next("M9 5L16 12L9 19"),
    More("M5 12h0.5 M12 12h0.5 M19 12h0.5"),
    Info("M12 2C25 2 25 22 12 22C-1 22 -1 2 12 2Z M12 7V7.5 M11 11H12V17 M10 17H14"),
    Folder("M2 5H10L13 8H22V20H2Z"),
    Offline("M4 3H17L21 7V21H4Z M8 3V9H16V3 M8 17H17"),
    Recent("M4 7C9 -2 23 3 21 14C19 23 7 24 3 15 M2 4V10H8 M12 7V12L16 14"),
    Refresh("M20 4V10H14 M4 20V14H10 M20 10C18 2 7 2 4 8 M4 14C6 22 17 22 20 16"),
    Search("M10 3C19 3 19 17 10 17C1 17 1 3 10 3Z M15 15L21 21"),
    Plus("M5 12H19 M12 5V19"),
    Minus("M5 12H19");

    val path = PathParser().parsePathString(data).toPath()
}

@Composable
internal fun StudioGlyph(icon: StudioIcon, color: Color) {
    val step = icon == StudioIcon.Minus || icon == StudioIcon.Plus
    Canvas(Modifier.size(if (step) 16.dp else 20.dp)) {
        scale(size.width / 24f, Offset.Zero) {
            val width = if (icon == StudioIcon.More) 4f else 1.85f
            drawPath(icon.path, color, style = Stroke(width, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
    }
}
