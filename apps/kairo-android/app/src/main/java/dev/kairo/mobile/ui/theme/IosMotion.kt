package dev.kairo.mobile.ui.theme

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.SpringSpec
import androidx.compose.animation.core.spring
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import kotlin.math.abs

/**
 * Central motion vocabulary for the Kairo shell.
 *
 * iOS does not use "fast animations"; it uses interruptible physics. Every spec here is a
 * real spring or a tuned bezier, and gestures feed velocity into them so a flick mid-flight
 * re-targets from the current value instead of snapping back to the start.
 */
internal object IosMotion {
    /** Momentary UI, presentation, anything that must not visibly overshoot. */
    val smooth: SpringSpec<Float> = spring(
        dampingRatio = 0.86f,
        stiffness = Spring.StiffnessMediumLow,
    )

    /** Navigation push/pop. A little overshoot so screens settle rather than stop dead. */
    val snappy: SpringSpec<Float> = spring(
        dampingRatio = 0.78f,
        stiffness = Spring.StiffnessMedium,
    )

    /** Things that should bounce: icon press release, card dismissal, toggle fill. */
    val bouncy: SpringSpec<Float> = spring(
        dampingRatio = 0.62f,
        stiffness = Spring.StiffnessMedium,
    )

    /** Decelerating release for a drag the user flicked. */
    val momentum: SpringSpec<Float> = spring(
        dampingRatio = 0.80f,
        stiffness = Spring.StiffnessLow,
        visibilityThreshold = 0.5f,
    )

    /** iOS default ease-in-out, for values a spring would overshoot (opacity, indicator). */
    val easeInOut = CubicBezierEasing(0.42f, 0f, 0.58f, 1f)

    /** iOS default for incoming elements: decelerating. */
    val easeOut = CubicBezierEasing(0.25f, 0.1f, 0.25f, 1f)
}

/** Resisted overscroll: approaches but never exceeds [coefficient] * dimension. */
internal fun rubberBand(distance: Float, dimension: Float, coefficient: Float = 0.55f): Float {
    if (dimension <= 0f || distance <= 0f) return 0f
    val c = coefficient * dimension
    return c * (1f - (1f / ((distance / c) + 1f)))
}

/** Signed rubber band beyond [min]..[max] in either direction. */
internal fun rubberBandClamped(value: Float, min: Float, max: Float, dimension: Float): Float =
    when {
        value < min -> min - rubberBand(min - value, dimension)
        value > max -> max + rubberBand(value - max, dimension)
        else -> value
    }

/** Progress 0..1 -> 0..1 with iOS's decelerating curve applied (for hand-rolled interpolation). */
internal fun Float.easeOut(): Float = 1f - (1f - this) * (1f - this)

/**
 * Press feedback the way iOS does it: the whole target scales down while the finger is
 * down, then springs back with overshoot on release. Android's ripple is a radial wash;
 * this is a physical press. Non-blocking: watches pointers without consuming them, so
 * click handlers keep working.
 */
internal fun Modifier.iosPressScale(
    pressedScale: Float = 0.90f,
    enabled: Boolean = true,
): Modifier = composed {
    var pressed by remember { mutableStateOf(false) }
    val scale = remember { Animatable(1f) }

    LaunchedEffect(pressed) {
        scale.animateTo(
            targetValue = if (pressed) pressedScale else 1f,
            animationSpec = if (pressed) IosMotion.snappy else IosMotion.bouncy,
        )
    }

    this
        .graphicsLayer {
            scaleX = scale.value
            scaleY = scale.value
        }
        .pointerInput(enabled) {
            if (!enabled) return@pointerInput
            awaitEachGesture {
                awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                pressed = true
                // Watch until every pointer under this node has lifted.
                while (true) {
                    val event = awaitPointerEvent(PointerEventPass.Initial)
                    if (event.changes.none { it.pressed }) break
                }
                pressed = false
            }
        }
}

/** Convenience: distance a drag must travel before it counts as intentional. */
internal fun dragPassedThreshold(total: Float, thresholdPx: Float): Boolean = abs(total) > thresholdPx
