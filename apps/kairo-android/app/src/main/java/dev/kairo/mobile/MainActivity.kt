package dev.kairo.mobile

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Public
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material.icons.filled.ViewCarousel
import androidx.compose.material.icons.outlined.Home
import androidx.compose.material.icons.outlined.Public
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material.icons.outlined.ViewCarousel
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.kairo.mobile.core.ConnectionState
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.core.WallpaperMode
import dev.kairo.mobile.core.WallpaperStore
import dev.kairo.mobile.ui.wallpaper.WallpaperScreen
import dev.kairo.mobile.ui.browser.KairoBrowserScreen
import dev.kairo.mobile.ui.home.AppSwitcherScreen
import dev.kairo.mobile.ui.home.ControlCenterScreen
import dev.kairo.mobile.ui.home.HomeScreen
import dev.kairo.mobile.ui.onboarding.OnboardingScreen
import dev.kairo.mobile.ui.surface.RemoteSurfaceScreen
import dev.kairo.mobile.ui.theme.KairoTheme

private object Routes {
    const val ONBOARDING = "onboarding"
    const val HOME = "home"
    const val CONTROL = "control"
    const val SWITCHER = "switcher"
    const val BROWSER = "browser?url={url}"
    const val SURFACE = "surface/{surfaceId}"
    const val WALLPAPER = "wallpaper"

    fun browser(url: String? = null): String =
        if (url.isNullOrBlank()) "browser?url=" else "browser?url=${Uri.encode(url)}"

    fun surface(surfaceId: String): String = "surface/${Uri.encode(surfaceId)}"
}

private data class BottomNavTab(
    val routePrefix: String,
    val label: String,
    val selectedIcon: ImageVector,
    val unselectedIcon: ImageVector,
    val onClick: () -> Unit,
)

class MainActivity : ComponentActivity() {
    private var homeRequests by mutableIntStateOf(0)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val app = application as KairoApp
        val repo = app.repository
        val wallpaperStore = app.wallpaperStore

        setContent {
            KairoTheme(dynamicColor = true) {
                KairoShell(repo = repo, wallpaperStore = wallpaperStore, homeRequests = homeRequests)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (intent.hasCategory(Intent.CATEGORY_HOME)) homeRequests++
    }
}

@Composable
private fun KairoShell(repo: KairoRepository, wallpaperStore: WallpaperStore, homeRequests: Int) {
    val wallpaper by wallpaperStore.mode.collectAsStateWithLifecycle()
    val backdrop = when (wallpaper) {
        // The phone's own wallpaper shows through; the shell itself adds nothing.
        WallpaperMode.PHONE -> Modifier.background(Color.Transparent)
        else -> Modifier.background(
            Brush.verticalGradient(listOf(wallpaper.topColor(), wallpaper.bottomColor())),
        )
    }
    Box(modifier = Modifier.fillMaxSize().then(backdrop)) {
        Surface(
            modifier = Modifier.fillMaxSize(),
            color = if (wallpaper == WallpaperMode.PHONE) {
                MaterialTheme.colorScheme.background
            } else {
                Color.Transparent
            },
        ) {
            PreviousCrashDialog()
            KairoRootShell(
                repo = repo,
                wallpaperStore = wallpaperStore,
                homeRequests = homeRequests,
            )
        }
    }
}

@Composable
private fun KairoRootShell(
    repo: KairoRepository,
    wallpaperStore: WallpaperStore,
    homeRequests: Int,
) {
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
        if (homeRequests > 0) {
            openTopLevel(Routes.HOME)
        }
    }

    val navTabs = remember(navController) {
        listOf(
            BottomNavTab(
                routePrefix = Routes.HOME,
                label = "Home",
                selectedIcon = Icons.Filled.Home,
                unselectedIcon = Icons.Outlined.Home,
                onClick = { openTopLevel(Routes.HOME) },
            ),
            BottomNavTab(
                routePrefix = "browser",
                label = "Browser",
                selectedIcon = Icons.Filled.Public,
                unselectedIcon = Icons.Outlined.Public,
                onClick = {
                    navController.navigate(Routes.browser(null)) {
                        popUpTo(Routes.HOME) { saveState = true }
                        launchSingleTop = true
                    }
                },
            ),
            BottomNavTab(
                routePrefix = Routes.SWITCHER,
                label = "Windows",
                selectedIcon = Icons.Filled.ViewCarousel,
                unselectedIcon = Icons.Outlined.ViewCarousel,
                onClick = { openTopLevel(Routes.SWITCHER) },
            ),
            BottomNavTab(
                routePrefix = Routes.CONTROL,
                label = "Controls",
                selectedIcon = Icons.Filled.Tune,
                unselectedIcon = Icons.Outlined.Tune,
                onClick = { openTopLevel(Routes.CONTROL) },
            ),
        )
    }

    val keyboardOpen = WindowInsets.ime.getBottom(LocalDensity.current) > 0
    val showBottomBar = !keyboardOpen && currentRoute in setOf(
        Routes.HOME,
        Routes.CONTROL,
        Routes.SWITCHER,
    )

    Scaffold(
        modifier = Modifier.fillMaxSize().imePadding(),
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        bottomBar = {
            if (showBottomBar) {
                NavigationBar {
                    navTabs.forEach { tab ->
                        val selected = currentRoute?.startsWith(tab.routePrefix) == true
                        NavigationBarItem(
                            selected = selected,
                            onClick = tab.onClick,
                            icon = {
                                Icon(
                                    imageVector = if (selected) tab.selectedIcon else tab.unselectedIcon,
                                    contentDescription = tab.label,
                                )
                            },
                            label = { Text(tab.label) },
                        )
                    }
                }
            }
        },
    ) { innerPadding ->
        NavHost(
            navController = navController,
            startDestination = startDest,
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding)
                .consumeWindowInsets(innerPadding),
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
                    onEnterKairoOs = { openTopLevel(Routes.HOME) },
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
                    onOpenSystem = { section -> openSystemActivity(section) },
                    onOpenSwitcher = { openTopLevel(Routes.SWITCHER) },
                    onOpenWallpaper = { navController.navigate(Routes.WALLPAPER) { launchSingleTop = true } },
                )
            }
            composable(Routes.WALLPAPER) {
                WallpaperScreen(
                    store = wallpaperStore,
                    onBack = { navController.popBackStack() },
                )
            }
            composable(Routes.SWITCHER) {
                AppSwitcherScreen(
                    repo = repo,
                    onBack = { navController.popBackStack() },
                    onOpenSurface = { navController.navigate(Routes.surface(it)) { launchSingleTop = true } },
                )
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
                KairoBrowserScreen(
                    initialUrl = entry.arguments?.getString("url"),
                    onBack = { navController.popBackStack() },
                )
            }
            composable(
                route = Routes.SURFACE,
                arguments = listOf(navArgument("surfaceId") { type = NavType.StringType }),
            ) { entry ->
                RemoteSurfaceScreen(
                    surfaceId = entry.arguments?.getString("surfaceId").orEmpty(),
                    repo = repo,
                    onBack = { navController.popBackStack() },
                )
            }
            composable(Routes.CONTROL) {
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
