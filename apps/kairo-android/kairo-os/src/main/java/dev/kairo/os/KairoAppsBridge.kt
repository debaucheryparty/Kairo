package dev.kairo.os

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.InsetDrawable
import android.graphics.drawable.LayerDrawable
import dev.kairo.mobile.core.ConnectionState
import uniffi.kairo_client_ffi.FfiFsScope
import uniffi.kairo_client_ffi.FfiLinuxApp
import java.util.concurrent.ConcurrentHashMap

/**
 * Registry that connects Kairo OS system tools and remote Linux applications to the
 * Android shell. This layer intentionally has no launcher-framework dependency: it exposes
 * plain labels, icons and intents that the launcher, recents and search surfaces consume.
 */
object KairoAppsBridge {
    private const val TOOL_BG_COLOR = 0xFF0E4A43.toInt()
    private const val TOOL_FG_COLOR = 0xFF8CF7E4.toInt()

    private data class CachedIcon(val iconHash: Int, val drawable: Drawable)

    data class SystemToolEntry(
        val toolId: String,
        val labelName: String,
        val iconName: String,
    )

    // Resource *names*, looked up in the hosting module at runtime. The same
    // kairo-os sources compile into :app (namespace dev.kairo.mobile) and into
    // the Lawnchair launcher (namespace com.android.launcher3), whose R
    // classes differ, so the ids cannot be compile-time constants.
    val systemTools = listOf(
        SystemToolEntry(
            toolId = KairoRemoteAppLauncher.TOOL_TERMINAL_ID,
            labelName = "kairo_terminal_label",
            iconName = "ic_kairo_terminal",
        ),
        SystemToolEntry(
            toolId = KairoRemoteAppLauncher.TOOL_FILES_ID,
            labelName = "kairo_files_label",
            iconName = "ic_kairo_files",
        ),
        SystemToolEntry(
            toolId = KairoRemoteAppLauncher.TOOL_RECENTS_ID,
            labelName = "kairo_recents_label",
            iconName = "ic_kairo_recents",
        ),
        SystemToolEntry(
            toolId = KairoRemoteAppLauncher.TOOL_SYSTEM_ID,
            labelName = "kairo_system_label",
            iconName = "ic_kairo_system",
        ),
    )

    private val systemToolsById = systemTools.associateBy { it.toolId }

    private val iconCache = ConcurrentHashMap<String, CachedIcon>()
    private val toolIconCache = ConcurrentHashMap<String, Drawable>()

    fun systemTool(toolId: String): SystemToolEntry? = systemToolsById[toolId]

    fun systemToolLabel(context: Context, toolId: String): String? =
        systemToolsById[toolId]?.let { tool ->
            val id = resolveResourceId(context, tool.labelName, "string")
            if (id != 0) context.getString(id) else null
        }

    fun systemToolIcon(context: Context, toolId: String): Drawable? =
        systemToolsById[toolId]?.let { getOrCreateToolIcon(context, it) }

    /** Remote Linux applications for the current connection, or an empty list. */
    fun connectedRemoteApps(context: Context): List<FfiLinuxApp> {
        val appContext = context.applicationContext
        KairoOsSession.initialize(appContext)
        val repo = KairoOsSession.repo(appContext)
        return if (repo.connectionState.value is ConnectionState.Connected) {
            repo.apps.value
        } else {
            emptyList()
        }
    }

    /** Icon for a remote Linux application, decoded from the icon bytes it reported. */
    fun remoteAppIcon(context: Context, app: FfiLinuxApp): Drawable =
        decodeOrGetCachedIcon(context.applicationContext, app)

    /** Icon and label for a remote app id, whether it is a system tool or a Linux app. */
    fun resolveIcon(context: Context, appId: String): Drawable? {
        val appContext = context.applicationContext
        systemToolsById[appId]?.let { return getOrCreateToolIcon(appContext, it) }
        val remote = connectedRemoteApps(appContext).firstOrNull { it.appId == appId }
        return remote?.let { decodeOrGetCachedIcon(appContext, it) }
    }

    fun resolveLabel(context: Context, appId: String): String? {
        val appContext = context.applicationContext
        systemToolsById[appId]?.let { tool ->
            val id = resolveResourceId(appContext, tool.labelName, "string")
            if (id != 0) return appContext.getString(id)
        }
        return connectedRemoteApps(appContext)
            .firstOrNull { it.appId == appId }
            ?.let { it.name.ifBlank { it.appId } }
    }

    /** Pre-decode every tool and remote icon so first paint never allocates bitmaps. */
    fun prewarmIconCache(context: Context) {
        val appContext = context.applicationContext
        for (tool in systemTools) {
            getOrCreateToolIcon(appContext, tool)
        }
        for (app in connectedRemoteApps(appContext)) {
            decodeOrGetCachedIcon(appContext, app)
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

    private fun getOrCreateToolIcon(context: Context, tool: SystemToolEntry): Drawable {
        toolIconCache[tool.toolId]?.let { return it }

        val background = GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            setColor(TOOL_BG_COLOR)
        }
        val iconId = resolveResourceId(context, tool.iconName, "drawable")
        val fg = iconId.takeIf { it != 0 }?.let { context.getDrawable(it) }?.mutate()?.apply {
            setTint(TOOL_FG_COLOR)
        } ?: ColorDrawable(TOOL_FG_COLOR)
        val layered: Drawable = LayerDrawable(arrayOf(background, InsetDrawable(fg, 0.24f)))

        toolIconCache[tool.toolId] = layered
        return layered
    }

    fun getFallbackRemoteDrawable(context: Context): Drawable =
        resolveResourceId(context, "ic_kairo_remote_app", "drawable")
            ?.let { context.getDrawable(it) }
            ?: ColorDrawable(TOOL_BG_COLOR)

    /**
     * Finds a resource by name in whichever package compiled these sources.
     * `getIdentifier` needs the R package, which is the app namespace of the
     * hosting module (`com.android.launcher3` in Lawnchair, `dev.kairo.mobile`
     * in the standalone app).
     */
    private fun resolveResourceId(context: Context, name: String, type: String): Int {
        for (pkg in RESOURCE_PACKAGES) {
            val id = context.resources.getIdentifier(name, type, pkg)
            if (id != 0) return id
        }
        return 0
    }

    private val RESOURCE_PACKAGES = listOf(
        "com.android.launcher3",
        "dev.kairo.mobile",
    )

    private fun decodeOrGetCachedIcon(context: Context, app: FfiLinuxApp): Drawable {
        val hash = app.iconPng.contentHashCode()
        iconCache[app.appId]?.let { cached ->
            if (cached.iconHash == hash) return cached.drawable
        }

        val bitmap: Bitmap? = app.iconPng
            .takeIf { it.isNotEmpty() }
            ?.let { bytes -> runCatching { BitmapFactory.decodeByteArray(bytes, 0, bytes.size) }.getOrNull() }
        val drawable: Drawable = if (bitmap != null) {
            BitmapDrawable(context.resources, bitmap)
        } else {
            getFallbackRemoteDrawable(context)
        }

        iconCache[app.appId] = CachedIcon(hash, drawable)
        return drawable
    }
}
