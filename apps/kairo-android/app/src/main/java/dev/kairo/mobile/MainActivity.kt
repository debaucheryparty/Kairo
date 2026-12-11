package dev.kairo.mobile

import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Apps
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import dev.kairo.mobile.core.ConnectionState
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.ui.files.FilesScreen
import dev.kairo.mobile.ui.home.HomeScreen
import dev.kairo.mobile.ui.onboarding.OnboardingScreen
import dev.kairo.mobile.ui.surface.RemoteSurfaceScreen
import dev.kairo.mobile.ui.system.SystemScreen
import dev.kairo.mobile.ui.terminal.TerminalScreen
import dev.kairo.mobile.ui.theme.KairoTheme

private object Routes {
    const val ONBOARDING = "onboarding"
    const val HOME = "home"
    const val TERMINAL = "terminal"
    const val FILES = "files"
    const val SYSTEM = "system"
    const val SURFACE = "surface/{surfaceId}"

    fun surface(surfaceId: String): String = "surface/${Uri.encode(surfaceId)}"
}

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val repo = (application as KairoApp).repository

        setContent {
            KairoTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    KairoRootShell(repo = repo)
                }
            }
        }
    }
}

@Composable
private fun KairoRootShell(repo: KairoRepository) {
    val navController = rememberNavController()
    val connectionState by repo.connectionState.collectAsStateWithLifecycle()
    val backStackEntry by navController.currentBackStackEntryAsState()
    val currentRoute = backStackEntry?.destination?.route

    val startDest = if (connectionState is ConnectionState.Connected) {
        Routes.HOME
    } else {
        Routes.ONBOARDING
    }

    val showBottomBar = currentRoute in setOf(
        Routes.HOME,
        Routes.TERMINAL,
        Routes.FILES,
        Routes.SYSTEM,
    )

    Scaffold(
        bottomBar = {
            if (showBottomBar) {
                NavigationBar {
                    NavigationBarItem(
                        selected = currentRoute == Routes.HOME,
                        onClick = {
                            navController.navigate(Routes.HOME) {
                                launchSingleTop = true
                            }
                        },
                        icon = { Icon(Icons.Rounded.Apps, contentDescription = "Home") },
                        label = { Text("Home") },
                    )
                    NavigationBarItem(
                        selected = currentRoute == Routes.TERMINAL,
                        onClick = {
                            navController.navigate(Routes.TERMINAL) {
                                launchSingleTop = true
                            }
                        },
                        icon = { Icon(Icons.Rounded.Terminal, contentDescription = "Terminal") },
                        label = { Text("Terminal") },
                    )
                    NavigationBarItem(
                        selected = currentRoute == Routes.FILES,
                        onClick = {
                            navController.navigate(Routes.FILES) {
                                launchSingleTop = true
                            }
                        },
                        icon = { Icon(Icons.Rounded.Folder, contentDescription = "Files") },
                        label = { Text("Files") },
                    )
                    NavigationBarItem(
                        selected = currentRoute == Routes.SYSTEM,
                        onClick = {
                            navController.navigate(Routes.SYSTEM) {
                                launchSingleTop = true
                            }
                        },
                        icon = { Icon(Icons.Rounded.Settings, contentDescription = "System") },
                        label = { Text("System") },
                    )
                }
            }
        },
    ) { innerPadding ->
        NavHost(
            navController = navController,
            startDestination = startDest,
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding),
        ) {
            composable(Routes.ONBOARDING) {
                OnboardingScreen(
                    repo = repo,
                    onConnected = {
                        navController.navigate(Routes.HOME) {
                            popUpTo(Routes.ONBOARDING) { inclusive = true }
                        }
                    },
                )
            }
            composable(Routes.HOME) {
                HomeScreen(
                    repo = repo,
                    onOpenSurface = { surfaceId ->
                        navController.navigate(Routes.surface(surfaceId))
                    },
                    onOpenOnboarding = {
                        navController.navigate(Routes.ONBOARDING)
                    },
                    onOpenTerminal = {
                        navController.navigate(Routes.TERMINAL)
                    },
                    onOpenFiles = {
                        navController.navigate(Routes.FILES)
                    },
                    onOpenSystem = {
                        navController.navigate(Routes.SYSTEM)
                    },
                )
            }
            composable(
                route = Routes.SURFACE,
                arguments = listOf(navArgument("surfaceId") { type = NavType.StringType }),
            ) { entry ->
                val surfaceId = Uri.decode(entry.arguments?.getString("surfaceId").orEmpty())
                RemoteSurfaceScreen(
                    surfaceId = surfaceId,
                    repo = repo,
                    onBack = { navController.popBackStack() },
                )
            }
            composable(Routes.TERMINAL) {
                TerminalScreen(
                    repo = repo,
                    onBack = { navController.popBackStack() },
                )
            }
            composable(Routes.FILES) {
                FilesScreen(
                    repo = repo,
                    onBack = { navController.popBackStack() },
                )
            }
            composable(Routes.SYSTEM) {
                SystemScreen(
                    repo = repo,
                    onBack = { navController.popBackStack() },
                )
            }
        }
    }
}
