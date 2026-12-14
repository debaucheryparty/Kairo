package dev.kairo.mobile.ui.theme

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp

/**
 * Continuous-curvature "squircle", the silhouette iOS gives app icons.
 *
 * A [RoundedCornerShape] joins a straight edge to a circular arc abruptly; iOS
 * uses a superellipse whose curvature eases into the edge. Side by side the
 * difference is obvious on a home screen, which is the first thing anyone sees,
 * so the icon mask is a superellipse rather than a rounded rectangle.
 *
 * The corner is sampled exactly from `|x|^n + |y|^n = 1`: parametrising with
 * `x = cos(t)^(2/n)` and `y = sin(t)^(2/n)` satisfies the equation for every `t`.
 * Paths are cached per size because icons are clipped on every frame while the
 * home screen scrolls.
 */
internal class SquircleShape(
    private val radiusFraction: Float = 0.2237f,
    exponent: Float = 4.5f,
) : Shape {
    private val power = 2f / exponent
    private val cache = HashMap<Long, Path>()

    override fun createOutline(
        size: Size,
        layoutDirection: LayoutDirection,
        density: Density,
    ): Outline {
        if (size.width <= 0f || size.height <= 0f) {
            return Outline.Rectangle(Rect.Zero)
        }
        return Outline.Generic(pathFor(size))
    }

    private fun pathFor(size: Size): Path {
        val width = size.width
        val height = size.height
        val key = (width.toRawBits().toLong() shl 32) or (height.toRawBits().toLong() and 0xFFFFFFFFL)
        synchronized(cache) {
            cache[key]?.let { return it }
        }

        val radius = minOf(width, height) * radiusFraction
        val steps = 24
        val corners = listOf(
            Corner(width - radius, radius, -90f),          // top-right
            Corner(width - radius, height - radius, 0f),   // bottom-right
            Corner(radius, height - radius, 90f),          // bottom-left
            Corner(radius, radius, 180f),                  // top-left
        )

        val path = Path().apply {
            moveTo(width / 2f, 0f)
            lineTo(width - radius, 0f)
            for ((index, corner) in corners.withIndex()) {
                for (step in 1..steps) {
                    val angle = Math.toRadians(
                        (corner.startDegrees + 90f * step / steps).toDouble(),
                    )
                    val dx = signedPow(Math.cos(angle).toFloat(), power)
                    val dy = signedPow(Math.sin(angle).toFloat(), power)
                    lineTo(corner.cx + radius * dx, corner.cy + radius * dy)
                }
                when (index) {
                    0 -> lineTo(width, height - radius)
                    1 -> lineTo(radius, height)
                    2 -> lineTo(0f, radius)
                    else -> lineTo(radius, 0f)
                }
            }
            close()
        }

        synchronized(cache) {
            if (cache.size > 16) cache.clear()
            cache[key] = path
        }
        return path
    }

    private data class Corner(val cx: Float, val cy: Float, val startDegrees: Float)
}

/**
 * Raises a value in `-1..1` to a fractional power while keeping its sign, which
 * is what the superellipse parametrisation needs for the lower quadrants.
 */
private fun signedPow(value: Float, power: Float): Float {
    if (value == 0f) return 0f
    val magnitude = Math.pow(Math.abs(value.toDouble()), power.toDouble()).toFloat()
    return if (value < 0f) -magnitude else magnitude
}

/** Icon mask for app tiles: iOS's continuous corner, not a rounded rectangle. */
internal val AppIconShape: Shape = SquircleShape()

/** Rounded rectangle used for cells and ripples that are not app icons. */
internal val ShellSquircle = RoundedCornerShape(22.dp)
