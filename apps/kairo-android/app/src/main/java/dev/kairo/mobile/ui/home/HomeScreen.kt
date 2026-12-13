package dev.kairo.mobile.ui.home

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Computer
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material.icons.rounded.ExpandLess
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.Memory
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material.icons.rounded.Notifications
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.PowerSettingsNew
import androidx.compose.material.icons.rounded.PushPin
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material.icons.rounded.SkipPrevious
import androidx.compose.material.icons.rounded.Speed
import androidx.compose.material.icons.rounded.SwapHoriz
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material.icons.rounded.Timeline
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material.icons.rounded.WifiOff
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.kairo.mobile.core.ConnectionState
import dev.kairo.mobile.core.KairoRepository
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.kairo_client_ffi.FfiLinuxApp
import uniffi.kairo_client_ffi.FfiMediaPlayerInfo
import uniffi.kairo_client_ffi.FfiNotificationInfo
import uniffi.kairo_client_ffi.FfiRemoteSurface
import uniffi.kairo_client_ffi.FfiSystemMetrics
import uniffi.kairo_client_ffi.FfiSystemProfile
import java.util.Locale
import kotlin.math.ceil
import kotlin.math.max

/**
 * Kairo mobile home — a Launcher3-inspired surface for a remote Linux host.
 *
 * Everything is drawn with Jetpack Compose + Material 3 (no WebView): a live
 * connection/telemetry pill, quick workspace launchers, a media mini player, a
 * collapsible notification tray, the pinned-app dock, the running-surface
 * multitasking switcher and a searchable all-applications drawer.
 *
 * Surface thumbnails are decoded locally from cached `raw_rgba` frames; the full
 * streaming player lives in [dev.kairo.mobile.ui.surface.RemoteSurfaceScreen].
 */
@Composable
fun HomeScreen(
    repo: KairoRepository,
    onOpenSurface: (String) -> Unit,
    onOpenOnboarding: () -> Unit,
    onOpenTerminal: () -> Unit,
    onOpenFiles: () -> Unit,
    onOpenSystem: () -> Unit,
) {
    val scope = rememberCoroutineScope()

    val connectionState by repo.connectionState.collectAsStateWithLifecycle()
    val apps by repo.apps.collectAsStateWithLifecycle()
    val surfaces by repo.surfaces.collectAsStateWithLifecycle()
    val metrics by repo.metrics.collectAsStateWithLifecycle()
    val notifications by repo.notifications.collectAsStateWithLifecycle()
    val mediaPlayers by repo.mediaPlayers.collectAsStateWithLifecycle()
    val pinnedAppIds by repo.pinnedAppIds.collectAsStateWithLifecycle()
    val snapshots by repo.latestSnapshotBySurface.collectAsStateWithLifecycle()

    var query by rememberSaveable { mutableStateOf("") }
    var trayExpanded by rememberSaveable { mutableStateOf(false) }
    var launchingAppId by remember { mutableStateOf<String?>(null) }
    var errorMessage by remember { mutableStateOf<String?>(null) }

    val connected = connectionState as? ConnectionState.Connected
    val handshake = connected?.handshake
    val profile = handshake?.systemProfile

    val orderedApps = remember(apps) { apps.sortedBy { it.name.lowercase(Locale.US) } }
    val pinnedApps = remember(orderedApps, pinnedAppIds) { orderedApps.filter { it.appId in pinnedAppIds } }
    val filteredApps = remember(orderedApps, query) {
        val needle = query.trim()
        if (needle.isEmpty()) {
            orderedApps
        } else {
            orderedApps.filter { app ->
                app.name.contains(needle, ignoreCase = true) ||
                    app.genericName.contains(needle, ignoreCase = true) ||
                    app.comment.contains(needle, ignoreCase = true) ||
                    app.appId.contains(needle, ignoreCase = true) ||
                    app.exec.contains(needle, ignoreCase = true) ||
                    app.categories.any { it.contains(needle, ignoreCase = true) }
            }
        }
    }

    fun report(error: Throwable) {
        errorMessage = error.shortMessage()
    }

    LaunchedEffect(connected != null) {
        if (connected == null) return@LaunchedEffect
        runCatching { repo.refreshHomeData() }.onFailure(::report)
    }

    val refresh: () -> Unit = {
        scope.launch { runCatching { repo.refreshHomeData() }.onFailure(::report) }
    }

    val disconnect: () -> Unit = {
        scope.launch {
            runCatching { repo.disconnect() }.onFailure(::report)
            onOpenOnboarding()
        }
    }

    val launchApp: (FfiLinuxApp) -> Unit = { app ->
        if (launchingAppId == null) {
            scope.launch {
                launchingAppId = app.appId
                runCatching { repo.launchApp(app.appId, app.exec) }
                    .onSuccess { result ->
                        val surfaceId = result.surfaceId.takeIf { it.isNotBlank() }
                            ?: runCatching {
                                repo.listSurfaces().firstOrNull { it.appId == app.appId }?.surfaceId
                            }.getOrNull()
                        if (surfaceId != null) {
                            onOpenSurface(surfaceId)
                        } else {
                            errorMessage = "${app.name} started, but the host reported no surface."
                        }
                    }
                    .onFailure(::report)
                launchingAppId = null
            }
        }
    }

    val togglePin: (String) -> Unit = { appId ->
        scope.launch { runCatching { repo.togglePinnedApp(appId) }.onFailure(::report) }
    }

    val openSurface: (FfiRemoteSurface) -> Unit = { surface ->
        scope.launch {
            runCatching { repo.focusSurface(surface.surfaceId) }.onFailure(::report)
            onOpenSurface(surface.surfaceId)
        }
    }

    val closeSurface: (String) -> Unit = { surfaceId ->
        scope.launch { runCatching { repo.closeSurface(surfaceId) }.onFailure(::report) }
    }

    val dismissNotification: (String) -> Unit = { id ->
        scope.launch { runCatching { repo.closeNotification(id) }.onFailure(::report) }
    }

    val mediaControl: (String, String) -> Unit = { playerId, action ->
        scope.launch { runCatching { repo.mediaControl(playerId, action) }.onFailure(::report) }
    }

    // Decode the newest cached RGBA frame for each surface into a thumbnail.
    // The snapshot record type belongs to the repository, so it is only ever
    // accessed here where its type is inferred from the StateFlow.
    val previewFor: @Composable (String) -> ImageBitmap? = { surfaceId ->
        val frame = snapshots[surfaceId]
        val preview by produceState<ImageBitmap?>(initialValue = null, frame) {
            value = withContext(Dispatchers.Default) {
                frame?.let {
                    decodeRgbaPreview(
                        codec = it.codec,
                        width = it.width.toLong(),
                        height = it.height.toLong(),
                        bytes = it.data,
                    )
                }
            }
        }
        preview
    }

    val frameLabelFor: (String) -> String? = { surfaceId ->
        snapshots[surfaceId]?.let { "${it.width}×${it.height} · ${it.codec}" }
    }

    LazyVerticalGrid(
        columns = GridCells.Adaptive(minSize = 88.dp),
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 16.dp, top = 12.dp, end = 16.dp, bottom = 28.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(span = { GridItemSpan(maxLineSpan) }) {
            BrandHeader(connected = connected != null, appCount = orderedApps.size)
        }

        item(span = { GridItemSpan(maxLineSpan) }) {
            ConnectionTelemetryCard(
                connected = connected != null,
                hostName = connected?.profile?.name,
                endpoint = connected?.profile?.endpoint,
                profile = profile,
                agentId = handshake?.agentId,
                metrics = metrics,
                onRefresh = refresh,
                onDisconnect = disconnect,
                onConnect = onOpenOnboarding,
            )
        }

        item(span = { GridItemSpan(maxLineSpan) }) {
            QuickWorkspaceRow(
                onOpenTerminal = onOpenTerminal,
                onOpenFiles = onOpenFiles,
                onOpenSystem = onOpenSystem,
                onOpenOnboarding = onOpenOnboarding,
            )
        }

        errorMessage?.let { message ->
            item(span = { GridItemSpan(maxLineSpan) }) {
                ErrorBanner(message = message, onDismiss = { errorMessage = null })
            }
        }

        if (mediaPlayers.isNotEmpty()) {
            item(span = { GridItemSpan(maxLineSpan) }) {
                MediaSection(players = mediaPlayers, onControl = mediaControl)
            }
        }

        if (notifications.isNotEmpty()) {
            item(span = { GridItemSpan(maxLineSpan) }) {
                NotificationTray(
                    notifications = notifications,
                    expanded = trayExpanded,
                    onToggle = { trayExpanded = !trayExpanded },
                    onDismiss = dismissNotification,
                )
            }
        }

        item(span = { GridItemSpan(maxLineSpan) }) {
            PinnedDock(
                apps = pinnedApps,
                launchingAppId = launchingAppId,
                onLaunch = launchApp,
                onTogglePin = togglePin,
            )
        }

        item(span = { GridItemSpan(maxLineSpan) }) {
            SurfaceSwitcher(
                surfaces = surfaces,
                previewFor = previewFor,
                frameLabelFor = frameLabelFor,
                onOpen = openSurface,
                onClose = closeSurface,
            )
        }

        item(span = { GridItemSpan(maxLineSpan) }) {
            DrawerHeader(
                query = query,
                onQueryChange = { query = it },
                totalApps = orderedApps.size,
                shownApps = filteredApps.size,
            )
        }

        if (filteredApps.isEmpty()) {
            item(span = { GridItemSpan(maxLineSpan) }) {
                EmptyApps(query = query, hasApps = orderedApps.isNotEmpty())
            }
        } else {
            items(items = filteredApps, span = { GridItemSpan(1) }) { app ->
                AppGridCell(
                    app = app,
                    pinned = app.appId in pinnedAppIds,
                    launching = launchingAppId == app.appId,
                    onLaunch = { launchApp(app) },
                    onTogglePin = { togglePin(app.appId) },
                )
            }
        }

        item(span = { GridItemSpan(maxLineSpan) }) {
            Text(
                text = "Long-press an app to pin it · tap to launch on the host",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = 4.dp, bottom = 8.dp),
            )
        }
    }
}

// ---------------------------------------------------------------------------
// Header & connection telemetry
// ---------------------------------------------------------------------------

@Composable
private fun BrandHeader(connected: Boolean, appCount: Int) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 4.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = "Kairo",
                style = MaterialTheme.typography.headlineSmall,
                fontWeight = FontWeight.Bold,
            )
            Text(
                text = if (appCount > 0) "$appCount host applications" else "Mobile Linux workspace",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Icon(
            imageVector = if (connected) Icons.Rounded.Wifi else Icons.Rounded.WifiOff,
            contentDescription = if (connected) "Connected" else "Disconnected",
            tint = if (connected) {
                MaterialTheme.colorScheme.primary
            } else {
                MaterialTheme.colorScheme.onSurfaceVariant
            },
        )
    }
}

@Composable
private fun ConnectionTelemetryCard(
    connected: Boolean,
    hostName: String?,
    endpoint: String?,
    profile: FfiSystemProfile?,
    agentId: String?,
    metrics: FfiSystemMetrics?,
    onRefresh: () -> Unit,
    onDisconnect: () -> Unit,
    onConnect: () -> Unit,
) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(24.dp),
        color = MaterialTheme.colorScheme.surfaceContainer,
        tonalElevation = 2.dp,
    ) {
        Column(
            modifier = Modifier.padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Box(
                    modifier = Modifier
                        .size(42.dp)
                        .background(
                            brush = Brush.linearGradient(
                                listOf(
                                    MaterialTheme.colorScheme.primary,
                                    MaterialTheme.colorScheme.secondary,
                                ),
                            ),
                            shape = RoundedCornerShape(13.dp),
                        ),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.Rounded.Computer,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onPrimary,
                    )
                }

                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = if (connected) hostLabel(hostName, profile) else "No host connected",
                        style = MaterialTheme.typography.titleMedium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        text = if (connected) hostSubtitle(profile, agentId, endpoint) else "Pick a Linux host to stream from",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }

                ConnectionStatusDot(connected = connected)

                if (connected) {
                    IconButton(onClick = onRefresh) {
                        Icon(Icons.Rounded.Refresh, contentDescription = "Refresh host telemetry")
                    }
                    IconButton(onClick = onDisconnect) {
                        Icon(
                            Icons.Rounded.PowerSettingsNew,
                            contentDescription = "Disconnect from host",
                            tint = MaterialTheme.colorScheme.error,
                        )
                    }
                }
            }

            if (connected && metrics != null) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    MetricPill(
                        icon = Icons.Rounded.Speed,
                        label = "CPU",
                        value = formatPercent(metrics.cpuUsagePercent),
                        progress = (metrics.cpuUsagePercent / 100f).coerceIn(0f, 1f),
                    )
                    MetricPill(
                        icon = Icons.Rounded.Memory,
                        label = "RAM",
                        value = "${formatBytes(metrics.memoryUsedBytes)} / ${formatBytes(metrics.memoryTotalBytes)}",
                        progress = memoryFraction(metrics),
                    )
                    MetricPill(
                        icon = Icons.Rounded.Timeline,
                        label = "Load 1m",
                        value = formatLoad(metrics.load1m),
                    )
                    MetricPill(
                        icon = Icons.Rounded.Timeline,
                        label = "Uptime",
                        value = formatUptime(metrics.uptimeSeconds),
                    )
                }
            }

            if (!connected) {
                FilledTonalButton(onClick = onConnect) {
                    Icon(Icons.Rounded.SwapHoriz, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Connect to a host")
                }
            }
        }
    }
}

@Composable
private fun ConnectionStatusDot(connected: Boolean) {
    Box(
        modifier = Modifier
            .size(9.dp)
            .background(
                color = if (connected) {
                    MaterialTheme.colorScheme.primary
                } else {
                    MaterialTheme.colorScheme.error
                },
                shape = CircleShape,
            ),
    )
}

@Composable
private fun MetricPill(
    icon: ImageVector,
    label: String,
    value: String,
    progress: Float? = null,
) {
    Surface(
        shape = RoundedCornerShape(14.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
    ) {
        Column(
            modifier = Modifier
                .width(118.dp)
                .padding(horizontal = 10.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Icon(
                    imageVector = icon,
                    contentDescription = null,
                    modifier = Modifier.size(13.dp),
                    tint = MaterialTheme.colorScheme.primary,
                )
                Text(
                    text = label,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Text(
                text = value,
                style = MaterialTheme.typography.labelLarge,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (progress != null) {
                LinearProgressIndicator(
                    progress = { progress },
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(3.dp),
                )
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Quick workspace launch
// ---------------------------------------------------------------------------

@Composable
private fun QuickWorkspaceRow(
    onOpenTerminal: () -> Unit,
    onOpenFiles: () -> Unit,
    onOpenSystem: () -> Unit,
    onOpenOnboarding: () -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        QuickLaunchTile(
            icon = Icons.Rounded.Terminal,
            label = "Terminal",
            onClick = onOpenTerminal,
            modifier = Modifier.weight(1f),
        )
        QuickLaunchTile(
            icon = Icons.Rounded.Folder,
            label = "Files",
            onClick = onOpenFiles,
            modifier = Modifier.weight(1f),
        )
        QuickLaunchTile(
            icon = Icons.Rounded.Settings,
            label = "System",
            onClick = onOpenSystem,
            modifier = Modifier.weight(1f),
        )
        QuickLaunchTile(
            icon = Icons.Rounded.SwapHoriz,
            label = "Host",
            onClick = onOpenOnboarding,
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
private fun QuickLaunchTile(
    icon: ImageVector,
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(18.dp),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        tonalElevation = 1.dp,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clickable(onClick = onClick)
                .padding(vertical = 12.dp, horizontal = 8.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.primary,
                modifier = Modifier.size(22.dp),
            )
            Text(
                text = label,
                style = MaterialTheme.typography.labelMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

// ---------------------------------------------------------------------------
// Media mini player
// ---------------------------------------------------------------------------

@Composable
private fun MediaSection(
    players: List<FfiMediaPlayerInfo>,
    onControl: (String, String) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionHeader(
            icon = Icons.Rounded.MusicNote,
            title = "Now playing",
            trailing = if (players.size > 1) "${players.size} players" else null,
        )
        LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            items(items = players) { player ->
                MediaPlayerCard(player = player, onControl = onControl)
            }
        }
    }
}

@Composable
private fun MediaPlayerCard(
    player: FfiMediaPlayerInfo,
    onControl: (String, String) -> Unit,
) {
    val playing = player.status.equals("playing", ignoreCase = true)

    Surface(
        modifier = Modifier.width(292.dp),
        shape = RoundedCornerShape(20.dp),
        color = MaterialTheme.colorScheme.surfaceContainer,
        tonalElevation = 2.dp,
    ) {
        Column(
            modifier = Modifier.padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Box(
                    modifier = Modifier
                        .size(46.dp)
                        .background(
                            brush = Brush.linearGradient(
                                listOf(
                                    MaterialTheme.colorScheme.tertiary,
                                    MaterialTheme.colorScheme.secondary,
                                ),
                            ),
                            shape = RoundedCornerShape(14.dp),
                        ),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.Rounded.MusicNote,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onTertiary,
                    )
                }
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = player.title.ifBlank { "Unknown track" },
                        style = MaterialTheme.typography.titleSmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        text = listOf(player.artist, player.album)
                            .filter { it.isNotBlank() }
                            .joinToString(" · ")
                            .ifBlank { player.playerName },
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Surface(
                    shape = CircleShape,
                    color = if (playing) {
                        MaterialTheme.colorScheme.primaryContainer
                    } else {
                        MaterialTheme.colorScheme.surfaceContainerHighest
                    },
                ) {
                    Text(
                        text = player.status.ifBlank { "idle" }.uppercase(Locale.US),
                        style = MaterialTheme.typography.labelSmall,
                        color = if (playing) {
                            MaterialTheme.colorScheme.onPrimaryContainer
                        } else {
                            MaterialTheme.colorScheme.onSurfaceVariant
                        },
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp),
                    )
                }
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                IconButton(onClick = { onControl(player.playerId, "previous") }) {
                    Icon(Icons.Rounded.SkipPrevious, contentDescription = "Previous track")
                }
                IconButton(
                    onClick = { onControl(player.playerId, if (playing) "pause" else "play") },
                ) {
                    Icon(
                        imageVector = if (playing) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
                        contentDescription = if (playing) "Pause" else "Play",
                        tint = MaterialTheme.colorScheme.primary,
                    )
                }
                IconButton(onClick = { onControl(player.playerId, "next") }) {
                    Icon(Icons.Rounded.SkipNext, contentDescription = "Next track")
                }
                Spacer(modifier = Modifier.weight(1f))
                Text(
                    text = player.playerName,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Notification tray
// ---------------------------------------------------------------------------

@Composable
private fun NotificationTray(
    notifications: List<FfiNotificationInfo>,
    expanded: Boolean,
    onToggle: () -> Unit,
    onDismiss: (String) -> Unit,
) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(20.dp),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        tonalElevation = 1.dp,
    ) {
        Column(modifier = Modifier.animateContentSize()) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable(onClick = onToggle)
                    .padding(horizontal = 14.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Icon(
                    imageVector = Icons.Rounded.Notifications,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.size(20.dp),
                )
                Text(
                    text = "Notifications",
                    style = MaterialTheme.typography.titleSmall,
                    modifier = Modifier.weight(1f),
                )
                Surface(
                    shape = CircleShape,
                    color = MaterialTheme.colorScheme.primaryContainer,
                ) {
                    Text(
                        text = notifications.size.toString(),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onPrimaryContainer,
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
                    )
                }
                Icon(
                    imageVector = if (expanded) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                    contentDescription = if (expanded) "Collapse notifications" else "Expand notifications",
                )
            }

            if (!expanded) {
                val latest = notifications.first()
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(start = 14.dp, end = 14.dp, bottom = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        text = "${latest.appName}: ${latest.summary}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    Text(
                        text = "Show all",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.primary,
                    )
                }
            }

            AnimatedVisibility(visible = expanded) {
                Column(
                    modifier = Modifier.padding(start = 12.dp, end = 12.dp, bottom = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    notifications.forEach { notification ->
                        NotificationCard(
                            notification = notification,
                            onDismiss = { onDismiss(notification.id) },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun NotificationCard(
    notification: FfiNotificationInfo,
    onDismiss: () -> Unit,
) {
    val accent = when (notification.urgency.lowercase(Locale.US)) {
        "critical" -> MaterialTheme.colorScheme.error
        "low" -> MaterialTheme.colorScheme.outline
        else -> MaterialTheme.colorScheme.primary
    }

    Surface(
        shape = RoundedCornerShape(14.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(start = 12.dp, end = 4.dp, top = 10.dp, bottom = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Box(
                modifier = Modifier
                    .width(4.dp)
                    .height(34.dp)
                    .background(color = accent, shape = CircleShape),
            )
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = notification.appName,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Text(
                    text = notification.summary.ifBlank { "Notification" },
                    style = MaterialTheme.typography.bodyMedium,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                if (notification.body.isNotBlank()) {
                    Text(
                        text = notification.body,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            IconButton(onClick = onDismiss, modifier = Modifier.size(32.dp)) {
                Icon(
                    imageVector = Icons.Rounded.Close,
                    contentDescription = "Dismiss ${notification.appName} notification",
                    modifier = Modifier.size(16.dp),
                )
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Pinned dock
// ---------------------------------------------------------------------------

@Composable
private fun PinnedDock(
    apps: List<FfiLinuxApp>,
    launchingAppId: String?,
    onLaunch: (FfiLinuxApp) -> Unit,
    onTogglePin: (String) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionHeader(
            icon = Icons.Rounded.PushPin,
            title = "Pinned",
            trailing = if (apps.isEmpty()) null else "${apps.size}",
        )
        if (apps.isEmpty()) {
            Surface(
                shape = RoundedCornerShape(18.dp),
                color = MaterialTheme.colorScheme.surfaceContainerLow,
            ) {
                Text(
                    text = "Pin your most used host apps and they stay on this dock.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
                )
            }
        } else {
            Surface(
                shape = RoundedCornerShape(20.dp),
                color = MaterialTheme.colorScheme.surfaceContainer,
                tonalElevation = 2.dp,
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .horizontalScroll(rememberScrollState())
                        .padding(horizontal = 10.dp, vertical = 10.dp),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    apps.forEach { app ->
                        PinnedAppButton(
                            app = app,
                            launching = launchingAppId == app.appId,
                            onLaunch = { onLaunch(app) },
                            onUnpin = { onTogglePin(app.appId) },
                        )
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun PinnedAppButton(
    app: FfiLinuxApp,
    launching: Boolean,
    onLaunch: () -> Unit,
    onUnpin: () -> Unit,
) {
    Column(
        modifier = Modifier
            .width(64.dp)
            .clip(RoundedCornerShape(16.dp))
            .combinedClickable(onClick = onLaunch, onLongClick = onUnpin)
            .padding(vertical = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Box(modifier = Modifier.size(44.dp)) {
            AppIcon(app = app, modifier = Modifier.fillMaxSize())
            if (launching) {
                Box(
                    modifier = Modifier
                        .matchParentSize()
                        .clip(RoundedCornerShape(14.dp))
                        .background(Color.Black.copy(alpha = 0.45f)),
                    contentAlignment = Alignment.Center,
                ) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(18.dp),
                        strokeWidth = 2.dp,
                        color = Color.White,
                    )
                }
            }
        }
        Text(
            text = app.name,
            style = MaterialTheme.typography.labelSmall,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.Center,
        )
    }
}

// ---------------------------------------------------------------------------
// Running surfaces / multitasking switcher
// ---------------------------------------------------------------------------

@Composable
private fun SurfaceSwitcher(
    surfaces: List<FfiRemoteSurface>,
    previewFor: @Composable (String) -> ImageBitmap?,
    frameLabelFor: (String) -> String?,
    onOpen: (FfiRemoteSurface) -> Unit,
    onClose: (String) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionHeader(
            icon = Icons.Rounded.Computer,
            title = "Running surfaces",
            trailing = if (surfaces.isEmpty()) null else "${surfaces.size}",
        )
        if (surfaces.isEmpty()) {
            Surface(
                shape = RoundedCornerShape(18.dp),
                color = MaterialTheme.colorScheme.surfaceContainerLow,
            ) {
                Text(
                    text = "No remote windows are running. Launch an app to stream a Linux surface here.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
                )
            }
        } else {
            LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                items(items = surfaces) { surface ->
                    SurfacePreviewCard(
                        surface = surface,
                        preview = previewFor(surface.surfaceId),
                        frameLabel = frameLabelFor(surface.surfaceId),
                        onOpen = { onOpen(surface) },
                        onClose = { onClose(surface.surfaceId) },
                    )
                }
            }
        }
    }
}

@Composable
private fun SurfacePreviewCard(
    surface: FfiRemoteSurface,
    preview: ImageBitmap?,
    frameLabel: String?,
    onOpen: () -> Unit,
    onClose: () -> Unit,
) {
    Surface(
        modifier = Modifier.width(204.dp),
        shape = RoundedCornerShape(20.dp),
        color = MaterialTheme.colorScheme.surfaceContainer,
        tonalElevation = 2.dp,
    ) {
        Column {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(126.dp)
                    .background(
                        brush = Brush.linearGradient(
                            listOf(
                                MaterialTheme.colorScheme.surfaceContainerHighest,
                                MaterialTheme.colorScheme.surfaceContainerLow,
                            ),
                        ),
                    )
                    .clickable(onClick = onOpen),
                contentAlignment = Alignment.Center,
            ) {
                if (preview != null) {
                    Image(
                        bitmap = preview,
                        contentDescription = "Preview of ${surface.title}",
                        modifier = Modifier.fillMaxSize(),
                        contentScale = ContentScale.Crop,
                    )
                } else {
                    InitialBadge(
                        seed = surface.appId,
                        label = surface.title,
                        modifier = Modifier.size(40.dp),
                        icon = Icons.Rounded.Computer,
                    )
                }

                Row(
                    modifier = Modifier
                        .align(Alignment.TopStart)
                        .padding(6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Surface(
                        shape = CircleShape,
                        color = Color.Black.copy(alpha = 0.45f),
                    ) {
                        Text(
                            text = surface.state.ifBlank { "live" },
                            style = MaterialTheme.typography.labelSmall,
                            color = Color.White,
                            modifier = Modifier.padding(horizontal = 7.dp, vertical = 2.dp),
                        )
                    }
                }

                IconButton(
                    onClick = onClose,
                    modifier = Modifier
                        .align(Alignment.TopEnd)
                        .padding(4.dp)
                        .size(28.dp)
                        .background(Color.Black.copy(alpha = 0.4f), CircleShape),
                ) {
                    Icon(
                        imageVector = Icons.Rounded.Close,
                        contentDescription = "Close ${surface.title}",
                        tint = Color.White,
                        modifier = Modifier.size(16.dp),
                    )
                }
            }

            Column(
                modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Text(
                    text = surface.title.ifBlank { surface.appId },
                    style = MaterialTheme.typography.titleSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = frameLabel ?: "${surface.width}×${surface.height} · ${surface.backend}",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

/** Decodes a cached `raw_rgba` frame into a downscaled thumbnail bitmap. */
private fun decodeRgbaPreview(
    codec: String,
    width: Long,
    height: Long,
    bytes: ByteArray,
    maxDimension: Int = 512,
): ImageBitmap? {
    if (!codec.equals("raw_rgba", ignoreCase = true)) return null
    if (width <= 0L || height <= 0L || maxDimension <= 0) return null
    val pixelCount = width * height
    if (pixelCount <= 0L || pixelCount > Int.MAX_VALUE / 4) return null
    if (bytes.size.toLong() < pixelCount * 4L) return null

    val step = max(1, ceil(max(width, height).toDouble() / maxDimension).toInt())
    val outWidth = (width / step).toInt().coerceAtLeast(1)
    val outHeight = (height / step).toInt().coerceAtLeast(1)
    val pixels = IntArray(outWidth * outHeight)

    val rowStride = step * width.toInt()
    var sourceRow = 0
    for (y in 0 until outHeight) {
        var sourcePixel = sourceRow
        val targetRow = y * outWidth
        for (x in 0 until outWidth) {
            val offset = sourcePixel * 4
            val r = bytes[offset].toInt() and 0xFF
            val g = bytes[offset + 1].toInt() and 0xFF
            val b = bytes[offset + 2].toInt() and 0xFF
            val a = bytes[offset + 3].toInt() and 0xFF
            pixels[targetRow + x] = (a shl 24) or (r shl 16) or (g shl 8) or b
            sourcePixel += step
        }
        sourceRow += rowStride
    }

    return runCatching {
        Bitmap.createBitmap(pixels, outWidth, outHeight, Bitmap.Config.ARGB_8888)
    }.getOrNull()?.asImageBitmap()
}

// ---------------------------------------------------------------------------
// All applications drawer
// ---------------------------------------------------------------------------

@Composable
private fun DrawerHeader(
    query: String,
    onQueryChange: (String) -> Unit,
    totalApps: Int,
    shownApps: Int,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = 4.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                text = "Applications",
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.weight(1f),
            )
            Text(
                text = if (query.isBlank()) "$totalApps" else "$shownApps / $totalApps",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        OutlinedTextField(
            value = query,
            onValueChange = onQueryChange,
            modifier = Modifier.fillMaxWidth(),
            singleLine = true,
            shape = CircleShape,
            placeholder = { Text("Search applications") },
            leadingIcon = {
                Icon(Icons.Rounded.Search, contentDescription = null, modifier = Modifier.size(18.dp))
            },
            trailingIcon = {
                if (query.isNotBlank()) {
                    IconButton(onClick = { onQueryChange("") }) {
                        Icon(
                            imageVector = Icons.Rounded.Close,
                            contentDescription = "Clear search",
                            modifier = Modifier.size(16.dp),
                        )
                    }
                }
            },
        )
    }
}

@Composable
private fun EmptyApps(query: String, hasApps: Boolean) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(18.dp),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Icon(
                imageVector = Icons.Rounded.Search,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.primary,
                modifier = Modifier.size(28.dp),
            )
            Text(
                text = when {
                    query.isNotBlank() -> "No applications match \"$query\""
                    hasApps -> "Applications are still loading"
                    else -> "No applications reported by the host yet"
                },
                style = MaterialTheme.typography.bodyMedium,
                textAlign = TextAlign.Center,
            )
            Text(
                text = "Refresh host telemetry to re-read the .desktop registry.",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
            )
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun AppGridCell(
    app: FfiLinuxApp,
    pinned: Boolean,
    launching: Boolean,
    onLaunch: () -> Unit,
    onTogglePin: () -> Unit,
) {
    Column(
        modifier = Modifier
            .clip(RoundedCornerShape(18.dp))
            .combinedClickable(onClick = onLaunch, onLongClick = onTogglePin)
            .padding(vertical = 8.dp, horizontal = 4.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(modifier = Modifier.size(52.dp)) {
            AppIcon(app = app, modifier = Modifier.fillMaxSize())

            if (launching) {
                Box(
                    modifier = Modifier
                        .matchParentSize()
                        .clip(RoundedCornerShape(14.dp))
                        .background(Color.Black.copy(alpha = 0.45f)),
                    contentAlignment = Alignment.Center,
                ) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(20.dp),
                        strokeWidth = 2.dp,
                        color = Color.White,
                    )
                }
            }

            if (pinned) {
                Box(
                    modifier = Modifier
                        .align(Alignment.TopEnd)
                        .size(16.dp)
                        .background(MaterialTheme.colorScheme.primary, CircleShape)
                        .clickable(onClick = onTogglePin),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.Rounded.PushPin,
                        contentDescription = "Unpin ${app.name}",
                        tint = MaterialTheme.colorScheme.onPrimary,
                        modifier = Modifier.size(10.dp),
                    )
                }
            }
        }

        Spacer(modifier = Modifier.height(6.dp))

        Text(
            text = app.name,
            style = MaterialTheme.typography.labelMedium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.Center,
        )
    }
}

/** Host application icon, decoded from the `.desktop` icon PNG on the agent. */
@Composable
private fun AppIcon(app: FfiLinuxApp, modifier: Modifier = Modifier) {
    val icon by produceState<ImageBitmap?>(initialValue = null, app.appId, app.iconPng.size) {
        value = if (app.iconPng.isEmpty()) {
            null
        } else {
            withContext(Dispatchers.Default) {
                runCatching {
                    BitmapFactory.decodeByteArray(app.iconPng, 0, app.iconPng.size)?.asImageBitmap()
                }.getOrNull()
            }
        }
    }

    val bitmap = icon
    if (bitmap != null) {
        Image(
            bitmap = bitmap,
            contentDescription = app.name,
            modifier = modifier.clip(RoundedCornerShape(14.dp)),
            contentScale = ContentScale.Fit,
        )
    } else {
        InitialBadge(seed = app.appId, label = app.name, modifier = modifier)
    }
}

// ---------------------------------------------------------------------------
// Shared bits
// ---------------------------------------------------------------------------

@Composable
private fun SectionHeader(icon: ImageVector, title: String, trailing: String? = null) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(
            imageVector = icon,
            contentDescription = null,
            modifier = Modifier.size(16.dp),
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(
            text = title,
            style = MaterialTheme.typography.titleSmall,
            modifier = Modifier.weight(1f),
        )
        if (trailing != null) {
            Text(
                text = trailing,
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun ErrorBanner(message: String, onDismiss: () -> Unit) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.errorContainer,
    ) {
        Row(
            modifier = Modifier.padding(start = 12.dp, end = 4.dp, top = 8.dp, bottom = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Icon(
                imageVector = Icons.Rounded.ErrorOutline,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onErrorContainer,
                modifier = Modifier.size(18.dp),
            )
            Text(
                text = message,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onErrorContainer,
                modifier = Modifier.weight(1f),
            )
            TextButton(onClick = onDismiss) {
                Text("Dismiss", color = MaterialTheme.colorScheme.onErrorContainer)
            }
        }
    }
}

/** Colourful initial badge used when the host ships no icon for an app. */
@Composable
private fun InitialBadge(
    seed: String,
    label: String,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
) {
    val gradient = remember(seed) { accentGradient(seed) }
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(14.dp))
            .background(brush = Brush.linearGradient(gradient)),
        contentAlignment = Alignment.Center,
    ) {
        if (icon != null) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = Color.White,
                modifier = Modifier.fillMaxSize(0.5f),
            )
        } else {
            Text(
                text = label.trim().firstOrNull()?.uppercaseChar()?.toString() ?: "?",
                color = Color.White,
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
            )
        }
    }
}

private val AccentPalette = listOf(
    Color(0xFF2DD4BF) to Color(0xFF0F766E),
    Color(0xFF818CF8) to Color(0xFF4338CA),
    Color(0xFFF472B6) to Color(0xFFBE185D),
    Color(0xFFFBBF24) to Color(0xFFB45309),
    Color(0xFF38BDF8) to Color(0xFF0369A1),
    Color(0xFFA78BFA) to Color(0xFF6D28D9),
)

private fun accentGradient(seed: String): List<Color> {
    val size = AccentPalette.size
    val index = (((seed.hashCode() % size) + size) % size)
    val pair = AccentPalette[index]
    return listOf(pair.first, pair.second)
}

// ---------------------------------------------------------------------------
// Formatting helpers
// ---------------------------------------------------------------------------

private fun hostLabel(hostName: String?, profile: FfiSystemProfile?): String =
    hostName?.takeIf { it.isNotBlank() }
        ?: profile?.distro?.takeIf { it.isNotBlank() }
        ?: profile?.osName?.takeIf { it.isNotBlank() }
        ?: "Kairo host"

private fun hostSubtitle(profile: FfiSystemProfile?, agentId: String?, endpoint: String?): String {
    val parts = buildList {
        endpoint?.takeIf { it.isNotBlank() }?.let { add(it) }
        profile?.architecture?.takeIf { it.isNotBlank() }?.let { add(it) }
        profile?.cpuCores?.let { add("$it cores") }
        profile?.distro?.takeIf { it.isNotBlank() }?.let { add(it) }
        agentId?.takeIf { it.isNotBlank() }?.let { add("agent ${it.take(8)}") }
    }
    return if (parts.isEmpty()) "Connected" else parts.joinToString(" · ")
}

private fun formatPercent(value: Float): String = String.format(Locale.US, "%.0f%%", value)

private fun formatLoad(value: Float): String = String.format(Locale.US, "%.2f", value)

private fun formatBytes(bytes: ULong): String {
    val gb = bytes.toDouble() / (1024.0 * 1024.0 * 1024.0)
    return if (gb >= 1.0) {
        String.format(Locale.US, "%.1f GB", gb)
    } else {
        String.format(Locale.US, "%.0f MB", bytes.toDouble() / (1024.0 * 1024.0))
    }
}

private fun formatUptime(seconds: ULong): String {
    val totalMinutes = seconds.toLong() / 60
    val hours = totalMinutes / 60
    val days = hours / 24
    return when {
        days > 0 -> "${days}d ${hours % 24}h"
        hours > 0 -> "${hours}h ${totalMinutes % 60}m"
        else -> "${totalMinutes}m"
    }
}

private fun memoryFraction(metrics: FfiSystemMetrics): Float {
    if (metrics.memoryTotalBytes == 0UL) return 0f
    return (metrics.memoryUsedBytes.toDouble() / metrics.memoryTotalBytes.toDouble())
        .toFloat()
        .coerceIn(0f, 1f)
}

private fun Throwable.shortMessage(): String =
    message?.takeIf { it.isNotBlank() } ?: (this::class.simpleName ?: "Unexpected error")
