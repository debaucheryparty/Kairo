package dev.kairo.mobile.ui.theme

import androidx.compose.foundation.BorderStroke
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
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.kairo_client_ffi.FfiSystemProfile

internal val ShellSquircle = RoundedCornerShape(22.dp)

@Composable
internal fun ShellWallpaper(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val base = if (dark) Color(0xFF101A2D) else Color(0xFFE9EFF9)
    val light = if (dark) Color(0xFF164254) else Color(0xFFC1EBE6)
    val accent = if (dark) Color(0xFF30254D) else Color(0xFFE5D7F5)
    Box(
        Modifier
            .fillMaxSize()
            .background(Brush.linearGradient(listOf(base, accent, base)))
            .background(Brush.radialGradient(listOf(light, Color.Transparent), center = Offset.Zero)),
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
                style = MaterialTheme.typography.labelLarge,
            )
        }
        FrostedPanel(Modifier.fillMaxWidth()) {
            Column(content = content)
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
