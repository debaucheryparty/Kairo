package dev.kairo.mobile.ui.home

import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.Drawable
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
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Android
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Computer
import androidx.compose.material.icons.rounded.Dashboard
import androidx.compose.material.icons.rounded.DesktopWindows
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material.icons.rounded.ExpandLess
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material.icons.rounded.Notifications
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PhoneAndroid
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.PowerSettingsNew
import androidx.compose.material.icons.rounded.Public
import androidx.compose.material.icons.rounded.PushPin
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material.icons.rounded.SkipPrevious
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material.icons.rounded.ViewCarousel
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ElevatedCard
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.kairo.mobile.core.AppProvisioningState
import dev.kairo.mobile.core.ConnectionState
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.ui.theme.KairoTopBar
import dev.kairo.mobile.ui.theme.hostPlatform
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.kairo_client_ffi.FfiAppLaunchMode
import uniffi.kairo_client_ffi.FfiLinuxApp
import uniffi.kairo_client_ffi.FfiMediaPlayerInfo
import uniffi.kairo_client_ffi.FfiMobileViewport
import uniffi.kairo_client_ffi.FfiNotificationInfo
import uniffi.kairo_client_ffi.FfiRemoteSurface
import uniffi.kairo_client_ffi.FfiSystemMetrics
import java.util.Locale
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.roundToInt

private const val T3_CODE_ANDROID_PACKAGE = "com.t3tools.t3code"
private const val T3_CODE_DOWNLOAD_URL = "https://github.com/pingdotgg/t3code/releases"

private enum class SourceFilter { ALL, HOST, ANDROID }

private data class LocalAndroidApp(
    val packageName: String,
    val activityName: String,
    val label: String,
    val icon: ImageBitmap?,
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HomeScreen(
    repo: KairoRepository,
    onOpenSurface: (String) -> Unit,
    onOpenBrowser: (String?) -> Unit,
    onOpenOnboarding: () -> Unit,
    onOpenTerminal: () -> Unit,
    onOpenFiles: () -> Unit,
    onOpenSystem: (Int) -> Unit,
    onOpenSwitcher: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val focus = LocalFocusManager.current
    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    val density = LocalDensity.current.density

    val connection by repo.connectionState.collectAsStateWithLifecycle()
    val apps by repo.apps.collectAsStateWithLifecycle()
    val surfaces by repo.surfaces.collectAsStateWithLifecycle()
    val metrics by repo.metrics.collectAsStateWithLifecycle()
    val pinned by repo.pinnedAppIds.collectAsStateWithLifecycle()
    val provisioning by repo.appProvisioning.collectAsStateWithLifecycle()
    val mobileViewportMode by repo.mobileViewportMode.collectAsStateWithLifecycle()
    val connected = connection as? ConnectionState.Connected

    var query by rememberSaveable { mutableStateOf("") }
    var filter by rememberSaveable { mutableStateOf(SourceFilter.ALL) }
    var launchingAppId by remember { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }

    val localAndroidApps by produceState<List<LocalAndroidApp>>(emptyList(), context) {
        value = withContext(Dispatchers.IO) { queryLocalAndroidApps(context.packageManager, context.packageName) }
    }
    val hasAndroidT3Code = remember(localAndroidApps) {
        localAndroidApps.any { it.packageName == T3_CODE_ANDROID_PACKAGE }
    }

    // Only real apps reported by the connected host (no invented/fake offline apps).
    val hostApps = remember(apps, pinned, connected) {
        if (connected == null) return@remember emptyList()
        apps.filter { app ->
            app.exec.isNotBlank() ||
                app.isTerminal ||
                app.launchMode in setOf(
                    FfiAppLaunchMode.NATIVE_TERMINAL,
                    FfiAppLaunchMode.NATIVE_FILES,
                    FfiAppLaunchMode.NATIVE_BROWSER,
                )
        }.map { app ->
            // Older agents send image labels even when the actual browser is unknown.
            when {
                app.appId == "safari" && app.name == "Safari" -> app.copy(name = "Browser")
                app.appId == "appstore" && app.name == "App Store" -> app.copy(name = "Packages")
                else -> app
            }
        }.sortedWith(
            compareByDescending<FfiLinuxApp> { it.appId in pinned }
                .thenBy { it.name.lowercase(Locale.US) },
        )
    }

    val needle = query.trim()
    val filteredHostApps = remember(hostApps, needle, filter) {
        if (filter == SourceFilter.ANDROID) return@remember emptyList()
        hostApps.filter { app ->
            needle.isEmpty() || listOf(app.name, app.genericName, app.comment, app.appId, app.exec).any {
                it.contains(needle, ignoreCase = true)
            } || app.categories.any { it.contains(needle, ignoreCase = true) }
        }
    }
    val filteredAndroidApps = remember(localAndroidApps, needle, filter) {
        if (filter == SourceFilter.HOST) return@remember emptyList()
        if (needle.isEmpty()) localAndroidApps
        else localAndroidApps.filter {
            it.label.contains(needle, ignoreCase = true) || it.packageName.contains(needle, ignoreCase = true)
        }
    }

    LaunchedEffect(connected) {
        if (connected != null) repo.refreshHomeData()
    }

    fun phoneViewport(): FfiMobileViewport {
        val wDp = configuration.screenWidthDp.coerceAtLeast(320)
        val hDp = configuration.screenHeightDp.coerceAtLeast(560)
        val scaleMilli = (density * 1000f).roundToInt().coerceIn(1000, 3000)
        return FfiMobileViewport(wDp.toUInt(), hDp.toUInt(), scaleMilli.toUInt())
    }

    fun launchStreamedApp(app: FfiLinuxApp, useMobileTranslate: Boolean = mobileViewportMode) {
        if (launchingAppId != null || connected == null) return
        if (app.exec.isBlank()) {
            error = "${app.name} has no host executable."
            return
        }
        launchingAppId = app.appId
        error = null
        scope.launch {
            try {
                val existingIds = repo.surfaces.value.mapTo(mutableSetOf()) { it.surfaceId }
                val vp = if (useMobileTranslate) phoneViewport() else null
                val result = repo.launchApp(app.appId, app.exec, viewport = vp)
                val screenId = result.nativeScreenId.trim().lowercase(Locale.US)
                if (result.launchMode == FfiAppLaunchMode.NATIVE_TERMINAL || screenId == "terminal") {
                    onOpenTerminal()
                    return@launch
                }
                if (result.launchMode == FfiAppLaunchMode.NATIVE_FILES || screenId == "files") {
                    onOpenFiles()
                    return@launch
                }
                val surfaceId = result.surfaceId.takeIf { it.isNotBlank() }
                    ?: scope.awaitRemoteWindow(repo, app, result.processId, result.state, existingIds)
                if (repo.connectionState.value == connected) onOpenSurface(surfaceId)
            } catch (failure: CancellationException) {
                throw failure
            } catch (failure: Exception) {
                error = failure.shortMessage()
            } finally {
                launchingAppId = null
            }
        }
    }

    fun openHostApp(app: FfiLinuxApp, forceStream: Boolean = false, mobileViewport: Boolean = mobileViewportMode) {
        focus.clearFocus()
        val id = app.appId.removeSuffix(".desktop").lowercase(Locale.US)
        val screen = app.nativeScreenId.trim().lowercase(Locale.US)
        if (!forceStream) {
            when {
                id == "terminal" || screen == "terminal" ||
                    app.isTerminal || app.launchMode == FfiAppLaunchMode.NATIVE_TERMINAL -> {
                    onOpenTerminal()
                    return
                }
                id == "files" || screen == "files" || app.launchMode == FfiAppLaunchMode.NATIVE_FILES -> {
                    onOpenFiles()
                    return
                }
                app.launchMode == FfiAppLaunchMode.NATIVE_BROWSER && app.exec.isBlank() -> {
                    onOpenBrowser(null)
                    return
                }
            }
        }
        if (connected == null) {
            onOpenOnboarding()
            return
        }
        launchStreamedApp(app, useMobileTranslate = mobileViewport)
    }

    fun launchAndroidApp(local: LocalAndroidApp) {
        focus.clearFocus()
        val launchIntent = Intent(Intent.ACTION_MAIN).apply {
            addCategory(Intent.CATEGORY_LAUNCHER)
            setClassName(local.packageName, local.activityName)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        runCatching { context.startActivity(launchIntent) }
            .onFailure { error = "Could not open ${local.label}" }
    }

    fun openOrDownloadT3Code() {
        val installedIntent = context.packageManager.getLaunchIntentForPackage(T3_CODE_ANDROID_PACKAGE)
        if (installedIntent != null) {
            installedIntent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            runCatching { context.startActivity(installedIntent) }
                .onFailure { onOpenBrowser(T3_CODE_DOWNLOAD_URL) }
            return
        }
        val hostT3 = hostApps.firstOrNull {
            it.adapterProfile == "t3code" ||
                it.appId.removeSuffix(".desktop").lowercase(Locale.US) in setOf("t3code", "t3-code")
        }
        if (hostT3 != null && hostT3.exec.isNotBlank()) {
            launchStreamedApp(hostT3)
        } else {
            onOpenBrowser(T3_CODE_DOWNLOAD_URL)
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Kairo") },
                actions = {
                    IconButton(onClick = if (connected != null) onOpenTerminal else onOpenOnboarding) {
                        Icon(Icons.Rounded.Terminal, contentDescription = "Host Terminal")
                    }
                    IconButton(onClick = if (connected != null) onOpenFiles else onOpenOnboarding) {
                        Icon(Icons.Rounded.Folder, contentDescription = "Host Files")
                    }
                    IconButton(onClick = { if (connected != null) onOpenSystem(1) else onOpenOnboarding() }) {
                        Icon(Icons.Rounded.Tune, contentDescription = "Host System & Packages")
                    }
                },
                windowInsets = WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal),
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.surface),
            )
        },
    ) { padding ->
        LazyVerticalGrid(
            columns = GridCells.Fixed(4),
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
                .widthIn(max = 760.dp),
            contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            item(span = { GridItemSpan(maxLineSpan) }) {
                Column(
                    modifier = Modifier.fillMaxWidth().animateContentSize(),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    HostStatusCard(
                        connected = connected,
                        metrics = metrics,
                        windows = surfaces.size,
                        mobileTranslate = mobileViewportMode,
                        hasAndroidT3Code = hasAndroidT3Code,
                        onConnect = onOpenOnboarding,
                        onOpenSwitcher = onOpenSwitcher,
                        onOpenTerminal = onOpenTerminal,
                        onOpenFiles = onOpenFiles,
                        onOpenSystem = { onOpenSystem(2) },
                        onToggleMobileTranslate = { repo.setMobileViewportMode(!mobileViewportMode) },
                        onOpenT3Code = ::openOrDownloadT3Code,
                    )
                    OutlinedTextField(
                        value = query,
                        onValueChange = { query = it },
                        modifier = Modifier.fillMaxWidth(),
                        singleLine = true,
                        shape = RoundedCornerShape(28.dp),
                        placeholder = { Text("Search Android & host apps") },
                        leadingIcon = { Icon(Icons.Rounded.Search, contentDescription = null) },
                        trailingIcon = if (query.isEmpty()) null else {
                            {
                                IconButton(onClick = { query = "" }) {
                                    Icon(Icons.Rounded.Close, contentDescription = "Clear search")
                                }
                            }
                        },
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                        keyboardActions = KeyboardActions(onSearch = { focus.clearFocus() }),
                    )
                    Row(
                        modifier = Modifier.horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        FilterChip(
                            selected = filter == SourceFilter.ALL,
                            onClick = { filter = SourceFilter.ALL },
                            label = { Text("All") },
                        )
                        if (connected != null) {
                            FilterChip(
                                selected = filter == SourceFilter.HOST,
                                onClick = { filter = SourceFilter.HOST },
                                label = { Text("Host (${hostApps.size})") },
                            )
                        }
                        FilterChip(
                            selected = filter == SourceFilter.ANDROID,
                            onClick = { filter = SourceFilter.ANDROID },
                            label = { Text("Android (${localAndroidApps.size})") },
                        )
                    }
                    AnimatedVisibility(visible = error != null) {
                        error?.let { message -> ErrorBanner(message) { error = null } }
                    }
                    AnimatedVisibility(visible = provisioning.running || provisioning.message.isNotBlank()) {
                        AppSetupBanner(provisioning) { repo.dismissAppProvisioning() }
                    }
                }
            }

            if (connected != null && filter != SourceFilter.ANDROID) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    SectionHeader(
                        icon = Icons.Rounded.DesktopWindows,
                        title = "Host Apps",
                        trailing = if (mobileViewportMode) "Mobile Translate ON" else "Desktop 16:9",
                    )
                }
                if (filteredHostApps.isEmpty()) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        EmptyPanel(
                            title = if (needle.isEmpty()) "No remote apps found" else "No matching host apps",
                            detail = if (needle.isEmpty()) {
                                "Install apps on the host or use Terminal and Files from the toolbar."
                            } else {
                                "No host apps matched \"$needle\"."
                            },
                        )
                    }
                } else {
                    items(filteredHostApps, key = { "host:${it.appId}" }) { app ->
                        val isPinned = app.appId in pinned
                        AppGridTile(
                            label = app.name,
                            onOpen = { openHostApp(app) },
                            enabled = launchingAppId == null || app.isTerminal,
                            launching = launchingAppId == app.appId,
                            pinned = isPinned,
                            canStream = app.exec.isNotBlank(),
                            onLaunchMobile = { openHostApp(app, forceStream = true, mobileViewport = true) },
                            onLaunchDesktop = { openHostApp(app, forceStream = true, mobileViewport = false) },
                            onPin = {
                                scope.launch {
                                    runCatching { repo.togglePinnedApp(app.appId) }
                                        .onFailure { error = it.shortMessage() }
                                }
                            },
                            icon = { HostAppBadge(app) },
                        )
                    }
                }
            }

            if (filter != SourceFilter.HOST) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    SectionHeader(
                        icon = Icons.Rounded.Android,
                        title = "Android Apps",
                        trailing = "${filteredAndroidApps.size}",
                    )
                }
                if (filteredAndroidApps.isEmpty()) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        EmptyPanel(
                            title = "No matching Android apps",
                            detail = "Installed Android launcher apps appear here automatically.",
                        )
                    }
                } else {
                    items(filteredAndroidApps, key = { "android:${it.packageName}:${it.activityName}" }) { local ->
                        AppGridTile(
                            label = local.label,
                            onOpen = { launchAndroidApp(local) },
                            icon = { AndroidAppBadge(local) },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun HostStatusCard(
    connected: ConnectionState.Connected?,
    metrics: FfiSystemMetrics?,
    windows: Int,
    mobileTranslate: Boolean,
    hasAndroidT3Code: Boolean,
    onConnect: () -> Unit,
    onOpenSwitcher: () -> Unit,
    onOpenTerminal: () -> Unit,
    onOpenFiles: () -> Unit,
    onOpenSystem: () -> Unit,
    onToggleMobileTranslate: () -> Unit,
    onOpenT3Code: () -> Unit,
) {
    val profile = connected?.handshake?.systemProfile
    val platform = hostPlatform(profile)
    val hostName = connected?.profile?.name?.takeIf { it.isNotBlank() } ?: platform.label
    ElevatedCard(modifier = Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Surface(
                    shape = RoundedCornerShape(12.dp),
                    color = MaterialTheme.colorScheme.primaryContainer,
                ) {
                    Icon(
                        imageVector = platform.icon,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onPrimaryContainer,
                        modifier = Modifier.padding(10.dp).size(22.dp),
                    )
                }
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = if (connected == null) "Local Android Mode" else hostName,
                        style = MaterialTheme.typography.titleMedium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    val cpuRam = metrics?.let {
                        "CPU ${formatPercent(it.cpuUsagePercent)} · RAM ${formatPercent(memoryFraction(it) * 100)}"
                    }
                    Text(
                        text = if (connected == null) {
                            "Connect a Linux, Windows, or macOS host to launch remote apps"
                        } else {
                            listOfNotNull(platform.label, cpuRam).joinToString(" · ")
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                if (connected == null) {
                    FilledTonalButton(onClick = onConnect) {
                        Text("Connect")
                    }
                } else if (windows > 0) {
                    AssistChip(
                        onClick = onOpenSwitcher,
                        label = { Text("$windows open") },
                        leadingIcon = {
                            Icon(Icons.Rounded.ViewCarousel, contentDescription = null, modifier = Modifier.size(16.dp))
                        },
                    )
                }
            }
            Row(
                modifier = Modifier.horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (connected != null) {
                    AssistChip(
                        onClick = onOpenTerminal,
                        label = { Text("Terminal") },
                        leadingIcon = { Icon(Icons.Rounded.Terminal, null, Modifier.size(16.dp)) },
                    )
                    AssistChip(
                        onClick = onOpenFiles,
                        label = { Text("Files") },
                        leadingIcon = { Icon(Icons.Rounded.Folder, null, Modifier.size(16.dp)) },
                    )
                    AssistChip(
                        onClick = onOpenSystem,
                        label = { Text("Packages") },
                        leadingIcon = { Icon(Icons.Rounded.Settings, null, Modifier.size(16.dp)) },
                    )
                }
                FilterChip(
                    selected = mobileTranslate,
                    onClick = onToggleMobileTranslate,
                    label = { Text(if (mobileTranslate) "Mobile Viewport" else "Desktop Viewport") },
                    leadingIcon = {
                        Icon(
                            if (mobileTranslate) Icons.Rounded.PhoneAndroid else Icons.Rounded.DesktopWindows,
                            contentDescription = null,
                            modifier = Modifier.size(16.dp),
                        )
                    },
                )
                AssistChip(
                    onClick = onOpenT3Code,
                    label = { Text(if (hasAndroidT3Code) "Open T3 Code" else "Download T3 Code") },
                    leadingIcon = {
                        Icon(
                            if (hasAndroidT3Code) Icons.Rounded.Public else Icons.Rounded.Download,
                            contentDescription = null,
                            modifier = Modifier.size(16.dp),
                        )
                    },
                )
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun AppGridTile(
    label: String,
    onOpen: () -> Unit,
    enabled: Boolean = true,
    launching: Boolean = false,
    pinned: Boolean = false,
    canStream: Boolean = false,
    onLaunchMobile: (() -> Unit)? = null,
    onLaunchDesktop: (() -> Unit)? = null,
    onPin: (() -> Unit)? = null,
    icon: @Composable () -> Unit,
) {
    var menuOpen by remember { mutableStateOf(false) }
    val hasMenu = onPin != null || (canStream && onLaunchMobile != null)
    Box(modifier = Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(16.dp))
                .combinedClickable(
                    enabled = enabled,
                    role = Role.Button,
                    onClick = onOpen,
                    onLongClick = if (hasMenu) {
                        { menuOpen = true }
                    } else null,
                    onLongClickLabel = "Options for $label",
                )
                .padding(horizontal = 4.dp, vertical = 6.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Box(Modifier.widthIn(max = 56.dp).fillMaxWidth().heightIn(min = 48.dp).aspectRatio(1f)) {
                icon()
                if (pinned && !launching) {
                    Surface(
                        modifier = Modifier.align(Alignment.TopEnd),
                        shape = CircleShape,
                        color = MaterialTheme.colorScheme.primaryContainer,
                    ) {
                        Icon(
                            Icons.Rounded.PushPin,
                            contentDescription = "Pinned",
                            tint = MaterialTheme.colorScheme.onPrimaryContainer,
                            modifier = Modifier.padding(3.dp).size(10.dp),
                        )
                    }
                }
                if (launching) {
                    Box(
                        Modifier
                            .matchParentSize()
                            .clip(RoundedCornerShape(16.dp))
                            .background(MaterialTheme.colorScheme.scrim.copy(alpha = 0.45f)),
                        contentAlignment = Alignment.Center,
                    ) {
                        CircularProgressIndicator(
                            modifier = Modifier.size(22.dp),
                            color = MaterialTheme.colorScheme.onPrimary,
                            strokeWidth = 2.dp,
                        )
                    }
                }
            }
            Text(
                text = label,
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                textAlign = TextAlign.Center,
            )
        }
        if (hasMenu) {
            DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                if (onPin != null) {
                    DropdownMenuItem(
                        text = { Text(if (pinned) "Unpin" else "Pin to top") },
                        onClick = {
                            menuOpen = false
                            onPin()
                        },
                    )
                }
                if (canStream && onLaunchMobile != null) {
                    DropdownMenuItem(
                        text = { Text("Launch Translated (Mobile)") },
                        onClick = {
                            menuOpen = false
                            onLaunchMobile()
                        },
                    )
                }
                if (canStream && onLaunchDesktop != null) {
                    DropdownMenuItem(
                        text = { Text("Launch Desktop (16:9)") },
                        onClick = {
                            menuOpen = false
                            onLaunchDesktop()
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun HostAppBadge(app: FfiLinuxApp) {
    val artwork by produceState<ImageBitmap?>(null, app.iconPng) {
        value = withContext(Dispatchers.Default) {
            if (app.iconPng.isEmpty()) null else runCatching {
                BitmapFactory.decodeByteArray(app.iconPng, 0, app.iconPng.size)?.asImageBitmap()
            }.getOrNull()
        }
    }
    Surface(
        modifier = Modifier.fillMaxSize(),
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.secondaryContainer,
    ) {
        Box(contentAlignment = Alignment.Center) {
            when {
                artwork != null -> Image(artwork!!, null, Modifier.fillMaxSize(0.74f), contentScale = ContentScale.Fit)
                app.isTerminal -> Icon(
                    Icons.Rounded.Terminal,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.onSecondaryContainer,
                    modifier = Modifier.fillMaxSize(0.50f),
                )
                else -> Text(
                    text = app.name.trim().firstOrNull()?.uppercaseChar()?.toString() ?: "?",
                    style = MaterialTheme.typography.titleLarge,
                    color = MaterialTheme.colorScheme.onSecondaryContainer,
                    fontWeight = FontWeight.SemiBold,
                )
            }
        }
    }
}

@Composable
private fun AndroidAppBadge(app: LocalAndroidApp) {
    Surface(
        modifier = Modifier.fillMaxSize(),
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
    ) {
        Box(contentAlignment = Alignment.Center) {
            if (app.icon != null) {
                Image(app.icon, app.label, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            } else {
                Icon(
                    Icons.Rounded.Android,
                    contentDescription = null,
                    modifier = Modifier.fillMaxSize(0.55f),
                    tint = MaterialTheme.colorScheme.primary,
                )
            }
        }
    }
}

@Composable
fun AppSwitcherScreen(repo: KairoRepository, onBack: () -> Unit, onOpenSurface: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    val surfaces by repo.surfaces.collectAsStateWithLifecycle()
    val snapshots by repo.latestSnapshotBySurface.collectAsStateWithLifecycle()
    var error by remember { mutableStateOf<String?>(null) }
    var focusingId by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(repo) { remoteProbe { repo.listSurfaces() } }

    fun focusAndOpen(surface: FfiRemoteSurface) {
        if (focusingId != null) return
        focusingId = surface.surfaceId
        error = null
        scope.launch {
            try {
                val focused = runCatching { repo.focusSurface(surface.surfaceId) }.getOrDefault(false)
                if (!focused) error = "The host did not confirm focus for this window."
                onOpenSurface(surface.surfaceId)
            } finally {
                focusingId = null
            }
        }
    }

    Scaffold(topBar = { KairoTopBar("Remote Windows", onBack) }) { padding ->
        LazyVerticalGrid(
            columns = GridCells.Adaptive(minSize = 260.dp),
            modifier = Modifier.fillMaxSize().padding(padding),
            contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            error?.let { message ->
                item(span = { GridItemSpan(maxLineSpan) }) { ErrorBanner(message) { error = null } }
            }
            if (surfaces.isEmpty()) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    EmptyPanel(
                        "No host windows",
                        "Launch an app from Home or connect a host to view running windows here.",
                    )
                }
            } else {
                items(surfaces, key = { it.surfaceId }) { surface ->
                    val frame = snapshots[surface.surfaceId]
                    val previewHolder = remember(surface.surfaceId) { mutableStateOf<ImageBitmap?>(null) }
                    val stillRequested = remember(surface.surfaceId) { mutableStateOf(false) }
                    LaunchedEffect(surface.surfaceId, frame) {
                        val live = frame?.let {
                            withContext(Dispatchers.Default) {
                                decodeRgbaPreview(it.codec, it.width.toLong(), it.height.toLong(), it.data)
                            }
                        }
                        if (live != null) {
                            previewHolder.value = live
                            return@LaunchedEffect
                        }
                        if (stillRequested.value) return@LaunchedEffect
                        stillRequested.value = true
                        val still = repo.snapshotSurface(surface.surfaceId)
                        if (still != null && still.success && still.rgba.isNotEmpty()) {
                            val decoded = withContext(Dispatchers.Default) {
                                decodeRgbaPreview("raw_rgba", still.width.toLong(), still.height.toLong(), still.rgba)
                            }
                            if (decoded != null) previewHolder.value = decoded
                        }
                    }
                    WindowCard(
                        surface = surface,
                        preview = previewHolder.value,
                        focusing = focusingId == surface.surfaceId,
                        onOpen = { focusAndOpen(surface) },
                        onClose = {
                            scope.launch {
                                runCatching {
                                    check(repo.closeSurface(surface.surfaceId)) {
                                        "The host could not close this window."
                                    }
                                }.onFailure { error = it.shortMessage() }
                            }
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun WindowCard(
    surface: FfiRemoteSurface,
    preview: ImageBitmap?,
    focusing: Boolean,
    onOpen: () -> Unit,
    onClose: () -> Unit,
) {
    val label = surface.title.ifBlank { "Untitled window" }
    val wmClass = surface.appId.ifBlank { "unknown" }
    ElevatedCard(modifier = Modifier.fillMaxWidth()) {
        Column {
            Surface(onClick = onOpen, enabled = !focusing, modifier = Modifier.fillMaxWidth()) {
                Box(
                    Modifier.fillMaxWidth().aspectRatio(1.9f)
                        .background(MaterialTheme.colorScheme.surfaceContainerHighest),
                    contentAlignment = Alignment.Center,
                ) {
                    if (preview != null) {
                        Image(preview, "Focus $label", Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
                    } else {
                        Icon(Icons.Rounded.Computer, "Focus $label", Modifier.size(42.dp))
                    }
                    if (focusing) {
                        Box(
                            Modifier.matchParentSize().background(Color.Black.copy(alpha = 0.4f)),
                            contentAlignment = Alignment.Center,
                        ) {
                            CircularProgressIndicator(Modifier.size(28.dp), color = Color.White, strokeWidth = 2.dp)
                        }
                    }
                }
            }
            Row(
                Modifier.padding(start = 14.dp, end = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f).padding(vertical = 8.dp)) {
                    Text(
                        label,
                        style = MaterialTheme.typography.titleMedium,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        wmClass,
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                IconButton(onClick = onClose) {
                    Icon(Icons.Rounded.Close, "Close $label")
                }
            }
        }
    }
}

@Composable
fun ControlCenterScreen(
    repo: KairoRepository,
    onBack: () -> Unit,
    onOpenSwitcher: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenHosts: () -> Unit,
    onDisconnected: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val connection by repo.connectionState.collectAsStateWithLifecycle()
    val surfaces by repo.surfaces.collectAsStateWithLifecycle()
    val metrics by repo.metrics.collectAsStateWithLifecycle()
    val players by repo.mediaPlayers.collectAsStateWithLifecycle()
    val notifications by repo.notifications.collectAsStateWithLifecycle()
    val mobileMode by repo.mobileViewportMode.collectAsStateWithLifecycle()
    val connected = connection as? ConnectionState.Connected
    val profile = connected?.handshake?.systemProfile
    val platform = hostPlatform(profile)
    var expanded by rememberSaveable { mutableStateOf(true) }
    var error by remember { mutableStateOf<String?>(null) }

    Scaffold(
        topBar = {
            KairoTopBar("Controls", onBack) {
                IconButton(onClick = { scope.launch { repo.refreshHomeData() } }, enabled = connected != null) {
                    Icon(Icons.Rounded.Refresh, "Refresh host status")
                }
                IconButton(
                    onClick = {
                        scope.launch {
                            runCatching { repo.disconnect() }
                                .onSuccess { onDisconnected() }
                                .onFailure { error = it.shortMessage() }
                        }
                    },
                    enabled = connected != null,
                ) {
                    Icon(Icons.Rounded.PowerSettingsNew, "Disconnect from host")
                }
            }
        },
    ) { padding ->
        LazyColumn(
            modifier = Modifier.fillMaxSize().padding(padding),
            horizontalAlignment = Alignment.CenterHorizontally,
            contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            error?.let { msg ->
                item { ErrorBanner(msg) { error = null } }
            }
            item {
                ElevatedCard(Modifier.widthIn(max = 660.dp).fillMaxWidth()) {
                    Column {
                        ListItem(
                            modifier = Modifier.clickable(onClick = onOpenHosts),
                            leadingContent = { Icon(platform.icon, contentDescription = null) },
                            headlineContent = { Text("Host Connection") },
                            supportingContent = {
                                Text(
                                    if (connected == null) "Not connected"
                                    else connected.profile.name.ifBlank { platform.label },
                                )
                            },
                        )
                        ListItem(
                            modifier = Modifier.clickable(onClick = onOpenSwitcher),
                            leadingContent = { Icon(Icons.Rounded.ViewCarousel, contentDescription = null) },
                            headlineContent = { Text("Remote Windows") },
                            supportingContent = { Text("${surfaces.size} running") },
                        )
                        ListItem(
                            modifier = Modifier.clickable(onClick = onOpenSettings),
                            leadingContent = { Icon(Icons.Rounded.Dashboard, contentDescription = null) },
                            headlineContent = { Text("Host Packages, Services & Metrics") },
                            supportingContent = {
                                Text(
                                    metrics?.let { "CPU ${formatPercent(it.cpuUsagePercent)}" }
                                        ?: (profile?.osName?.ifBlank { platform.label } ?: platform.label),
                                )
                            },
                        )
                        ListItem(
                            modifier = Modifier.clickable { repo.setMobileViewportMode(!mobileMode) },
                            leadingContent = { Icon(Icons.Rounded.PhoneAndroid, contentDescription = null) },
                            headlineContent = { Text("Mobile Portrait App Translation") },
                            supportingContent = {
                                Text(
                                    if (mobileMode) {
                                        "Adapts launched host apps to phone width & DPI"
                                    } else {
                                        "Uses desktop 16:9 layout for remote apps"
                                    },
                                )
                            },
                            trailingContent = {
                                Switch(
                                    checked = mobileMode,
                                    onCheckedChange = { repo.setMobileViewportMode(it) },
                                )
                            },
                        )
                    }
                }
            }
            item {
                Box(Modifier.widthIn(max = 660.dp).fillMaxWidth()) {
                    if (players.isEmpty()) {
                        EmptyPanel("Media", "No active remote media players.")
                    } else {
                        MediaSection(players) { playerId, action ->
                            scope.launch {
                                runCatching { repo.mediaControl(playerId, action) }
                                    .onFailure { error = it.shortMessage() }
                            }
                        }
                    }
                }
            }
            item {
                Box(Modifier.widthIn(max = 660.dp).fillMaxWidth()) {
                    if (notifications.isEmpty()) {
                        EmptyPanel("Notifications", "No remote notifications.")
                    } else {
                        NotificationTray(notifications, expanded, { expanded = !expanded }) { id ->
                            scope.launch {
                                runCatching { repo.closeNotification(id) }
                                    .onFailure { error = it.shortMessage() }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun EmptyPanel(title: String, detail: String) {
    OutlinedCard(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(title, style = MaterialTheme.typography.titleSmall)
            Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun MediaSection(
    players: List<FfiMediaPlayerInfo>,
    onControl: (String, String) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionHeader(
            icon = Icons.Rounded.MusicNote,
            title = "Media",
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
    ElevatedCard(Modifier.width(280.dp)) {
        Column(
            modifier = Modifier.padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Surface(
                    modifier = Modifier.size(44.dp),
                    shape = RoundedCornerShape(12.dp),
                    color = MaterialTheme.colorScheme.tertiaryContainer,
                ) {
                    Box(contentAlignment = Alignment.Center) {
                        Icon(
                            imageVector = Icons.Rounded.MusicNote,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.onTertiaryContainer,
                        )
                    }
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

@Composable
private fun NotificationTray(
    notifications: List<FfiNotificationInfo>,
    expanded: Boolean,
    onToggle: () -> Unit,
    onDismiss: (String) -> Unit,
) {
    ElevatedCard(Modifier.fillMaxWidth()) {
        Column(modifier = Modifier.animateContentSize()) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .clickable(role = Role.Button, onClick = onToggle)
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
                Text("Notifications", style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                Surface(shape = CircleShape, color = MaterialTheme.colorScheme.primaryContainer) {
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
            AnimatedVisibility(visible = expanded) {
                Column(
                    modifier = Modifier.padding(start = 12.dp, end = 12.dp, bottom = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    notifications.forEach { notification ->
                        NotificationCard(notification) { onDismiss(notification.id) }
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
    Card(
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerHigh),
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
            IconButton(onClick = onDismiss) {
                Icon(
                    imageVector = Icons.Rounded.Close,
                    contentDescription = "Dismiss ${notification.appName} notification",
                    modifier = Modifier.size(16.dp),
                )
            }
        }
    }
}

private fun queryLocalAndroidApps(pm: PackageManager, selfPackage: String): List<LocalAndroidApp> {
    val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
    val resolved = runCatching { pm.queryIntentActivities(intent, 0) }.getOrDefault(emptyList())
    return resolved
        .mapNotNull { info ->
            val pkg = info.activityInfo?.packageName ?: return@mapNotNull null
            val act = info.activityInfo?.name ?: return@mapNotNull null
            if (pkg == selfPackage) return@mapNotNull null
            val label = runCatching { info.loadLabel(pm).toString() }.getOrElse { pkg }
            val bitmap = runCatching { info.loadIcon(pm).toBitmapOrNull(128) }.getOrNull()
            LocalAndroidApp(pkg, act, label, bitmap)
        }
        .distinctBy { "${it.packageName}:${it.activityName}" }
        .sortedBy { it.label.lowercase(Locale.US) }
}

private fun Drawable.toBitmapOrNull(sizePx: Int): ImageBitmap? {
    if (this is BitmapDrawable && bitmap != null) {
        return bitmap.asImageBitmap()
    }
    val w = intrinsicWidth.takeIf { it > 0 } ?: sizePx
    val h = intrinsicHeight.takeIf { it > 0 } ?: sizePx
    val bmp = Bitmap.createBitmap(w.coerceAtMost(256), h.coerceAtMost(256), Bitmap.Config.ARGB_8888)
    val canvas = Canvas(bmp)
    setBounds(0, 0, canvas.width, canvas.height)
    draw(canvas)
    return bmp.asImageBitmap()
}

private suspend fun CoroutineScope.awaitRemoteWindow(
    repo: KairoRepository,
    app: FfiLinuxApp,
    processId: String,
    launchState: String,
    previousIds: Set<String>,
): String {
    val exitMessage = "${app.name} exited before opening a window."
    if (launchState.lowercase() in setOf("exited", "failed", "zombie")) error(exitMessage)

    fun findWindow(windows: List<FfiRemoteSurface>): String? =
        windows.firstOrNull {
            it.appId == app.appId && it.surfaceId.isNotBlank() && it.surfaceId !in previousIds
        }?.surfaceId

    val outcome = CompletableDeferred<String>()
    val events = launch {
        val windows = repo.surfaces.first { findWindow(it) != null }
        findWindow(windows)?.let { outcome.complete(it) }
    }
    val probe = launch {
        while (!outcome.isCompleted) {
            val windows = remoteProbe { repo.listSurfaces() }
            findWindow(windows.orEmpty())?.let {
                outcome.complete(it)
                return@launch
            }
            if (processId.isNotBlank()) {
                val processes = remoteProbe { repo.listProcesses() }
                if (processes != null && processes.none {
                        it.processId == processId && it.status !in setOf("exited", "failed", "zombie")
                    }
                ) {
                    val window = findWindow(repo.surfaces.value)
                        ?: findWindow(remoteProbe { repo.listSurfaces() }.orEmpty())
                    if (window != null) outcome.complete(window)
                    else outcome.completeExceptionally(IllegalStateException(exitMessage))
                    return@launch
                }
            }
            delay(180)
        }
    }
    return try {
        withTimeoutOrNull(3_500L) { outcome.await() }
            ?: error("${app.name} did not open a remote window in time.")
    } finally {
        events.cancel()
        probe.cancel()
    }
}

private suspend fun <T> remoteProbe(request: suspend () -> T): T? =
    try {
        request()
    } catch (failure: CancellationException) {
        throw failure
    } catch (_: Exception) {
        null
    }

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

@Composable
private fun SectionHeader(icon: ImageVector, title: String, trailing: String? = null) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(horizontal = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            imageVector = icon,
            contentDescription = null,
            modifier = Modifier.size(18.dp),
            tint = MaterialTheme.colorScheme.primary,
        )
        Text(text = title, style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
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
private fun AppSetupBanner(state: AppProvisioningState, onDismiss: () -> Unit) {
    val container =
        if (state.failed) MaterialTheme.colorScheme.errorContainer
        else MaterialTheme.colorScheme.secondaryContainer
    val content =
        if (state.failed) MaterialTheme.colorScheme.onErrorContainer
        else MaterialTheme.colorScheme.onSecondaryContainer
    Card(
        modifier = Modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(containerColor = container),
    ) {
        Row(
            modifier = Modifier.padding(start = 12.dp, end = 4.dp, top = 8.dp, bottom = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (state.running) {
                CircularProgressIndicator(modifier = Modifier.size(16.dp), strokeWidth = 2.dp, color = content)
            } else {
                Icon(
                    imageVector = if (state.failed) Icons.Rounded.ErrorOutline else Icons.Rounded.Refresh,
                    contentDescription = null,
                    tint = content,
                    modifier = Modifier.size(18.dp),
                )
            }
            Text(
                text = if (state.running) "Installing declared host packages…" else state.message,
                style = MaterialTheme.typography.bodySmall,
                color = content,
                modifier = Modifier.weight(1f),
            )
            if (!state.running) {
                TextButton(onClick = onDismiss) { Text("Dismiss", color = content) }
            }
        }
    }
}

@Composable
private fun ErrorBanner(message: String, onDismiss: () -> Unit) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer),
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

private fun memoryFraction(metrics: FfiSystemMetrics): Float {
    if (metrics.memoryTotalBytes == 0UL) return 0f
    return (metrics.memoryUsedBytes.toDouble() / metrics.memoryTotalBytes.toDouble())
        .toFloat()
        .coerceIn(0f, 1f)
}

private fun Throwable.shortMessage(): String =
    message?.takeIf { it.isNotBlank() } ?: (this::class.simpleName ?: "Unexpected error")

private fun formatPercent(value: Float): String = String.format(Locale.getDefault(), "%.0f%%", value)
