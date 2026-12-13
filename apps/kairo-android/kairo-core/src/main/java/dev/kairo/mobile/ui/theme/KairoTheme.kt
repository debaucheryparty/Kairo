package dev.kairo.mobile.ui.theme

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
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
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat

/**
 * Kairo's Material 3 theme.
 *
 * On Android 12+ the wallpaper-derived Material You palette is used when
 * [dynamicColor] is enabled, so the mobile client inherits the device's colour
 * scheme. Older devices fall back to a hand-tuned slate/teal/indigo palette that
 * mirrors the Kairo desktop shell (deep slate layers, teal primary actions,
 * indigo secondary accents).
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
        shapes = KairoShapes,
        content = content,
    )
}

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}

/** Rounded, end-4 inspired corner radii (small cards → floating islands). */
private val KairoShapes = Shapes(
    extraSmall = RoundedCornerShape(6.dp),
    small = RoundedCornerShape(12.dp),
    medium = RoundedCornerShape(17.dp),
    large = RoundedCornerShape(23.dp),
    extraLarge = RoundedCornerShape(30.dp),
)

// ---------------------------------------------------------------------------
// Dark palette — slate surfaces, teal primary, indigo secondary.
// ---------------------------------------------------------------------------

private val SlateZero = Color(0xFF0B0F14)
private val SlateLowest = Color(0xFF10151C)
private val SlateLow = Color(0xFF151B24)
private val SlateContainer = Color(0xFF1A222C)
private val SlateHigh = Color(0xFF222B37)
private val SlateHighest = Color(0xFF2C3644)
private val SlateBright = Color(0xFF39465A)
private val SlateDim = Color(0xFF0B0F14)

private val SlateOnSurface = Color(0xFFE3E9F2)
private val SlateOnSurfaceVariant = Color(0xFFA9B6C7)
private val SlateOutline = Color(0xFF7D8CA1)
private val SlateOutlineVariant = Color(0xFF38455A)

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
    background = SlateZero,
    onBackground = SlateOnSurface,
    surface = SlateZero,
    onSurface = SlateOnSurface,
    surfaceVariant = SlateContainer,
    onSurfaceVariant = SlateOnSurfaceVariant,
    surfaceTint = Teal,
    surfaceDim = SlateDim,
    surfaceBright = SlateBright,
    surfaceContainerLowest = SlateLowest,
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

// ---------------------------------------------------------------------------
// Light palette — cool paper surfaces, deeper teal primary, indigo secondary.
// ---------------------------------------------------------------------------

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
