package dev.kairo.os

import android.app.Activity
import android.os.Bundle

/**
 * PackageManager-resolvable Activity target for pinned Workspace / Hotseat shortcuts
 * and fallback Intent launches for remote Linux apps.
 */
class KairoLaunchTrampolineActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        KairoRemoteAppLauncher.maybeLaunchFromIntent(this, intent)
        finish()
    }
}
