package dev.kairo.mobile.ui.home

import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.Drawable
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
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
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Android
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Computer
import androidx.compose.material.icons.rounded.Dashboard
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material.icons.rounded.ExpandLess
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material.icons.rounded.Notifications
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PhoneAndroid
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.PowerSettingsNew
import androidx.compose.material.icons.rounded.PushPin
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material.icons.rounded.SkipPrevious
import androidx.compose.material.icons.rounded.SystemUpdate
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material.icons.rounded.ViewCarousel
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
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
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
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
import dev.kairo.mobile.ui.theme.AppIconShape
import dev.kairo.mobile.ui.theme.CoreSystemIcon
import dev.kairo.mobile.ui.theme.FrostedPanel
import dev.kairo.mobile.ui.theme.IosMotion
import dev.kairo.mobile.ui.theme.ShellSquircle
import dev.kairo.mobile.ui.theme.ShellTopBar
import dev.kairo.mobile.ui.theme.Wire
import dev.kairo.mobile.ui.theme.framedShape
import dev.kairo.mobile.ui.theme.hostPlatform
import dev.kairo.mobile.ui.theme.iosPressScale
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
import uniffi.kairo_client_ffi.FfiAppOrigin
import uniffi.kairo_client_ffi.FfiAppVisibility
import uniffi.kairo_client_ffi.FfiLinuxApp
import uniffi.kairo_client_ffi.FfiMediaPlayerInfo
import uniffi.kairo_client_ffi.FfiMobileViewport
import uniffi.kairo_client_ffi.FfiNotificationInfo
import uniffi.kairo_client_ffi.FfiRemoteSurface
import uniffi.kairo_client_ffi.FfiSystemMetrics
import java.util.Locale
import kotlin.math.absoluteValue
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.roundToInt

private data class LocalAndroidApp(
    val packageName: String,
    val activityName: String,
    val label: String,
    val icon: ImageBitmap?,
)

private const val T3_CODE_ANDROID_PACKAGE = "com.t3tools.t3code"
private const val T3_CODE_DOWNLOAD_URL = "https://github.com/pingdotgg/t3code/releases"

private val CORE_ICON_IDS = setOf(
    "safari", "browser", "files", "terminal", "activity",
    "appstore", "settings", "hosts", "notes", "calculator",
    "t3code", "t3-code",
)

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun HomeScreen(
    repo: KairoRepository,
    onOpenSurface: (String) -> Unit,
    onOpenBrowser: (String?) -> Unit,
    onOpenOnboarding: () -> Unit,
    onOpenTerminal: () -> Unit,
    onOpenFiles: () -> Unit,
    onOpenControlCenter: () -> Unit,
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

    val pagerState = rememberPagerState(initialPage = 0) { 2 }
    var query by rememberSaveable { mutableStateOf("") }
    var category by rememberSaveable { mutableStateOf<String?>(null) }
    var launchingAppId by remember { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }

    val localAndroidApps by produceState<List<LocalAndroidApp>>(emptyList(), context) {
        value = withContext(Dispatchers.IO) { queryLocalAndroidApps(context.packageManager, context.packageName) }
    }

    val homeApps = remember(apps, pinned) {
        val eligible = apps.filter { app ->
            app.appId in pinned ||
                app.visibility == FfiAppVisibility.HOME ||
                app.origin == FfiAppOrigin.CORE ||
                app.adapterProfile == "t3code"
        }
        val base = if (eligible.isNotEmpty()) eligible.toMutableList() else defaultOfflineCoreApps().toMutableList()
        if (base.none {
                it.appId.removeSuffix(".desktop").lowercase(Locale.US) in setOf("t3code", "t3-code") ||
                    it.adapterProfile == "t3code"
            }
        ) {
            base += defaultT3CodeApp()
        }
        base.sortedWith(
            compareByDescending<FfiLinuxApp> { it.appId in pinned }
                .thenBy { if (it.origin == FfiAppOrigin.CORE) 0 else 1 }
                .thenBy { it.name.lowercase(Locale.US) },
        )
    }

    val allCatalogApps = remember(apps, pinned) {
        val base = if (apps.isNotEmpty()) apps else defaultOfflineCoreApps()
        base.sortedWith(compareByDescending<FfiLinuxApp> { it.appId in pinned }.thenBy { it.name.lowercase(Locale.US) })
    }
    val library = remember(allCatalogApps) { allCatalogApps.groupBy(::appCategory).toSortedMap() }
    val selectedCategory = category?.takeIf { it in library }
    val needle = query.trim()

    val filteredRemote = remember(allCatalogApps, library, selectedCategory, needle) {
        (selectedCategory?.let(library::get) ?: allCatalogApps).filter { app ->
            needle.isEmpty() || listOf(app.name, app.genericName, app.comment, app.appId, app.exec).any {
                it.contains(needle, ignoreCase = true)
            } || app.categories.any { it.contains(needle, ignoreCase = true) }
        }
    }
    val filteredAndroid = remember(localAndroidApps, needle) {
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

    fun launchStreamedApp(app: FfiLinuxApp) {
        if (launchingAppId != null || connected == null) return
        if (app.exec.isBlank()) {
            error = "${app.name} is not installed on the host yet. Open App Store to install it."
            return
        }
        launchingAppId = app.appId
        error = null
        scope.launch {
            try {
                val existingIds = repo.surfaces.value.mapTo(mutableSetOf()) { it.surfaceId }
                val vp = if (mobileViewportMode) phoneViewport() else null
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

    fun openApp(app: FfiLinuxApp, forceStream: Boolean = false) {
        focus.clearFocus()
        val id = app.appId.removeSuffix(".desktop").lowercase(Locale.US)
        val screen = app.nativeScreenId.trim().lowercase(Locale.US)
        if (!forceStream) {
            when {
                id == "t3code" || id == "t3-code" || app.adapterProfile == "t3code" -> {
                    val installedIntent = context.packageManager.getLaunchIntentForPackage(T3_CODE_ANDROID_PACKAGE)
                    if (installedIntent != null) {
                        installedIntent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        runCatching { context.startActivity(installedIntent) }
                            .onFailure { onOpenBrowser(T3_CODE_DOWNLOAD_URL) }
                        return
                    }
                    if (connected != null && app.exec.isNotBlank()) {
                        launchStreamedApp(app)
                    } else {
                        onOpenBrowser(T3_CODE_DOWNLOAD_URL)
                    }
                    return
                }
                id == "hosts" || screen == "hosts" -> {
                    onOpenOnboarding()
                    return
                }
                id == "terminal" || screen == "terminal" ||
                    app.isTerminal || app.launchMode == FfiAppLaunchMode.NATIVE_TERMINAL -> {
                    onOpenTerminal()
                    return
                }
                id == "files" || screen == "files" || app.launchMode == FfiAppLaunchMode.NATIVE_FILES -> {
                    onOpenFiles()
                    return
                }
                id == "safari" || screen == "safari" || id == "browser" ||
                    app.launchMode == FfiAppLaunchMode.NATIVE_BROWSER -> {
                    onOpenBrowser(null)
                    return
                }
                id == "appstore" || screen == "appstore" -> {
                    onOpenSystem(2)
                    return
                }
                id == "activity" || screen == "activity" || id == "settings" || screen == "settings" ||
                    screen == "system" || app.launchMode == FfiAppLaunchMode.NATIVE_UI -> {
                    if (app.exec.isBlank() || id in setOf("activity", "settings", "appstore", "system")) {
                        onOpenSystem(if (id == "settings") 0 else 1)
                        return
                    }
                }
            }
        }
        if (connected == null) {
            onOpenOnboarding()
            return
        }
        if (app.exec.isBlank()) {
            onOpenSystem(2)
            return
        }
        launchStreamedApp(app)
    }

    fun launchAndroidApp(local: LocalAndroidApp) {
        val launchIntent = Intent(Intent.ACTION_MAIN).apply {
            addCategory(Intent.CATEGORY_LAUNCHER)
            setClassName(local.packageName, local.activityName)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        runCatching { context.startActivity(launchIntent) }
            .onFailure { error = "Could not open ${local.label}" }
    }

    Column(
        Modifier.fillMaxSize().windowInsetsPadding(
            WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal),
        ),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        HorizontalPager(
            state = pagerState,
            modifier = Modifier.weight(1f).fillMaxWidth(),
        ) { page ->
            val pageModifier = Modifier
                .fillMaxSize()
                .widthIn(max = 720.dp)
                .graphicsLayer {
                    val pageOffset = ((pagerState.currentPage - page) + pagerState.currentPageOffsetFraction)
                        .absoluteValue
                        .coerceIn(0f, 1f)
                    val s = 1f - 0.05f * pageOffset
                    scaleX = s
                    scaleY = s
                    alpha = 1f - 0.22f * pageOffset
                }
            if (page == 0) {
                LazyVerticalGrid(
                    columns = GridCells.Fixed(4),
                    modifier = pageModifier,
                    contentPadding = PaddingValues(horizontal = 16.dp, vertical = 10.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalArrangement = Arrangement.spacedBy(14.dp),
                ) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        Column(
                            modifier = Modifier.fillMaxWidth().animateContentSize(),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            HostIsland(
                                connected = connected,
                                metrics = metrics,
                                windows = surfaces.size,
                                onClick = if (connected == null) onOpenOnboarding else onOpenSwitcher,
                            )
                            AnimatedVisibility(
                                visible = error != null,
                                enter = expandVertically(spring(dampingRatio = IosMotion.smooth.dampingRatio, stiffness = IosMotion.smooth.stiffness)) + fadeIn(tween(180)),
                                exit = shrinkVertically(spring(dampingRatio = IosMotion.smooth.dampingRatio, stiffness = IosMotion.smooth.stiffness)) + fadeOut(tween(140)),
                            ) {
                                error?.let { message ->
                                    ErrorBanner(message) { error = null }
                                }
                            }
                            AnimatedVisibility(
                                visible = provisioning.running || provisioning.message.isNotBlank(),
                                enter = expandVertically(spring(dampingRatio = IosMotion.smooth.dampingRatio, stiffness = IosMotion.smooth.stiffness)) + fadeIn(tween(180)),
                                exit = shrinkVertically(spring(dampingRatio = IosMotion.smooth.dampingRatio, stiffness = IosMotion.smooth.stiffness)) + fadeOut(tween(140)),
                            ) {
                                AppSetupBanner(provisioning) { repo.dismissAppProvisioning() }
                            }
                        }
                    }
                    items(homeApps, key = { "home:${it.appId}" }) { app ->
                        val isPinned = app.appId in pinned
                        HomeIcon(
                            label = app.name,
                            onOpen = { openApp(app) },
                            enabled = launchingAppId == null || app.isTerminal,
                            launching = launchingAppId == app.appId,
                            pinned = isPinned,
                            canStream = app.exec.isNotBlank() && connected != null,
                            onStreamDesktop = { openApp(app, forceStream = true) },
                            onPin = {
                                scope.launch {
                                    runCatching { repo.togglePinnedApp(app.appId) }
                                        .onFailure { error = it.shortMessage() }
                                }
                            },
                            icon = { RemoteIcon(app) },
                        )
                    }
                }
            } else {
                LazyVerticalGrid(
                    columns = GridCells.Fixed(4),
                    modifier = pageModifier,
                    contentPadding = PaddingValues(horizontal = 16.dp, vertical = 10.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalArrangement = Arrangement.spacedBy(14.dp),
                ) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        Spotlight(query, onChange = {
                            query = it
                            category = null
                        })
                    }
                    if (needle.isBlank() && library.isNotEmpty()) {
                        item(span = { GridItemSpan(maxLineSpan) }) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Text(
                                    "App Library",
                                    modifier = Modifier.weight(1f),
                                    style = MaterialTheme.typography.titleLarge,
                                    fontWeight = FontWeight.Bold,
                                )
                                if (selectedCategory != null) {
                                    TextButton(onClick = { category = null }) { Text("Show all") }
                                }
                            }
                        }
                        items(library.entries.toList(), key = { "cat:${it.key}" }, span = { GridItemSpan(2) }) { group ->
                            CategoryCard(group.key, group.value, selectedCategory == group.key) {
                                focus.clearFocus()
                                category = group.key.takeUnless { it == selectedCategory }
                            }
                        }
                    }
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        Text(
                            selectedCategory ?: if (needle.isBlank()) "Remote Apps & Utilities" else "Remote Results",
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.SemiBold,
                        )
                    }
                    items(filteredRemote, key = { "lib:${it.appId}" }) { app ->
                        val isPinned = app.appId in pinned
                        HomeIcon(
                            label = app.name,
                            onOpen = { openApp(app) },
                            enabled = launchingAppId == null || app.isTerminal,
                            launching = launchingAppId == app.appId,
                            pinned = isPinned,
                            canStream = app.exec.isNotBlank() && connected != null,
                            onStreamDesktop = { openApp(app, forceStream = true) },
                            onPin = {
                                scope.launch {
                                    runCatching { repo.togglePinnedApp(app.appId) }
                                        .onFailure { error = it.shortMessage() }
                                }
                            },
                            icon = { RemoteIcon(app) },
                        )
                    }
                    if (filteredAndroid.isNotEmpty()) {
                        item(span = { GridItemSpan(maxLineSpan) }) {
                            Row(
                                modifier = Modifier.padding(top = 8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                Icon(Icons.Rounded.Android, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.primary)
                                Text(
                                    "Phone Android Apps",
                                    style = MaterialTheme.typography.titleMedium,
                                    fontWeight = FontWeight.SemiBold,
                                )
                            }
                        }
                        items(filteredAndroid, key = { "android:${it.packageName}:${it.activityName}" }) { local ->
                            HomeIcon(
                                label = local.label,
                                onOpen = { launchAndroidApp(local) },
                                icon = { AndroidAppBadge(local) },
                            )
                        }
                    }
                }
            }
        }

        Row(
            modifier = Modifier.padding(vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Surface(
                onClick = { scope.launch { pagerState.animateScrollToPage(if (pagerState.currentPage == 0) 1 else 0) } },
                shape = CircleShape,
                color = MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.72f),
                border = BorderStroke(0.5.dp, Wire),
                modifier = Modifier.heightIn(min = 34.dp),
            ) {
                Row(
                    modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Icon(Icons.Rounded.Search, contentDescription = "Search & App Library", modifier = Modifier.size(14.dp))
                    Text(
                        if (pagerState.currentPage == 0) "Search" else "Home",
                        style = MaterialTheme.typography.labelMedium,
                    )
                    Spacer(Modifier.width(2.dp))
                    repeat(2) { idx ->
                        val selected = pagerState.currentPage == idx
                        val dotWidth by animateDpAsState(
                            targetValue = if (selected) 18.dp else 6.dp,
                            animationSpec = spring(
                                dampingRatio = IosMotion.snappy.dampingRatio,
                                stiffness = IosMotion.snappy.stiffness,
                            ),
                            label = "pageDotWidth",
                        )
                        val dotColor by animateColorAsState(
                            targetValue = if (selected) {
                                MaterialTheme.colorScheme.primary
                            } else {
                                MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.45f)
                            },
                            animationSpec = tween(180),
                            label = "pageDotColor",
                        )
                        Box(
                            Modifier
                                .width(dotWidth)
                                .height(6.dp)
                                .clip(CircleShape)
                                .background(dotColor),
                        )
                    }
                }
            }
        }
    }
}

private fun defaultOfflineCoreApps(): List<FfiLinuxApp> {
    fun core(id: String, name: String, mode: FfiAppLaunchMode) = FfiLinuxApp(
        appId = id,
        name = name,
        genericName = "",
        comment = "",
        icon = id,
        exec = "",
        categories = emptyList(),
        isTerminal = mode == FfiAppLaunchMode.NATIVE_TERMINAL,
        iconPng = ByteArray(0),
        platform = "kairo",
        appKind = if (mode == FfiAppLaunchMode.NATIVE_TERMINAL) "terminal" else "gui",
        origin = FfiAppOrigin.CORE,
        visibility = FfiAppVisibility.HOME,
        launchMode = mode,
        nativeScreenId = id,
        adapterProfile = id,
    )
    return listOf(
        core("safari", "Safari", FfiAppLaunchMode.NATIVE_BROWSER),
        core("files", "Files", FfiAppLaunchMode.NATIVE_FILES),
        core("terminal", "Terminal", FfiAppLaunchMode.NATIVE_TERMINAL),
        core("activity", "Activity", FfiAppLaunchMode.NATIVE_UI),
        core("appstore", "App Store", FfiAppLaunchMode.NATIVE_UI),
        core("settings", "Settings", FfiAppLaunchMode.NATIVE_UI),
        core("hosts", "Hosts", FfiAppLaunchMode.NATIVE_UI),
        defaultT3CodeApp(),
    )
}

private fun defaultT3CodeApp() = FfiLinuxApp(
    appId = "t3code",
    name = "T3 Code",
    genericName = "Agent Control Plane",
    comment = "Open or download T3 Code",
    icon = "t3code",
    exec = "",
    categories = listOf("Development"),
    isTerminal = false,
    iconPng = ByteArray(0),
    platform = "kairo",
    appKind = "gui",
    origin = FfiAppOrigin.CORE,
    visibility = FfiAppVisibility.HOME,
    launchMode = FfiAppLaunchMode.MOBILE_SURFACE_STREAM,
    nativeScreenId = "",
    adapterProfile = "t3code",
)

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
                    // A window event can arrive while the process request is in flight.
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
    // Repository RPCs are blocking native calls on IO. Cancel the probes without
    // making navigation or the timeout wait for an in-flight request to return.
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

@Composable
private fun HostIsland(
    connected: ConnectionState.Connected?,
    metrics: FfiSystemMetrics?,
    windows: Int,
    onClick: () -> Unit,
) {
    val profile = connected?.handshake?.systemProfile
    val platform = hostPlatform(profile)
    val hostName = connected?.profile?.name?.takeIf { it.isNotBlank() } ?: platform.label
    val colors = MaterialTheme.colorScheme
    Surface(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth().heightIn(min = 64.dp),
        shape = framedShape(64.dp),
        color = colors.inverseSurface,
        contentColor = colors.inverseOnSurface,
    ) {
        Row(
            Modifier.padding(horizontal = 14.dp, vertical = 10.dp),
            horizontalArrangement = Arrangement.spacedBy(9.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(platform.icon, contentDescription = null, modifier = Modifier.size(23.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    if (connected == null) "Connect a host" else hostName,
                    style = MaterialTheme.typography.titleSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                val cpuRam = metrics?.let {
                    "CPU ${formatPercent(it.cpuUsagePercent)} · RAM ${formatPercent(memoryFraction(it) * 100)}"
                }
                Text(
                    if (connected == null) "Remote workspace" else listOfNotNull(platform.label, cpuRam).joinToString(" · "),
                    style = MaterialTheme.typography.labelSmall,
                )
            }
            if (connected != null) {
                Surface(shape = CircleShape, color = colors.inverseOnSurface.copy(alpha = 0.16f)) {
                    Row(
                        Modifier.padding(horizontal = 9.dp, vertical = 6.dp),
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(Icons.Rounded.ViewCarousel, "Open App Switcher", Modifier.size(16.dp))
                        Text(windows.toString(), style = MaterialTheme.typography.labelMedium, color = colors.inverseOnSurface)
                    }
                }
            }
        }
    }
}

@Composable
private fun Spotlight(query: String, onChange: (String) -> Unit) {
    val focus = LocalFocusManager.current
    val colors = MaterialTheme.colorScheme
    val fill = colors.surfaceContainerHigh.copy(alpha = 0.88f)
    TextField(
        value = query,
        onValueChange = onChange,
        modifier = Modifier.fillMaxWidth(),
        singleLine = true,
        shape = CircleShape,
        label = { Text("Spotlight") },
        placeholder = { Text("Search apps and tools") },
        leadingIcon = { Icon(Icons.Rounded.Search, contentDescription = null) },
        trailingIcon = if (query.isEmpty()) null else {
            { IconButton(onClick = { onChange("") }) { Icon(Icons.Rounded.Close, "Clear search") } }
        },
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { focus.clearFocus() }),
        colors = TextFieldDefaults.colors(
            focusedContainerColor = fill,
            unfocusedContainerColor = fill,
            focusedIndicatorColor = Color.Transparent,
            unfocusedIndicatorColor = Color.Transparent,
        ),
    )
}

private fun appCategory(app: FfiLinuxApp): String {
    val categories = app.categories.map { it.lowercase() }.toSet()
    val kind = app.appKind.trim().lowercase()
    return when {
        app.isTerminal || kind == "terminal" || "development" in categories -> "Developer Tools"
        "game" in categories -> "Games"
        categories.any { it in setOf("audiovideo", "audio", "video", "graphics") } -> "Media & Design"
        "network" in categories -> "Internet"
        categories.any { it in setOf("office", "education", "science") } -> "Productivity"
        else -> "Utilities"
    }
}

@Composable
private fun CategoryCard(name: String, apps: List<FfiLinuxApp>, selected: Boolean, onClick: () -> Unit) {
    FrostedPanel(onClick = onClick) {
        Column(
            Modifier.fillMaxWidth().padding(11.dp),
            verticalArrangement = Arrangement.spacedBy(7.dp),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                apps.take(3).forEach { app ->
                    Box(Modifier.size(29.dp)) { RemoteIcon(app) }
                }
            }
            Text(
                name,
                color = if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface,
                style = MaterialTheme.typography.titleSmall,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                if (selected) "Selected · ${apps.size} apps" else "${apps.size} apps",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun HomeIcon(
    label: String,
    onOpen: () -> Unit,
    enabled: Boolean = true,
    launching: Boolean = false,
    pinned: Boolean = false,
    canStream: Boolean = false,
    onStreamDesktop: (() -> Unit)? = null,
    onPin: (() -> Unit)? = null,
    icon: @Composable () -> Unit,
) {
    var menuOpen by remember { mutableStateOf(false) }
    val hasContextMenu = onPin != null || (canStream && onStreamDesktop != null)
    Box(modifier = Modifier.fillMaxWidth()) {
        Column(
            Modifier
                .fillMaxWidth()
                .clip(ShellSquircle)
                .iosPressScale(pressedScale = 0.90f, enabled = enabled)
                .combinedClickable(
                    enabled = enabled,
                    role = Role.Button,
                    onClick = onOpen,
                    onLongClick = if (hasContextMenu) {
                        { menuOpen = true }
                    } else null,
                    onLongClickLabel = "Options for $label",
                )
                .padding(horizontal = 2.dp, vertical = 4.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(5.dp),
        ) {
            Box(Modifier.widthIn(max = 60.dp).fillMaxWidth().heightIn(min = 48.dp).aspectRatio(1f)) {
                icon()
                if (pinned && !launching) {
                    Surface(modifier = Modifier.align(Alignment.TopEnd), shape = CircleShape) {
                        Icon(Icons.Rounded.PushPin, "Pinned", Modifier.padding(3.dp).size(10.dp))
                    }
                }
                if (launching) {
                    Box(
                        Modifier.matchParentSize().clip(AppIconShape).background(Color.Black.copy(alpha = 0.48f)),
                        contentAlignment = Alignment.Center,
                    ) {
                        CircularProgressIndicator(modifier = Modifier.size(24.dp), color = Color.White, strokeWidth = 2.dp)
                    }
                }
            }
            Text(
                label,
                style = MaterialTheme.typography.labelSmall.copy(
                    shadow = Shadow(Color.Black.copy(alpha = 0.55f), Offset(0f, 1f), 4f),
                ),
                color = Color.White,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                textAlign = TextAlign.Center,
            )
        }
        if (hasContextMenu) {
            DropdownMenu(
                expanded = menuOpen,
                onDismissRequest = { menuOpen = false },
                shape = framedShape(112.dp),
            ) {
                if (onPin != null) {
                    DropdownMenuItem(
                        text = { Text(if (pinned) "Unpin from Home" else "Pin to Home") },
                        onClick = {
                            menuOpen = false
                            onPin()
                        },
                    )
                }
                if (canStream && onStreamDesktop != null) {
                    DropdownMenuItem(
                        text = { Text("Stream Host App (Mobile)") },
                        onClick = {
                            menuOpen = false
                            onStreamDesktop()
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun RemoteIcon(app: FfiLinuxApp) {
    val artwork by produceState<ImageBitmap?>(null, app.iconPng) {
        value = withContext(Dispatchers.Default) {
            if (app.iconPng.isEmpty()) null else runCatching {
                BitmapFactory.decodeByteArray(app.iconPng, 0, app.iconPng.size)?.asImageBitmap()
            }.getOrNull()
        }
    }
    val key = app.appId.removeSuffix(".desktop").lowercase(Locale.US)
    if (artwork == null && key in CORE_ICON_IDS) {
        CoreSystemIcon(appId = key, modifier = Modifier.fillMaxSize())
    } else {
        Badge(app.name, vector = if (app.isTerminal) Icons.Rounded.Terminal else null, artwork = artwork)
    }
}

@Composable
private fun AndroidAppBadge(app: LocalAndroidApp) {
    Box(
        Modifier.fillMaxSize().clip(AppIconShape).background(Color(0xFF1F2734)),
        contentAlignment = Alignment.Center,
    ) {
        if (app.icon != null) {
            Image(app.icon, app.label, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        } else {
            Icon(Icons.Rounded.Android, null, Modifier.fillMaxSize(0.55f), tint = Color(0xFF6FD9C9))
        }
    }
}

private val badgeColors = listOf(
    Color(0xFF197F82) to Color(0xFF10475C),
    Color(0xFF525CCB) to Color(0xFF323784),
    Color(0xFFAB4784) to Color(0xFF6E265C),
    Color(0xFF2873BB) to Color(0xFF214B80),
    Color(0xFF4D7F43) to Color(0xFF34512F),
)

@Composable
private fun Badge(label: String, vector: ImageVector?, artwork: ImageBitmap? = null) {
    val (top, bottom) = badgeColors[Math.floorMod(label.hashCode(), badgeColors.size)]
    Box(
        Modifier.fillMaxSize().clip(AppIconShape).background(Brush.linearGradient(listOf(top, bottom))),
        contentAlignment = Alignment.Center,
    ) {
        when {
            artwork != null -> Image(artwork, null, Modifier.fillMaxSize(0.70f), contentScale = ContentScale.Fit)
            vector != null -> Icon(vector, null, Modifier.fillMaxSize(0.48f), tint = Color.White)
            else -> Text(
                label.trim().firstOrNull()?.uppercaseChar()?.toString() ?: "?",
                color = Color.White,
                style = MaterialTheme.typography.labelLarge,
                fontWeight = FontWeight.Bold,
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AppSwitcherScreen(repo: KairoRepository, onBack: () -> Unit, onOpenSurface: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    // Every entry is a real X11 window reported by the host (Opcode::SurfaceList).
    // The client never invents windows or apps here.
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
                // Ask the host WM to raise and focus this exact X11 window, then
                // stream it. If the host refuses, still open the stream so the
                // user is never stranded.
                val focused = runCatching { repo.focusSurface(surface.surfaceId) }.getOrDefault(false)
                if (!focused) error = "The host did not confirm focus for this window."
                onOpenSurface(surface.surfaceId)
            } finally {
                focusingId = null
            }
        }
    }

    Scaffold(
        containerColor = Color.Transparent,
        topBar = { ShellTopBar("App Switcher", onBack) },
    ) { padding ->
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
                        "The host reported no open windows. Launch an app from Home, then return here.",
                    )
                }
            } else {
                items(surfaces, key = { it.surfaceId }) { surface ->
                    val frame = snapshots[surface.surfaceId]
                    // Held in `remember`, not `produceState`: a delta frame or an
                    // H.264 frame decodes to null, and resetting the state on every
                    // frame would flash the icon back on each one.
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
                        // Only the focused surface streams and H.264 frames are not
                        // decodable here yet, so ask the host for one still instead of
                        // showing an icon and calling it a preview. Once per window.
                        stillRequested.value = true
                        val still = repo.snapshotSurface(surface.surfaceId)
                        if (still != null && still.success && still.rgba.isNotEmpty()) {
                            val decoded = withContext(Dispatchers.Default) {
                                decodeRgbaPreview(
                                    "raw_rgba",
                                    still.width.toLong(),
                                    still.height.toLong(),
                                    still.rgba,
                                )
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
    // Title and WM class both come straight from the host.
    val label = surface.title.ifBlank { "Untitled window" }
    val wmClass = surface.appId.ifBlank { "unknown" }
    FrostedPanel(Modifier.fillMaxWidth()) {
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
                Column(Modifier.weight(1f).padding(vertical = 6.dp)) {
                    Text(
                        label,
                        style = MaterialTheme.typography.titleMedium,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        "WM_CLASS · $wmClass",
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

@OptIn(ExperimentalMaterial3Api::class)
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
    val osImage by repo.osImageState.collectAsStateWithLifecycle()
    val connected = connection as? ConnectionState.Connected
    val profile = connected?.handshake?.systemProfile
    val platform = hostPlatform(profile)
    var expanded by rememberSaveable { mutableStateOf(true) }
    var otaStatus by remember { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }

    Scaffold(
        containerColor = Color.Transparent,
        topBar = {
            ShellTopBar("Control Center", onBack) {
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
            Modifier.fillMaxSize().padding(padding),
            horizontalAlignment = Alignment.CenterHorizontally,
            contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp),
        ) {
            item {
                Column(
                    Modifier.widthIn(max = 660.dp).fillMaxWidth(),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    error?.let { ErrorBanner(it) { error = null } }
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        ControlTile(
                            Modifier.weight(1f), platform.icon, "Hosts",
                            if (connected == null) "Disconnected" else connected.profile.name.ifBlank { platform.label },
                            onOpenHosts,
                        )
                        ControlTile(
                            Modifier.weight(1f), Icons.Rounded.ViewCarousel, "App Switcher",
                            "${surfaces.size} open", onOpenSwitcher,
                        )
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        ControlTile(
                            Modifier.weight(1f), Icons.Rounded.Settings, "Host Settings",
                            profile?.osName?.ifBlank { platform.label } ?: platform.label,
                            onOpenSettings,
                        )
                        ControlTile(
                            Modifier.weight(1f), Icons.Rounded.Dashboard, "Performance",
                            metrics?.let { "CPU ${formatPercent(it.cpuUsagePercent)}" } ?: "Metrics unavailable",
                            onOpenSettings,
                        )
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        ControlTile(
                            Modifier.weight(1f),
                            Icons.Rounded.PhoneAndroid,
                            "App Viewport",
                            if (mobileMode) "Mobile Portrait (No Desktop)" else "Desktop 16:9 Mode",
                        ) {
                            repo.setMobileViewportMode(!mobileMode)
                        }
                        ControlTile(
                            Modifier.weight(1f),
                            Icons.Rounded.SystemUpdate,
                            "OS Image OTA",
                            otaStatus ?: "${osImage.theme.imageId} v${osImage.theme.version}",
                        ) {
                            scope.launch {
                                otaStatus = "Checking…"
                                repo.checkOsImageUpdate()
                                    .onSuccess { check ->
                                        if (check.status == "update_available") {
                                            otaStatus = "Applying v${check.candidateVersion}…"
                                            repo.applyOsImageUpdate(candidateDigest = check.candidateManifestDigest)
                                                .onSuccess { applied -> otaStatus = "Active v${applied.version}" }
                                                .onFailure { otaStatus = it.shortMessage() }
                                        } else {
                                            otaStatus = "Up to date (v${osImage.theme.version})"
                                        }
                                    }
                                    .onFailure { otaStatus = it.shortMessage() }
                            }
                        }
                    }
                    if (players.isEmpty()) EmptyPanel("Now Playing", "No active remote media.")
                    else MediaSection(players) { playerId, action ->
                        scope.launch {
                            runCatching { repo.mediaControl(playerId, action) }.onFailure { error = it.shortMessage() }
                        }
                    }
                    if (notifications.isEmpty()) EmptyPanel("Notifications", "No remote notifications.")
                    else NotificationTray(notifications, expanded, { expanded = !expanded }) { id ->
                        scope.launch {
                            runCatching { repo.closeNotification(id) }.onFailure { error = it.shortMessage() }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ControlTile(modifier: Modifier, icon: ImageVector, title: String, detail: String, onClick: () -> Unit) {
    FrostedPanel(modifier.heightIn(min = 104.dp), onClick = onClick) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Icon(icon, null, tint = MaterialTheme.colorScheme.primary)
            Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
            Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun EmptyPanel(title: String, detail: String) {
    FrostedPanel(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            Text(detail, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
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
            title = "Now Playing",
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

    FrostedPanel(Modifier.width(280.dp)) {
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

// Notification tray

@Composable
private fun NotificationTray(
    notifications: List<FfiNotificationInfo>,
    expanded: Boolean,
    onToggle: () -> Unit,
    onDismiss: (String) -> Unit,
) {
    FrostedPanel(Modifier.fillMaxWidth()) {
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
private fun AppSetupBanner(state: AppProvisioningState, onDismiss: () -> Unit) {
    val container =
        if (state.failed) MaterialTheme.colorScheme.errorContainer
        else MaterialTheme.colorScheme.secondaryContainer
    val content =
        if (state.failed) MaterialTheme.colorScheme.onErrorContainer
        else MaterialTheme.colorScheme.onSecondaryContainer
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(16.dp),
        color = container,
    ) {
        Row(
            modifier = Modifier.padding(start = 12.dp, end = 4.dp, top = 8.dp, bottom = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (state.running) {
                CircularProgressIndicator(
                    modifier = Modifier.size(16.dp),
                    strokeWidth = 2.dp,
                    color = content,
                )
            } else {
                Icon(
                    imageVector = if (state.failed) Icons.Rounded.ErrorOutline else Icons.Rounded.Refresh,
                    contentDescription = null,
                    tint = content,
                    modifier = Modifier.size(18.dp),
                )
            }
            Text(
                text = if (state.running) {
                    "Setting up this image's host apps. Package installs can take a few minutes."
                } else {
                    state.message
                },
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

private fun memoryFraction(metrics: FfiSystemMetrics): Float {
    if (metrics.memoryTotalBytes == 0UL) return 0f
    return (metrics.memoryUsedBytes.toDouble() / metrics.memoryTotalBytes.toDouble())
        .toFloat()
        .coerceIn(0f, 1f)
}

private fun Throwable.shortMessage(): String =
    message?.takeIf { it.isNotBlank() } ?: (this::class.simpleName ?: "Unexpected error")

private fun formatPercent(value: Float): String = String.format(Locale.getDefault(), "%.0f%%", value)
