package io.github.quentincrane.nefkon

import android.content.Context
import android.provider.Settings
import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.ui.Modifier

/**
 * Unified finite, interruptible UI motion tokens mirroring `apps/desktop/src/motion.rs`.
 * Animations are strictly visual: they never delay editing commits, saves, or I/O.
 * System animator_duration_scale == 0 always overrides app settings.
 */
internal object MotionTokens {
    const val PRESS_MS = 90
    const val SELECTION_MS = 120
    const val POPUP_MS = 140
    const val DISCLOSURE_MS = 170
    const val PANEL_MS = 180
    const val IMAGE_MS = 200

    fun effectiveDuration(baseMs: Int, reducedMotion: Boolean): Int =
        if (reducedMotion || baseMs <= 0) 0 else baseMs

    fun isSystemReducedMotion(context: Context): Boolean = runCatching {
        Settings.Global.getFloat(
            context.contentResolver,
            Settings.Global.ANIMATOR_DURATION_SCALE,
            1f
        ) <= 0f
    }.getOrDefault(false)
}

internal val LocalReducedMotion = compositionLocalOf { false }

@Composable
internal fun ProvideMotionPolicy(reducedMotion: Boolean, content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalReducedMotion provides reducedMotion, content = content)
}

@Composable
internal fun NefKonDisclosure(
    visible: Boolean,
    modifier: Modifier = Modifier,
    content: @Composable AnimatedVisibilityScope.() -> Unit
) {
    val reduced = LocalReducedMotion.current
    val ms = MotionTokens.effectiveDuration(MotionTokens.DISCLOSURE_MS, reduced)
    AnimatedVisibility(
        visible = visible,
        modifier = modifier,
        enter = if (ms == 0) EnterTransition.None else fadeIn(tween(ms, easing = FastOutSlowInEasing)) +
            expandVertically(tween(ms, easing = FastOutSlowInEasing)),
        exit = if (ms == 0) ExitTransition.None else fadeOut(tween(ms, easing = FastOutSlowInEasing)) +
            shrinkVertically(tween(ms, easing = FastOutSlowInEasing)),
        content = content
    )
}

@Composable
internal fun NefKonSidePanel(
    visible: Boolean,
    fromEnd: Boolean,
    modifier: Modifier = Modifier,
    content: @Composable AnimatedVisibilityScope.() -> Unit
) {
    val reduced = LocalReducedMotion.current
    val ms = MotionTokens.effectiveDuration(MotionTokens.PANEL_MS, reduced)
    AnimatedVisibility(
        visible = visible,
        modifier = modifier,
        enter = if (ms == 0) EnterTransition.None else fadeIn(tween(ms)) +
            expandHorizontally(tween(ms, easing = FastOutSlowInEasing)) +
            slideInHorizontally(tween(ms, easing = FastOutSlowInEasing)) { if (fromEnd) it / 4 else -it / 4 },
        exit = if (ms == 0) ExitTransition.None else fadeOut(tween(ms)) +
            shrinkHorizontally(tween(ms, easing = FastOutSlowInEasing)) +
            slideOutHorizontally(tween(ms, easing = FastOutSlowInEasing)) { if (fromEnd) it / 4 else -it / 4 },
        content = content
    )
}
