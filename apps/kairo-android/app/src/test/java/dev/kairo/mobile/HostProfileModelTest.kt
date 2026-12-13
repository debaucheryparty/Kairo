package dev.kairo.mobile

import dev.kairo.mobile.data.HostProfile
import dev.kairo.mobile.data.HostProfileListWrapper
import dev.kairo.mobile.data.hostProfileJson
import dev.kairo.mobile.data.toFfiTrustMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.kairo_client_ffi.FfiTlsTrustMode

class HostProfileModelTest {
    private val baseProfile = HostProfile(
        id = "profile-1",
        name = "Lab box",
        endpoint = "wss://kairo.example:8443/ws",
        authToken = "token-1",
    )

    private val fingerprintHex = "0123456789abcdef".repeat(4)

    @Test
    fun pinnedTrustKindMapsToPinnedSha256() {
        val profile = baseProfile.copy(
            tlsTrustKind = HostProfile.TRUST_PINNED_SHA256,
            tlsSha256Hex = fingerprintHex,
        )

        assertEquals(
            FfiTlsTrustMode.PinnedSha256(fingerprintHex),
            profile.toFfiTrustMode(),
        )
    }

    @Test
    fun pinnedFingerprintIsNormalizedBeforeMapping() {
        val colonSeparated = fingerprintHex.uppercase().chunked(2).joinToString(":")
        val profile = baseProfile.copy(
            tlsTrustKind = HostProfile.TRUST_PINNED_SHA256,
            tlsSha256Hex = colonSeparated,
        )

        assertEquals(
            FfiTlsTrustMode.PinnedSha256(fingerprintHex),
            profile.toFfiTrustMode(),
        )
    }

    @Test
    fun systemRootsTrustKindMapsToSystemRoots() {
        val profile = baseProfile.copy(
            tlsTrustKind = HostProfile.TRUST_SYSTEM_ROOTS,
            tlsSha256Hex = fingerprintHex,
        )

        assertEquals(FfiTlsTrustMode.SystemRoots, profile.toFfiTrustMode())
    }

    @Test
    fun customCaTrustKindMapsToCustomCaPem() {
        val pem = "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n"
        val profile = baseProfile.copy(
            tlsTrustKind = HostProfile.TRUST_CUSTOM_CA_PEM,
            tlsSha256Hex = "",
            customCaPem = pem,
        )

        assertEquals(FfiTlsTrustMode.CustomCaPem(pem), profile.toFfiTrustMode())
    }

    @Test
    fun customCaTrustKindWithoutPemFallsBackToSystemRoots() {
        val profile = baseProfile.copy(
            tlsTrustKind = HostProfile.TRUST_CUSTOM_CA_PEM,
            customCaPem = "",
        )

        assertEquals(FfiTlsTrustMode.SystemRoots, profile.toFfiTrustMode())
    }

    @Test
    fun insecurePlaintextTrustKindMapsToAllowInsecurePlaintext() {
        val profile = baseProfile.copy(
            endpoint = "ws://10.0.0.5:8443/ws",
            tlsTrustKind = HostProfile.TRUST_INSECURE_PLAINTEXT,
        )

        assertEquals(FfiTlsTrustMode.AllowInsecurePlaintext, profile.toFfiTrustMode())
    }

    @Test
    fun pinnedTrustKindWithoutFingerprintFallsBackToSystemRoots() {
        val profile = baseProfile.copy(tlsTrustKind = HostProfile.TRUST_PINNED_SHA256, tlsSha256Hex = "")

        assertEquals(FfiTlsTrustMode.SystemRoots, profile.toFfiTrustMode())
    }

    @Test
    fun profileJsonRoundTripPreservesEveryField() {
        val profile = HostProfile(
            id = "profile-2",
            name = "Office workstation",
            endpoint = "wss://office.example:9443/agent",
            authToken = "secret-token",
            tlsSha256Hex = fingerprintHex,
            tlsTrustKind = HostProfile.TRUST_PINNED_SHA256,
            customCaPem = "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n",
            sshHost = "office.example",
            sshPort = 2222,
            sshUsername = "kairo",
            sshFingerprint = "SHA256:abc123",
            pinnedApps = listOf("org.gnome.Terminal", "code"),
            preferH264 = false,
            lastConnectedEpochMs = 1_700_000_000_000L,
        )

        val encoded = hostProfileJson.encodeToString(HostProfile.serializer(), profile)
        val decoded = hostProfileJson.decodeFromString(HostProfile.serializer(), encoded)

        assertEquals(profile, decoded)
        assertTrue(encoded.contains("\"pinnedApps\""))
        assertTrue(encoded.contains("\"sshPort\":2222"))
    }

    @Test
    fun profileListWrapperRoundTripKeepsOrderAndDefaults() {
        val second = HostProfile(
            id = "profile-3",
            name = "Fresh box",
            endpoint = "wss://fresh.example:443/ws",
            authToken = "token-3",
        )
        val wrapper = HostProfileListWrapper(profiles = listOf(baseProfile, second))

        val encoded = hostProfileJson.encodeToString(HostProfileListWrapper.serializer(), wrapper)
        val decoded = hostProfileJson.decodeFromString(HostProfileListWrapper.serializer(), encoded)

        assertEquals(wrapper, decoded)
        assertEquals(listOf("profile-1", "profile-3"), decoded.profiles.map { it.id })
        assertEquals(22, decoded.profiles[1].sshPort)
        assertTrue(decoded.profiles[1].preferH264)
        assertTrue(decoded.profiles[1].pinnedApps.isEmpty())
        assertEquals(0L, decoded.profiles[1].lastConnectedEpochMs)
    }

    @Test
    fun unknownJsonFieldsAreIgnored() {
        val json = """
            {
              "id": "profile-4",
              "name": "Forward compatible",
              "endpoint": "wss://future.example:443/ws",
              "authToken": "token-4",
              "futureField": {"nested": true}
            }
        """.trimIndent()

        val decoded = hostProfileJson.decodeFromString(HostProfile.serializer(), json)

        assertEquals(
            HostProfile(
                id = "profile-4",
                name = "Forward compatible",
                endpoint = "wss://future.example:443/ws",
                authToken = "token-4",
            ),
            decoded,
        )
    }
}
