package dev.kairo.mobile

import android.app.ActivityManager
import android.app.Application
import android.app.ApplicationExitInfo
import android.os.Build
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

internal object CrashReport {
    private const val FILE = "last-crash.txt"

    // Messages may contain endpoints or credentials. Only record code locations.
    fun summary(error: Throwable): String = generateSequence(error) { it.cause }.take(4)
        .joinToString("\n") { failure ->
            val frames = failure.stackTrace.take(4).joinToString("\n") {
                "${it.className}.${it.methodName}:${it.lineNumber}"
            }
            "${failure.javaClass.name}\n$frames"
        }

    fun install(app: Application) {
        val previous = Thread.getDefaultUncaughtExceptionHandler() ?: return
        Thread.setDefaultUncaughtExceptionHandler { thread, error ->
            try {
                File(app.filesDir, FILE).writeText(summary(error))
            } finally {
                previous.uncaughtException(thread, error)
            }
        }
    }

    fun read(app: Application): String? {
        val file = File(app.filesDir, FILE)
        val report = if (file.exists()) file.readText() else null
        if (Build.VERSION.SDK_INT < 30) return report
        val exit = app.getSystemService(ActivityManager::class.java)
            .getHistoricalProcessExitReasons(app.packageName, 0, 1).firstOrNull() ?: return report
        val prefs = app.getSharedPreferences("exit_history", 0)
        if (exit.timestamp <= prefs.getLong("seen", 0)) return report
        prefs.edit().putLong("seen", exit.timestamp).apply()
        return report ?: when (exit.reason) {
            ApplicationExitInfo.REASON_CRASH_NATIVE -> "Native crash (signal ${exit.status})"
            ApplicationExitInfo.REASON_CRASH -> "Android runtime crash"
            ApplicationExitInfo.REASON_ANR -> "Android reported that Kairo stopped responding."
            else -> null
        }
    }

    fun clear(app: Application) {
        app.deleteFile(FILE)
    }
}

@Composable
internal fun PreviousCrashDialog() {
    val app = LocalContext.current.applicationContext as Application
    var report by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(app) {
        report = withContext(Dispatchers.IO) { runCatching { CrashReport.read(app) }.getOrNull() }
    }
    report?.let { details ->
        val dismiss = { CrashReport.clear(app); report = null }
        AlertDialog(
            onDismissRequest = dismiss,
            title = { Text("Kairo closed unexpectedly") },
            text = { SelectionContainer { Text(details) } },
            confirmButton = { TextButton(onClick = dismiss) { Text("Dismiss") } },
        )
    }
}
