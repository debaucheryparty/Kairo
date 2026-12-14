package dev.kairo.mobile

import android.app.Application
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.security.KeystoreProfileStore
import dev.kairo.os.KairoOsSession

class KairoApp : Application() {
    val profileStore: KeystoreProfileStore by lazy { KairoOsSession.profileStore(applicationContext) }
    val repository: KairoRepository by lazy { KairoOsSession.repo(applicationContext) }

    override fun onCreate() {
        super.onCreate()
        CrashReport.install(this)
        KairoOsSession.initialize(this)
    }
}
