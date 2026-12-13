package dev.kairo.os

import android.app.Activity
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.BitmapFactory
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.InsetDrawable
import android.graphics.drawable.LayerDrawable
import android.os.Process
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.lifecycleScope
import com.android.launcher3.Launcher
import com.android.launcher3.LauncherSettings
import com.android.launcher3.R
import com.android.launcher3.icons.BitmapInfo
import com.android.launcher3.icons.LauncherIcons
import com.android.launcher3.icons.ThemedBitmap
import com.android.launcher3.model.data.AppInfo
import com.android.launcher3.model.data.WorkspaceItemInfo
import com.android.launcher3.util.Executors.MAIN_EXECUTOR
import com.android.launcher3.util.PackageUserKey
import dev.kairo.mobile.core.ConnectionState
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.withContext
import uniffi.kairo_client_ffi.FfiFsScope
import uniffi.kairo_client_ffi.FfiLinuxApp
import java.util.Arrays
import java.util.concurrent.ConcurrentHashMap

/**
 * Bridges remote Linux applications and built-in Kairo OS system tools discovered by
 * KairoCore ([KairoOsSession.repo]) into upstream Launcher3 / Lawnchair's [AllAppsStore],
 * Search providers, and Workspace persistence pipeline.
 */
object KairoAppsBridge {
    private const val KAIRO_REMOTE_PACKAGE = "dev.kairo.remote"
    private const val REMOTE_CLASS_PREFIX = "dev.kairo.remote.app."

    private const val TOOL_BG_COLOR = 0xFF0E4A43.toInt()
    private const val TOOL_FG_COLOR = 0xFF8CF7E4.toInt()

    private data class CachedBitmap(val iconHash: Int, val bitmap: BitmapInfo)

    private data class SystemToolEntry(
        val toolId: String,
        @StringRes val labelRes: Int,
        @DrawableRes val iconRes: Int,
    )

    private val systemTools = listOf(
        SystemToolEntry(
            toolId = KairoRemoteAppLauncher.TOOL_TERMINAL_ID,
            labelRes = R.string.kairo_terminal_label,
            iconRes = R.drawable.ic_kairo_terminal,
        ),
        SystemToolEntry(
            toolId = KairoRemoteAppLauncher.TOOL_FILES_ID,
            labelRes = R.string.kairo_files_label,
            iconRes = R.drawable.ic_kairo_files,
        ),
        SystemToolEntry(
            toolId = KairoRemoteAppLauncher.TOOL_RECENTS_ID,
            labelRes = R.string.kairo_recents_label,
            iconRes = R.drawable.ic_kairo_recents,
        ),
        SystemToolEntry(
            toolId = KairoRemoteAppLauncher.TOOL_SYSTEM_ID,
            labelRes = R.string.kairo_system_label,
            iconRes = R.drawable.ic_kairo_system,
        ),
    )

    private val systemToolsById = systemTools.associateBy { it.toolId }

    private val iconCache = ConcurrentHashMap<String, CachedBitmap>()
    private val toolIconCache = ConcurrentHashMap<String, BitmapInfo>()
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
                    mergeLocked(appContext, lastAndroidApps.toList(), remoteApps).toTypedArray()
                }
                launcher.appsView?.appsStore?.setApps(merged, lastFlags, lastUidMap)
            }
        }.launchIn(lifecycleOwner.lifecycleScope)
    }

    /**
     * Called from `ModelCallbacks.bindAllApplications` to merge remote Linux [AppInfo]
     * entries and built-in Kairo OS tools with Android's installed apps in a single sorted array.
     */
    @JvmStatic
    fun mergeWithAndroidApps(
        context: Context,
        androidApps: Array<AppInfo>,
        flags: Int,
        uidMap: Map<PackageUserKey, Int>,
    ): Array<AppInfo> {
        val appContext = context.applicationContext
        val remoteApps = connectedRemoteApps(appContext)

        return synchronized(stateLock) {
            lastAndroidApps = androidApps
            lastFlags = flags
            lastUidMap = uidMap
            mergeLocked(appContext, androidApps.toList(), remoteApps).toTypedArray()
        }
    }

    /**
     * Merges Android [AppInfo] items with built-in Kairo OS tools and connected remote Linux apps
     * for Lawnchair's app search and local search providers.
     */
    @JvmStatic
    fun mergeAllAppsList(context: Context, androidApps: List<AppInfo>): List<AppInfo> {
        val appContext = context.applicationContext
        val remoteApps = connectedRemoteApps(appContext)
        return mergeLocked(appContext, androidApps, remoteApps)
    }

    /**
     * Refreshes the icon and metadata for a persisted Workspace / Hotseat [WorkspaceItemInfo]
     * pointing to a remote Linux app or built-in Kairo OS tool.
     */
    @JvmStatic
    fun refreshWorkspaceRemoteIcon(context: Context, info: WorkspaceItemInfo) {
        val appContext = context.applicationContext
        val intent = info.intent
        val appId = intent.getStringExtra(KairoRemoteAppLauncher.EXTRA_APP_ID)
            ?.takeIf { it.isNotBlank() }
            ?: return

        val tool = systemToolsById[appId]
        if (tool != null) {
            val label = appContext.getString(tool.labelRes)
            if (info.title.isNullOrBlank()) {
                info.title = label
            }
            info.contentDescription = "${info.title} (Kairo OS)"
            info.bitmap = getOrCreateToolIcon(appContext, tool)
            return
        }

        KairoOsSession.initialize(appContext)
        val repo = KairoOsSession.repo(appContext)
        val remoteApp = repo.apps.value.firstOrNull { it.appId == appId }
        if (remoteApp != null) {
            if (info.title.isNullOrBlank()) {
                info.title = remoteApp.name.ifBlank { remoteApp.appId }
            }
            info.contentDescription = "${info.title} (Linux)"
            info.bitmap = decodeOrGetCachedIcon(appContext, remoteApp)
        } else if (info.bitmap.isNullOrLowRes) {
            info.bitmap = getFallbackRemoteBitmap(appContext)
        }
    }

    @JvmStatic
    fun openGateway(context: Context) {
        val intent = Intent(context, KairoGatewayActivity::class.java).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        }
        context.startActivity(intent)
    }

    @JvmStatic
    @JvmOverloads
    fun openTerminal(context: Context, initialPtyId: String? = null) {
        val intent = KairoTerminalActivity.createIntent(context, initialPtyId).apply {
            if (context !is Activity) {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        }
        context.startActivity(intent)
    }

    @JvmStatic
    @JvmOverloads
    fun openFiles(context: Context, initialScope: FfiFsScope = FfiFsScope.SESSION) {
        val intent = KairoFilesActivity.createIntent(context, initialScope).apply {
            if (context !is Activity) {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        }
        context.startActivity(intent)
    }

    @JvmStatic
    fun openRecents(context: Context) {
        val intent = KairoRecentsActivity.createIntent(context).apply {
            if (context !is Activity) {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        }
        context.startActivity(intent)
    }

    @JvmStatic
    @JvmOverloads
    fun openSystemCenter(context: Context, initialSection: Int = 0) {
        val intent = KairoSystemActivity.createIntent(context, initialSection).apply {
            if (context !is Activity) {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        }
        context.startActivity(intent)
    }

    private fun connectedRemoteApps(appContext: Context): List<FfiLinuxApp> {
        KairoOsSession.initialize(appContext)
        val repo = KairoOsSession.repo(appContext)
        return if (repo.connectionState.value is ConnectionState.Connected) {
            repo.apps.value
        } else {
            emptyList()
        }
    }

    private fun mergeLocked(
        context: Context,
        androidApps: List<AppInfo>,
        remoteApps: List<FfiLinuxApp>,
    ): List<AppInfo> {
        val filteredAndroid = androidApps.filterNot {
            it.componentName?.packageName == KAIRO_REMOTE_PACKAGE
        }
        val toolInfos = systemTools.map { tool -> toSystemToolAppInfo(context, tool) }
        val remoteInfos = remoteApps.map { app -> toLauncherAppInfo(context, app) }
        val merged = ArrayList<AppInfo>(filteredAndroid.size + toolInfos.size + remoteInfos.size).apply {
            addAll(filteredAndroid)
            addAll(toolInfos)
            addAll(remoteInfos)
        }.toTypedArray()
        Arrays.sort(merged, AppInfo.COMPONENT_KEY_COMPARATOR)
        return merged.toList()
    }

    private fun prewarmIconCache(context: Context, remoteApps: List<FfiLinuxApp>) {
        for (tool in systemTools) {
            getOrCreateToolIcon(context, tool)
        }
        for (app in remoteApps) {
            decodeOrGetCachedIcon(context, app)
        }
    }

    private fun toSystemToolAppInfo(context: Context, tool: SystemToolEntry): AppInfo {
        val label = context.getString(tool.labelRes)
        val component = ComponentName(KAIRO_REMOTE_PACKAGE, remoteClassName(tool.toolId))
        val user = Process.myUserHandle()
        val intent = KairoRemoteAppLauncher.createToolLaunchIntent(context, tool.toolId, label)
        return AppInfo(component, label, user, intent).apply {
            itemType = LauncherSettings.Favorites.ITEM_TYPE_APPLICATION
            container = LauncherSettings.Favorites.CONTAINER_ALL_APPS
            contentDescription = "$label (Kairo OS)"
            bitmap = getOrCreateToolIcon(context, tool)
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

    private fun getOrCreateToolIcon(context: Context, tool: SystemToolEntry): BitmapInfo {
        toolIconCache[tool.toolId]?.let { return it }

        val background = GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            setColor(TOOL_BG_COLOR)
        }
        val fg = context.getDrawable(tool.iconRes)?.mutate()?.apply {
            setTint(TOOL_FG_COLOR)
        } ?: ColorDrawable(TOOL_FG_COLOR)
        val layered = LayerDrawable(arrayOf(background, InsetDrawable(fg, 0.24f)))

        val bitmapInfo = LauncherIcons.obtain(context).use { icons ->
            icons.createBadgedIconBitmap(layered)
        }
        if (bitmapInfo.themedBitmap == null) {
            bitmapInfo.themedBitmap = ThemedBitmap.NOT_SUPPORTED
        }
        toolIconCache[tool.toolId] = bitmapInfo
        return bitmapInfo
    }

    private fun getFallbackRemoteBitmap(context: Context): BitmapInfo {
        val fallbackKey = "__kairo_remote_fallback__"
        toolIconCache[fallbackKey]?.let { return it }
        val drawable = context.getDrawable(R.drawable.ic_kairo_remote_app)
            ?: ColorDrawable(TOOL_BG_COLOR)
        val bitmapInfo = LauncherIcons.obtain(context).use { icons ->
            icons.createBadgedIconBitmap(drawable)
        }
        if (bitmapInfo.themedBitmap == null) {
            bitmapInfo.themedBitmap = ThemedBitmap.NOT_SUPPORTED
        }
        toolIconCache[fallbackKey] = bitmapInfo
        return bitmapInfo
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
            ?: ColorDrawable(TOOL_BG_COLOR)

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
