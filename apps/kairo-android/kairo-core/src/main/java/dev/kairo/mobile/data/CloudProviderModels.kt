package dev.kairo.mobile.data

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/**
 * Supported remote cloud sandbox & VPS API providers for one-tap Kairo OS provisioning.
 */
@Serializable
enum class CloudProviderKind(
    val id: String,
    val displayName: String,
    val subtitle: String,
    val defaultBaseUrl: String,
    val defaultTemplateOrPlan: String,
    val templatePresets: List<String>,
    val defaultRegionOrLocation: String,
    val regionPresets: List<String>,
    val apiKeyHint: String,
    val supportsExecBootstrap: Boolean,
) {
    INSTABOX(
        id = "instabox",
        displayName = "InstaBox",
        subtitle = "Firecracker cloud sandboxes via api.instabox.sh",
        defaultBaseUrl = "https://api.instabox.sh",
        defaultTemplateOrPlan = "agent-browser",
        templatePresets = listOf("agent-browser", "universal", "minimal", "ci", "android"),
        defaultRegionOrLocation = "",
        regionPresets = emptyList(),
        apiKeyHint = "ibk_... API key",
        supportsExecBootstrap = true,
    ),
    DAYTONA(
        id = "daytona",
        displayName = "Daytona",
        subtitle = "Instant isolated workspaces & preview URLs",
        defaultBaseUrl = "https://app.daytona.io/api",
        defaultTemplateOrPlan = "default",
        templatePresets = listOf("default", "ubuntu", "python"),
        defaultRegionOrLocation = "us",
        regionPresets = listOf("us", "eu"),
        apiKeyHint = "Daytona API key",
        supportsExecBootstrap = true,
    ),
    E2B(
        id = "e2b",
        displayName = "E2B Sandboxes",
        subtitle = "On-demand cloud microVMs via api.e2b.app",
        defaultBaseUrl = "https://api.e2b.app",
        defaultTemplateOrPlan = "base",
        templatePresets = listOf("base", "desktop"),
        defaultRegionOrLocation = "",
        regionPresets = emptyList(),
        apiKeyHint = "e2b_... API key",
        supportsExecBootstrap = true,
    ),
    HETZNER(
        id = "hetzner",
        displayName = "Hetzner Cloud",
        subtitle = "Cloud VPS with cloud-init Kairo Agent setup",
        defaultBaseUrl = "https://api.hetzner.cloud/v1",
        defaultTemplateOrPlan = "cx22",
        templatePresets = listOf("cx22", "cpx11", "cax11", "cx32"),
        defaultRegionOrLocation = "fsn1",
        regionPresets = listOf("fsn1", "nbg1", "hel1", "ash", "hil"),
        apiKeyHint = "Hetzner Cloud API token",
        supportsExecBootstrap = false,
    ),
    DIGITALOCEAN(
        id = "digitalocean",
        displayName = "DigitalOcean",
        subtitle = "Droplets with cloud-init Kairo Agent setup",
        defaultBaseUrl = "https://api.digitalocean.com/v2",
        defaultTemplateOrPlan = "s-1vcpu-1gb",
        templatePresets = listOf("s-1vcpu-1gb", "s-1vcpu-2gb", "s-2vcpu-2gb", "s-2vcpu-4gb"),
        defaultRegionOrLocation = "nyc3",
        regionPresets = listOf("nyc3", "sfo3", "fra1", "ams3", "sgp1", "blr1"),
        apiKeyHint = "dop_v1_... token",
        supportsExecBootstrap = false,
    );

    companion object {
        fun fromId(id: String): CloudProviderKind? =
            entries.firstOrNull { it.id.equals(id.trim(), ignoreCase = true) }
    }
}

@Serializable
data class CloudProviderAccount(
    val id: String,
    val kind: CloudProviderKind,
    val label: String,
    val apiKey: String,
    val baseUrl: String = kind.defaultBaseUrl,
    val updatedAtEpochMs: Long = 0L,
) {
    fun effectiveBaseUrl(): String =
        normalizeHttpsBaseUrl(baseUrl.ifBlank { kind.defaultBaseUrl })
}

@Serializable
data class CloudAccountListWrapper(val accounts: List<CloudProviderAccount> = emptyList())

val cloudAccountJson: Json = Json {
    ignoreUnknownKeys = true
    encodeDefaults = true
}

data class CloudSandboxSummary(
    val id: String,
    val name: String,
    val provider: CloudProviderKind,
    val state: String,
    val ready: Boolean,
    val specsSummary: String = "",
    val publicEndpoint: String = "",
    val publicIp: String = "",
    val createdAt: String = "",
)

data class CloudBootstrapResult(
    val sandbox: CloudSandboxSummary,
    val profile: HostProfile,
    val agentLog: String = "",
    val readyForImmediateConnect: Boolean = true,
)

class CloudApiException(
    val statusCode: Int,
    message: String,
) : Exception(message)

fun normalizeHttpsBaseUrl(raw: String): String {
    val trimmed = raw.trim().trimEnd('/')
    require(trimmed.startsWith("https://", ignoreCase = true)) {
        "Provider API base URL must use https://"
    }
    return trimmed
}

fun httpUrlToWebSocketUrl(rawUrl: String): String {
    val trimmed = rawUrl.trim()
    return when {
        trimmed.startsWith("https://", ignoreCase = true) ->
            "wss://" + trimmed.substring("https://".length)
        trimmed.startsWith("http://", ignoreCase = true) ->
            "ws://" + trimmed.substring("http://".length)
        trimmed.startsWith("wss://", ignoreCase = true) ||
            trimmed.startsWith("ws://", ignoreCase = true) -> trimmed
        else -> "wss://$trimmed"
    }
}
