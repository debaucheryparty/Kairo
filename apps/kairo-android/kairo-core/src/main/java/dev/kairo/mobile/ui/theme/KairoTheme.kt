package dev.kairo.mobile.ui.theme

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat

/**
 * Kairo's Material 3 theme.
 *
 * Uses wallpaper-derived Material You colors on Android 12+, with the
 * standard Material 3 color schemes as the fallback.
 */
@Suppress("DEPRECATION")
@Composable
fun KairoTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    dynamicColor: Boolean = true,
    content: @Composable () -> Unit,
) {
    val context = LocalContext.current
    val colorScheme = when {
        dynamicColor && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> {
            if (darkTheme) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        }

        darkTheme -> KairoDarkColors
        else -> KairoLightColors
    }

    val view = LocalView.current
    if (!view.isInEditMode) {
        SideEffect {
            val window = view.context.findActivity()?.window ?: return@SideEffect
            // Edge-to-edge is already enabled by MainActivity; keep the system
            // bars transparent and match the icon contrast to the active theme.
            window.statusBarColor = Color.Transparent.toArgb()
            window.navigationBarColor = Color.Transparent.toArgb()
            WindowCompat.getInsetsController(window, view).apply {
                isAppearanceLightStatusBars = !darkTheme
                isAppearanceLightNavigationBars = !darkTheme
            }
        }
    }

    MaterialTheme(
        colorScheme = colorScheme,
        typography = Typography(),
        shapes = Shapes(),
        content = content,
    )
}

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}

/**
 * Structural edge colour used for framed surfaces (panels, cards). This is a
 * deliberate Kairo token distinct from `outlineVariant`: the latter is a
 * low-contrast hairline, while Wire is tuned to read as an actual panel edge.
 */
val Wire = Color(0xFF55698A)

private val MinFrameRadius = 6.dp
private val MaxFrameRadius = 24.dp

/**
 * Corner-radius rule for framed surfaces: `r = clamp(0.22 * height, 6.dp, 24.dp)`.
 *
 * Larger surfaces get proportionally softer corners, but never sharper than
 * [MinFrameRadius] nor rounder than [MaxFrameRadius].
 */
fun frameCornerRadius(height: Dp): Dp =
    (height * 0.22f).coerceIn(MinFrameRadius, MaxFrameRadius)

/**
 * Shape for a framed surface with the given [height] (see [frameCornerRadius]).
 *
 * When the surface has inner [contentPadding], pass it so the inner radius
 * tracks the outer edge (`inner = outer - padding`, clamped at >= 0) — use this
 * value for nested content that is clipped to the parent's silhouette.
 */
fun framedShape(
    height: Dp,
    contentPadding: Dp = 0.dp,
): RoundedCornerShape {
    val outer = frameCornerRadius(height)
    val inner = (outer - contentPadding).coerceAtLeast(0.dp)
    return RoundedCornerShape(inner)
}

private val KairoDarkColors = darkColorScheme()
private val KairoLightColors = lightColorScheme()
