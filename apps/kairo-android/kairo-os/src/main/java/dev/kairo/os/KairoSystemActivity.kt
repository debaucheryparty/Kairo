package dev.kairo.os

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.provider.Settings
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.AspectRatio
import androidx.compose.material.icons.rounded.Brightness6
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.Hub
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material.icons.rounded.Notifications
import androidx.compose.material.icons.rounded.NotificationsActive
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material.icons.rounded.SkipPrevious
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material.icons.rounded.ViewCarousel
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.kairo.mobile.core.ConnectionState
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.ui.theme.KairoTheme
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import uniffi.kairo_client_ffi.FfiActionResult
import uniffi.kairo_client_ffi.FfiCoreStatus
import uniffi.kairo_client_ffi.FfiIssuedToken
import uniffi.kairo_client_ffi.FfiMediaPlayerInfo
import uniffi.kairo_client_ffi.FfiNotificationInfo
import uniffi.kairo_client_ffi.FfiPackageInfo
import uniffi.kairo_client_ffi.FfiProcessInfo
import uniffi.kairo_client_ffi.FfiServiceAction
import uniffi.kairo_client_ffi.FfiServiceInfo
import uniffi.kairo_client_ffi.FfiServiceListResult
import uniffi.kairo_client_ffi.FfiSystemMetrics
import uniffi.kairo_client_ffi.FfiSystemProfile
import java.util.Locale

private const val SECTION_QUICK_DRAWER = 0
private const val SECTION_OVERVIEW_CORE = 1
private const val SECTION_SERVICES_PACKAGES = 2

private const val SUB_SERVICES = 0
private const val SUB_PACKAGES = 1
private const val SUB_PROCESSES = 2

private const val PREFS_NAME = "kairo_os_control_center"
private const val KEY_PREFERRED_DPI = "preferred_dpi"
private val DPI_OPTIONS = listOf(96, 144, 192, 240)
private val PACKAGE_NAME_PATTERN = Regex("[A-Za-z0-9._+:-]+")

/**
 * Stage 4 In-OS Control Center & Quick Settings / Notification Drawer.
 *
 * Self-contained Material 3 SettingsLib-patterned console hosting quick settings tiles,
 * live host media controls, host notification drawer, system overview/config/audit/tokens,
 * and host services, packages, and processes.
 */
class KairoSystemActivity : ComponentActivity() {

    private var requestedSection by mutableIntStateOf(SECTION_QUICK_DRAWER)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        KairoOsSession.initialize(this)
        requestedSection = intent.getIntExtra(EXTRA_INITIAL_SECTION, SECTION_QUICK_DRAWER)
            .coerceIn(SECTION_QUICK_DRAWER, SECTION_SERVICES_PACKAGES)
        val repo = KairoOsSession.repo(this)

        setContent {
            KairoTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    ControlCenterScreen(
                        repo = repo,
                        initialSection = requestedSection,
                        onBack = { finish() },
                    )
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        if (intent.hasExtra(EXTRA_INITIAL_SECTION)) {
            requestedSection = intent.getIntExtra(EXTRA_INITIAL_SECTION, SECTION_QUICK_DRAWER)
                .coerceIn(SECTION_QUICK_DRAWER, SECTION_SERVICES_PACKAGES)
        }
    }

    companion object {
        private const val EXTRA_INITIAL_SECTION = "dev.kairo.os.EXTRA_INITIAL_SECTION"

        fun createIntent(context: Context, initialSection: Int = 0): Intent =
            Intent(context, KairoSystemActivity::class.java).apply {
                putExtra(EXTRA_INITIAL_SECTION, initialSection.coerceIn(0, 2))
                addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
                if (context !is Activity) {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
            }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ControlCenterScreen(
    repo: KairoRepository,
    initialSection: Int,
    onBack: () -> Unit,
) {
    val connectionState by repo.connectionState.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    var selectedSection by rememberSaveable { mutableIntStateOf(initialSection) }
    val snackbarHostState = remember { SnackbarHostState() }

    LaunchedEffect(initialSection) {
        selectedSection = initialSection
    }

    Scaffold(
        snackbarHost = { SnackbarHost(hostState = snackbarHostState) },
        topBar = {
            TopAppBar(
                title = {
                    Column {
                        Text(
                            text = "Control Center",
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            text = when (val state = connectionState) {
                                is ConnectionState.Connected -> "${state.profile.name} · ${state.profile.endpoint}"
                                is ConnectionState.Connecting -> "Connecting to ${state.hostName}…"
                                is ConnectionState.Error -> "Error: ${state.message}"
                                ConnectionState.Disconnected -> "Offline — open Gateway to connect"
                            },
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(Icons.AutoMirrored.Rounded.ArrowBack, contentDescription = "Back")
                    }
                },
                actions = {
                    IconButton(
                        onClick = {
                            scope.launch { runCatching { repo.refreshHomeData() } }
                        },
                    ) {
                        Icon(Icons.Rounded.Refresh, contentDescription = "Refresh telemetry")
                    }
                },
            )
        },
    ) { innerPadding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding),
        ) {
            PrimaryTabRow(selectedTabIndex = selectedSection) {
                Tab(
                    selected = selectedSection == SECTION_QUICK_DRAWER,
                    onClick = { selectedSection = SECTION_QUICK_DRAWER },
                    text = { Text("Quick & Drawer", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                )
                Tab(
                    selected = selectedSection == SECTION_OVERVIEW_CORE,
                    onClick = { selectedSection = SECTION_OVERVIEW_CORE },
                    text = { Text("Overview", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                )
                Tab(
                    selected = selectedSection == SECTION_SERVICES_PACKAGES,
                    onClick = { selectedSection = SECTION_SERVICES_PACKAGES },
                    text = { Text("Host & Apps", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                )
            }

            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f),
            ) {
                when (selectedSection) {
                    SECTION_QUICK_DRAWER -> QuickSettingsAndDrawerTab(repo, snackbarHostState)
                    SECTION_OVERVIEW_CORE -> OverviewConfigTokensTab(repo)
                    else -> ServicesPackagesProcessesTab(repo, snackbarHostState)
                }
            }
        }
    }
}

// -----------------------------------------------------------------------------
// Tab 0: Quick Settings & Notifications / Media Drawer
// -----------------------------------------------------------------------------

private data class QuickTileSpec(
    val icon: ImageVector,
    val title: String,
    val subtitle: String,
    val active: Boolean,
    /**
     * Only tiles that mirror a persistent on/off state get the `primaryContainer` "on"
     * highlight; one-shot shortcut tiles (Android Wi-Fi, Display, notification access)
     * stay neutral so the highlight never implies a toggle (M6).
     */
    val showsActiveState: Boolean,
    val stateDescription: String,
    val onClick: () -> Unit,
)

@Composable
private fun QuickSettingsAndDrawerTab(
    repo: KairoRepository,
    snackbarHostState: SnackbarHostState,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val connectionState by repo.connectionState.collectAsStateWithLifecycle()
    val surfaces by repo.surfaces.collectAsStateWithLifecycle()
    val ptys by repo.ptys.collectAsStateWithLifecycle()
    val mediaPlayers by repo.mediaPlayers.collectAsStateWithLifecycle()
    val notifications by repo.notifications.collectAsStateWithLifecycle()

    val prefs = remember(context) {
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
    }
    var preferredDpi by remember {
        mutableIntStateOf(
            prefs.getInt(KEY_PREFERRED_DPI, 144).takeIf { it in DPI_OPTIONS } ?: 144,
        )
    }

    val connected = connectionState as? ConnectionState.Connected
    val dm = context.resources.displayMetrics
    val orientationLabel = if (dm.widthPixels > dm.heightPixels) "landscape" else "portrait"

    fun showFeedback(message: String) {
        scope.launch {
            snackbarHostState.showSnackbar(
                message = message,
                duration = SnackbarDuration.Short,
            )
        }
    }

    val cycleDpi: () -> Unit = {
        val currentIdx = DPI_OPTIONS.indexOf(preferredDpi).coerceAtLeast(0)
        val nextDpi = DPI_OPTIONS[(currentIdx + 1) % DPI_OPTIONS.size]
        preferredDpi = nextDpi
        prefs.edit().putInt(KEY_PREFERRED_DPI, nextDpi).apply()
        if (connected != null && surfaces.isNotEmpty()) {
            scope.launch {
                surfaces.forEach { surface ->
                    runCatching {
                        repo.configureSurface(
                            surfaceId = surface.surfaceId,
                            width = dm.widthPixels.coerceAtLeast(360).toUInt(),
                            height = dm.heightPixels.coerceAtLeast(480).toUInt(),
                            scaleDpi = nextDpi.toUInt(),
                            orientation = orientationLabel,
                        )
                    }
                }
                // M10: snackbar instead of an inline banner that reflows the LazyColumn.
                snackbarHostState.showSnackbar(
                    message = "Display DPI set to $nextDpi for ${surfaces.size} surface(s).",
                    duration = SnackbarDuration.Short,
                )
            }
        } else {
            showFeedback("Display DPI set to $nextDpi. No active surfaces to reconfigure.")
        }
    }

    val tiles = listOf(
        QuickTileSpec(
            icon = Icons.Rounded.Hub,
            title = "Gateway",
            subtitle = when (val st = connectionState) {
                is ConnectionState.Connected -> st.profile.name
                is ConnectionState.Connecting -> "Connecting…"
                is ConnectionState.Error -> "Error"
                ConnectionState.Disconnected -> "Disconnected"
            },
            active = connected != null,
            showsActiveState = true,
            stateDescription = if (connected != null) {
                "Linked to ${connected.profile.name}"
            } else {
                "Not linked to a Linux host"
            },
            onClick = { KairoAppsBridge.openGateway(context) },
        ),
        QuickTileSpec(
            icon = Icons.Rounded.AspectRatio,
            title = "Surface DPI",
            subtitle = "$preferredDpi dpi (tap to cycle)",
            active = false,
            showsActiveState = false,
            stateDescription = "$preferredDpi dots per inch. Cycles to the next option",
            onClick = cycleDpi,
        ),
        QuickTileSpec(
            icon = Icons.Rounded.ViewCarousel,
            title = "Active Surfaces",
            subtitle = "${surfaces.size} running",
            active = surfaces.isNotEmpty(),
            showsActiveState = true,
            stateDescription = if (surfaces.isEmpty()) {
                "No remote surfaces running"
            } else {
                "${surfaces.size} remote surfaces running"
            },
            onClick = { KairoAppsBridge.openRecents(context) },
        ),
        QuickTileSpec(
            icon = Icons.Rounded.Terminal,
            title = "Terminal",
            subtitle = if (ptys.isEmpty()) "New shell" else "${ptys.size} active PTY",
            active = ptys.isNotEmpty(),
            showsActiveState = true,
            stateDescription = if (ptys.isEmpty()) {
                "No active shells. Opens a new shell"
            } else {
                "${ptys.size} active shells"
            },
            onClick = { KairoAppsBridge.openTerminal(context) },
        ),
        QuickTileSpec(
            icon = Icons.Rounded.Folder,
            title = "Files",
            subtitle = "Session & Host FS",
            active = connected != null,
            showsActiveState = true,
            stateDescription = if (connected != null) {
                "Host file browser available"
            } else {
                "Connect to a host to browse files"
            },
            onClick = { KairoAppsBridge.openFiles(context) },
        ),
        QuickTileSpec(
            icon = Icons.Rounded.Wifi,
            title = "Android Wi-Fi",
            subtitle = "Network settings",
            active = false,
            showsActiveState = false,
            stateDescription = "Opens Android Wi-Fi settings",
            onClick = { launchAndroidSettings(context, Settings.ACTION_WIFI_SETTINGS) },
        ),
        QuickTileSpec(
            icon = Icons.Rounded.Brightness6,
            title = "Display",
            subtitle = "Android display",
            active = false,
            showsActiveState = false,
            stateDescription = "Opens Android display settings",
            onClick = { launchAndroidSettings(context, Settings.ACTION_DISPLAY_SETTINGS) },
        ),
        QuickTileSpec(
            icon = Icons.Rounded.NotificationsActive,
            title = "Notifications",
            subtitle = "App notif settings",
            active = false,
            showsActiveState = false,
            stateDescription = "Opens Android notification settings for Kairo OS",
            onClick = {
                launchAndroidSettings(
                    context = context,
                    action = Settings.ACTION_APP_NOTIFICATION_SETTINGS,
                    configureIntent = { putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName) },
                )
            },
        ),
    )

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            SettingsGroupHeader(
                title = "Quick Settings",
                subtitle = "Kairo OS controls and Android system shortcuts",
            )
        }

        items(tiles.chunked(2)) { pair ->
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                pair.forEach { tile ->
                    QuickSettingsTile(
                        tile = tile,
                        modifier = Modifier.weight(1f),
                    )
                }
                if (pair.size == 1) {
                    Spacer(modifier = Modifier.weight(1f))
                }
            }
        }

        item {
            Spacer(modifier = Modifier.height(4.dp))
            SettingsGroupHeader(
                title = "Media Controls",
                subtitle = if (mediaPlayers.isEmpty()) "No host MPRIS players active" else "${mediaPlayers.size} active player(s)",
            )
        }

        if (mediaPlayers.isEmpty()) {
            item {
                SettingsCard {
                    MutedLabel("Play audio or video on the Linux host to control playback here.")
                }
            }
        } else {
            items(mediaPlayers, key = { it.playerId }) { player ->
                MediaControlCard(
                    player = player,
                    onControl = { action ->
                        scope.launch {
                            runCatching { repo.mediaControl(player.playerId, action) }
                                .onFailure { err -> showFeedback(err.shortMessage()) }
                        }
                    },
                )
            }
        }

        item {
            Spacer(modifier = Modifier.height(4.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(modifier = Modifier.weight(1f)) {
                    SettingsGroupHeader(
                        title = "Host Notifications",
                        subtitle = if (notifications.isEmpty()) "All clear" else "${notifications.size} active",
                    )
                }
                IconButton(
                    onClick = { scope.launch { runCatching { repo.refreshHomeData() } } },
                ) {
                    Icon(Icons.Rounded.Refresh, contentDescription = "Refresh notifications")
                }
            }
        }

        if (notifications.isEmpty()) {
            item {
                SettingsCard {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.Notifications,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.size(20.dp),
                        )
                        MutedLabel("No desktop notifications from the host.")
                    }
                }
            }
        } else {
            items(notifications, key = { it.id }) { notification ->
                NotificationDrawerCard(
                    notification = notification,
                    onDismiss = {
                        scope.launch {
                            runCatching { repo.closeNotification(notification.id) }
                                .onFailure { err -> showFeedback(err.shortMessage()) }
                        }
                    },
                )
            }
        }
    }
}

@Composable
private fun QuickSettingsTile(
    tile: QuickTileSpec,
    modifier: Modifier = Modifier,
) {
    // Neutral surface unless the tile mirrors a real on/off state.
    val highlighted = tile.showsActiveState && tile.active
    val containerColor = if (highlighted) {
        MaterialTheme.colorScheme.primaryContainer
    } else {
        MaterialTheme.colorScheme.surfaceContainerHigh
    }
    val contentColor = if (highlighted) {
        MaterialTheme.colorScheme.onPrimaryContainer
    } else {
        MaterialTheme.colorScheme.onSurface
    }
    val secondaryColor = if (highlighted) {
        MaterialTheme.colorScheme.onPrimaryContainer.copy(alpha = 0.78f)
    } else {
        MaterialTheme.colorScheme.onSurfaceVariant
    }

    Surface(
        modifier = modifier
            .semantics(mergeDescendants = true) {
                stateDescription = tile.stateDescription
            }
            .clip(RoundedCornerShape(20.dp))
            .clickable(onClick = tile.onClick),
        shape = RoundedCornerShape(20.dp),
        color = containerColor,
        tonalElevation = if (highlighted) 2.dp else 1.dp,
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 14.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Icon(
                imageVector = tile.icon,
                contentDescription = null,
                tint = contentColor,
                modifier = Modifier.size(22.dp),
            )
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = tile.title,
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                    color = contentColor,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = tile.subtitle,
                    style = MaterialTheme.typography.labelSmall,
                    color = secondaryColor,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun MediaControlCard(
    player: FfiMediaPlayerInfo,
    onControl: (String) -> Unit,
) {
    val playing = player.status.equals("playing", ignoreCase = true)

    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(22.dp),
        color = MaterialTheme.colorScheme.surfaceContainer,
        tonalElevation = 2.dp,
    ) {
        Column(
            modifier = Modifier.padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Box(
                    modifier = Modifier
                        .size(44.dp)
                        .background(
                            brush = Brush.linearGradient(
                                listOf(
                                    MaterialTheme.colorScheme.primary,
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
                        tint = MaterialTheme.colorScheme.onPrimary,
                    )
                }
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = player.title.ifBlank { "Unknown track" },
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        text = listOf(player.artist, player.album)
                            .filter { it.isNotBlank() }
                            .joinToString(" · ")
                            .ifBlank { player.playerName },
                        style = MaterialTheme.typography.bodySmall,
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
                IconButton(onClick = { onControl("previous") }) {
                    Icon(Icons.Rounded.SkipPrevious, contentDescription = "Previous")
                }
                IconButton(onClick = { onControl(if (playing) "pause" else "play") }) {
                    Icon(
                        imageVector = if (playing) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
                        contentDescription = if (playing) "Pause" else "Play",
                        tint = MaterialTheme.colorScheme.primary,
                    )
                }
                IconButton(onClick = { onControl("next") }) {
                    Icon(Icons.Rounded.SkipNext, contentDescription = "Next")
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

@Composable
private fun NotificationDrawerCard(
    notification: FfiNotificationInfo,
    onDismiss: () -> Unit,
) {
    val accent = when (notification.urgency.lowercase(Locale.US)) {
        "critical" -> MaterialTheme.colorScheme.error
        "low" -> MaterialTheme.colorScheme.outline
        else -> MaterialTheme.colorScheme.primary
    }

    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(18.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        tonalElevation = 1.dp,
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(start = 14.dp, end = 6.dp, top = 12.dp, bottom = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Box(
                modifier = Modifier
                    .width(4.dp)
                    .height(36.dp)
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
                    fontWeight = FontWeight.Medium,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                if (notification.body.isNotBlank()) {
                    Text(
                        text = notification.body,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 3,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            IconButton(onClick = onDismiss) {
                Icon(
                    imageVector = Icons.Rounded.Close,
                    contentDescription = "Dismiss notification",
                    modifier = Modifier.size(18.dp),
                )
            }
        }
    }
}

// -----------------------------------------------------------------------------
// Tab 1: Overview, Config & Tokens
// -----------------------------------------------------------------------------

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun OverviewConfigTokensTab(repo: KairoRepository) {
    val scope = rememberCoroutineScope()
    val handshake by repo.handshakeInfo.collectAsStateWithLifecycle()
    val metrics by repo.metrics.collectAsStateWithLifecycle()
    val systemProfile = handshake?.systemProfile

    var coreStatus by remember { mutableStateOf<FfiCoreStatus?>(null) }
    var overviewError by remember { mutableStateOf<String?>(null) }
    var overviewLoading by remember { mutableStateOf(false) }

    var configDocument by remember {
        mutableStateOf(
            """
            {
              "version": "1",
              "packages": [],
              "services": []
            }
            """.trimIndent(),
        )
    }
    var configResult by remember { mutableStateOf<FfiActionResult?>(null) }
    var configError by remember { mutableStateOf<String?>(null) }
    var configBusy by remember { mutableStateOf(false) }
    var showApplyDialog by remember { mutableStateOf(false) }

    var auditRaw by remember { mutableStateOf<String?>(null) }
    var auditError by remember { mutableStateOf<String?>(null) }
    var auditBusy by remember { mutableStateOf(false) }

    var tokenLabel by remember { mutableStateOf("kairo-os-session") }
    var tokenTtl by remember { mutableStateOf("3600") }
    var issuedToken by remember { mutableStateOf<FfiIssuedToken?>(null) }
    var revokeTokenId by remember { mutableStateOf("") }
    var tokenError by remember { mutableStateOf<String?>(null) }
    var tokenInfo by remember { mutableStateOf<String?>(null) }
    var tokenBusy by remember { mutableStateOf(false) }

    fun loadOverview() {
        scope.launch {
            overviewLoading = true
            overviewError = null
            runCatching { repo.coreStatus() }
                .onSuccess { coreStatus = it }
                .onFailure { overviewError = it.shortMessage() }
            runCatching { repo.refreshHomeData() }
            overviewLoading = false
        }
    }

    fun loadAudit() {
        scope.launch {
            auditBusy = true
            auditError = null
            runCatching { repo.coreAuditList(50u) }
                .onSuccess { auditRaw = formatPrettyJson(it) }
                .onFailure { auditError = it.shortMessage() }
            auditBusy = false
        }
    }

    LaunchedEffect(Unit) {
        loadOverview()
        loadAudit()
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Row(verticalAlignment = Alignment.CenterVertically) {
                SettingsGroupHeader(
                    title = "Host & Kairo Core",
                    subtitle = "Hardware telemetry, declarative config, audit trail & tokens",
                    modifier = Modifier.weight(1f),
                )
                if (overviewLoading) {
                    CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                }
                IconButton(onClick = { loadOverview() }) {
                    Icon(Icons.Rounded.Refresh, contentDescription = "Refresh overview")
                }
            }
        }

        overviewError?.let { msg -> item { ErrorLabel(msg) } }

        item {
            SettingsCard(title = "System Profile") {
                val profile = systemProfile
                if (profile == null) {
                    MutedLabel("System profile not reported by the host yet.")
                } else {
                    ProfileRows(profile)
                }
            }
        }

        item {
            SettingsCard(title = "Live Metrics") {
                val current = metrics
                if (current == null) {
                    MutedLabel("No metrics sampled yet.")
                } else {
                    MetricsRows(current)
                }
            }
        }

        item {
            SettingsCard(title = "Kairo Core Status") {
                val status = coreStatus
                if (status == null) {
                    MutedLabel("Core status unavailable.")
                } else {
                    CoreStatusRows(status)
                }
            }
        }

        item {
            SettingsCard(title = "Declarative Config") {
                MutedLabel("Check drift before applying declarative host configuration.")
                Spacer(Modifier.height(6.dp))
                OutlinedTextField(
                    value = configDocument,
                    onValueChange = { configDocument = it },
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 140.dp),
                    textStyle = MaterialTheme.typography.bodySmall.copy(
                        fontFamily = FontFamily.Monospace,
                        fontSize = 12.sp,
                    ),
                    label = { Text("Config JSON") },
                )
                Spacer(Modifier.height(8.dp))
                // M4: wraps instead of clipping at 200% font scale.
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedButton(
                        enabled = !configBusy,
                        onClick = {
                            scope.launch {
                                configBusy = true
                                configError = null
                                runCatching { repo.coreConfigDrift(configDocument) }
                                    .onSuccess { configResult = it }
                                    .onFailure { configError = it.shortMessage() }
                                configBusy = false
                            }
                        },
                    ) {
                        Text("Check drift")
                    }
                    FilledTonalButton(
                        enabled = !configBusy,
                        onClick = { showApplyDialog = true },
                    ) {
                        Text("Apply config")
                    }
                    if (configBusy) {
                        CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                    }
                }
                configError?.let {
                    Spacer(Modifier.height(6.dp))
                    ErrorLabel(it)
                }
                configResult?.let {
                    Spacer(Modifier.height(8.dp))
                    ActionResultBlock(it)
                }
            }
        }

        item {
            SettingsCard(title = "Audit Log") {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    MutedLabel("Latest 50 core mutations", modifier = Modifier.weight(1f))
                    TextButton(onClick = { loadAudit() }, enabled = !auditBusy) {
                        Text(if (auditBusy) "Loading…" else "Refresh")
                    }
                }
                val raw = auditRaw
                when {
                    auditError != null -> ErrorLabel(auditError.orEmpty())
                    raw.isNullOrBlank() -> MutedLabel("No audit events returned.")
                    else -> MonospaceBlock(raw)
                }
            }
        }

        item {
            SettingsCard(title = "Auth Tokens") {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = tokenLabel,
                        onValueChange = { tokenLabel = it },
                        label = { Text("Label") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        value = tokenTtl,
                        onValueChange = { tokenTtl = it.filter(Char::isDigit) },
                        label = { Text("TTL (s)") },
                        singleLine = true,
                        modifier = Modifier.width(108.dp),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    )
                }
                Spacer(Modifier.height(8.dp))
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Button(
                        enabled = !tokenBusy,
                        onClick = {
                            val ttl = tokenTtl.toLongOrNull()
                            if (ttl == null || ttl <= 0L) {
                                tokenError = "TTL must be a positive number of seconds."
                            } else {
                                scope.launch {
                                    tokenBusy = true
                                    tokenError = null
                                    tokenInfo = null
                                    runCatching {
                                        repo.authIssueToken(tokenLabel.ifBlank { "session" }, ttl.toULong())
                                    }
                                        .onSuccess { issuedToken = it }
                                        .onFailure { tokenError = it.shortMessage() }
                                    tokenBusy = false
                                }
                            }
                        },
                    ) {
                        Text("Issue token")
                    }
                    if (tokenBusy) {
                        CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                    }
                }
                tokenError?.let {
                    Spacer(Modifier.height(6.dp))
                    ErrorLabel(it)
                }
                tokenInfo?.let {
                    Spacer(Modifier.height(6.dp))
                    InfoLabel(it)
                }
                issuedToken?.let { token ->
                    Spacer(Modifier.height(8.dp))
                    Surface(
                        shape = RoundedCornerShape(12.dp),
                        color = MaterialTheme.colorScheme.surfaceContainerHighest,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(
                            modifier = Modifier.padding(10.dp),
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            PreferenceKeyValue("Token ID", token.tokenId)
                            PreferenceKeyValue("Expires", token.expiresAtUnix.toString())
                            SelectionContainer {
                                Text(
                                    text = token.token,
                                    fontFamily = FontFamily.Monospace,
                                    fontSize = 12.sp,
                                    style = MaterialTheme.typography.bodySmall,
                                )
                            }
                        }
                    }
                }
                Spacer(Modifier.height(10.dp))
                OutlinedTextField(
                    value = revokeTokenId,
                    onValueChange = { revokeTokenId = it },
                    label = { Text("Token ID to revoke") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Spacer(Modifier.height(6.dp))
                OutlinedButton(
                    enabled = revokeTokenId.isNotBlank() && !tokenBusy,
                    onClick = {
                        scope.launch {
                            tokenBusy = true
                            tokenError = null
                            tokenInfo = null
                            val id = revokeTokenId.trim()
                            runCatching { repo.authRevokeToken(id) }
                                .onSuccess { revoked ->
                                    if (revoked) {
                                        if (issuedToken?.tokenId == id) issuedToken = null
                                        revokeTokenId = ""
                                        tokenInfo = "Revoked token $id."
                                    } else {
                                        tokenError = "Agent reported token was not revoked."
                                    }
                                }
                                .onFailure { tokenError = it.shortMessage() }
                            tokenBusy = false
                        }
                    },
                ) {
                    Text("Revoke token")
                }
            }
        }
    }

    if (showApplyDialog) {
        AlertDialog(
            onDismissRequest = { showApplyDialog = false },
            title = { Text("Apply configuration?") },
            text = {
                Text(
                    "Applying this document updates the remote host's managed userspace, " +
                        "packages, and services. Continue?",
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        showApplyDialog = false
                        scope.launch {
                            configBusy = true
                            configError = null
                            runCatching { repo.coreConfigApply(configDocument) }
                                .onSuccess { configResult = it }
                                .onFailure { configError = it.shortMessage() }
                            configBusy = false
                            loadOverview()
                        }
                    },
                ) {
                    Text("Apply")
                }
            },
            dismissButton = {
                TextButton(onClick = { showApplyDialog = false }) { Text("Cancel") }
            },
        )
    }
}

@Composable
private fun ProfileRows(profile: FfiSystemProfile) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        PreferenceKeyValue("OS", "${profile.osName} (${profile.osFamily})")
        PreferenceKeyValue("Distro", profile.distro)
        PreferenceKeyValue("Arch", profile.architecture)
        PreferenceKeyValue("CPU cores", profile.cpuCores.toString())
        PreferenceKeyValue("Memory", formatSizeBytes(profile.memoryTotalBytes))
        PreferenceKeyValue("Display", profile.displayServer.ifBlank { "—" })
        PreferenceKeyValue("Backends", profile.displayBackends.joinToString().ifBlank { "—" })
        PreferenceKeyValue("Encoders", profile.videoEncoders.joinToString().ifBlank { "—" })
        PreferenceKeyValue("Audio", profile.audioBackends.joinToString().ifBlank { "—" })
        PreferenceKeyValue("Packages", profile.packageManager.ifBlank { "—" })
        PreferenceKeyValue("Services", profile.serviceManager.ifBlank { "—" })
        PreferenceKeyValue("HW Encode", if (profile.hasHardwareEncoder) "Yes" else "No")
    }
}

@Composable
private fun MetricsRows(metrics: FfiSystemMetrics) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        PreferenceKeyValue("CPU", String.format(Locale.US, "%.1f%%", metrics.cpuUsagePercent))
        PreferenceKeyValue(
            "Memory",
            "${formatSizeBytes(metrics.memoryUsedBytes)} / ${formatSizeBytes(metrics.memoryTotalBytes)}" +
                " · ${formatSizeBytes(metrics.memoryAvailableBytes)} free",
        )
        PreferenceKeyValue(
            "Disk",
            "${formatSizeBytes(metrics.diskUsedBytes)} / ${formatSizeBytes(metrics.diskTotalBytes)}",
        )
        PreferenceKeyValue(
            "Load avg",
            String.format(Locale.US, "%.2f / %.2f / %.2f", metrics.load1m, metrics.load5m, metrics.load15m),
        )
        PreferenceKeyValue("Uptime", formatDurationUptime(metrics.uptimeSeconds))
    }
}

@Composable
private fun CoreStatusRows(status: FfiCoreStatus) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        PreferenceKeyValue("Userspace", if (status.userspaceInitialized) "Initialized" else "Not initialized")
        PreferenceKeyValue("Managed root", status.managedRoot)
        PreferenceKeyValue("Managed pkgs", status.managedPackagesCount.toString())
        PreferenceKeyValue("Managed svcs", status.managedServicesCount.toString())
        PreferenceKeyValue("Audit events", status.auditEventsCount.toString())
        PreferenceKeyValue("Config ver", status.configAppliedVersion.ifBlank { "—" })
    }
}

// -----------------------------------------------------------------------------
// Tab 2: Services, Packages & Processes
// -----------------------------------------------------------------------------

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ServicesPackagesProcessesTab(
    repo: KairoRepository,
    snackbarHostState: SnackbarHostState,
) {
    val scope = rememberCoroutineScope()
    var subSection by rememberSaveable { mutableIntStateOf(SUB_SERVICES) }

    var hostServices by remember { mutableStateOf<FfiServiceListResult?>(null) }
    var managedServices by remember { mutableStateOf<List<String>>(emptyList()) }
    var servicesLoading by remember { mutableStateOf(false) }
    var serviceBusyName by remember { mutableStateOf<String?>(null) }
    var serviceError by remember { mutableStateOf<String?>(null) }

    var packageQuery by remember { mutableStateOf("") }
    var packages by remember { mutableStateOf<List<FfiPackageInfo>>(emptyList()) }
    var packageManager by remember { mutableStateOf("") }
    var packagesLoading by remember { mutableStateOf(false) }
    var packagesSearched by remember { mutableStateOf(false) }
    var packageError by remember { mutableStateOf<String?>(null) }
    var showInstallDialog by remember { mutableStateOf(false) }

    var processes by remember { mutableStateOf<List<FfiProcessInfo>>(emptyList()) }
    var processesLoading by remember { mutableStateOf(false) }
    var processError by remember { mutableStateOf<String?>(null) }
    var killTarget by remember { mutableStateOf<FfiProcessInfo?>(null) }

    fun announce(message: String) {
        scope.launch {
            snackbarHostState.showSnackbar(
                message = message,
                duration = SnackbarDuration.Short,
            )
        }
    }

    fun loadServices() {
        scope.launch {
            servicesLoading = true
            serviceError = null
            runCatching { repo.listServices() }
                .onSuccess { hostServices = it }
                .onFailure { serviceError = it.shortMessage() }
            runCatching { repo.coreManagedServices() }
                .onSuccess { managedServices = parseServiceNameList(it) }
                .onFailure { if (serviceError == null) serviceError = it.shortMessage() }
            servicesLoading = false
        }
    }

    fun actHostService(service: FfiServiceInfo, action: FfiServiceAction) {
        scope.launch {
            serviceBusyName = service.name
            serviceError = null
            runCatching { repo.manageService(service.name, action) }
                .onSuccess { announce("${service.name}: ${it.message}") }
                .onFailure { serviceError = it.shortMessage() }
            serviceBusyName = null
            loadServices()
        }
    }

    fun actManagedService(name: String, action: FfiServiceAction) {
        scope.launch {
            serviceBusyName = name
            serviceError = null
            runCatching { repo.coreManagedServiceAction(name, action) }
                .onSuccess { announce("$name: ${it.message}") }
                .onFailure { serviceError = it.shortMessage() }
            serviceBusyName = null
            loadServices()
        }
    }

    fun loadPackages(filter: String) {
        packagesSearched = true
        scope.launch {
            packagesLoading = true
            packageError = null
            runCatching { repo.listPackages(filter) }
                .onSuccess { result ->
                    packages = result.packages
                    packageManager = result.managerName
                }
                .onFailure { packageError = it.shortMessage() }
            packagesLoading = false
        }
    }

    fun loadProcesses() {
        scope.launch {
            processesLoading = true
            processError = null
            runCatching { repo.listProcesses() }
                .onSuccess { processes = it }
                .onFailure { processError = it.shortMessage() }
            processesLoading = false
        }
    }

    LaunchedEffect(Unit) {
        loadServices()
        loadProcesses()
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .padding(top = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            FilterChip(
                selected = subSection == SUB_SERVICES,
                onClick = { subSection = SUB_SERVICES },
                label = { Text("Services") },
            )
            FilterChip(
                selected = subSection == SUB_PACKAGES,
                onClick = { subSection = SUB_PACKAGES },
                label = { Text("Packages") },
            )
            FilterChip(
                selected = subSection == SUB_PROCESSES,
                onClick = { subSection = SUB_PROCESSES },
                label = { Text("Processes") },
            )
        }

        when (subSection) {
            SUB_SERVICES -> {
                LazyColumn(
                    modifier = Modifier.weight(1f),
                    contentPadding = PaddingValues(bottom = 16.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    item {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            SettingsGroupHeader(
                                title = "Services",
                                subtitle = "Host systemd units and Kairo-managed services",
                                modifier = Modifier.weight(1f),
                            )
                            if (servicesLoading) {
                                CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                            }
                            IconButton(onClick = { loadServices() }) {
                                Icon(Icons.Rounded.Refresh, contentDescription = "Refresh services")
                            }
                        }
                    }
                    serviceError?.let { item { ErrorLabel(it) } }

                    item {
                        SettingsCard(title = "Host systemd services") {
                            val result = hostServices
                            when {
                                result == null -> MutedLabel("No service data loaded yet.")
                                !result.serviceManagerAvailable ->
                                    MutedLabel("No supported service manager (${result.managerName}).")
                                result.services.isEmpty() -> MutedLabel("No host services reported.")
                                else -> Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                    result.services.forEachIndexed { idx, service ->
                                        ServiceEntryRow(
                                            name = service.name,
                                            description = service.description,
                                            statusLine = "${service.activeState}/${service.subState} · enabled=${service.enabled}",
                                            activeState = service.activeState,
                                            busy = serviceBusyName != null,
                                            onStart = { actHostService(service, FfiServiceAction.START) },
                                            onStop = { actHostService(service, FfiServiceAction.STOP) },
                                            onRestart = { actHostService(service, FfiServiceAction.RESTART) },
                                        )
                                        if (idx < result.services.lastIndex) {
                                            HorizontalDivider()
                                        }
                                    }
                                }
                            }
                        }
                    }

                    item {
                        SettingsCard(title = "Kairo-managed services") {
                            if (managedServices.isEmpty()) {
                                MutedLabel("No Kairo-managed services registered.")
                            } else {
                                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                    managedServices.forEachIndexed { idx, name ->
                                        ServiceEntryRow(
                                            name = name,
                                            description = "",
                                            statusLine = "Kairo core managed",
                                            activeState = null,
                                            busy = serviceBusyName != null,
                                            onStart = { actManagedService(name, FfiServiceAction.START) },
                                            onStop = { actManagedService(name, FfiServiceAction.STOP) },
                                            onRestart = { actManagedService(name, FfiServiceAction.RESTART) },
                                        )
                                        if (idx < managedServices.lastIndex) {
                                            HorizontalDivider()
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            SUB_PACKAGES -> {
                OutlinedTextField(
                    value = packageQuery,
                    onValueChange = { packageQuery = it },
                    label = { Text("Search packages") },
                    placeholder = { Text("Query or leave blank for all") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                // M4: two buttons wrap under the field instead of squeezing it at 200% font.
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    FilledTonalButton(
                        enabled = !packagesLoading,
                        onClick = { loadPackages(packageQuery.trim()) },
                    ) {
                        Text("Search")
                    }
                    Button(
                        enabled = !packagesLoading,
                        onClick = { showInstallDialog = true },
                    ) {
                        Text("Install")
                    }
                }
                if (packageManager.isNotBlank()) {
                    MutedLabel("Package manager: $packageManager")
                }
                packageError?.let { ErrorLabel(it) }

                Box(modifier = Modifier.weight(1f)) {
                    if (packages.isEmpty() && !packagesLoading) {
                        // M12: state the pre-search condition instead of claiming "no matches".
                        CenteredMuted(
                            if (packagesSearched) {
                                "No packages matched."
                            } else {
                                "Enter a query to search the host package manager, then tap Search."
                            },
                        )
                    } else {
                        LazyColumn(
                            contentPadding = PaddingValues(bottom = 16.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            items(packages, key = { it.name }) { pkg ->
                                PackageEntryCard(pkg)
                            }
                        }
                    }
                    if (packagesLoading) {
                        CircularProgressIndicator(
                            modifier = Modifier
                                .align(Alignment.Center)
                                .size(26.dp),
                            strokeWidth = 2.dp,
                        )
                    }
                }
            }

            else -> {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    SettingsGroupHeader(
                        title = "Running Processes",
                        subtitle = "${processes.size} reported",
                        modifier = Modifier.weight(1f),
                    )
                    if (processesLoading) {
                        CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                    }
                    IconButton(onClick = { loadProcesses() }) {
                        Icon(Icons.Rounded.Refresh, contentDescription = "Refresh processes")
                    }
                }
                processError?.let { ErrorLabel(it) }
                Box(modifier = Modifier.weight(1f)) {
                    if (processes.isEmpty() && !processesLoading) {
                        CenteredMuted("No processes reported.")
                    } else {
                        LazyColumn(
                            contentPadding = PaddingValues(bottom = 16.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            items(processes, key = { it.processId }) { process ->
                                ProcessEntryCard(
                                    process = process,
                                    onKill = { killTarget = process },
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    if (showInstallDialog) {
        InstallHostPackageDialog(
            manager = packageManager,
            onDismiss = { showInstallDialog = false },
            onInstall = { packageName ->
                showInstallDialog = false
                scope.launch {
                    packagesLoading = true
                    packageError = null
                    runCatching { repo.installPackages(listOf(packageName)) }
                        .onSuccess { result ->
                            announce(
                                result.message.ifBlank {
                                    if (result.success) "Installed $packageName." else "Install failed."
                                },
                            )
                        }
                        .onFailure { packageError = it.shortMessage() }
                    packagesLoading = false
                    loadPackages(packageQuery.trim())
                }
            },
        )
    }

    killTarget?.let { target ->
        AlertDialog(
            onDismissRequest = { killTarget = null },
            title = { Text("Kill ${target.name}?") },
            text = {
                Text(
                    "Send SIGTERM to PID ${target.pid} (${target.user}). " +
                        "Unsaved work in that process may be lost.",
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        killTarget = null
                        scope.launch {
                            processError = null
                            runCatching { repo.killProcess(target.processId, 15) }
                                .onFailure { processError = it.shortMessage() }
                            loadProcesses()
                        }
                    },
                ) {
                    Text("Kill")
                }
            },
            dismissButton = {
                TextButton(onClick = { killTarget = null }) { Text("Cancel") }
            },
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ServiceEntryRow(
    name: String,
    description: String,
    statusLine: String,
    activeState: String?,
    busy: Boolean,
    onStart: () -> Unit,
    onStop: () -> Unit,
    onRestart: () -> Unit,
) {
    // M6: mirror the reported unit state so redundant Start/Stop taps are disabled.
    val isActive = activeState?.equals("active", ignoreCase = true) == true
    val isInactive = activeState != null && !isActive
    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Text(
            text = name,
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = FontWeight.SemiBold,
        )
        if (description.isNotBlank()) {
            Text(
                text = description,
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Text(
            text = statusLine,
            style = MaterialTheme.typography.labelSmall,
            fontFamily = FontFamily.Monospace,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            TextButton(onClick = onStart, enabled = !busy && !isActive) { Text("Start") }
            TextButton(onClick = onStop, enabled = !busy && isInactive) { Text("Stop") }
            TextButton(onClick = onRestart, enabled = !busy) { Text("Restart") }
        }
    }
}

@Composable
private fun PackageEntryCard(pkg: FfiPackageInfo) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        tonalElevation = 1.dp,
    ) {
        Column(modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = pkg.name,
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier.weight(1f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = pkg.version,
                    style = MaterialTheme.typography.labelSmall,
                    fontFamily = FontFamily.Monospace,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (pkg.description.isNotBlank()) {
                Text(
                    text = pkg.description,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun ProcessEntryCard(
    process: FfiProcessInfo,
    onKill: () -> Unit,
) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        tonalElevation = 1.dp,
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = "${process.name} · ${process.pid}",
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = "${process.user} · ${process.status} · CPU " +
                        "${String.format(Locale.US, "%.1f%%", process.cpuPercent)} · " +
                        formatSizeBytes(process.memoryBytes),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    fontFamily = FontFamily.Monospace,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            TextButton(onClick = onKill) {
                Text("Kill", color = MaterialTheme.colorScheme.error)
            }
        }
    }
}

@Composable
private fun InstallHostPackageDialog(
    manager: String,
    onDismiss: () -> Unit,
    onInstall: (String) -> Unit,
) {
    var packageName by remember { mutableStateOf("") }
    var validationError by remember { mutableStateOf<String?>(null) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Install host package") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    text = "Installing packages invokes the host package manager" +
                        (if (manager.isNotBlank()) " ($manager)" else "") +
                        " with elevated privileges.",
                    style = MaterialTheme.typography.bodySmall,
                )
                OutlinedTextField(
                    value = packageName,
                    onValueChange = { packageName = it },
                    label = { Text("Package name") },
                    singleLine = true,
                )
                validationError?.let { ErrorLabel(it) }
            }
        },
        confirmButton = {
            Button(
                onClick = {
                    val candidate = packageName.trim()
                    when {
                        candidate.isEmpty() -> validationError = "Enter a package name."
                        !PACKAGE_NAME_PATTERN.matches(candidate) ->
                            validationError = "Package names may only contain letters, digits, '.', '+', '-' and '_'."
                        else -> onInstall(candidate)
                    }
                },
            ) {
                Text("Install")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}

// -----------------------------------------------------------------------------
// SettingsLib-patterned shared composables & helpers
// -----------------------------------------------------------------------------

@Composable
private fun SettingsGroupHeader(
    title: String,
    subtitle: String,
    modifier: Modifier = Modifier,
) {
    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(
            text = title,
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
        )
        Text(
            text = subtitle,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun SettingsCard(
    title: String? = null,
    content: @Composable () -> Unit,
) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(22.dp),
        color = MaterialTheme.colorScheme.surfaceContainer,
        tonalElevation = 1.dp,
    ) {
        Column(
            modifier = Modifier.padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            if (title != null) {
                Text(
                    text = title,
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                )
            }
            content()
        }
    }
}

@Composable
private fun PreferenceKeyValue(label: String, value: String) {
    Row(modifier = Modifier.fillMaxWidth()) {
        Text(
            text = label,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.width(116.dp),
        )
        Text(
            text = value.ifBlank { "—" },
            style = MaterialTheme.typography.bodySmall,
            fontFamily = FontFamily.Monospace,
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
private fun ActionResultBlock(result: FfiActionResult) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            text = (if (result.success) "OK: " else "Failed: ") + result.message,
            style = MaterialTheme.typography.bodySmall,
            color = if (result.success) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error,
        )
        if (result.detailsJson.isNotBlank()) {
            MonospaceBlock(formatPrettyJson(result.detailsJson), maxHeight = 180.dp)
        }
    }
}

@Composable
private fun MonospaceBlock(raw: String, maxHeight: Dp = 240.dp) {
    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(max = maxHeight),
        shape = RoundedCornerShape(12.dp),
        color = MaterialTheme.colorScheme.surfaceVariant,
    ) {
        Box(
            modifier = Modifier
                .verticalScroll(rememberScrollState())
                .horizontalScroll(rememberScrollState())
                .padding(10.dp),
        ) {
            SelectionContainer {
                Text(
                    text = raw,
                    fontFamily = FontFamily.Monospace,
                    fontSize = 11.sp,
                    lineHeight = 15.sp,
                )
            }
        }
    }
}

@Composable
private fun ErrorLabel(message: String) {
    Text(
        text = message,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.error,
    )
}

@Composable
private fun InfoLabel(message: String) {
    Text(
        text = message,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.primary,
    )
}

@Composable
private fun MutedLabel(message: String, modifier: Modifier = Modifier) {
    Text(
        text = message,
        modifier = modifier,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun CenteredMuted(message: String) {
    Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        MutedLabel(message)
    }
}

private fun launchAndroidSettings(
    context: Context,
    action: String,
    configureIntent: Intent.() -> Unit = {},
) {
    val intent = Intent(action).apply {
        configureIntent()
        if (context !is Activity) {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
    }
    val launched = runCatching { context.startActivity(intent) }.isSuccess
    if (!launched) {
        val fallback = Intent(Settings.ACTION_SETTINGS).apply {
            if (context !is Activity) {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        }
        val ok = runCatching { context.startActivity(fallback) }.isSuccess
        if (!ok) {
            Toast.makeText(context, "Unable to open Android Settings.", Toast.LENGTH_SHORT).show()
        }
    }
}

private fun parseServiceNameList(raw: String): List<String> {
    if (raw.isBlank()) return emptyList()
    val element = runCatching { Json.parseToJsonElement(raw) }.getOrNull() ?: return emptyList()
    return collectServiceNames(element).distinct()
}

private fun collectServiceNames(element: JsonElement): List<String> = when (element) {
    is JsonPrimitive -> if (element.isString) listOf(element.content) else emptyList()
    is JsonArray -> element.flatMap(::collectServiceNames)
    is JsonObject -> {
        val named = (element["name"] as? JsonPrimitive)?.contentOrNull
        if (named != null) listOf(named) else element.values.flatMap(::collectServiceNames)
    }
    else -> emptyList()
}

private fun formatPrettyJson(raw: String): String {
    if (raw.isBlank()) return raw
    return runCatching {
        val element = Json.parseToJsonElement(raw)
        Json { prettyPrint = true }.encodeToString(JsonElement.serializer(), element)
    }.getOrDefault(raw)
}

private fun formatSizeBytes(bytes: ULong): String {
    if (bytes < 1024uL) return "$bytes B"
    val units = listOf("KiB", "MiB", "GiB", "TiB")
    var value = bytes.toDouble() / 1024.0
    var index = 0
    while (value >= 1024.0 && index < units.lastIndex) {
        value /= 1024.0
        index++
    }
    return String.format(Locale.US, "%.1f %s", value, units[index])
}

private fun formatDurationUptime(seconds: ULong): String {
    val days = seconds / 86_400uL
    val hours = (seconds % 86_400uL) / 3_600uL
    val minutes = (seconds % 3_600uL) / 60uL
    return when {
        days > 0uL -> "${days}d ${hours}h ${minutes}m"
        hours > 0uL -> "${hours}h ${minutes}m"
        else -> "${minutes}m"
    }
}

private fun Throwable.shortMessage(): String =
    message?.takeIf { it.isNotBlank() } ?: (this::class.simpleName ?: "Unexpected error")
