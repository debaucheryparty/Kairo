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
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat

/**
 * Kairo's Material 3 theme.
 *
 * By default the hand-tuned Kairo palette (deep slate layers, teal primary
 * actions, indigo secondary accents) is used so the client keeps the Kairo
 * identity. Opting into [dynamicColor] on Android 12+ instead adopts the
 * wallpaper-derived Material You scheme, trading brand fidelity for the
 * device's colour scheme.
 */
@Suppress("DEPRECATION")
@Composable
fun KairoTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    dynamicColor: Boolean = false,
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
        typography = KairoTypography,
        shapes = KairoShapes,
        content = content,
    )
}

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}

private val KairoTypography = Typography(
    displayLarge = TextStyle(
        fontWeight = FontWeight.Normal,
        fontSize = 57.sp,
        lineHeight = 64.sp,
        letterSpacing = (-0.25).sp,
    ),
    displayMedium = TextStyle(
        fontWeight = FontWeight.Normal,
        fontSize = 45.sp,
        lineHeight = 52.sp,
        letterSpacing = 0.sp,
    ),
    displaySmall = TextStyle(
        fontWeight = FontWeight.Normal,
        fontSize = 36.sp,
        lineHeight = 44.sp,
        letterSpacing = 0.sp,
    ),
    headlineLarge = TextStyle(
        fontWeight = FontWeight.Normal,
        fontSize = 32.sp,
        lineHeight = 40.sp,
        letterSpacing = 0.sp,
    ),
    headlineMedium = TextStyle(
        fontWeight = FontWeight.Normal,
        fontSize = 28.sp,
        lineHeight = 36.sp,
        letterSpacing = 0.sp,
    ),
    headlineSmall = TextStyle(
        fontWeight = FontWeight.Normal,
        fontSize = 24.sp,
        lineHeight = 32.sp,
        letterSpacing = 0.sp,
    ),
    titleLarge = TextStyle(
        fontWeight = FontWeight.Medium,
        fontSize = 22.sp,
        lineHeight = 28.sp,
        letterSpacing = 0.sp,
    ),
    titleMedium = TextStyle(
        fontWeight = FontWeight.Medium,
        fontSize = 16.sp,
        lineHeight = 24.sp,
        letterSpacing = 0.15.sp,
    ),
    titleSmall = TextStyle(
        fontWeight = FontWeight.Medium,
        fontSize = 14.sp,
        lineHeight = 20.sp,
        letterSpacing = 0.1.sp,
    ),
    bodyLarge = TextStyle(
        fontWeight = FontWeight.Normal,
        fontSize = 16.sp,
        lineHeight = 24.sp,
        letterSpacing = 0.5.sp,
    ),
    bodyMedium = TextStyle(
        fontWeight = FontWeight.Normal,
        fontSize = 14.sp,
        lineHeight = 20.sp,
        letterSpacing = 0.25.sp,
    ),
    bodySmall = TextStyle(
        fontWeight = FontWeight.Normal,
        fontSize = 12.sp,
        lineHeight = 16.sp,
        letterSpacing = 0.4.sp,
    ),
    labelLarge = TextStyle(
        fontWeight = FontWeight.Medium,
        fontSize = 14.sp,
        lineHeight = 20.sp,
        letterSpacing = 0.1.sp,
    ),
    labelMedium = TextStyle(
        fontWeight = FontWeight.Medium,
        fontSize = 12.sp,
        lineHeight = 16.sp,
        letterSpacing = 0.5.sp,
    ),
    labelSmall = TextStyle(
        fontWeight = FontWeight.Medium,
        fontSize = 11.sp,
        lineHeight = 16.sp,
        letterSpacing = 0.5.sp,
    ),
)
private val KairoShapes = Shapes(
    extraSmall = RoundedCornerShape(4.dp),
    small = RoundedCornerShape(8.dp),
    medium = RoundedCornerShape(16.dp),
    large = RoundedCornerShape(24.dp),
    extraLarge = RoundedCornerShape(32.dp),
)

// Dark palette — slate surfaces, teal primary, indigo secondary.

private val SlateZero = Color(0xFF0B0F14)
private val SlateLowest = Color(0xFF10151C)
private val SlateLow = Color(0xFF151B24)
private val SlateContainer = Color(0xFF1A222C)
private val SlateHigh = Color(0xFF222B37)
private val SlateHighest = Color(0xFF2C3644)
private val SlateBright = Color(0xFF39465A)

private val SlateOnSurface = Color(0xFFE3E9F2)
private val SlateOnSurfaceVariant = Color(0xFFA9B6C7)
private val SlateOutline = Color(0xFF7D8CA1)
private val SlateOutlineVariant = Color(0xFF38455A)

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

private val Teal = Color(0xFF6FD9C9)
private val TealOn = Color(0xFF00312C)
private val TealContainer = Color(0xFF0E4A43)
private val TealOnContainer = Color(0xFF8CF7E4)

private val Indigo = Color(0xFFB4C4FF)
private val IndigoOn = Color(0xFF152450)
private val IndigoContainer = Color(0xFF2F3F72)
private val IndigoOnContainer = Color(0xFFDCE2FF)

private val Rose = Color(0xFFF2B8CB)
private val RoseOn = Color(0xFF4C1129)
private val RoseContainer = Color(0xFF6A243F)
private val RoseOnContainer = Color(0xFFFFD9E4)

private val KairoDarkColors = darkColorScheme(
    primary = Teal,
    onPrimary = TealOn,
    primaryContainer = TealContainer,
    onPrimaryContainer = TealOnContainer,
    inversePrimary = Color(0xFF00695F),
    secondary = Indigo,
    onSecondary = IndigoOn,
    secondaryContainer = IndigoContainer,
    onSecondaryContainer = IndigoOnContainer,
    tertiary = Rose,
    onTertiary = RoseOn,
    tertiaryContainer = RoseContainer,
    onTertiaryContainer = RoseOnContainer,
    background = SlateLowest,
    onBackground = SlateOnSurface,
    surface = SlateLowest,
    onSurface = SlateOnSurface,
    surfaceVariant = SlateContainer,
    onSurfaceVariant = SlateOnSurfaceVariant,
    surfaceTint = Teal,
    surfaceDim = SlateZero,
    surfaceBright = SlateBright,
    surfaceContainerLowest = SlateZero,
    surfaceContainerLow = SlateLow,
    surfaceContainer = SlateContainer,
    surfaceContainerHigh = SlateHigh,
    surfaceContainerHighest = SlateHighest,
    outline = SlateOutline,
    outlineVariant = SlateOutlineVariant,
    error = Color(0xFFFFB4AB),
    onError = Color(0xFF690005),
    errorContainer = Color(0xFF93000A),
    onErrorContainer = Color(0xFFFFDAD6),
    inverseSurface = Color(0xFFE3E9F2),
    inverseOnSurface = Color(0xFF26313D),
    scrim = Color(0xFF000000),
)

// Light palette — cool paper surfaces, deeper teal primary, indigo secondary.

private val KairoLightColors = lightColorScheme(
    primary = Color(0xFF006B60),
    onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0xFF9CF2E4),
    onPrimaryContainer = Color(0xFF00201C),
    inversePrimary = Teal,
    secondary = Color(0xFF4A5B90),
    onSecondary = Color(0xFFFFFFFF),
    secondaryContainer = Color(0xFFDAE2FF),
    onSecondaryContainer = Color(0xFF021945),
    tertiary = Color(0xFF7B4E63),
    onTertiary = Color(0xFFFFFFFF),
    tertiaryContainer = Color(0xFFFFD9E6),
    onTertiaryContainer = Color(0xFF301020),
    background = Color(0xFFF7F9FC),
    onBackground = Color(0xFF171C22),
    surface = Color(0xFFF7F9FC),
    onSurface = Color(0xFF171C22),
    surfaceVariant = Color(0xFFDCE3EC),
    onSurfaceVariant = Color(0xFF414B59),
    surfaceTint = Color(0xFF006B60),
    surfaceDim = Color(0xFFD7DCE4),
    surfaceBright = Color(0xFFF7F9FC),
    surfaceContainerLowest = Color(0xFFFFFFFF),
    surfaceContainerLow = Color(0xFFF1F4F9),
    surfaceContainer = Color(0xFFEBEFF5),
    surfaceContainerHigh = Color(0xFFE5EAF1),
    surfaceContainerHighest = Color(0xFFDFE5ED),
    outline = Color(0xFF717C8B),
    outlineVariant = Color(0xFFC1C9D5),
    error = Color(0xFFBA1A1A),
    onError = Color(0xFFFFFFFF),
    errorContainer = Color(0xFFFFDAD6),
    onErrorContainer = Color(0xFF410002),
    inverseSurface = Color(0xFF2C3138),
    inverseOnSurface = Color(0xFFEFF1F6),
    scrim = Color(0xFF000000),
)
