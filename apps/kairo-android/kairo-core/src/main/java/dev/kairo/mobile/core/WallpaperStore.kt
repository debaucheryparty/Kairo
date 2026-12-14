package dev.kairo.mobile.core

import android.content.Context
import androidx.compose.ui.graphics.Color
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * Wallpaper chosen on the phone.
 *
 * Kairo ships no remote wallpaper service: the home screen's backdrop is a
 * local choice, stored as one of a few real gradients (or the phone's own
 * wallpaper through [WallpaperMode.PHONE]). It is persisted in plain
 * SharedPreferences because there is nothing secret in a colour choice.
 */
enum class WallpaperMode(val id: String, val label: String, val top: Long, val bottom: Long) {
    AURORA("aurora", "Aurora", 0xFF1B2A4A, 0xFF6C5B7B),
    SUNSET("sunset", "Sunset", 0xFF3B1F4F, 0xFFE08A6B),
    FOREST("forest", "Forest", 0xFF14322B, 0xFF3F6E55),
    NIGHT("night", "Night", 0xFF10131F, 0xFF2B3350),
    PHONE("phone", "Phone wallpaper", 0x00000000, 0x00000000),
    ;

    fun topColor(): Color = Color(top)
    fun bottomColor(): Color = Color(bottom)
}

class WallpaperStore(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    private val _mode = MutableStateFlow(load())
    val mode: StateFlow<WallpaperMode> = _mode.asStateFlow()

    private fun load(): WallpaperMode {
        val id = prefs.getString(KEY_MODE, WallpaperMode.AURORA.id)
        return WallpaperMode.entries.firstOrNull { it.id == id } ?: WallpaperMode.AURORA
    }

    fun setMode(mode: WallpaperMode) {
        prefs.edit().putString(KEY_MODE, mode.id).apply()
        _mode.value = mode
    }

    private companion object {
        const val PREFS = "kairo_wallpaper"
        const val KEY_MODE = "mode"
    }
}
