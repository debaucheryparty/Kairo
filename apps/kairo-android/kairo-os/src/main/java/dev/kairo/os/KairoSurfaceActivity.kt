package dev.kairo.os

import android.content.Context
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Surface
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import dev.kairo.mobile.ui.surface.RemoteSurfaceScreen
import dev.kairo.mobile.ui.theme.KairoTheme

/**
 * Full-screen hardware-accelerated H.264 + input surface host for remote Linux GUI apps,
 * supporting instant multi-surface switching and Active Surfaces overview navigation.
 */
class KairoSurfaceActivity : ComponentActivity() {

    private var activeSurfaceId by mutableStateOf("")

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        KairoOsSession.initialize(this)
        val initialSurfaceId = intent.getStringExtra(EXTRA_SURFACE_ID).orEmpty()
        if (initialSurfaceId.isBlank()) {
            finish()
            return
        }
        activeSurfaceId = initialSurfaceId
        val repo = KairoOsSession.repo(this)

        setContent {
            KairoTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    RemoteSurfaceScreen(
                        surfaceId = activeSurfaceId,
                        repo = repo,
                        onBack = { finish() },
                        onSelectSurface = { newId ->
                            if (newId.isNotBlank() && newId != activeSurfaceId) {
                                activeSurfaceId = newId
                            }
                        },
                        onOpenOverview = {
                            startActivity(KairoRecentsActivity.createIntent(this))
                        },
                    )
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        val nextSurfaceId = intent.getStringExtra(EXTRA_SURFACE_ID).orEmpty()
        if (nextSurfaceId.isNotBlank()) {
            activeSurfaceId = nextSurfaceId
        }
    }

    companion object {
        private const val EXTRA_SURFACE_ID = "dev.kairo.os.EXTRA_SURFACE_ID"

        fun createIntent(context: Context, surfaceId: String): Intent =
            Intent(context, KairoSurfaceActivity::class.java).apply {
                putExtra(EXTRA_SURFACE_ID, surfaceId)
                addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
                if (context !is android.app.Activity) {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
            }
    }
}
