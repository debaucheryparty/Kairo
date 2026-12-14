package dev.kairo.mobile.ui.theme

import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Computer
import androidx.compose.material.icons.rounded.DesktopWindows
import androidx.compose.material.icons.rounded.Dns
import androidx.compose.material.icons.rounded.LaptopMac
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.style.TextOverflow
import uniffi.kairo_client_ffi.FfiSystemProfile

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun KairoTopBar(
    title: String,
    onBack: (() -> Unit)? = null,
    actions: @Composable RowScope.() -> Unit = {},
) {
    TopAppBar(
        title = {
            Text(
                text = title,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        },
        navigationIcon = {
            if (onBack != null) {
                IconButton(onClick = onBack) {
                    Icon(
                        imageVector = Icons.AutoMirrored.Rounded.ArrowBack,
                        contentDescription = "Navigate back",
                    )
                }
            }
        },
        actions = actions,
        windowInsets = WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal),
        colors = TopAppBarDefaults.topAppBarColors(
            containerColor = MaterialTheme.colorScheme.surface,
        ),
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
        profile == null -> HostPlatform("Host", Icons.Rounded.Dns)
        else -> HostPlatform("Remote Host", Icons.Rounded.Computer)
    }
}
