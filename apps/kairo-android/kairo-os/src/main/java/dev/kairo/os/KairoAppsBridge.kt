package dev.kairo.os

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.BitmapFactory
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.ColorDrawable
import android.os.Process
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.lifecycleScope
import com.android.launcher3.Launcher
import com.android.launcher3.LauncherSettings
import com.android.launcher3.R
import com.android.launcher3.icons.BitmapInfo
import com.android.launcher3.icons.LauncherIcons
import com.android.launcher3.icons.ThemedBitmap
import com.android.launcher3.model.data.AppInfo
import com.android.launcher3.util.Executors.MAIN_EXECUTOR
import com.android.launcher3.util.PackageUserKey
import dev.kairo.mobile.core.ConnectionState
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.withContext
import uniffi.kairo_client_ffi.FfiLinuxApp
import java.util.Arrays
import java.util.concurrent.ConcurrentHashMap

/**
 * Bridges remote Linux applications discovered by KairoCore ([KairoOsSession.repo])
 * into upstream Launcher3 / Lawnchair's [AllAppsStore] and workspace pipeline.
 */
object KairoAppsBridge {
    private const val KAIRO_REMOTE_PACKAGE = "dev.kairo.remote"
    private const val REMOTE_CLASS_PREFIX = "dev.kairo.remote.app."

    private data class CachedBitmap(val iconHash: Int, val bitmap: BitmapInfo)

    private val iconCache = ConcurrentHashMap<String, CachedBitmap>()
    private val stateLock = Any()

    private var lastAndroidApps: Array<AppInfo> = AppInfo.EMPTY_ARRAY
    private var lastFlags: Int = 0
    private var lastUidMap: Map<PackageUserKey, Int> = emptyMap()
    private var activeObserverJob: Job? = null

    fun attachLauncher(launcher: Launcher) {
        val appContext = launcher.applicationContext
        KairoOsSession.initialize(appContext)
        val repo = KairoOsSession.repo(appContext)

        activeObserverJob?.cancel()
        val lifecycleOwner = launcher as? LifecycleOwner ?: return
        activeObserverJob = combine(repo.connectionState, repo.apps) { state, apps ->
            if (state is ConnectionState.Connected) apps else emptyList()
        }.onEach { remoteApps ->
            withContext(Dispatchers.Default) {
                prewarmIconCache(appContext, remoteApps)
            }
            MAIN_EXECUTOR.execute {
                if (launcher.isDestroyed) return@execute
                val merged = synchronized(stateLock) {
                    mergeLocked(appContext, lastAndroidApps, remoteApps)
                }
                launcher.appsView?.appsStore?.setApps(merged, lastFlags, lastUidMap)
            }
        }.launchIn(lifecycleOwner.lifecycleScope)
    }

    /**
     * Called from `ModelCallbacks.bindAllApplications` to merge remote Linux [AppInfo]
     * entries with Android's installed apps in a single sorted [AppInfo] array.
     */
    fun mergeWithAndroidApps(
        context: Context,
        androidApps: Array<AppInfo>,
        flags: Int,
        uidMap: Map<PackageUserKey, Int>,
    ): Array<AppInfo> {
        val appContext = context.applicationContext
        KairoOsSession.initialize(appContext)
        val repo = KairoOsSession.repo(appContext)
        val remoteApps = if (repo.connectionState.value is ConnectionState.Connected) {
            repo.apps.value
        } else {
            emptyList()
        }

        return synchronized(stateLock) {
            lastAndroidApps = androidApps
            lastFlags = flags
            lastUidMap = uidMap
            mergeLocked(appContext, androidApps, remoteApps)
        }
    }

    fun openGateway(context: Context) {
        val intent = Intent(context, KairoGatewayActivity::class.java).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        }
        context.startActivity(intent)
    }

    private fun mergeLocked(
        context: Context,
        androidApps: Array<AppInfo>,
        remoteApps: List<FfiLinuxApp>,
    ): Array<AppInfo> {
        if (remoteApps.isEmpty()) {
            return androidApps
        }
        val filteredAndroid = androidApps.filterNot {
            it.componentName?.packageName == KAIRO_REMOTE_PACKAGE
        }
        val remoteInfos = remoteApps.map { app -> toLauncherAppInfo(context, app) }
        val merged = ArrayList<AppInfo>(filteredAndroid.size + remoteInfos.size).apply {
            addAll(filteredAndroid)
            addAll(remoteInfos)
        }.toTypedArray()
        Arrays.sort(merged, AppInfo.COMPONENT_KEY_COMPARATOR)
        return merged
    }

    private fun prewarmIconCache(context: Context, remoteApps: List<FfiLinuxApp>) {
        for (app in remoteApps) {
            decodeOrGetCachedIcon(context, app)
        }
    }

    private fun toLauncherAppInfo(context: Context, app: FfiLinuxApp): AppInfo {
        val label = app.name.ifBlank { app.appId }
        val component = ComponentName(KAIRO_REMOTE_PACKAGE, remoteClassName(app.appId))
        val user = Process.myUserHandle()
        val intent = KairoRemoteAppLauncher.createLaunchIntent(context, app)
        return AppInfo(component, label, user, intent).apply {
            itemType = LauncherSettings.Favorites.ITEM_TYPE_APPLICATION
            container = LauncherSettings.Favorites.CONTAINER_ALL_APPS
            contentDescription = "$label (Linux)"
            bitmap = decodeOrGetCachedIcon(context, app)
        }
    }

    private fun decodeOrGetCachedIcon(context: Context, app: FfiLinuxApp): BitmapInfo {
        val hash = app.iconPng.contentHashCode()
        iconCache[app.appId]?.let { cached ->
            if (cached.iconHash == hash) return cached.bitmap
        }

        val decodedDrawable = app.iconPng
            .takeIf { it.isNotEmpty() }
            ?.let { bytes -> runCatching { BitmapFactory.decodeByteArray(bytes, 0, bytes.size) }.getOrNull() }
            ?.let { bmp -> BitmapDrawable(context.resources, bmp) }
            ?: context.getDrawable(R.drawable.ic_kairo_remote_app)
            ?: ColorDrawable(0xFF0E4A43.toInt())

        val bitmapInfo = LauncherIcons.obtain(context).use { icons ->
            icons.createBadgedIconBitmap(decodedDrawable)
        }
        if (bitmapInfo.themedBitmap == null) {
            bitmapInfo.themedBitmap = ThemedBitmap.NOT_SUPPORTED
        }
        iconCache[app.appId] = CachedBitmap(hash, bitmapInfo)
        return bitmapInfo
    }

    private fun remoteClassName(appId: String): String {
        val sanitized = appId.map { ch ->
            if (ch.isLetterOrDigit() || ch == '_' || ch == '.') ch else '_'
        }.joinToString("")
        return REMOTE_CLASS_PREFIX + sanitized.ifEmpty { "remote" }
    }
}
