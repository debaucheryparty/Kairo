package dev.kairo.mobile

import android.app.Application
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.security.KeystoreProfileStore

class KairoApp : Application() {
    val profileStore: KeystoreProfileStore by lazy { KeystoreProfileStore(applicationContext) }
    val repository: KairoRepository by lazy { KairoRepository(profileStore) }
}
