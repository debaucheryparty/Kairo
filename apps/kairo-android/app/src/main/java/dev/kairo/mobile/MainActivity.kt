package dev.kairo.mobile

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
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
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material.icons.rounded.ViewCarousel
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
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
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import dev.kairo.mobile.core.ConnectionState
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.ui.home.AppSwitcherScreen
import dev.kairo.mobile.ui.home.ControlCenterScreen
import dev.kairo.mobile.ui.home.HomeScreen
import dev.kairo.mobile.ui.onboarding.OnboardingScreen
import dev.kairo.mobile.ui.surface.RemoteSurfaceScreen
import dev.kairo.mobile.ui.theme.FrostedPanel
import dev.kairo.mobile.ui.theme.HomeIndicator
import dev.kairo.mobile.ui.theme.KairoTheme
import dev.kairo.mobile.ui.theme.ShellWallpaper
import dev.kairo.mobile.ui.theme.SwipeBackContainer
import dev.kairo.mobile.ui.theme.iosPopEnter
import dev.kairo.mobile.ui.theme.iosPopExit
import dev.kairo.mobile.ui.theme.iosPressScale
import dev.kairo.mobile.ui.theme.iosPushEnter
import dev.kairo.mobile.ui.theme.iosPushExit

private object Routes {
    const val ONBOARDING = "onboarding"
    const val HOME = "home"
    const val TERMINAL = "terminal"
    const val FILES = "files"
    const val CONTROL = "control"
    const val SYSTEM = "system"
    const val SWITCHER = "switcher"
    const val SURFACE = "surface/{surfaceId}"

    fun surface(surfaceId: String): String = "surface/${Uri.encode(surfaceId)}"
}

private data class DockItem(val route: String, val label: String, val icon: ImageVector)

private val homeItem = DockItem(Routes.HOME, "Home", Icons.Rounded.Apps)
private val terminalItem = DockItem(Routes.TERMINAL, "Terminal", Icons.Rounded.Terminal)
private val filesItem = DockItem(Routes.FILES, "Files", Icons.Rounded.Folder)
private val controlItem = DockItem(Routes.CONTROL, "Control Center", Icons.Rounded.Dashboard)
private val switcherItem = DockItem(Routes.SWITCHER, "Switcher", Icons.Rounded.ViewCarousel)
private val hostsItem = DockItem(Routes.ONBOARDING, "Hosts", Icons.Rounded.Cloud)

class MainActivity : ComponentActivity() {
    private var homeRequests by mutableIntStateOf(0)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val repo = (application as KairoApp).repository

        setContent {
            KairoTheme {
                ShellWallpaper {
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
    // The composable lambda receiver is AnimatedContentScope, so bind the real Context explicitly.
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

    LaunchedEffect(homeRequests) {
        if (homeRequests > 0 && repo.connectionState.value is ConnectionState.Connected) {
            openTopLevel(Routes.HOME)
        }
    }

    val dock = when (currentRoute) {
        Routes.HOME -> listOf(terminalItem, filesItem, switcherItem, hostsItem)
        Routes.TERMINAL, Routes.FILES, Routes.CONTROL, Routes.SWITCHER ->
            listOf(homeItem, terminalItem, filesItem, controlItem)
        else -> emptyList()
    }
    val keyboardOpen = WindowInsets.ime.getBottom(LocalDensity.current) > 0

    Scaffold(
        modifier = Modifier.fillMaxSize().imePadding(),
        containerColor = Color.Transparent,
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        bottomBar = {
            if (dock.isNotEmpty() && !keyboardOpen) {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    ShellDock(dock, currentRoute, ::openTopLevel)
                    HomeIndicator(Modifier.padding(bottom = 4.dp))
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
                        listOf(Routes.TERMINAL, Routes.FILES, Routes.CONTROL, Routes.SWITCHER).forEach {
                            navController.clearBackStack(it)
                        }
                    },
                )
            }
            composable(Routes.HOME) {
                HomeScreen(
                    repo = repo,
                    onOpenSurface = { navController.navigate(Routes.surface(it)) { launchSingleTop = true } },
                    onOpenOnboarding = { openTopLevel(Routes.ONBOARDING) },
                    onOpenTerminal = { openTopLevel(Routes.TERMINAL) },
                    onOpenFiles = { openTopLevel(Routes.FILES) },
                    onOpenControlCenter = { openTopLevel(Routes.CONTROL) },
                    onOpenSwitcher = { openTopLevel(Routes.SWITCHER) },
                )
            }
            composable(Routes.SWITCHER) {
                SwipeBackContainer(enabled = true, onBack = { navController.popBackStack() }) {
                    AppSwitcherScreen(
                        repo = repo,
                        onBack = { navController.popBackStack() },
                        onOpenSurface = { navController.navigate(Routes.surface(it)) { launchSingleTop = true } },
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
            // Terminal and Files are host-native OS surfaces. The host already owns
            // them; the client never reimplements them. Launch the real activity.
            composable(Routes.TERMINAL) {
                LaunchHostActivity(
                    intent = { dev.kairo.os.KairoTerminalActivity.createIntent(hostContext) },
                    onReturn = { navController.popBackStack() },
                )
            }
            composable(Routes.FILES) {
                LaunchHostActivity(
                    intent = { dev.kairo.os.KairoFilesActivity.createIntent(hostContext) },
                    onReturn = { navController.popBackStack() },
                )
            }
            composable(Routes.CONTROL) {
                ControlCenterScreen(
                    repo = repo,
                    onBack = { navController.popBackStack() },
                    onOpenSwitcher = { openTopLevel(Routes.SWITCHER) },
                    onOpenSettings = { navController.navigate(Routes.SYSTEM) },
                    onOpenHosts = { openTopLevel(Routes.ONBOARDING) },
                    onDisconnected = {
                        navController.navigate(Routes.ONBOARDING) {
                            popUpTo(Routes.HOME) { inclusive = true }
                            launchSingleTop = true
                        }
                    },
                )
            }
            composable(Routes.SYSTEM) {
                LaunchHostActivity(
                    intent = { dev.kairo.os.KairoSystemActivity.createIntent(hostContext) },
                    onReturn = { navController.popBackStack() },
                )
            }
        }
    }
}

@Composable
private fun LaunchHostActivity(intent: () -> Intent, onReturn: () -> Unit) {
    val context = LocalContext.current
    LaunchedEffect(Unit) {
        context.startActivity(intent())
        onReturn()
    }
}

@Composable
private fun ShellDock(
    items: List<DockItem>, currentRoute: String?, onNavigate: (String) -> Unit) {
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
                    val selected = currentRoute == item.route
                    val shape = RoundedCornerShape(17.dp)
                    val colors = MaterialTheme.colorScheme
                    val color = if (selected) colors.onSecondaryContainer else colors.onSurface
                    Column(
                        modifier = Modifier
                            .weight(1f)
                            .heightIn(min = 54.dp)
                            .clip(shape)
                            .iosPressScale(pressedScale = 0.88f)
                            .background(if (selected) colors.secondaryContainer else Color.Transparent)
                            .selectable(selected, onClick = { onNavigate(item.route) }, role = Role.Tab)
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
                        )
                    }
                }
            }
        }
    }
}
