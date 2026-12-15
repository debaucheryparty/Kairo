package dev.kairo.os

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Surface
import androidx.compose.ui.Modifier
import dev.kairo.mobile.ui.onboarding.OnboardingScreen
import dev.kairo.mobile.ui.theme.KairoTheme

/**
 * Slim Gateway entry point for Kairo App:
 * saved machines, add/edit/remove, SSH host-key verification & provisioning,
 * connect/disconnect, and entering Kairo OS.
 */
class KairoGatewayActivity : ComponentActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        KairoOsSession.initialize(this)
        val repo = KairoOsSession.repo(this)

        setContent {
            KairoTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    OnboardingScreen(
                        repo = repo,
                        onConnected = { enterKairoOs() },
                        onEnterKairoOs = { enterKairoOs() },
                    )
                }
            }
        }
    }

    private fun enterKairoOs() {
        // Launch the Home activity of whichever host app compiled these
        // sources: the Compose shell's MainActivity in the standalone app, or
        // LawnchairLauncher in the Kairo OS Launcher. Resolving the HOME intent
        // works in both and never names a class that is not in this APK.
        val intent = Intent(Intent.ACTION_MAIN).apply {
            addCategory(Intent.CATEGORY_HOME)
            addFlags(
                Intent.FLAG_ACTIVITY_NEW_TASK or
                    Intent.FLAG_ACTIVITY_CLEAR_TOP or
                    Intent.FLAG_ACTIVITY_SINGLE_TOP,
            )
        }
        try {
            startActivity(intent)
        } catch (missing: android.content.ActivityNotFoundException) {
            // No HOME activity in this package: fall back to the launcher
            // component the build generates.
            val launcher = Intent(Intent.ACTION_MAIN).apply {
                addCategory(Intent.CATEGORY_LAUNCHER)
                setClassName(packageName, "app.lawnchair.LawnchairLauncher")
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            startActivity(launcher)
        }
    }
}
