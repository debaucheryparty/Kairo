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
        val intent = Intent().apply {
            setClassName(packageName, LAUNCHER_CLASS_NAME)
            addFlags(
                Intent.FLAG_ACTIVITY_NEW_TASK or
                    Intent.FLAG_ACTIVITY_CLEAR_TOP or
                    Intent.FLAG_ACTIVITY_SINGLE_TOP,
            )
        }
        startActivity(intent)
    }

    companion object {
        private const val LAUNCHER_CLASS_NAME = "app.lawnchair.LawnchairLauncher"
    }
}
