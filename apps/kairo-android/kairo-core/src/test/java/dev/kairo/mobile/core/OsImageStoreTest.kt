package dev.kairo.mobile.core

import java.io.File
import java.security.MessageDigest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.kairo_client_ffi.FfiOsImageSnapshot

class OsImageStoreTest {
    @get:Rule val folder = TemporaryFolder()

    @Test
    fun restoresThemeAndHostBindingsAfterRestart() {
        val store = OsImageStore(folder.root)
        assertEquals("ios-18-liquid", store.load().theme.imageId)
        val snapshot = snapshot(7)
        val state = store.install(snapshot)
        assertEquals(snapshot.manifestDigestHex, state.activeManifestDigest)
        assertEquals(7uL, state.theme.buildNumber)
        assertEquals("#445566", state.theme.wallpaperMidHex)
        assertEquals("#ABCDEF", state.theme.accentHex)
        assertEquals(0.4f, state.theme.glassOpacity, 0.001f)
        assertEquals(20, state.theme.cornerRadiusDp)
        assertEquals(4, state.theme.dockCapacity)
        assertEquals(listOf("safari"), state.theme.dockAppIds)
        assertEquals(ICON_DIGEST, state.theme.customIcons["safari"])
        assertEquals(
            ParsedAppBinding("firefox", "owned-firefox", "browser", "native_browser", "safari", "", "firefox"),
            state.bindings["firefox"],
        )
        assertEquals(state, OsImageStore(folder.root).load())
    }

    @Test
    fun corruptOrDowngradedCandidatesLeaveGoodRevisionOnDisk() {
        val store = OsImageStore(folder.root)
        val current = store.install(snapshot(7))
        assertThrows(IllegalArgumentException::class.java) { store.install(snapshot(6)) }
        assertThrows(IllegalArgumentException::class.java) {
            store.install(snapshot(8).copy(bindingsJson = """{"bindings":[]}"""))
        }
        assertThrows(IllegalArgumentException::class.java) {
            store.install(snapshot(8, accent = "invalid"))
        }
        assertThrows(IllegalArgumentException::class.java) {
            store.install(snapshot(8).copy(buildNumber = 9uL))
        }
        assertEquals(current, OsImageStore(folder.root).load())
    }

    @Test
    fun sameBuildBindingChangeCommitsAndDamagedCacheRecoversPreviousRevision() {
        val store = OsImageStore(folder.root)
        val first = store.install(snapshot(7))
        val second = snapshot(7, bindings = """{"bindings":[]}""")
        assertEquals(emptyMap<String, ParsedAppBinding>(), store.install(second).bindings)
        assertEquals(second.revision, OsImageStore(folder.root).load().revision)
        File(folder.root, "active.json").writeText("{")
        assertEquals(first, OsImageStore(folder.root).load())
        File(folder.root, "previous.json").writeText("{}")
        assertEquals(OsImageState(), OsImageStore(folder.root).load())
    }

    private fun snapshot(
        build: Int,
        accent: String = "#ABCDEF",
        bindings: String = """{"bindings":[{"binding_id":"owned-firefox","desktop_id":"firefox.desktop","package_name":"firefox"}]}""",
    ): FfiOsImageSnapshot {
        val image = """
            {
              "schema_version":1,"image_id":"test-image",
              "theme":{"wallpaper_gradient":["#112233","#445566","#778899"],"accent_color":"$accent",
                       "glass_color":"#66123456","icon_radius_dp":20},
              "home_layout":{"columns":4,"dock_app_ids":["safari"]},
              "system_apps":[{"app_id":"safari","icon_asset_digest_hex":"$ICON_DIGEST"}],
              "app_adapter_rules":[{"id":"browser","package_names":["firefox"],"launch_mode":"native_browser",
                                    "native_screen_id":"safari","adapter_profile":"firefox"}]
            }
        """.trimIndent()
        val imageDigest = digest(image)
        val manifest = """{"schema_version":1,"image_id":"test-image","version":"1.2","build_number":$build,"image":{"digest_hex":"$imageDigest"}}"""
        return FfiOsImageSnapshot(
            revision = digest(manifest + bindings), imageId = "test-image", version = "1.2",
            buildNumber = build.toULong(), manifestDigestHex = digest(manifest), imageDigestHex = imageDigest,
            bindingsDigestHex = digest(bindings), manifestJson = manifest, imageJson = image,
            bindingsJson = bindings, updatedAtMs = 1uL,
        )
    }

    @OptIn(ExperimentalStdlibApi::class)
    private fun digest(text: String) =
        MessageDigest.getInstance("SHA-256").digest(text.encodeToByteArray()).toHexString()

    private companion object {
        const val ICON_DIGEST = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
    }
}
