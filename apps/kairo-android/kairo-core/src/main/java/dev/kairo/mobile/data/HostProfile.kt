package dev.kairo.mobile.data

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import uniffi.kairo_client_ffi.FfiTlsTrustMode

@Serializable
data class HostProfile(
    val id: String,
    val name: String,
    val endpoint: String,
    val authToken: String,
    val tlsSha256Hex: String = "",
    val tlsTrustKind: String = HostProfile.TRUST_PINNED_SHA256,
    val customCaPem: String = "",
    val sshHost: String = "",
    val sshPort: Int = 22,
    val sshUsername: String = "",
    val sshFingerprint: String = "",
    val pinnedApps: List<String> = emptyList(),
    val preferH264: Boolean = true,
    val lastConnectedEpochMs: Long = 0L,
    val providerKind: String = "",
    val providerMachineId: String = "",
    val providerBaseUrl: String = "",
) {
    companion object {
        const val TRUST_PINNED_SHA256 = "pinned_sha256"
        const val TRUST_SYSTEM_ROOTS = "system_roots"
        const val TRUST_CUSTOM_CA_PEM = "custom_ca_pem"
        const val TRUST_INSECURE_PLAINTEXT = "insecure_plaintext"

        const val SHA256_HEX_LENGTH = 64
    }
}

@Serializable
data class HostProfileListWrapper(val profiles: List<HostProfile> = emptyList())

val hostProfileJson: Json = Json {
    ignoreUnknownKeys = true
    encodeDefaults = true
}

fun HostProfile.normalizedTlsSha256(): String =
    tlsSha256Hex.filter { it.isHexDigit() }.lowercase()

fun HostProfile.toFfiTrustMode(): FfiTlsTrustMode {
    val fingerprint = normalizedTlsSha256()
    return when {
        tlsTrustKind == HostProfile.TRUST_SYSTEM_ROOTS -> FfiTlsTrustMode.SystemRoots
        tlsTrustKind.contains("insecure") || tlsTrustKind.contains("plaintext") ->
            FfiTlsTrustMode.AllowInsecurePlaintext
        tlsTrustKind == HostProfile.TRUST_CUSTOM_CA_PEM && customCaPem.isNotBlank() ->
            FfiTlsTrustMode.CustomCaPem(customCaPem)
        fingerprint.length == HostProfile.SHA256_HEX_LENGTH ->
            FfiTlsTrustMode.PinnedSha256(fingerprint)
        customCaPem.isNotBlank() -> FfiTlsTrustMode.CustomCaPem(customCaPem)
        else -> FfiTlsTrustMode.SystemRoots
    }
}

private fun Char.isHexDigit(): Boolean =
    this in '0'..'9' || this in 'a'..'f' || this in 'A'..'F'
