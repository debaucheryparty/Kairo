package dev.kairo.mobile.ui.theme

import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp

/** Springs are Float-typed; navigation transitions animate IntOffset. */
private val offsetSpring: FiniteAnimationSpec<IntOffset> = spring(
    dampingRatio = 0.82f,
    stiffness = Spring.StiffnessMedium,
)

/**
 * iOS home indicator: the rounded pill at the bottom of every screen.
 * Dims while the user is interacting and returns to full strength after.
 */
@Composable
internal fun HomeIndicator(
    modifier: Modifier = Modifier,
    dimmed: Boolean = false,
) {
    val indicatorAlpha by animateFloatAsState(
        targetValue = if (dimmed) 0.38f else 0.92f,
        animationSpec = tween(180),
        label = "homeIndicatorAlpha",
    )
    Box(
        modifier = modifier.fillMaxWidth(),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier
                .width(134.dp)
                .height(5.dp)
                .graphicsLayer { alpha = indicatorAlpha }
                .background(Color.White, RoundedCornerShape(3.dp)),
        )
    }
}

/**
 * Interactive edge-swipe back: the most-felt iOS gesture.
 *
 * Drag from the left edge and the screen follows the finger with rubber-band resistance.
 * Releasing past the distance/velocity threshold springs the screen off and pops;
 * otherwise it springs back from wherever the finger left it.
 */
@Composable
internal fun SwipeBackContainer(
    enabled: Boolean,
    onBack: () -> Unit,
    content: @Composable () -> Unit,
) {
    val density = LocalDensity.current
    val config = LocalConfiguration.current
    val widthPx = with(density) { config.screenWidthDp.dp.toPx() }
    val heightPx = with(density) { config.screenHeightDp.dp.toPx() }
    val edgePx = with(density) { 28.dp.toPx() }
    val haptics = LocalHapticFeedback.current

    // Live drag position and the release spring are separate: the gesture writes drag
    // state directly, the spring owns the settle. That keeps it interruptible mid-flight.
    var dragX by remember { mutableFloatStateOf(0f) }
    var settleTarget by remember { mutableFloatStateOf(0f) }
    var releaseStart by remember { mutableFloatStateOf(0f) }
    var releaseVelocity by remember { mutableFloatStateOf(0f) }
    var settling by remember { mutableStateOf(false) }
    var gestureEpoch by remember { mutableIntStateOf(0) }
    val settle = remember { Animatable(0f) }

    val current = if (settling) settle.value else dragX

    Box(Modifier.fillMaxSize()) {
        Box(
            Modifier
                .fillMaxSize()
                .graphicsLayer {
                    translationX = current
                    val p = (current / widthPx).coerceIn(0f, 1f)
                    shadowElevation = p * 18f
                    shape = RoundedCornerShape(p * 22f)
                    clip = current > 0f
                },
        ) {
            content()
        }

        if (!enabled) return@Box

        Box(
            Modifier
                .width(28.dp)
                .height(with(density) { heightPx.toDp() })
                .pointerInput(onBack) {
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                        if (down.position.x > edgePx) return@awaitEachGesture

                        // Hand-off: grabbing the screen mid-settle continues from where the
                        // card is. Without this the card jumps back to the finger's own
                        // travel, because dragX is measured from the new down point.
                        if (settling) {
                            dragX = settle.value
                            // Bumping the epoch restarts the settle effect, which cancels the
                            // running spring. A restricted pointer scope may not suspend, so
                            // this is the only way to interrupt it from here.
                            gestureEpoch += 1
                            settling = false
                        }

                        val tracker = VelocityTracker()
                        tracker.addPosition(down.uptimeMillis, down.position)
                        var total = 0f
                        var committed = false
                        // The edge strip sits on top of real content, so it must not steal
                        // gestures that belong to that content. Nothing is consumed until the
                        // finger has moved horizontally past slop; a vertical scroll from the
                        // left edge therefore reaches the list underneath untouched.
                        var horizontal: Boolean? = null

                        drag(down.id) { change ->
                            val dx = change.position.x - down.position.x
                            val dy = change.position.y - down.position.y
                            if (horizontal == null) {
                                val slop = viewConfiguration.touchSlop
                                if (kotlin.math.abs(dx) > slop && kotlin.math.abs(dx) > kotlin.math.abs(dy)) {
                                    horizontal = true
                                } else if (kotlin.math.abs(dy) > slop) {
                                    horizontal = false
                                }
                            }
                            if (horizontal != true) return@drag

                            tracker.addPosition(change.uptimeMillis, change.position)
                            total = dx
                            if (total <= 0f) return@drag
                            change.consume()
                            settling = false
                            dragX = rubberBandClamped(
                                value = total,
                                min = 0f,
                                max = widthPx * 0.6f,
                                dimension = widthPx * 0.85f,
                            )
                            if (!committed && total > widthPx * 0.33f) {
                                committed = true
                                haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                            }
                        }

                        // A gesture that never turned horizontal is the content's, not ours.
                        if (horizontal != true) return@awaitEachGesture

                        val velocity = tracker.calculateVelocity().x
                        val shouldPop = committed || velocity > 900f ||
                            (total > widthPx * 0.28f && velocity > 300f)

                        // Restricted scope: only write state here. The spring runs below.
                        releaseStart = dragX
                        releaseVelocity = velocity
                        settleTarget = if (shouldPop) widthPx else 0f
                        settling = true
                    }
                },
        )
    }

    // Snap to where the finger let go, then spring to the release target carrying its
    // momentum. Both happen in an unrestricted scope, so the settle is real physics.
    LaunchedEffect(settling, settleTarget, gestureEpoch) {
        if (!settling) return@LaunchedEffect
        val destination = settleTarget
        settle.snapTo(releaseStart)
        settle.animateTo(destination, IosMotion.momentum, initialVelocity = releaseVelocity)
        dragX = 0f
        settling = false
        if (destination > 0f) onBack()
    }
}

/** Push: incoming screen slides from the trailing edge while fading up. */
internal val iosPushEnter: EnterTransition =
    slideInHorizontally(animationSpec = offsetSpring) { it } + fadeIn(tween(160))

internal val iosPushExit: ExitTransition =
    slideOutHorizontally(animationSpec = offsetSpring) { -it / 5 } + fadeOut(tween(160))

/** Pop returns the old screen from the left with parallax. */
internal val iosPopEnter: EnterTransition =
    slideInHorizontally(animationSpec = offsetSpring) { -it / 5 } + fadeIn(tween(160))

internal val iosPopExit: ExitTransition =
    slideOutHorizontally(animationSpec = offsetSpring) { it } + fadeOut(tween(160))

/** Modal presentation: scale up from 0.92 with the parent dimming behind. */
internal val iosPresentEnter: EnterTransition =
    scaleIn(initialScale = 0.92f, animationSpec = IosMotion.smooth) + fadeIn(tween(180))

internal val iosPresentExit: ExitTransition =
    scaleOut(targetScale = 0.94f, animationSpec = IosMotion.smooth) + fadeOut(tween(140))
