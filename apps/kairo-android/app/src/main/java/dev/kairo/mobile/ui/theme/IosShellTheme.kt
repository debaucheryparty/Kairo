package dev.kairo.mobile.ui.theme

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ChevronLeft
import androidx.compose.material.icons.rounded.DesktopWindows
import androidx.compose.material.icons.rounded.Dns
import androidx.compose.material.icons.rounded.LaptopMac
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.kairo.mobile.core.ParsedOsTheme
import uniffi.kairo_client_ffi.FfiSystemProfile
import kotlin.math.cos
import kotlin.math.sin

/** Icon mask: continuous corners, defined in SquircleShape.kt. */

private fun parseHexColor(hex: String, fallback: Color): Color =
    runCatching { Color(android.graphics.Color.parseColor(hex.trim())) }.getOrElse { fallback }

@Composable
internal fun ShellWallpaper(
    osTheme: ParsedOsTheme? = null,
    content: @Composable () -> Unit,
) {
    val dark = isSystemInDarkTheme()
    val base = if (dark) {
        osTheme?.let { parseHexColor(it.wallpaperTopHex, Color(0xFF0E1624)) } ?: Color(0xFF0E1624)
    } else {
        Color(0xFFE9EFF9)
    }
    val glow = if (dark) {
        osTheme?.let { parseHexColor(it.accentHex, Color(0xFF154B59)) }.let { c ->
            (c ?: Color(0xFF154B59)).copy(alpha = 0.28f)
        }
    } else {
        Color(0xFFC1EBE6)
    }
    val mid = if (dark) {
        osTheme?.let { parseHexColor(it.wallpaperMidHex, Color(0xFF263352)) }?.copy(alpha = 0.55f)
            ?: Color(0xFF263352).copy(alpha = 0.55f)
    } else {
        Color(0xFFE5D7F5)
    }
    val bottom = if (dark) {
        osTheme?.let { parseHexColor(it.wallpaperBottomHex, Color(0xFF10151C)) } ?: Color(0xFF10151C)
    } else {
        Color(0xFFF3F6FC)
    }
    Box(
        Modifier
            .fillMaxSize()
            .background(Brush.verticalGradient(listOf(base, mid, bottom)))
            .background(Brush.radialGradient(listOf(glow, Color.Transparent), center = Offset(120f, 220f), radius = 900f)),
    ) {
        CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurface) {
            content()
        }
    }
}

@Composable
internal fun FrostedPanel(
    modifier: Modifier = Modifier,
    onClick: (() -> Unit)? = null,
    content: @Composable () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    val fill = colors.surfaceContainerHigh.copy(alpha = if (isSystemInDarkTheme()) 0.79f else 0.86f)
    val border = BorderStroke(1.dp, Wire)
    // Panels are sized by their content; track the realised height so the
    // silhouette follows the r = clamp(0.22 * height, 6.dp, 24.dp) rule.
    // onSizeChanged reports raw pixels, so convert with toDp(); using
    // `it.height.dp` would treat pixels as dp and pin the radius at the max.
    val density = LocalDensity.current
    var panelHeight by remember { mutableStateOf(48.dp) }
    val shape = framedShape(panelHeight)
    val heightTracker = Modifier.onSizeChanged {
        panelHeight = with(density) { it.height.toDp() }
    }
    if (onClick == null) {
        Surface(
            modifier = modifier.then(heightTracker),
            shape = shape,
            color = fill,
            border = border,
            content = content,
        )
    } else {
        Surface(
            onClick = onClick,
            modifier = modifier.heightIn(min = 48.dp).then(heightTracker),
            shape = shape,
            color = fill,
            border = border,
            content = content,
        )
    }
}

@Composable
internal fun InsetGroup(
    modifier: Modifier = Modifier,
    title: String? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (title != null) {
            Text(
                title,
                modifier = Modifier.padding(horizontal = 12.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.labelSmall,
            )
        }
        FrostedPanel(Modifier.fillMaxWidth()) {
            Column(content = content)
        }
    }
}

@Composable
internal fun CoreSystemIcon(appId: String, modifier: Modifier = Modifier) {
    val key = appId.removeSuffix(".desktop").lowercase()
    Canvas(modifier = modifier.fillMaxSize().clip(AppIconShape)) {
        val w = size.width
        val h = size.height
        val cx = w / 2f
        val cy = h / 2f
        when (key) {
            "safari", "browser" -> {
                drawRect(Brush.verticalGradient(listOf(Color(0xFFF9FBFF), Color(0xFFE7EEF7))))
                val dialR = w * 0.36f
                drawCircle(
                    brush = Brush.radialGradient(listOf(Color(0xFF42B6FF), Color(0xFF007AFF)), center = Offset(cx, cy), radius = dialR),
                    radius = dialR,
                    center = Offset(cx, cy),
                )
                for (i in 0 until 24) {
                    val rad = Math.toRadians((i * 15).toDouble())
                    val inner = if (i % 2 == 0) dialR * 0.72f else dialR * 0.82f
                    drawLine(
                        Color.White.copy(alpha = 0.75f),
                        Offset(cx + inner * cos(rad).toFloat(), cy + inner * sin(rad).toFloat()),
                        Offset(cx + dialR * 0.92f * cos(rad).toFloat(), cy + dialR * 0.92f * sin(rad).toFloat()),
                        strokeWidth = w * 0.018f,
                    )
                }
                val redNeedle = Path().apply {
                    moveTo(cx + dialR * 0.56f, cy - dialR * 0.56f)
                    lineTo(cx + dialR * 0.14f, cy + dialR * 0.14f)
                    lineTo(cx - dialR * 0.14f, cy - dialR * 0.14f)
                    close()
                }
                val whiteNeedle = Path().apply {
                    moveTo(cx - dialR * 0.56f, cy + dialR * 0.56f)
                    lineTo(cx - dialR * 0.14f, cy - dialR * 0.14f)
                    lineTo(cx + dialR * 0.14f, cy + dialR * 0.14f)
                    close()
                }
                drawPath(redNeedle, Color(0xFFFF3B30))
                drawPath(whiteNeedle, Color.White)
            }
            "files" -> {
                drawRect(Brush.verticalGradient(listOf(Color(0xFFF6F9FD), Color(0xFFE1E8F2))))
                val tabPath = Path().apply {
                    moveTo(w * 0.18f, h * 0.36f)
                    lineTo(w * 0.18f, h * 0.27f)
                    lineTo(w * 0.42f, h * 0.27f)
                    lineTo(w * 0.49f, h * 0.34f)
                    lineTo(w * 0.82f, h * 0.34f)
                    lineTo(w * 0.82f, h * 0.38f)
                    close()
                }
                drawPath(tabPath, Color(0xFF0A84FF))
                drawRoundRect(
                    brush = Brush.verticalGradient(listOf(Color(0xFF56CCF2), Color(0xFF007AFF))),
                    topLeft = Offset(w * 0.16f, h * 0.34f),
                    size = Size(w * 0.68f, h * 0.42f),
                    cornerRadius = CornerRadius(w * 0.09f, w * 0.09f),
                )
            }
            "terminal" -> {
                drawRect(Brush.verticalGradient(listOf(Color(0xFF232832), Color(0xFF12161E))))
                val stroke = w * 0.085f
                val chevron = Path().apply {
                    moveTo(w * 0.24f, h * 0.34f)
                    lineTo(w * 0.44f, h * 0.50f)
                    lineTo(w * 0.24f, h * 0.66f)
                }
                drawPath(chevron, Color(0xFF6FD9C9), style = Stroke(stroke, cap = StrokeCap.Round, join = StrokeJoin.Round))
                drawLine(Color.White, Offset(w * 0.50f, h * 0.66f), Offset(w * 0.74f, h * 0.66f), strokeWidth = stroke, cap = StrokeCap.Round)
            }
            "activity" -> {
                drawRect(Brush.verticalGradient(listOf(Color(0xFF1B232D), Color(0xFF10151C))))
                val pulse = Path().apply {
                    moveTo(w * 0.14f, cy)
                    lineTo(w * 0.30f, cy)
                    lineTo(w * 0.41f, h * 0.28f)
                    lineTo(w * 0.54f, h * 0.72f)
                    lineTo(w * 0.66f, h * 0.38f)
                    lineTo(w * 0.74f, cy)
                    lineTo(w * 0.86f, cy)
                }
                drawPath(pulse, Color(0xFF30D158), style = Stroke(w * 0.08f, cap = StrokeCap.Round, join = StrokeJoin.Round))
            }
            "appstore" -> {
                drawRect(Brush.verticalGradient(listOf(Color(0xFF28C3FF), Color(0xFF0066EE))))
                val stroke = w * 0.085f
                drawLine(Color.White, Offset(w * 0.50f, h * 0.24f), Offset(w * 0.28f, h * 0.72f), strokeWidth = stroke, cap = StrokeCap.Round)
                drawLine(Color.White, Offset(w * 0.50f, h * 0.24f), Offset(w * 0.72f, h * 0.72f), strokeWidth = stroke, cap = StrokeCap.Round)
                drawLine(Color.White, Offset(w * 0.24f, h * 0.59f), Offset(w * 0.76f, h * 0.59f), strokeWidth = stroke, cap = StrokeCap.Round)
            }
            "settings" -> {
                drawRect(Brush.verticalGradient(listOf(Color(0xFF8E8E93), Color(0xFF48484A))))
                drawCircle(Color(0xFFD1D1D6), radius = w * 0.26f, center = Offset(cx, cy), style = Stroke(w * 0.10f))
                for (i in 0 until 8) {
                    val rad = Math.toRadians((i * 45).toDouble())
                    drawLine(
                        Color(0xFFE5E5EA),
                        Offset(cx + w * 0.24f * cos(rad).toFloat(), cy + w * 0.24f * sin(rad).toFloat()),
                        Offset(cx + w * 0.36f * cos(rad).toFloat(), cy + w * 0.36f * sin(rad).toFloat()),
                        strokeWidth = w * 0.11f,
                        cap = StrokeCap.Round,
                    )
                }
                drawCircle(Color(0xFF2C2C2E), radius = w * 0.11f, center = Offset(cx, cy))
            }
            "hosts" -> {
                drawRect(Brush.verticalGradient(listOf(Color(0xFF1F6FEB), Color(0xFF0E4A43))))
                drawCircle(Color.White.copy(alpha = 0.85f), radius = w * 0.28f, center = Offset(cx, cy), style = Stroke(w * 0.055f))
                drawCircle(Color(0xFF6FD9C9), radius = w * 0.09f, center = Offset(cx, h * 0.26f))
                drawCircle(Color(0xFFB4C4FF), radius = w * 0.09f, center = Offset(w * 0.28f, h * 0.66f))
                drawCircle(Color.White, radius = w * 0.09f, center = Offset(w * 0.72f, h * 0.66f))
            }
            "notes" -> {
                drawRect(Color(0xFFFFFDF8))
                drawRect(Brush.verticalGradient(listOf(Color(0xFFFFD60A), Color(0xFFF5B700))), size = Size(w, h * 0.28f))
                for (row in 1..3) {
                    val y = h * (0.28f + row * 0.18f)
                    drawLine(Color(0xFFD2D8E0), Offset(w * 0.14f, y), Offset(w * 0.86f, y), strokeWidth = w * 0.025f)
                }
            }
            "calculator" -> {
                drawRect(Color(0xFF1C1C1E))
                val r = w * 0.10f
                drawCircle(Color(0xFFA5A5A5), radius = r, center = Offset(w * 0.34f, h * 0.36f))
                drawCircle(Color(0xFF505050), radius = r, center = Offset(w * 0.66f, h * 0.36f))
                drawCircle(Color(0xFF505050), radius = r, center = Offset(w * 0.34f, h * 0.66f))
                drawCircle(Color(0xFFFF9F0A), radius = r, center = Offset(w * 0.66f, h * 0.66f))
            }
            "t3code", "t3-code" -> {
                drawRect(Brush.verticalGradient(listOf(Color(0xFF1A222C), Color(0xFF0E141B))))
                val s = w * 0.085f
                // Stylized "T3" geometric mark in crisp white + Kairo teal.
                drawLine(Color.White, Offset(w * 0.22f, h * 0.32f), Offset(w * 0.50f, h * 0.32f), strokeWidth = s, cap = StrokeCap.Round)
                drawLine(Color.White, Offset(w * 0.36f, h * 0.32f), Offset(w * 0.36f, h * 0.70f), strokeWidth = s, cap = StrokeCap.Round)
                drawLine(Color(0xFF6FD9C9), Offset(w * 0.56f, h * 0.32f), Offset(w * 0.76f, h * 0.32f), strokeWidth = s, cap = StrokeCap.Round)
                drawLine(Color(0xFF6FD9C9), Offset(w * 0.76f, h * 0.32f), Offset(w * 0.60f, h * 0.50f), strokeWidth = s, cap = StrokeCap.Round)
                drawLine(Color(0xFF6FD9C9), Offset(w * 0.60f, h * 0.50f), Offset(w * 0.76f, h * 0.66f), strokeWidth = s, cap = StrokeCap.Round)
                drawLine(Color(0xFF6FD9C9), Offset(w * 0.56f, h * 0.70f), Offset(w * 0.76f, h * 0.70f), strokeWidth = s, cap = StrokeCap.Round)
            }
            else -> {
                drawRect(Brush.verticalGradient(listOf(Color(0xFF2873BB), Color(0xFF1A3A64))))
                drawCircle(Color.White.copy(alpha = 0.24f), radius = w * 0.26f, center = Offset(cx, cy))
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ShellTopBar(
    title: String,
    onBack: () -> Unit,
    actions: @Composable RowScope.() -> Unit = {},
) {
    TopAppBar(
        title = {
            Text(title, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        },
        navigationIcon = {
            IconButton(onClick = onBack) {
                Icon(Icons.Rounded.ChevronLeft, contentDescription = "Back", tint = MaterialTheme.colorScheme.primary)
            }
        },
        actions = actions,
        windowInsets = WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal),
        colors = TopAppBarDefaults.topAppBarColors(containerColor = Color.Transparent),
    )
}

internal data class HostPlatform(val label: String, val icon: ImageVector)

internal fun hostPlatform(profile: FfiSystemProfile?): HostPlatform {
    val family = profile?.osFamily.orEmpty().trim().lowercase()
    val name = profile?.osName.orEmpty().trim().lowercase()
    val packageManager = profile?.packageManager.orEmpty().trim().lowercase()
    val serviceManager = profile?.serviceManager.orEmpty().trim().lowercase()

    return when {
        family == "windows" || name.startsWith("windows") ->
            HostPlatform("Windows", Icons.Rounded.DesktopWindows)
        family in setOf("macos", "darwin", "mac", "osx") || name.startsWith("macos") ||
            name.startsWith("mac os") ->
            HostPlatform("macOS", Icons.Rounded.LaptopMac)
        family == "linux" || name == "linux" -> HostPlatform("Linux", Icons.Rounded.Terminal)
        packageManager == "winget" || serviceManager == "scm" ->
            HostPlatform("Windows", Icons.Rounded.DesktopWindows)
        serviceManager == "launchd" -> HostPlatform("macOS", Icons.Rounded.LaptopMac)
        serviceManager in setOf("systemd", "openrc") ||
            packageManager in setOf("apt", "dnf", "pacman", "zypper", "apk") ->
            HostPlatform("Linux", Icons.Rounded.Terminal)
        packageManager == "brew" -> HostPlatform("macOS", Icons.Rounded.LaptopMac)
        else -> HostPlatform("Remote Host", Icons.Rounded.Dns)
    }
}
