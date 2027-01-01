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
    RotateLeft("M4 3V9H10 M4 9C6 3 14 2 18 7C22 12 19 20 12 20 M3 13H11V21H3Z"),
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
    Minus("M5 12H19"),
    Lock("M7 11V7C7 4 9 2 12 2C15 2 17 4 17 7V11 M5 11H19V21H5Z"),
    Grid("M3 3H21V21H3Z M9 3V21 M15 3V21 M3 9H21 M3 15H21"),
    Focus("M4 8V4H8 M16 4H20V8 M20 16V20H16 M8 20H4V16 M12 9V15 M9 12H15"),
    Histogram("M3 20H21 M5 20V14 M9 20V8 M13 20V11 M17 20V5 M20 20V16"),
    ListView("M4 6H20 M4 12H20 M4 18H20"),
    GridView("M3 3H10V10H3Z M14 3H21V10H14Z M3 14H10V21H3Z M14 14H21V21H14Z"),
    Pipette("M19 3L21 5L14 12L16 14L14 16L12 14L6 20H3V17L9 11L7 9L9 7L11 9L19 3Z"),
    Filter("M3 5H21L14 13V19L10 21V13L3 5Z"),
    Sort("M4 7H14 M4 12H11 M4 17H8 M17 5V19 M14 16L17 19L20 16"),
    Burst("M4 7H16V19H4Z M8 4H20V16"),
    Settings("M12 8C15 8 15 16 12 16C9 16 9 8 12 8Z M12 3V5 M12 19V21 M3 12H5 M19 12H21 M5.6 5.6L7.2 7.2 M16.8 16.8L18.4 18.4 M18.4 5.6L16.8 7.2 M7.2 16.8L5.6 18.4"),
    Favorite("M12 20L4.8 13.2C2.4 10.9 2.6 7 5.5 5.4C7.7 4.2 10.4 5 12 7C13.6 5 16.3 4.2 18.5 5.4C21.4 7 21.6 10.9 19.2 13.2Z"),
    Queue("M4 6H20 M4 12H15 M4 18H12 M17 15L21 18L17 21"),
    Light("M12 3V5 M12 19V21 M3 12H5 M19 12H21 M5.6 5.6L7 7 M17 17L18.4 18.4 M18.4 5.6L17 7 M7 17L5.6 18.4 M12 7C18.7 7 18.7 17 12 17C5.3 17 5.3 7 12 7Z"),
    Color("M12 3C17 3 19 9 15 12C11 15 6 12 6 8C6 5 9 3 12 3Z M9 12C13 10 18 11 20 15C22 19 18 22 14 21C10 20 7 16 9 12Z M5 11C9 10 12 14 11 18C10 22 4 22 2 18C0 14 2 12 5 11Z"),
    Curve("M4 3V20H21 M6 17C10 17 10 6 20 6 M6 17h.1 M13 10h.1 M20 6h.1"),
    Grading("M12 3C20 3 21 14 14 17C7 20 2 13 5 7C6 5 9 3 12 3Z M12 4V12L5 15 M12 12L19 16"),
    Portrait("M12 3C20 3 20 13 12 13C4 13 4 3 12 3Z M4 21V19C4 12 20 12 20 19V21"),
    Detail("M4 19L12 4L20 19H4Z M9 15H15 M12 9V12"),
    Mask("M12 3H13 M17 5L18 6 M20 10V13 M18 18L17 19 M12 21H11 M7 19L6 18 M4 13V10 M6 6L7 5 M12 8C17 8 17 16 12 16C7 16 7 8 12 8Z"),
    Crop("M6 2V18H22 M2 6H18V22 M6 6L18 18"),
    Optics("M12 3C24 3 24 21 12 21C0 21 0 3 12 3Z M12 7C20 7 20 17 12 17C4 17 4 7 12 7Z M12 11V13"),
    Effects("M12 2L14 9L21 11L14 13L12 20L10 13L3 11L10 9Z M19 2V6 M17 4H21"),
    Presets("M3 5H21 M3 12H21 M3 19H21 M8 2V8 M16 9V15 M10 16V22"),
    Monochrome("M12 3C24 3 24 21 12 21C0 21 0 3 12 3Z M12 3V21 M6 8H9 M6 12H9 M6 16H9");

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
