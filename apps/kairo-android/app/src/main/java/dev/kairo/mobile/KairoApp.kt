package dev.kairo.mobile

import android.app.Application
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.core.WallpaperStore
import dev.kairo.mobile.security.KeystoreProfileStore
import dev.kairo.os.KairoOsSession

class KairoApp : Application() {
    val profileStore: KeystoreProfileStore by lazy { KairoOsSession.profileStore(applicationContext) }
    val repository: KairoRepository by lazy { KairoOsSession.repo(applicationContext) }
    val wallpaperStore: WallpaperStore by lazy { KairoOsSession.wallpaperStore(applicationContext) }

    override fun onCreate() {
        super.onCreate()
        CrashReport.install(this)
        KairoOsSession.initialize(this)
    }
}
