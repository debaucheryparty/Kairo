package dev.kairo.mobile.core

import dev.kairo.mobile.data.CloudApiException
import dev.kairo.mobile.data.CloudProviderAccount
import dev.kairo.mobile.data.CloudProviderKind
import dev.kairo.mobile.data.HostProfile
import dev.kairo.mobile.data.httpUrlToWebSocketUrl
import dev.kairo.mobile.data.normalizeHttpsBaseUrl
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

private class FakeCloudTransport(
    private val handler: (RecordedRequest) -> CloudHttpResponse,
) : CloudHttpTransport {
    data class RecordedRequest(
        val method: String,
        val url: String,
        val headers: Map<String, String>,
        val bodyText: String,
        val bodyBytes: ByteArray,
        val contentType: String,
    )

    val recorded = mutableListOf<RecordedRequest>()

    override suspend fun request(
        method: String,
        url: String,
        headers: Map<String, String>,
        bodyBytes: ByteArray?,
        contentType: String,
    ): CloudHttpResponse {
        val raw = bodyBytes ?: ByteArray(0)
        val req = RecordedRequest(
            method = method,
            url = url,
            headers = headers,
            bodyText = raw.decodeToString(),
            bodyBytes = raw,
            contentType = contentType,
        )
        recorded += req
        return handler(req)
    }
}

class CloudServerClientTest {

    @Test
    fun instaboxListCreateBootstrapAndPublishWssPort() = runTest {
        val transport = FakeCloudTransport { req ->
            when {
                req.method == "GET" && req.url == "https://api.instabox.sh/v1/machines" ->
                    CloudHttpResponse(
                        200,
                        """
                        {
                          "machines": [
                            {
                              "id": "m_existing",
                              "name": "box-1",
                              "state": "running",
                              "template": {"id": "universal"},
                              "spec": {"vcpus": 4, "memMiB": 8192},
                              "runtime": {"ready": true},
                              "ports": [{"port": 9600, "url": "https://9600-m_existing.instabox.sh"}]
                            }
                          ]
                        }
                        """.trimIndent().encodeToByteArray(),
                    )
                req.method == "POST" && req.url == "https://api.instabox.sh/v1/machines" -> {
                    assertTrue(req.headers.containsKey("Idempotency-Key"))
                    assertEquals("Bearer ibk_test", req.headers["Authorization"])
                    assertTrue(req.bodyText.contains("agent-browser"))
                    CloudHttpResponse(
                        201,
                        """{"id": "m_new123", "operationId": "op_999", "state": "creating"}"""
                            .encodeToByteArray(),
                    )
                }
                req.method == "GET" && req.url.startsWith("https://api.instabox.sh/v1/operations/op_999") ->
                    CloudHttpResponse(200, """{"id": "op_999", "state": "succeeded"}""".encodeToByteArray())
                req.method == "GET" && req.url == "https://api.instabox.sh/v1/machines/m_new123" ->
                    CloudHttpResponse(
                        200,
                        """
                        {
                          "id": "m_new123",
                          "name": "kairo-dev",
                          "state": "running",
                          "template": {"id": "agent-browser"},
                          "spec": {"vcpus": 4, "memMiB": 8192},
                          "runtime": {"ready": true}
                        }
                        """.trimIndent().encodeToByteArray(),
                    )
                req.method == "POST" && req.url == "https://api.instabox.sh/v1/machines/m_new123/exec" -> {
                    assertTrue(req.bodyText.contains("kairo-agent"))
                    assertTrue(req.bodyText.contains("secret-tok-1"))
                    CloudHttpResponse(
                        200,
                        """{"stdout": "KAIRO_PROXY_AGENT_OK port=9600\n", "stderr": "", "exitCode": 0}"""
                            .encodeToByteArray(),
                    )
                }
                req.method == "POST" && req.url == "https://api.instabox.sh/v1/machines/m_new123/ports" ->
                    CloudHttpResponse(
                        201,
                        """{"id": "port_1", "port": 9600, "url": "https://9600-m_new123.instabox.sh"}"""
                            .encodeToByteArray(),
                    )
                else -> CloudHttpResponse(404, "unexpected ${req.method} ${req.url}".encodeToByteArray())
            }
        }

        val client = CloudServerClient(transport = transport, sleepFn = {})
        val account = CloudProviderAccount("acc-1", CloudProviderKind.INSTABOX, "InstaBox", "ibk_test")

        val listed = client.listSandboxes(account)
        assertEquals(1, listed.size)
        assertEquals("wss://9600-m_existing.instabox.sh", listed[0].publicEndpoint)
        assertEquals("universal · 4vCPU / 8GiB", listed[0].specsSummary)

        val result = client.createAndBootstrap(account, "Kairo Dev!", "agent-browser", "", "secret-tok-1")
        assertTrue(result.readyForImmediateConnect)
        assertEquals("wss://9600-m_new123.instabox.sh", result.profile.endpoint)
        assertEquals(HostProfile.TRUST_SYSTEM_ROOTS, result.profile.tlsTrustKind)
        assertEquals("instabox", result.profile.providerKind)
        assertEquals("m_new123", result.profile.providerMachineId)
    }

    @Test
    fun instaboxExecNonZeroFailureThrowsClearError() = runTest {
        val transport = FakeCloudTransport { req ->
            when {
                req.url.endsWith("/exec") -> CloudHttpResponse(
                    200,
                    """{"stdout": "", "stderr": "kairo-agent tarball 404", "exitCode": 42}""".encodeToByteArray(),
                )
                else -> CloudHttpResponse(200, """{"machines": []}""".encodeToByteArray())
            }
        }
        val client = CloudServerClient(transport = transport, sleepFn = {})
        val account = CloudProviderAccount("acc-1", CloudProviderKind.INSTABOX, "InstaBox", "ibk_test")
        val existing = dev.kairo.mobile.data.CloudSandboxSummary(
            id = "m_1",
            name = "box-1",
            provider = CloudProviderKind.INSTABOX,
            state = "running",
            ready = true,
        )
        try {
            client.bootstrapAndBuildProfile(account, existing, "tok")
            fail("Expected CloudApiException on non-zero exit code")
        } catch (e: CloudApiException) {
            assertTrue(e.message.orEmpty().contains("42"))
        }
    }

    @Test
    fun daytonaCreateToolboxExecAndSignedPreviewUrl() = runTest {
        val transport = FakeCloudTransport { req ->
            when {
                req.method == "POST" && req.url == "https://app.daytona.io/api/sandbox" ->
                    CloudHttpResponse(200, """{"id": "sbx_day_1", "state": "creating"}""".encodeToByteArray())
                req.method == "GET" && req.url == "https://app.daytona.io/api/sandbox/sbx_day_1" ->
                    CloudHttpResponse(200, """{"id": "sbx_day_1", "name": "work", "state": "started"}""".encodeToByteArray())
                req.method == "GET" && req.url == "https://app.daytona.io/api/sandbox/sbx_day_1/toolbox-proxy-url" ->
                    CloudHttpResponse(200, """{"url": "https://proxy.app.daytona.io/toolbox"}""".encodeToByteArray())
                req.method == "POST" && req.url == "https://proxy.app.daytona.io/toolbox/sbx_day_1/process/execute" ->
                    CloudHttpResponse(200, """{"exitCode": 0, "result": "KAIRO_PROXY_AGENT_OK port=9600"}""".encodeToByteArray())
                req.method == "GET" && req.url == "https://app.daytona.io/api/sandbox/sbx_day_1/ports/9600/signed-preview-url" ->
                    CloudHttpResponse(200, """{"url": "https://9600-sbx_day_1.proxy.daytona.io?t=signed"}""".encodeToByteArray())
                else -> CloudHttpResponse(404, "unexpected ${req.url}".encodeToByteArray())
            }
        }
        val client = CloudServerClient(transport = transport, sleepFn = {})
        val account = CloudProviderAccount("acc-d", CloudProviderKind.DAYTONA, "Daytona", "dt_key")
        val out = client.createAndBootstrap(account, "work", "default", "us", "day-tok")
        assertEquals("wss://9600-sbx_day_1.proxy.daytona.io?t=signed", out.profile.endpoint)
        assertEquals(HostProfile.TRUST_SYSTEM_ROOTS, out.profile.tlsTrustKind)
    }

    @Test
    fun e2bCreateUsesXApiKeyAndConnectEnvelope() = runTest {
        val transport = FakeCloudTransport { req ->
            when {
                req.method == "POST" && req.url == "https://api.e2b.app/sandboxes" -> {
                    assertEquals("e2b_key_1", req.headers["X-API-Key"])
                    CloudHttpResponse(
                        201,
                        """{"sandboxID": "sbx_e2b_77", "envdAccessToken": "envd_tok", "domain": "e2b.app"}"""
                            .encodeToByteArray(),
                    )
                }
                req.method == "POST" && req.url == "https://49983-sbx_e2b_77.e2b.app/process.Process/Start" -> {
                    assertEquals("envd_tok", req.headers["X-Access-Token"])
                    assertEquals("1", req.headers["Connect-Protocol-Version"])
                    assertEquals("application/connect+json", req.contentType)
                    assertTrue(req.bodyBytes.size > 5)
                    val replyPayload = """{"result":{"event":{"end":{"exitCode":0}}}}""".encodeToByteArray()
                    CloudHttpResponse(200, CloudServerClient.encodeConnectEnvelope(replyPayload))
                }
                else -> CloudHttpResponse(404, "unexpected ${req.url}".encodeToByteArray())
            }
        }
        val client = CloudServerClient(transport = transport, sleepFn = {})
        val account = CloudProviderAccount("acc-e", CloudProviderKind.E2B, "E2B", "e2b_key_1")
        val out = client.createAndBootstrap(account, "e2b-box", "base", "", "tok-e2b")
        assertEquals("wss://9600-sbx_e2b_77.e2b.app", out.profile.endpoint)
    }

    @Test
    fun hetznerAndDigitalOceanCloudInitAndTlsProbing() = runTest {
        val transport = FakeCloudTransport { req ->
            when {
                req.method == "POST" && req.url == "https://api.hetzner.cloud/v1/servers" -> {
                    assertTrue(req.bodyText.contains("#cloud-config"))
                    CloudHttpResponse(
                        201,
                        """{"server": {"id": 42, "name": "hz-node", "status": "running", "public_net": {"ipv4": {"ip": "203.0.113.10"}}}}"""
                            .encodeToByteArray(),
                    )
                }
                req.method == "POST" && req.url == "https://api.digitalocean.com/v2/droplets" -> {
                    assertTrue(req.bodyText.contains("#cloud-config"))
                    CloudHttpResponse(
                        202,
                        """{"droplet": {"id": 99, "name": "do-node", "status": "active", "networks": {"v4": [{"ip_address": "198.51.100.20", "type": "public"}]}}}"""
                            .encodeToByteArray(),
                    )
                }
                else -> CloudHttpResponse(404, ByteArray(0))
            }
        }

        val fakeSha = "a".repeat(64)
        val readyClient = CloudServerClient(
            transport = transport,
            sleepFn = {},
            tlsProbeFn = { _, _ -> fakeSha },
        )
        val hzRes = readyClient.createAndBootstrap(
            CloudProviderAccount("h", CloudProviderKind.HETZNER, "Hetzner", "hcloud_tok"),
            "hz-node",
            "cx22",
            "fsn1",
            "tok-h",
        )
        assertTrue(hzRes.readyForImmediateConnect)
        assertEquals("wss://203.0.113.10:9600", hzRes.profile.endpoint)
        assertEquals(fakeSha, hzRes.profile.tlsSha256Hex)

        val bootingClient = CloudServerClient(
            transport = transport,
            sleepFn = {},
            tlsProbeFn = { _, _ -> null },
        )
        val doRes = bootingClient.createAndBootstrap(
            CloudProviderAccount("d", CloudProviderKind.DIGITALOCEAN, "DigitalOcean", "do_tok"),
            "do-node",
            "s-1vcpu-1gb",
            "nyc3",
            "tok-d",
        )
        assertFalse(doRes.readyForImmediateConnect)
        assertEquals("wss://198.51.100.20:9600", doRes.profile.endpoint)
    }

    @Test
    fun urlAndConnectFrameHelpersHandleEdgeCases() {
        assertEquals("https://api.instabox.sh", normalizeHttpsBaseUrl(" https://api.instabox.sh/// "))
        try {
            normalizeHttpsBaseUrl("http://api.instabox.sh")
            fail("Non-HTTPS URL must be rejected")
        } catch (_: IllegalArgumentException) {
            // expected
        }
        assertEquals("wss://box.example.com/p?x=1", httpUrlToWebSocketUrl("https://box.example.com/p?x=1"))
        val msg = """{"ok":true}"""
        val framed = CloudServerClient.encodeConnectEnvelope(msg.encodeToByteArray())
        assertTrue(CloudServerClient.decodeConnectTextFrames(framed).contains(msg))
    }
}
