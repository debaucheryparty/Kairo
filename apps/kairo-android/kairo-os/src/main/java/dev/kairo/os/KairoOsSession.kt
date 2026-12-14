package dev.kairo.os

import android.content.Context
import dev.kairo.mobile.core.ConnectionState
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.core.WallpaperStore
import dev.kairo.mobile.security.KeystoreProfileStore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach

/**
 * Shared process-wide Kairo Core runtime for both the Gateway activity and the
 * Launcher3/Lawnchair Kairo OS shell.
 */
object KairoOsSession {
    private val lock = Any()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    @Volatile
    private var profileStore: KeystoreProfileStore? = null

    @Volatile
    private var repository: KairoRepository? = null

    @Volatile
    private var wallpaperStore: WallpaperStore? = null

    @Volatile
    private var initialized = false

    fun initialize(context: Context) {
        val appContext = context.applicationContext
        val repo = repo(appContext)
        synchronized(lock) {
            if (initialized) return
            initialized = true
        }
        repo.connectionState
            .onEach { state ->
                if (state is ConnectionState.Connected) {
                    runCatching { repo.refreshHomeData() }
                }
            }
            .launchIn(scope)
    }

    fun profileStore(context: Context): KeystoreProfileStore {
        profileStore?.let { return it }
        return synchronized(lock) {
            profileStore ?: KeystoreProfileStore(context.applicationContext).also {
                profileStore = it
            }
        }
    }

    fun repo(context: Context): KairoRepository {
        repository?.let { return it }
        return synchronized(lock) {
            repository ?: run {
                val appContext = context.applicationContext
                val store = profileStore ?: KeystoreProfileStore(appContext).also {
                    profileStore = it
                }
                KairoRepository(store).also { repository = it }
            }
        }
    }

    fun wallpaperStore(context: Context): WallpaperStore {
        wallpaperStore?.let { return it }
        return synchronized(lock) {
            wallpaperStore ?: WallpaperStore(context.applicationContext).also {
                wallpaperStore = it
            }
        }
    }
}
