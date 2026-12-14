package dev.kairo.mobile

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Apps
import androidx.compose.material.icons.rounded.Cloud
import androidx.compose.material.icons.rounded.Dashboard
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.Language
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material.icons.rounded.ViewCarousel
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import dev.kairo.mobile.core.ConnectionState
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.ui.browser.KairoBrowserScreen
import dev.kairo.mobile.ui.home.AppSwitcherScreen
import dev.kairo.mobile.ui.home.ControlCenterScreen
import dev.kairo.mobile.ui.home.HomeScreen
import dev.kairo.mobile.ui.onboarding.OnboardingScreen
import dev.kairo.mobile.ui.surface.RemoteSurfaceScreen
import dev.kairo.mobile.ui.theme.AppIconShape
import dev.kairo.mobile.ui.theme.CoreSystemIcon
import dev.kairo.mobile.ui.theme.FrostedPanel
import dev.kairo.mobile.ui.theme.HomeIndicator
import dev.kairo.mobile.ui.theme.KairoTheme
import dev.kairo.mobile.ui.theme.ShellWallpaper
import dev.kairo.mobile.ui.theme.SwipeBackContainer
import dev.kairo.mobile.ui.theme.Wire
import dev.kairo.mobile.ui.theme.iosPopEnter
import dev.kairo.mobile.ui.theme.iosPopExit
import dev.kairo.mobile.ui.theme.iosPresentEnter
import dev.kairo.mobile.ui.theme.iosPresentExit
import dev.kairo.mobile.ui.theme.iosPressScale
import dev.kairo.mobile.ui.theme.iosPushEnter
import dev.kairo.mobile.ui.theme.iosPushExit

private object Routes {
    const val ONBOARDING = "onboarding"
    const val HOME = "home"
    const val CONTROL = "control"
    const val SWITCHER = "switcher"
    const val BROWSER = "browser?url={url}"
    const val SURFACE = "surface/{surfaceId}"

    fun browser(url: String? = null): String =
        if (url.isNullOrBlank()) "browser?url=" else "browser?url=${Uri.encode(url)}"

    fun surface(surfaceId: String): String = "surface/${Uri.encode(surfaceId)}"
}

private data class DockAction(
    val id: String,
    val label: String,
    val icon: ImageVector,
    val onClick: () -> Unit,
)

class MainActivity : ComponentActivity() {
    private var homeRequests by mutableIntStateOf(0)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val repo = (application as KairoApp).repository

        setContent {
            val osImage by repo.osImageState.collectAsStateWithLifecycle()
            KairoTheme {
                ShellWallpaper(osTheme = osImage.theme) {
                    KairoRootShell(repo = repo, homeRequests = homeRequests)
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (intent.hasCategory(Intent.CATEGORY_HOME)) homeRequests++
    }
}

@Composable
private fun KairoRootShell(repo: KairoRepository, homeRequests: Int) {
    val navController = rememberNavController()
    val hostContext = LocalContext.current
    val backStackEntry by navController.currentBackStackEntryAsState()
    val currentRoute = backStackEntry?.destination?.route
    val startDest = remember {
        if (repo.connectionState.value is ConnectionState.Connected) Routes.HOME else Routes.ONBOARDING
    }

    fun openTopLevel(route: String) {
        if (navController.currentDestination?.route == route) return
        navController.navigate(route) {
            popUpTo(Routes.HOME) {
                saveState = true
            }
            launchSingleTop = true
            restoreState = true
        }
    }

    fun openTerminalActivity() {
        runCatching {
            hostContext.startActivity(dev.kairo.os.KairoTerminalActivity.createIntent(hostContext))
        }
    }

    fun openFilesActivity() {
        runCatching {
            hostContext.startActivity(dev.kairo.os.KairoFilesActivity.createIntent(hostContext))
        }
    }

    fun openSystemActivity(section: Int = 0) {
        runCatching {
            hostContext.startActivity(dev.kairo.os.KairoSystemActivity.createIntent(hostContext, section))
        }
    }

    LaunchedEffect(homeRequests) {
        if (homeRequests > 0 && repo.connectionState.value is ConnectionState.Connected) {
            openTopLevel(Routes.HOME)
        }
    }

    val homeDock = remember(hostContext) {
        listOf(
            DockAction("hosts", "Hosts", Icons.Rounded.Cloud) { openTopLevel(Routes.ONBOARDING) },
            DockAction("safari", "Safari", Icons.Rounded.Language) {
                navController.navigate(Routes.browser(null)) { launchSingleTop = true }
            },
            DockAction("files", "Files", Icons.Rounded.Folder) { openFilesActivity() },
            DockAction("terminal", "Terminal", Icons.Rounded.Terminal) { openTerminalActivity() },
            DockAction("control", "Control Center", Icons.Rounded.Dashboard) { openTopLevel(Routes.CONTROL) },
        )
    }

    val utilityTabs = remember(hostContext) {
        listOf(
            DockAction(Routes.HOME, "Home", Icons.Rounded.Apps) { openTopLevel(Routes.HOME) },
            DockAction("terminal", "Terminal", Icons.Rounded.Terminal) { openTerminalActivity() },
            DockAction("files", "Files", Icons.Rounded.Folder) { openFilesActivity() },
            DockAction(Routes.SWITCHER, "Switcher", Icons.Rounded.ViewCarousel) { openTopLevel(Routes.SWITCHER) },
            DockAction(Routes.CONTROL, "Control", Icons.Rounded.Dashboard) { openTopLevel(Routes.CONTROL) },
        )
    }

    val keyboardOpen = WindowInsets.ime.getBottom(LocalDensity.current) > 0
    val showHomeDock = currentRoute == Routes.HOME && !keyboardOpen
    val showUtilityDock = currentRoute in setOf(Routes.CONTROL, Routes.SWITCHER) && !keyboardOpen

    Scaffold(
        modifier = Modifier.fillMaxSize().imePadding(),
        containerColor = Color.Transparent,
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        bottomBar = {
            Column(
                modifier = Modifier.fillMaxWidth(),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                AnimatedVisibility(
                    visible = showHomeDock,
                    enter = slideInVertically(tween(220)) { it } + fadeIn(tween(180)),
                    exit = slideOutVertically(tween(180)) { it } + fadeOut(tween(140)),
                ) {
                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                        IosFloatingDock(homeDock)
                        HomeIndicator(Modifier.padding(bottom = 6.dp))
                    }
                }
                AnimatedVisibility(
                    visible = showUtilityDock,
                    enter = slideInVertically(tween(220)) { it } + fadeIn(tween(180)),
                    exit = slideOutVertically(tween(180)) { it } + fadeOut(tween(140)),
                ) {
                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                        UtilityDock(utilityTabs, currentRoute)
                        HomeIndicator(Modifier.padding(bottom = 4.dp))
                    }
                }
            }
        },
    ) { innerPadding ->
        NavHost(
            navController = navController,
            startDestination = startDest,
            modifier = Modifier.fillMaxSize().padding(innerPadding).consumeWindowInsets(innerPadding),
            enterTransition = { iosPushEnter },
            exitTransition = { iosPushExit },
            popEnterTransition = { iosPopEnter },
            popExitTransition = { iosPopExit },
        ) {
            composable(Routes.ONBOARDING) {
                OnboardingScreen(
                    repo = repo,
                    onConnected = {
                        navController.navigate(Routes.HOME) {
                            popUpTo(Routes.ONBOARDING) { inclusive = true }
                            launchSingleTop = true
                        }
                    },
                )
            }
            composable(Routes.HOME) {
                HomeScreen(
                    repo = repo,
                    onOpenSurface = { navController.navigate(Routes.surface(it)) { launchSingleTop = true } },
                    onOpenBrowser = { url -> navController.navigate(Routes.browser(url)) { launchSingleTop = true } },
                    onOpenOnboarding = { openTopLevel(Routes.ONBOARDING) },
                    onOpenTerminal = { openTerminalActivity() },
                    onOpenFiles = { openFilesActivity() },
                    onOpenControlCenter = { openTopLevel(Routes.CONTROL) },
                    onOpenSystem = { section -> openSystemActivity(section) },
                    onOpenSwitcher = { openTopLevel(Routes.SWITCHER) },
                )
            }
            composable(
                route = Routes.SWITCHER,
                enterTransition = { iosPresentEnter },
                exitTransition = { iosPresentExit },
                popEnterTransition = { iosPresentEnter },
                popExitTransition = { iosPresentExit },
            ) {
                SwipeBackContainer(enabled = true, onBack = { navController.popBackStack() }) {
                    AppSwitcherScreen(
                        repo = repo,
                        onBack = { navController.popBackStack() },
                        onOpenSurface = { navController.navigate(Routes.surface(it)) { launchSingleTop = true } },
                    )
                }
            }
            composable(
                route = Routes.BROWSER,
                arguments = listOf(
                    navArgument("url") {
                        type = NavType.StringType
                        defaultValue = ""
                    },
                ),
            ) { entry ->
                SwipeBackContainer(enabled = true, onBack = { navController.popBackStack() }) {
                    KairoBrowserScreen(
                        initialUrl = entry.arguments?.getString("url"),
                        onBack = { navController.popBackStack() },
                    )
                }
            }
            composable(
                route = Routes.SURFACE,
                arguments = listOf(navArgument("surfaceId") { type = NavType.StringType }),
            ) { entry ->
                SwipeBackContainer(enabled = true, onBack = { navController.popBackStack() }) {
                    RemoteSurfaceScreen(
                        surfaceId = entry.arguments?.getString("surfaceId").orEmpty(),
                        repo = repo,
                        onBack = { navController.popBackStack() },
                    )
                }
            }
            composable(
                route = Routes.CONTROL,
                enterTransition = { iosPresentEnter },
                exitTransition = { iosPresentExit },
                popEnterTransition = { iosPresentEnter },
                popExitTransition = { iosPresentExit },
            ) {
                ControlCenterScreen(
                    repo = repo,
                    onBack = { navController.popBackStack() },
                    onOpenSwitcher = { openTopLevel(Routes.SWITCHER) },
                    onOpenSettings = { openSystemActivity(1) },
                    onOpenHosts = { openTopLevel(Routes.ONBOARDING) },
                    onDisconnected = {
                        navController.navigate(Routes.ONBOARDING) {
                            popUpTo(Routes.HOME) { inclusive = true }
                            launchSingleTop = true
                        }
                    },
                )
            }
        }
    }
}

@Composable
private fun IosFloatingDock(items: List<DockAction>) {
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .navigationBarsPadding()
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))
            .padding(horizontal = 16.dp, vertical = 6.dp),
        contentAlignment = Alignment.Center,
    ) {
        Surface(
            modifier = Modifier.widthIn(max = 460.dp).fillMaxWidth(),
            shape = RoundedCornerShape(28.dp),
            color = MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.78f),
            border = BorderStroke(1.dp, Wire),
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                horizontalArrangement = Arrangement.SpaceEvenly,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                items.forEach { item ->
                    Box(
                        modifier = Modifier
                            .size(54.dp)
                            .clip(AppIconShape)
                            .iosPressScale(pressedScale = 0.88f)
                            .semantics { contentDescription = item.label }
                            .clickable(role = Role.Button, onClick = item.onClick),
                        contentAlignment = Alignment.Center,
                    ) {
                        if (item.id == "control") {
                            Box(
                                modifier = Modifier
                                    .fillMaxSize()
                                    .background(MaterialTheme.colorScheme.surfaceContainerHighest),
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(
                                    imageVector = item.icon,
                                    contentDescription = item.label,
                                    tint = MaterialTheme.colorScheme.primary,
                                    modifier = Modifier.size(26.dp),
                                )
                            }
                        } else {
                            CoreSystemIcon(appId = item.id, modifier = Modifier.fillMaxSize())
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun UtilityDock(
    items: List<DockAction>,
    currentRoute: String?,
) {
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .navigationBarsPadding()
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))
            .padding(horizontal = 16.dp, vertical = 8.dp),
        contentAlignment = Alignment.Center,
    ) {
        FrostedPanel(Modifier.widthIn(max = 520.dp).fillMaxWidth()) {
            Row(Modifier.selectableGroup().padding(5.dp)) {
                items.forEach { item ->
                    val selected = currentRoute == item.id
                    val shape = RoundedCornerShape(17.dp)
                    val colors = MaterialTheme.colorScheme
                    val color = if (selected) colors.onSecondaryContainer else colors.onSurface
                    Column(
                        modifier = Modifier
                            .weight(1f)
                            .heightIn(min = 50.dp)
                            .clip(shape)
                            .iosPressScale(pressedScale = 0.88f)
                            .background(if (selected) colors.secondaryContainer else Color.Transparent)
                            .selectable(selected, onClick = item.onClick, role = Role.Tab)
                            .padding(horizontal = 2.dp, vertical = 5.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.Center,
                    ) {
                        Icon(item.icon, contentDescription = null, tint = color)
                        Text(
                            item.label,
                            textAlign = TextAlign.Center,
                            style = MaterialTheme.typography.labelSmall,
                            color = color,
                            maxLines = 1,
                        )
                    }
                }
            }
        }
    }
}
