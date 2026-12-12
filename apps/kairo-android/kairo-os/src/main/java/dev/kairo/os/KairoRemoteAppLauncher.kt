package dev.kairo.os

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.widget.Toast
import dev.kairo.mobile.core.ConnectionState
import dev.kairo.mobile.core.KairoRepository
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.kairo_client_ffi.FfiLinuxApp
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Handles launches of remote Linux applications and built-in Kairo OS tools initiated
 * from Launcher3/Lawnchair (AllApps drawer, Search, Workspace shortcuts, or Hotseat)
 * and opens the corresponding host activity.
 */
object KairoRemoteAppLauncher {
    const val ACTION_LAUNCH_REMOTE_APP = "dev.kairo.os.ACTION_LAUNCH_REMOTE_APP"
    const val EXTRA_APP_ID = "dev.kairo.os.EXTRA_APP_ID"
    const val EXTRA_APP_NAME = "dev.kairo.os.EXTRA_APP_NAME"
    const val EXTRA_EXEC = "dev.kairo.os.EXTRA_EXEC"
    const val EXTRA_WORKING_DIR = "dev.kairo.os.EXTRA_WORKING_DIR"

    const val TOOL_APP_ID_PREFIX = "kairo-tool:"
    const val TOOL_TERMINAL_ID = "kairo-tool:terminal"
    const val TOOL_FILES_ID = "kairo-tool:files"
    const val TOOL_RECENTS_ID = "kairo-tool:recents"
    const val TOOL_SYSTEM_ID = "kairo-tool:system"

    private const val PREFS_NAME = "kairo_os_control_center"
    private const val KEY_PREFERRED_DPI = "preferred_dpi"
    private val VALID_DPIS = setOf(96, 144, 192, 240)

    private const val SURFACE_WAIT_ATTEMPTS = 40
    private const val SURFACE_WAIT_INTERVAL_MS = 150L

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val launching = AtomicBoolean(false)

    @JvmStatic
    fun isRemoteAppIntent(intent: Intent?): Boolean {
        if (intent == null || intent.action != ACTION_LAUNCH_REMOTE_APP) {
            return false
        }
        val appId = intent.getStringExtra(EXTRA_APP_ID)
        return !appId.isNullOrBlank()
    }

    fun createLaunchIntent(context: Context, app: FfiLinuxApp): Intent =
        Intent(context, KairoLaunchTrampolineActivity::class.java).apply {
            action = ACTION_LAUNCH_REMOTE_APP
            data = Uri.Builder()
                .scheme("kairo")
                .authority("remote")
                .appendPath(app.appId)
                .build()
            putExtra(EXTRA_APP_ID, app.appId)
            putExtra(EXTRA_APP_NAME, app.name.ifBlank { app.appId })
            putExtra(EXTRA_EXEC, app.exec)
            putExtra(EXTRA_WORKING_DIR, "")
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }

    fun createToolLaunchIntent(context: Context, toolId: String, label: String): Intent =
        Intent(context, KairoLaunchTrampolineActivity::class.java).apply {
            action = ACTION_LAUNCH_REMOTE_APP
            data = Uri.Builder()
                .scheme("kairo")
                .authority("tool")
                .appendPath(toolId.removePrefix(TOOL_APP_ID_PREFIX))
                .build()
            putExtra(EXTRA_APP_ID, toolId)
            putExtra(EXTRA_APP_NAME, label)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }

    @JvmStatic
    fun maybeLaunchFromIntent(context: Context, intent: Intent?): Boolean {
        if (intent == null || intent.action != ACTION_LAUNCH_REMOTE_APP) {
            return false
        }
        val appId = intent.getStringExtra(EXTRA_APP_ID)?.takeIf { it.isNotBlank() }
            ?: return false

        when (appId) {
            TOOL_TERMINAL_ID -> {
                KairoAppsBridge.openTerminal(context)
                return true
            }
            TOOL_FILES_ID -> {
                KairoAppsBridge.openFiles(context)
                return true
            }
            TOOL_RECENTS_ID -> {
                KairoAppsBridge.openRecents(context)
                return true
            }
            TOOL_SYSTEM_ID -> {
                KairoAppsBridge.openSystemCenter(context)
                return true
            }
        }

        val appName = intent.getStringExtra(EXTRA_APP_NAME)?.takeIf { it.isNotBlank() } ?: appId
        val exec = intent.getStringExtra(EXTRA_EXEC).orEmpty()
        val workingDir = intent.getStringExtra(EXTRA_WORKING_DIR).orEmpty()

        launchRemoteApp(context, appId, appName, exec, workingDir)
        return true
    }

    private fun launchRemoteApp(
        context: Context,
        appId: String,
        appName: String,
        exec: String,
        workingDir: String,
    ) {
        val appContext = context.applicationContext
        KairoOsSession.initialize(appContext)
        val repo = KairoOsSession.repo(appContext)

        if (repo.connectionState.value !is ConnectionState.Connected) {
            Toast.makeText(
                appContext,
                "Connect to a Linux host in Kairo Gateway first.",
                Toast.LENGTH_SHORT,
            ).show()
            KairoAppsBridge.openGateway(appContext)
            return
        }

        if (!launching.compareAndSet(false, true)) {
            Toast.makeText(appContext, "Launching $appName...", Toast.LENGTH_SHORT).show()
            return
        }

        val resolvedExec = exec.ifBlank {
            repo.apps.value.firstOrNull { it.appId == appId }?.exec.orEmpty()
        }
        if (resolvedExec.isBlank()) {
            launching.set(false)
            Toast.makeText(appContext, "$appName is unavailable on the host.", Toast.LENGTH_SHORT).show()
            return
        }

        Toast.makeText(appContext, "Launching $appName...", Toast.LENGTH_SHORT).show()

        scope.launch {
            try {
                val existingSurfaceIds = repo.surfaces.value.mapTo(HashSet()) { it.surfaceId }
                val result = withContext(Dispatchers.IO) {
                    repo.launchApp(
                        appId = appId,
                        exec = resolvedExec,
                        workingDir = workingDir,
                    )
                }
                val surfaceId = result.surfaceId.takeIf { it.isNotBlank() }
                    ?: awaitSurfaceId(repo, appId, existingSurfaceIds)
                if (surfaceId.isNullOrBlank()) {
                    Toast.makeText(
                        appContext,
                        "$appName started, but no graphical surface was reported.",
                        Toast.LENGTH_LONG,
                    ).show()
                    return@launch
                }

                val dm = appContext.resources.displayMetrics
                val widthPx = dm.widthPixels.coerceAtLeast(360)
                val heightPx = dm.heightPixels.coerceAtLeast(480)
                val savedDpi = appContext
                    .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                    .getInt(KEY_PREFERRED_DPI, 0)
                    .takeIf { it in VALID_DPIS }
                val dpi = savedDpi ?: dm.densityDpi.coerceIn(96, 240)
                val orientation = if (widthPx > heightPx) "landscape" else "portrait"

                withContext(Dispatchers.IO) {
                    runCatching {
                        repo.configureSurface(
                            surfaceId = surfaceId,
                            width = widthPx.toUInt(),
                            height = heightPx.toUInt(),
                            scaleDpi = dpi.toUInt(),
                            orientation = orientation,
                        )
                    }
                }

                appContext.startActivity(KairoSurfaceActivity.createIntent(appContext, surfaceId))
            } catch (t: Throwable) {
                val message = t.message?.takeIf { it.isNotBlank() } ?: t::class.simpleName ?: "Launch error"
                Toast.makeText(appContext, "Failed to launch $appName: $message", Toast.LENGTH_LONG).show()
            } finally {
                launching.set(false)
            }
        }
    }

    private suspend fun awaitSurfaceId(
        repo: KairoRepository,
        appId: String,
        existingSurfaceIds: Set<String>,
    ): String? {
        for (attempt in 0 until SURFACE_WAIT_ATTEMPTS) {
            val cached = repo.surfaces.value
            cached.firstOrNull { it.appId == appId && it.surfaceId !in existingSurfaceIds }?.let {
                return it.surfaceId
            }
            cached.firstOrNull { it.surfaceId !in existingSurfaceIds }?.let {
                return it.surfaceId
            }

            if (attempt == 0 || attempt % 3 == 2) {
                val polled = runCatching { repo.listSurfaces() }.getOrDefault(emptyList())
                polled.firstOrNull { it.appId == appId && it.surfaceId !in existingSurfaceIds }?.let {
                    return it.surfaceId
                }
                polled.firstOrNull { it.surfaceId !in existingSurfaceIds }?.let {
                    return it.surfaceId
                }
                polled.firstOrNull { it.appId == appId }?.let {
                    return it.surfaceId
                }
            }
            delay(SURFACE_WAIT_INTERVAL_MS)
        }
        return repo.surfaces.value.firstOrNull { it.appId == appId }?.surfaceId
    }
}
