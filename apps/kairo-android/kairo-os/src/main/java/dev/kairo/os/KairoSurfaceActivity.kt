package dev.kairo.os

import android.content.Context
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Surface
import androidx.compose.ui.Modifier
import dev.kairo.mobile.ui.surface.RemoteSurfaceScreen
import dev.kairo.mobile.ui.theme.KairoTheme

/**
 * Full-screen hardware-accelerated H.264 + input surface host for a single remote Linux GUI app.
 */
class KairoSurfaceActivity : ComponentActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        KairoOsSession.initialize(this)
        val surfaceId = intent.getStringExtra(EXTRA_SURFACE_ID).orEmpty()
        if (surfaceId.isBlank()) {
            finish()
            return
        }
        val repo = KairoOsSession.repo(this)

        setContent {
            KairoTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    RemoteSurfaceScreen(
                        surfaceId = surfaceId,
                        repo = repo,
                        onBack = { finish() },
                    )
                }
            }
        }
    }

    companion object {
        private const val EXTRA_SURFACE_ID = "dev.kairo.os.EXTRA_SURFACE_ID"

        fun createIntent(context: Context, surfaceId: String): Intent =
            Intent(context, KairoSurfaceActivity::class.java).apply {
                putExtra(EXTRA_SURFACE_ID, surfaceId)
                if (context !is android.app.Activity) {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
            }
    }
}
