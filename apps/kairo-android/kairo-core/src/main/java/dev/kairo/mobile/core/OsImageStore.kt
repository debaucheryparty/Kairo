package dev.kairo.mobile.core

import android.content.Context
import java.io.File
import java.io.FileOutputStream
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.MessageDigest
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import uniffi.kairo_client_ffi.FfiOsImageSnapshot

/** Offline defaults mirror the embedded iOS 18 Liquid image in kairo-core. */
data class ParsedOsTheme(
    val imageId: String = "ios-18-liquid",
    val version: String = "18.4.0",
    val buildNumber: ULong = 180400uL,
    val wallpaperTopHex: String = "#14162F",
    val wallpaperMidHex: String = "#8D71AB",
    val wallpaperBottomHex: String = "#EEA0AD",
    val accentHex: String = "#007AFF",
    val dockCapacity: Int = 4,
    val cornerRadiusDp: Int = 14,
    val glassOpacity: Float = 0.4f,
    val dockAppIds: List<String> = listOf("safari", "files", "terminal"),
    val customIcons: Map<String, String> = emptyMap(),
)

data class ParsedAppBinding(
    val installedAppId: String,
    val bindingId: String,
    val ruleId: String,
    val launchMode: String,
    val nativeScreenId: String,
    val mobileUrl: String,
    val adapterProfile: String,
)

data class OsImageState(
    val theme: ParsedOsTheme = ParsedOsTheme(),
    val bindings: Map<String, ParsedAppBinding> = emptyMap(),
    val revision: String = "",
    val activeManifestDigest: String = "",
)

/** One cache per host. Retain the exact JSON bytes used to compute the wire digests. */
internal class OsImageStore(private val directory: File) {
    constructor(context: Context, hostId: String) : this(
        File(File(context.filesDir, "os_image"), sha256(hostId)),
    )

    private val active = File(directory, "active.json")
    private val previous = File(directory, "previous.json")

    @Synchronized
    fun load(): OsImageState = read(active) ?: read(previous) ?: OsImageState()

    @Synchronized
    fun install(snapshot: FfiOsImageSnapshot): OsImageState {
        val cached = CachedImage(
            revision = snapshot.revision,
            manifestDigest = snapshot.manifestDigestHex,
            imageDigest = snapshot.imageDigestHex,
            bindingsDigest = snapshot.bindingsDigestHex,
            manifestJson = snapshot.manifestJson,
            imageJson = snapshot.imageJson,
            bindingsJson = snapshot.bindingsJson,
        )
        val next = cached.parse()
        require(next.theme.imageId == snapshot.imageId && next.theme.version == snapshot.version &&
            next.theme.buildNumber == snapshot.buildNumber) { "OS image metadata does not match its manifest" }
        val current = read(active)
        val lastGood = current ?: read(previous)
        if (lastGood != null && lastGood.theme.imageId == next.theme.imageId) {
            require(next.theme.buildNumber >= lastGood.theme.buildNumber) { "OS image build rollback" }
        }
        Files.createDirectories(directory.toPath())
        if (current != null && current.revision != next.revision) {
            writeAtomic(previous, active.readBytes())
        }
        writeAtomic(active, Json.encodeToString(CachedImage.serializer(), cached).encodeToByteArray())
        return next
    }

    private fun read(file: File): OsImageState? {
        if (!file.isFile || file.length() > MAX_CACHE_BYTES) return null
        return try {
            Json.decodeFromString(CachedImage.serializer(), file.readText()).parse()
        } catch (_: IllegalArgumentException) {
            null
        } catch (_: java.io.IOException) {
            null
        } catch (_: NoSuchElementException) {
            null
        }
    }

    private fun writeAtomic(target: File, bytes: ByteArray) {
        val staging = File.createTempFile("stage-", ".json", directory)
        try {
            FileOutputStream(staging).use { output ->
                output.write(bytes)
                output.fd.sync()
            }
            Files.move(staging.toPath(), target.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
        } finally {
            staging.delete()
        }
    }
}

@Serializable
private data class CachedImage(
    val revision: String,
    val manifestDigest: String,
    val imageDigest: String,
    val bindingsDigest: String,
    val manifestJson: String,
    val imageJson: String,
    val bindingsJson: String,
) {
    fun parse(): OsImageState {
        require(revision.isNotBlank()) { "Missing OS image revision" }
        val manifest = checkedObject(manifestJson, manifestDigest)
        val image = checkedObject(imageJson, imageDigest)
        val overlay = checkedObject(bindingsJson, bindingsDigest)
        require(manifest.number("schema_version") == 1 && image.number("schema_version") == 1) {
            "Unsupported OS image schema"
        }
        val imageId = manifest.string("image_id")
        require(image.string("image_id") == imageId && manifest.getValue("image").jsonObject.string("digest_hex") == imageDigest) {
            "OS image does not match its manifest"
        }
        val theme = image.getValue("theme").jsonObject
        val layout = image.getValue("home_layout").jsonObject
        val gradient = theme.strings("wallpaper_gradient")
        require(gradient.size in 2..4 && gradient.all(COLOR::matches)) { "Invalid wallpaper gradient" }
        val glass = theme.string("glass_color")
        val accent = theme.string("accent_color")
        require(COLOR.matches(glass) && COLOR.matches(accent)) { "Invalid OS theme color" }
        val columns = layout.number("columns")
        val dock = layout.strings("dock_app_ids")
        val radius = theme.number("icon_radius_dp")
        require(columns in 2..8 && dock.size <= columns && radius in 4..64) { "Invalid OS theme dimensions" }
        val icons = buildMap {
            for (entry in image.getValue("system_apps").jsonArray) {
                val app = entry.jsonObject
                app.optionalString("icon_asset_digest_hex")?.let { put(app.string("app_id"), it) }
            }
        }
        return OsImageState(
            theme = ParsedOsTheme(
                imageId = imageId,
                version = manifest.string("version"),
                buildNumber = manifest.getValue("build_number").jsonPrimitive.content.toULong(),
                wallpaperTopHex = gradient.first(),
                wallpaperMidHex = gradient[gradient.size / 2],
                wallpaperBottomHex = gradient.last(),
                accentHex = accent,
                dockCapacity = columns,
                cornerRadiusDp = radius,
                glassOpacity = if (glass.length == 9) glass.substring(1, 3).toInt(16) / 255f else 1f,
                dockAppIds = dock,
                customIcons = icons,
            ),
            bindings = parseBindings(image, overlay),
            revision = revision,
            activeManifestDigest = manifestDigest,
        )
    }
}

private fun parseBindings(image: JsonObject, overlay: JsonObject): Map<String, ParsedAppBinding> {
    val rules = image["app_adapter_rules"]?.jsonArray.orEmpty().map { it.jsonObject }
    return buildMap {
        for (entry in overlay.getValue("bindings").jsonArray) {
            val binding = entry.jsonObject
            val appId = binding.string("desktop_id").removeSuffix(".desktop")
            val packageName = binding.string("package_name")
            // The overlay only carries verified package ownership. The catalog RPC supplies
            // definitive launch metadata, including category and terminal-specific matches.
            val rule = rules.firstOrNull { candidate ->
                candidate.stringsOrEmpty("desktop_ids").any { it.removeSuffix(".desktop").equals(appId, true) }
            } ?: rules.firstOrNull { candidate ->
                candidate.stringsOrEmpty("package_names").any { it.equals(packageName, true) }
            }
            val parsed = ParsedAppBinding(
                installedAppId = appId,
                bindingId = binding.string("binding_id"),
                ruleId = rule?.string("id").orEmpty(),
                launchMode = rule?.string("launch_mode") ?: "mobile_surface_stream",
                nativeScreenId = rule?.optionalString("native_screen_id").orEmpty(),
                mobileUrl = rule?.optionalString("mobile_url").orEmpty(),
                adapterProfile = rule?.string("adapter_profile").orEmpty(),
            )
            require(put(appId, parsed) == null) { "Duplicate OS image binding" }
        }
    }
}

private fun checkedObject(json: String, digest: String): JsonObject {
    require(json.length <= MAX_DOCUMENT_BYTES && json.encodeToByteArray().size <= MAX_DOCUMENT_BYTES) { "Oversized OS image document" }
    require(sha256(json) == digest) { "OS image document digest mismatch" }
    return Json.parseToJsonElement(json).jsonObject
}

@OptIn(ExperimentalStdlibApi::class)
private fun sha256(text: String): String =
    MessageDigest.getInstance("SHA-256").digest(text.encodeToByteArray()).toHexString()

private fun JsonObject.string(key: String): String =
    requireNotNull(optionalString(key)?.takeIf { it.isNotBlank() }) { "Missing OS image field $key" }
private fun JsonObject.optionalString(key: String): String? = this[key]?.jsonPrimitive?.contentOrNull
private fun JsonObject.number(key: String): Int = getValue(key).jsonPrimitive.int
private fun JsonObject.strings(key: String): List<String> = getValue(key).jsonArray.map { it.jsonPrimitive.content }
private fun JsonObject.stringsOrEmpty(key: String): List<String> = this[key]?.jsonArray.orEmpty().map { it.jsonPrimitive.content }

private const val MAX_DOCUMENT_BYTES = 512 * 1024
private const val MAX_CACHE_BYTES = MAX_DOCUMENT_BYTES * 6 + 4096
private val COLOR = Regex("#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?")
