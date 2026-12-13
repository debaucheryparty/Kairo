package dev.kairo.mobile.core

import dev.kairo.mobile.data.CloudApiException
import dev.kairo.mobile.data.CloudBootstrapResult
import dev.kairo.mobile.data.CloudProviderAccount
import dev.kairo.mobile.data.CloudProviderKind
import dev.kairo.mobile.data.CloudSandboxSummary
import dev.kairo.mobile.data.HostProfile
import dev.kairo.mobile.data.httpUrlToWebSocketUrl
import kotlinx.coroutines.delay
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.intOrNull
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.SecureRandom
import java.util.UUID

/**
 * Multi-provider cloud sandbox & VPS API client supporting InstaBox, Daytona, E2B,
 * Hetzner Cloud, and DigitalOcean over standard REST + Connect-RPC calls.
 */
class CloudServerClient(
    private val transport: CloudHttpTransport = UrlConnectionCloudHttpTransport(),
    private val sleepFn: suspend (Long) -> Unit = { delay(it) },
    private val tlsProbeFn: suspend (String, UShort) -> String? = { host, port ->
        runCatching { probeTls(host, port).sha256Hex }.getOrNull()
    },
) {

    suspend fun listSandboxes(account: CloudProviderAccount): List<CloudSandboxSummary> {
        val key = account.apiKey.trim()
        require(key.isNotEmpty()) { "${account.kind.displayName} API key is required" }
        val base = account.effectiveBaseUrl()

        return when (account.kind) {
            CloudProviderKind.INSTABOX -> listInstaBoxMachines(base, key)
            CloudProviderKind.DAYTONA -> listDaytonaSandboxes(base, key)
            CloudProviderKind.E2B -> listE2bSandboxes(base, key)
            CloudProviderKind.HETZNER -> listHetznerServers(base, key)
            CloudProviderKind.DIGITALOCEAN -> listDigitalOceanDroplets(base, key)
        }
    }

    suspend fun createAndBootstrap(
        account: CloudProviderAccount,
        name: String,
        templateOrPlan: String,
        regionOrLocation: String,
        authToken: String = generateAuthToken(),
    ): CloudBootstrapResult {
        val key = account.apiKey.trim()
        require(key.isNotEmpty()) { "${account.kind.displayName} API key is required" }
        val base = account.effectiveBaseUrl()
        val effectiveName = sanitizeHostName(name, account.kind)
        val effectiveTemplate = templateOrPlan.trim().ifBlank { account.kind.defaultTemplateOrPlan }
        val effectiveRegion = regionOrLocation.trim().ifBlank { account.kind.defaultRegionOrLocation }
        val effectiveToken = authToken.trim().ifBlank { generateAuthToken() }

        return when (account.kind) {
            CloudProviderKind.INSTABOX ->
                createInstaBoxMachine(account, base, key, effectiveName, effectiveTemplate, effectiveToken)
            CloudProviderKind.DAYTONA ->
                createDaytonaSandbox(account, base, key, effectiveName, effectiveTemplate, effectiveRegion, effectiveToken)
            CloudProviderKind.E2B ->
                createE2bSandbox(account, base, key, effectiveName, effectiveTemplate, effectiveToken)
            CloudProviderKind.HETZNER ->
                createHetznerServer(account, base, key, effectiveName, effectiveTemplate, effectiveRegion, effectiveToken)
            CloudProviderKind.DIGITALOCEAN ->
                createDigitalOceanDroplet(account, base, key, effectiveName, effectiveTemplate, effectiveRegion, effectiveToken)
        }
    }

    suspend fun bootstrapAndBuildProfile(
        account: CloudProviderAccount,
        sandbox: CloudSandboxSummary,
        authToken: String = generateAuthToken(),
    ): CloudBootstrapResult {
        val key = account.apiKey.trim()
        require(key.isNotEmpty()) { "${account.kind.displayName} API key is required" }
        val base = account.effectiveBaseUrl()
        val effectiveToken = authToken.trim().ifBlank { generateAuthToken() }

        return when (account.kind) {
            CloudProviderKind.INSTABOX ->
                bootstrapExistingInstaBox(account, base, key, sandbox, effectiveToken)
            CloudProviderKind.DAYTONA ->
                bootstrapExistingDaytona(account, base, key, sandbox, effectiveToken)
            CloudProviderKind.E2B -> throw CloudApiException(
                400,
                "E2B list endpoints do not return envdAccessToken; create a fresh E2B sandbox " +
                    "from Cloud API or reconnect using the saved profile in Saved Hosts.",
            )
            CloudProviderKind.HETZNER, CloudProviderKind.DIGITALOCEAN -> {
                val ip = sandbox.publicIp.ifBlank {
                    throw CloudApiException(400, "Server ${sandbox.name} has no public IPv4 address yet.")
                }
                val sha = tlsProbeFn(ip, DEFAULT_AGENT_PORT.toUShort())
                val profile = buildVpsProfile(account, sandbox.id, sandbox.name, ip, effectiveToken, sha)
                CloudBootstrapResult(
                    sandbox = sandbox.copy(publicEndpoint = profile.endpoint),
                    profile = profile,
                    agentLog = if (sha != null) {
                        "Verified live TLS on $ip:$DEFAULT_AGENT_PORT (SHA-256 ${sha.take(16)}...)."
                    } else {
                        "Port $DEFAULT_AGENT_PORT is not reachable yet or uses a manual token. " +
                            "Use Saved -> Edit or Provision via SSH if the VPS was created without Kairo cloud-init."
                    },
                    readyForImmediateConnect = sha != null,
                )
            }
        }
    }

    suspend fun deleteSandbox(account: CloudProviderAccount, sandboxId: String) {
        val key = account.apiKey.trim()
        require(key.isNotEmpty()) { "${account.kind.displayName} API key is required" }
        val base = account.effectiveBaseUrl()
        val id = sandboxId.trim()
        require(id.isNotEmpty()) { "Sandbox or server id is required" }

        when (account.kind) {
            CloudProviderKind.INSTABOX ->
                transport.request("DELETE", "$base/v1/machines/$id", bearerHeaders(key))
                    .requireSuccess("InstaBox delete machine")
            CloudProviderKind.DAYTONA ->
                transport.request("DELETE", "$base/sandbox/$id", bearerHeaders(key))
                    .requireSuccess("Daytona delete sandbox")
            CloudProviderKind.E2B ->
                transport.request("DELETE", "$base/sandboxes/$id", e2bHeaders(key))
                    .requireSuccess("E2B delete sandbox")
            CloudProviderKind.HETZNER ->
                transport.request("DELETE", "$base/servers/$id", bearerHeaders(key))
                    .requireSuccess("Hetzner delete server")
            CloudProviderKind.DIGITALOCEAN ->
                transport.request("DELETE", "$base/droplets/$id", bearerHeaders(key))
                    .requireSuccess("DigitalOcean delete droplet")
        }
    }

    // -------------------------------------------------------------------------
    // InstaBox (https://api.instabox.sh)
    // -------------------------------------------------------------------------

    private suspend fun listInstaBoxMachines(base: String, key: String): List<CloudSandboxSummary> {
        val resp = transport.request("GET", "$base/v1/machines", bearerHeaders(key))
            .requireSuccess("InstaBox list machines")
        val root = parseJsonObject(resp.bodyText, "InstaBox machines response")
        val machines = root.arrayField("machines") ?: JsonArray(emptyList())
        return machines.mapNotNull { elem ->
            val obj = elem as? JsonObject ?: return@mapNotNull null
            parseInstaBoxMachine(obj)
        }
    }

    private fun parseInstaBoxMachine(obj: JsonObject): CloudSandboxSummary {
        val id = obj.stringField("id").orEmpty()
        val name = obj.stringField("name").orEmpty().ifBlank { id }
        val state = obj.stringField("state").orEmpty().ifBlank { obj.stringField("desiredState").orEmpty() }
        val runtimeObj = obj.objectField("runtime")
        val ready = (runtimeObj?.boolField("ready") ?: false) && state.equals("running", ignoreCase = true)
        val specObj = obj.objectField("spec")
        val templateId = obj.objectField("template")?.stringField("id").orEmpty()
        val vcpus = specObj?.intField("vcpus")
        val memMiB = specObj?.intField("memMiB")
        val specs = buildString {
            if (templateId.isNotBlank()) append(templateId)
            if (vcpus != null && memMiB != null) {
                if (isNotEmpty()) append(" · ")
                append("${vcpus}vCPU / ${memMiB / 1024}GiB")
            }
        }
        val ports = obj.arrayField("ports")
        val agentPortUrl = ports
            ?.mapNotNull { it as? JsonObject }
            ?.firstOrNull { it.intField("port") == DEFAULT_AGENT_PORT }
            ?.stringField("url")
            .orEmpty()
        return CloudSandboxSummary(
            id = id,
            name = name,
            provider = CloudProviderKind.INSTABOX,
            state = state.ifBlank { "unknown" },
            ready = ready,
            specsSummary = specs,
            publicEndpoint = if (agentPortUrl.isNotBlank()) httpUrlToWebSocketUrl(agentPortUrl) else "",
            createdAt = obj.stringField("createdAt").orEmpty(),
        )
    }

    private suspend fun createInstaBoxMachine(
        account: CloudProviderAccount,
        base: String,
        key: String,
        name: String,
        templateId: String,
        authToken: String,
    ): CloudBootstrapResult {
        val payload = JsonObject(
            mapOf(
                "name" to JsonPrimitive(name),
                "templateId" to JsonPrimitive(templateId),
            ),
        ).toString().encodeToByteArray()

        val headers = bearerHeaders(key) + ("Idempotency-Key" to UUID.randomUUID().toString())
        val createResp = transport.request("POST", "$base/v1/machines", headers, payload)
            .requireSuccess("InstaBox create machine")
        val created = parseJsonObject(createResp.bodyText, "InstaBox create response")
        val machineId = created.stringField("id")
            ?: throw CloudApiException(500, "InstaBox response omitted machine id")
        val operationId = created.stringField("operationId")

        if (!operationId.isNullOrBlank()) {
            waitForInstaBoxOperation(base, key, operationId)
        }
        val machine = waitForInstaBoxRunning(base, key, machineId)
        return bootstrapExistingInstaBox(account, base, key, machine, authToken)
    }

    private suspend fun waitForInstaBoxOperation(base: String, key: String, operationId: String) {
        for (attempt in 0 until 6) {
            val resp = transport.request(
                "GET",
                "$base/v1/operations/$operationId?wait=25s",
                bearerHeaders(key),
            )
            if (resp.statusCode !in 200..299) break
            val obj = runCatching { parseJsonObject(resp.bodyText, "operation") }.getOrNull() ?: break
            val state = obj.stringField("state")?.lowercase().orEmpty()
            when (state) {
                "succeeded" -> return
                "failed", "canceled", "cancelled" -> {
                    val err = obj.stringField("error").orEmpty().ifBlank { state }
                    throw CloudApiException(500, "InstaBox provisioning operation failed: $err")
                }
            }
            sleepFn(1_500L)
        }
    }

    private suspend fun waitForInstaBoxRunning(
        base: String,
        key: String,
        machineId: String,
    ): CloudSandboxSummary {
        var latest: CloudSandboxSummary? = null
        for (attempt in 0 until MAX_POLL_ATTEMPTS) {
            val resp = transport.request("GET", "$base/v1/machines/$machineId", bearerHeaders(key))
                .requireSuccess("InstaBox get machine")
            val obj = parseJsonObject(resp.bodyText, "InstaBox machine status")
            val summary = parseInstaBoxMachine(obj)
            latest = summary
            if (summary.ready) return summary
            if (summary.state.equals("failed", ignoreCase = true) ||
                summary.state.equals("deleted", ignoreCase = true)
            ) {
                throw CloudApiException(500, "InstaBox machine entered state '${summary.state}'")
            }
            sleepFn(POLL_INTERVAL_MS)
        }
        return latest ?: throw CloudApiException(504, "Timed out waiting for InstaBox machine $machineId")
    }

    private suspend fun bootstrapExistingInstaBox(
        account: CloudProviderAccount,
        base: String,
        key: String,
        sandbox: CloudSandboxSummary,
        authToken: String,
    ): CloudBootstrapResult {
        val execBody = JsonObject(
            mapOf("cmd" to JsonPrimitive(buildReverseProxiedAgentScript(authToken, DEFAULT_AGENT_PORT))),
        ).toString().encodeToByteArray()
        val execResp = transport.request(
            "POST",
            "$base/v1/machines/${sandbox.id}/exec",
            bearerHeaders(key),
            execBody,
        ).requireSuccess("InstaBox exec kairo-agent")
        val execJson = parseJsonObject(execResp.bodyText, "InstaBox exec response")
        val exitCode = execJson.intField("exitCode") ?: 0
        val stdout = execJson.stringField("stdout").orEmpty()
        val stderr = execJson.stringField("stderr").orEmpty()
        if (exitCode != 0) {
            throw CloudApiException(
                422,
                "InstaBox bootstrap exited with code $exitCode: ${(stderr + "\n" + stdout).trim().take(280)}",
            )
        }

        val portBody = JsonObject(
            mapOf(
                "port" to JsonPrimitive(DEFAULT_AGENT_PORT),
                "name" to JsonPrimitive("kairo-agent"),
            ),
        ).toString().encodeToByteArray()
        val portResp = transport.request(
            "POST",
            "$base/v1/machines/${sandbox.id}/ports",
            bearerHeaders(key),
            portBody,
        ).requireSuccess("InstaBox publish port $DEFAULT_AGENT_PORT")
        val portObj = parseJsonObject(portResp.bodyText, "InstaBox port response")
        val rawUrl = portObj.stringField("url")
            ?: portObj.objectField("port")?.stringField("url")
            ?: sandbox.publicEndpoint.takeIf { it.isNotBlank() }
            ?: throw CloudApiException(500, "InstaBox did not return a public URL for port $DEFAULT_AGENT_PORT")

        val wsUrl = httpUrlToWebSocketUrl(rawUrl)
        val profile = buildProxyTlsProfile(account, sandbox.id, sandbox.name, wsUrl, authToken)
        return CloudBootstrapResult(
            sandbox = sandbox.copy(publicEndpoint = wsUrl, ready = true),
            profile = profile,
            agentLog = stdout.trim(),
            readyForImmediateConnect = true,
        )
    }

    // -------------------------------------------------------------------------
    // Daytona (https://app.daytona.io/api)
    // -------------------------------------------------------------------------

    private suspend fun listDaytonaSandboxes(base: String, key: String): List<CloudSandboxSummary> {
        val resp = transport.request("GET", "$base/sandbox", bearerHeaders(key))
            .requireSuccess("Daytona list sandboxes")
        val root = jsonParser.parseToJsonElement(resp.bodyText)
        val arr = when (root) {
            is JsonArray -> root
            is JsonObject -> root.arrayField("items") ?: root.arrayField("sandboxes") ?: JsonArray(emptyList())
            else -> JsonArray(emptyList())
        }
        return arr.mapNotNull { elem ->
            val obj = elem as? JsonObject ?: return@mapNotNull null
            parseDaytonaSandbox(obj)
        }
    }

    private fun parseDaytonaSandbox(obj: JsonObject): CloudSandboxSummary {
        val id = obj.stringField("id").orEmpty()
        val name = obj.stringField("name").orEmpty().ifBlank { id }
        val state = obj.stringField("state").orEmpty()
        val cpu = obj.intField("cpu")
        val mem = obj.intField("memory")
        val target = obj.stringField("target").orEmpty()
        val specs = buildString {
            if (target.isNotBlank()) append(target)
            if (cpu != null && mem != null) {
                if (isNotEmpty()) append(" · ")
                append("${cpu}vCPU / ${mem}GiB")
            }
        }
        return CloudSandboxSummary(
            id = id,
            name = name,
            provider = CloudProviderKind.DAYTONA,
            state = state.ifBlank { "unknown" },
            ready = state.equals("started", ignoreCase = true) || state.equals("running", ignoreCase = true),
            specsSummary = specs,
            createdAt = obj.stringField("createdAt").orEmpty(),
        )
    }

    private suspend fun createDaytonaSandbox(
        account: CloudProviderAccount,
        base: String,
        key: String,
        name: String,
        snapshotOrPlan: String,
        targetRegion: String,
        authToken: String,
    ): CloudBootstrapResult {
        val map = linkedMapOf<String, JsonElement>("name" to JsonPrimitive(name))
        if (snapshotOrPlan.isNotBlank() && snapshotOrPlan != "default") {
            map["snapshot"] = JsonPrimitive(snapshotOrPlan)
        }
        if (targetRegion.isNotBlank()) {
            map["target"] = JsonPrimitive(targetRegion)
        }
        val createResp = transport.request(
            "POST",
            "$base/sandbox",
            bearerHeaders(key),
            JsonObject(map).toString().encodeToByteArray(),
        ).requireSuccess("Daytona create sandbox")
        val createdObj = parseJsonObject(createResp.bodyText, "Daytona create response")
        val sandboxId = createdObj.stringField("id")
            ?: throw CloudApiException(500, "Daytona response omitted sandbox id")

        val readySandbox = waitForDaytonaRunning(base, key, sandboxId)
        return bootstrapExistingDaytona(account, base, key, readySandbox, authToken)
    }

    private suspend fun waitForDaytonaRunning(
        base: String,
        key: String,
        sandboxId: String,
    ): CloudSandboxSummary {
        var latest: CloudSandboxSummary? = null
        var startedRequested = false
        for (attempt in 0 until MAX_POLL_ATTEMPTS) {
            val resp = transport.request("GET", "$base/sandbox/$sandboxId", bearerHeaders(key))
                .requireSuccess("Daytona get sandbox")
            val summary = parseDaytonaSandbox(parseJsonObject(resp.bodyText, "Daytona sandbox"))
            latest = summary
            if (summary.ready) return summary
            if (summary.state.equals("stopped", ignoreCase = true) && !startedRequested) {
                startedRequested = true
                transport.request("POST", "$base/sandbox/$sandboxId/start", bearerHeaders(key), ByteArray(0))
            }
            if (summary.state.equals("error", ignoreCase = true) || summary.state.equals("destroyed", ignoreCase = true)) {
                throw CloudApiException(500, "Daytona sandbox entered state '${summary.state}'")
            }
            sleepFn(POLL_INTERVAL_MS)
        }
        return latest ?: throw CloudApiException(504, "Timed out waiting for Daytona sandbox $sandboxId")
    }

    private suspend fun bootstrapExistingDaytona(
        account: CloudProviderAccount,
        base: String,
        key: String,
        sandbox: CloudSandboxSummary,
        authToken: String,
    ): CloudBootstrapResult {
        val toolboxResp = transport.request(
            "GET",
            "$base/sandbox/${sandbox.id}/toolbox-proxy-url",
            bearerHeaders(key),
        ).requireSuccess("Daytona toolbox proxy lookup")
        val toolboxObj = parseJsonObject(toolboxResp.bodyText, "Daytona toolbox proxy URL")
        val toolboxBase = toolboxObj.stringField("url")?.trimEnd('/')
            ?: throw CloudApiException(500, "Daytona omitted toolbox proxy url")

        val execBody = JsonObject(
            mapOf("command" to JsonPrimitive(buildReverseProxiedAgentScript(authToken, DEFAULT_AGENT_PORT))),
        ).toString().encodeToByteArray()
        val execUrl = if (toolboxBase.endsWith("/${sandbox.id}")) {
            "$toolboxBase/process/execute"
        } else {
            "$toolboxBase/${sandbox.id}/process/execute"
        }
        val execResp = transport.request("POST", execUrl, bearerHeaders(key), execBody)
            .requireSuccess("Daytona toolbox process execute")
        val execObj = parseJsonObject(execResp.bodyText, "Daytona execute response")
        val exitCode = execObj.intField("exitCode") ?: 0
        val resultText = execObj.stringField("result").orEmpty()
        if (exitCode != 0) {
            throw CloudApiException(422, "Daytona bootstrap exited with $exitCode: ${resultText.take(280)}")
        }

        val signedResp = transport.request(
            "GET",
            "$base/sandbox/${sandbox.id}/ports/$DEFAULT_AGENT_PORT/signed-preview-url",
            bearerHeaders(key),
        )
        val previewResp = if (signedResp.statusCode in 200..299) {
            signedResp
        } else {
            transport.request(
                "GET",
                "$base/sandbox/${sandbox.id}/ports/$DEFAULT_AGENT_PORT/preview-url",
                bearerHeaders(key),
            ).requireSuccess("Daytona port preview URL")
        }
        val previewObj = parseJsonObject(previewResp.bodyText, "Daytona preview URL")
        val rawUrl = previewObj.stringField("url")
            ?: throw CloudApiException(500, "Daytona did not return a preview URL for port $DEFAULT_AGENT_PORT")

        val wsUrl = httpUrlToWebSocketUrl(rawUrl)
        val profile = buildProxyTlsProfile(account, sandbox.id, sandbox.name, wsUrl, authToken)
        return CloudBootstrapResult(
            sandbox = sandbox.copy(publicEndpoint = wsUrl, ready = true),
            profile = profile,
            agentLog = resultText.trim(),
            readyForImmediateConnect = true,
        )
    }

    // -------------------------------------------------------------------------
    // E2B Sandboxes (https://api.e2b.app)
    // -------------------------------------------------------------------------

    private suspend fun listE2bSandboxes(base: String, key: String): List<CloudSandboxSummary> {
        val resp = transport.request("GET", "$base/sandboxes", e2bHeaders(key))
            .requireSuccess("E2B list sandboxes")
        val arr = jsonParser.parseToJsonElement(resp.bodyText) as? JsonArray ?: JsonArray(emptyList())
        return arr.mapNotNull { elem ->
            val obj = elem as? JsonObject ?: return@mapNotNull null
            val id = obj.stringField("sandboxID").orEmpty()
            val templateId = obj.stringField("templateID").orEmpty()
            val state = obj.stringField("state").orEmpty().ifBlank { "running" }
            val cpus = obj.intField("cpuCount")
            val memMb = obj.intField("memoryMB")
            val domain = obj.stringField("domain").orEmpty().ifBlank { DEFAULT_E2B_DOMAIN }
            val specs = buildString {
                if (templateId.isNotBlank()) append(templateId)
                if (cpus != null && memMb != null) {
                    if (isNotEmpty()) append(" · ")
                    append("${cpus}vCPU / ${memMb}MiB")
                }
            }
            CloudSandboxSummary(
                id = id,
                name = id,
                provider = CloudProviderKind.E2B,
                state = state,
                ready = state.equals("running", ignoreCase = true),
                specsSummary = specs,
                publicEndpoint = "wss://$DEFAULT_AGENT_PORT-$id.$domain",
                createdAt = obj.stringField("startedAt").orEmpty(),
            )
        }
    }

    private suspend fun createE2bSandbox(
        account: CloudProviderAccount,
        base: String,
        key: String,
        name: String,
        templateId: String,
        authToken: String,
    ): CloudBootstrapResult {
        val reqBody = JsonObject(
            mapOf(
                "templateID" to JsonPrimitive(templateId),
                "timeout" to JsonPrimitive(3600),
                "metadata" to JsonObject(mapOf("kairoName" to JsonPrimitive(name))),
            ),
        ).toString().encodeToByteArray()

        val createResp = transport.request("POST", "$base/sandboxes", e2bHeaders(key), reqBody)
            .requireSuccess("E2B create sandbox")
        val created = parseJsonObject(createResp.bodyText, "E2B create response")
        val sandboxId = created.stringField("sandboxID")
            ?: throw CloudApiException(500, "E2B response omitted sandboxID")
        val envdToken = created.stringField("envdAccessToken").orEmpty()
        val domain = created.stringField("domain").orEmpty().ifBlank { DEFAULT_E2B_DOMAIN }

        val execPayloadJson = JsonObject(
            mapOf(
                "process" to JsonObject(
                    mapOf(
                        "cmd" to JsonPrimitive("/bin/sh"),
                        "args" to JsonArray(
                            listOf(
                                JsonPrimitive("-lc"),
                                JsonPrimitive(buildReverseProxiedAgentScript(authToken, DEFAULT_AGENT_PORT)),
                            ),
                        ),
                    ),
                ),
                "stdin" to JsonPrimitive(false),
            ),
        ).toString().encodeToByteArray()

        val connectFramedBody = encodeConnectEnvelope(execPayloadJson)
        val envdHeaders = buildMap {
            put("Connect-Protocol-Version", "1")
            put("Connect-Timeout-Ms", "60000")
            put("E2b-Sandbox-Id", sandboxId)
            put("E2b-Sandbox-Port", "49983")
            if (envdToken.isNotBlank()) {
                put("X-Access-Token", envdToken)
            }
        }
        val execUrl = "https://49983-$sandboxId.$domain/process.Process/Start"
        val execResp = transport.request(
            method = "POST",
            url = execUrl,
            headers = envdHeaders,
            bodyBytes = connectFramedBody,
            contentType = "application/connect+json",
        ).requireSuccess("E2B envd process start")

        val decodedText = decodeConnectTextFrames(execResp.bodyBytes)
        if (decodedText.contains("\"exitCode\":") && !decodedText.contains("\"exitCode\":0")) {
            throw CloudApiException(422, "E2B bootstrap failed: ${decodedText.take(280)}")
        }

        val wsUrl = "wss://$DEFAULT_AGENT_PORT-$sandboxId.$domain"
        val profile = buildProxyTlsProfile(account, sandboxId, name.ifBlank { sandboxId }, wsUrl, authToken)
        return CloudBootstrapResult(
            sandbox = CloudSandboxSummary(
                id = sandboxId,
                name = name,
                provider = CloudProviderKind.E2B,
                state = "running",
                ready = true,
                specsSummary = templateId,
                publicEndpoint = wsUrl,
            ),
            profile = profile,
            agentLog = decodedText.take(400),
            readyForImmediateConnect = true,
        )
    }

    // -------------------------------------------------------------------------
    // Hetzner Cloud (https://api.hetzner.cloud/v1)
    // -------------------------------------------------------------------------

    private suspend fun listHetznerServers(base: String, key: String): List<CloudSandboxSummary> {
        val resp = transport.request("GET", "$base/servers", bearerHeaders(key))
            .requireSuccess("Hetzner list servers")
        val root = parseJsonObject(resp.bodyText, "Hetzner servers response")
        val servers = root.arrayField("servers") ?: JsonArray(emptyList())
        return servers.mapNotNull { elem ->
            val obj = elem as? JsonObject ?: return@mapNotNull null
            val id = obj.intField("id")?.toString() ?: obj.stringField("id").orEmpty()
            val name = obj.stringField("name").orEmpty().ifBlank { id }
            val status = obj.stringField("status").orEmpty()
            val ip = obj.objectField("public_net")?.objectField("ipv4")?.stringField("ip").orEmpty()
            val typeName = obj.objectField("server_type")?.stringField("name").orEmpty()
            val dc = obj.objectField("datacenter")?.stringField("name").orEmpty()
            CloudSandboxSummary(
                id = id,
                name = name,
                provider = CloudProviderKind.HETZNER,
                state = status.ifBlank { "unknown" },
                ready = status.equals("running", ignoreCase = true) && ip.isNotBlank(),
                specsSummary = listOf(typeName, dc).filter { it.isNotBlank() }.joinToString(" · "),
                publicEndpoint = if (ip.isNotBlank()) "wss://$ip:$DEFAULT_AGENT_PORT" else "",
                publicIp = ip,
                createdAt = obj.stringField("created").orEmpty(),
            )
        }
    }

    private suspend fun createHetznerServer(
        account: CloudProviderAccount,
        base: String,
        key: String,
        name: String,
        serverType: String,
        location: String,
        authToken: String,
    ): CloudBootstrapResult {
        val reqBody = JsonObject(
            mapOf(
                "name" to JsonPrimitive(name),
                "server_type" to JsonPrimitive(serverType),
                "image" to JsonPrimitive("ubuntu-24.04"),
                "location" to JsonPrimitive(location),
                "start_after_create" to JsonPrimitive(true),
                "user_data" to JsonPrimitive(buildCloudInitScript(authToken, DEFAULT_AGENT_PORT)),
                "public_net" to JsonObject(
                    mapOf(
                        "enable_ipv4" to JsonPrimitive(true),
                        "enable_ipv6" to JsonPrimitive(false),
                    ),
                ),
            ),
        ).toString().encodeToByteArray()

        val resp = transport.request("POST", "$base/servers", bearerHeaders(key), reqBody)
            .requireSuccess("Hetzner create server")
        val root = parseJsonObject(resp.bodyText, "Hetzner create response")
        val server = root.objectField("server")
            ?: throw CloudApiException(500, "Hetzner response omitted server object")
        val serverId = server.intField("id")?.toString() ?: server.stringField("id")
            ?: throw CloudApiException(500, "Hetzner server omitted id")

        var ip = server.objectField("public_net")?.objectField("ipv4")?.stringField("ip").orEmpty()
        var status = server.stringField("status").orEmpty()
        if (ip.isBlank()) {
            for (attempt in 0 until 15) {
                sleepFn(POLL_INTERVAL_MS)
                val poll = transport.request("GET", "$base/servers/$serverId", bearerHeaders(key))
                    .requireSuccess("Hetzner get server")
                val polled = parseJsonObject(poll.bodyText, "Hetzner server").objectField("server")
                ip = polled?.objectField("public_net")?.objectField("ipv4")?.stringField("ip").orEmpty()
                status = polled?.stringField("status").orEmpty()
                if (ip.isNotBlank() && status.equals("running", ignoreCase = true)) break
            }
        }
        if (ip.isBlank()) {
            throw CloudApiException(504, "Hetzner server $serverId did not report an IPv4 address yet")
        }
        val sha = tlsProbeFn(ip, DEFAULT_AGENT_PORT.toUShort())
        val profile = buildVpsProfile(account, serverId, name, ip, authToken, sha)
        return CloudBootstrapResult(
            sandbox = CloudSandboxSummary(
                id = serverId,
                name = name,
                provider = CloudProviderKind.HETZNER,
                state = status.ifBlank { "initializing" },
                ready = sha != null,
                specsSummary = "$serverType · $location",
                publicEndpoint = profile.endpoint,
                publicIp = ip,
            ),
            profile = profile,
            agentLog = if (sha != null) {
                "Cloud-init ready on wss://$ip:$DEFAULT_AGENT_PORT (SHA-256 ${sha.take(16)}...)."
            } else {
                "Server created at $ip; saved to Saved Hosts. Cloud-init takes ~45-90s to install Kairo Agent, " +
                    "then tap Connect (or Edit -> Probe TLS to pin the fresh self-signed certificate)."
            },
            readyForImmediateConnect = sha != null,
        )
    }

    // -------------------------------------------------------------------------
    // DigitalOcean (https://api.digitalocean.com/v2)
    // -------------------------------------------------------------------------

    private suspend fun listDigitalOceanDroplets(base: String, key: String): List<CloudSandboxSummary> {
        val resp = transport.request("GET", "$base/droplets", bearerHeaders(key))
            .requireSuccess("DigitalOcean list droplets")
        val root = parseJsonObject(resp.bodyText, "DigitalOcean droplets response")
        val droplets = root.arrayField("droplets") ?: JsonArray(emptyList())
        return droplets.mapNotNull { elem ->
            val obj = elem as? JsonObject ?: return@mapNotNull null
            val id = obj.intField("id")?.toString() ?: obj.stringField("id").orEmpty()
            val name = obj.stringField("name").orEmpty().ifBlank { id }
            val status = obj.stringField("status").orEmpty()
            val ip = extractDigitalOceanPublicIpv4(obj)
            val sizeSlug = obj.stringField("size_slug").orEmpty()
            val region = obj.objectField("region")?.stringField("slug").orEmpty()
            CloudSandboxSummary(
                id = id,
                name = name,
                provider = CloudProviderKind.DIGITALOCEAN,
                state = status.ifBlank { "unknown" },
                ready = status.equals("active", ignoreCase = true) && ip.isNotBlank(),
                specsSummary = listOf(sizeSlug, region).filter { it.isNotBlank() }.joinToString(" · "),
                publicEndpoint = if (ip.isNotBlank()) "wss://$ip:$DEFAULT_AGENT_PORT" else "",
                publicIp = ip,
                createdAt = obj.stringField("created_at").orEmpty(),
            )
        }
    }

    private suspend fun createDigitalOceanDroplet(
        account: CloudProviderAccount,
        base: String,
        key: String,
        name: String,
        sizeSlug: String,
        region: String,
        authToken: String,
    ): CloudBootstrapResult {
        val reqBody = JsonObject(
            mapOf(
                "name" to JsonPrimitive(name),
                "region" to JsonPrimitive(region),
                "size" to JsonPrimitive(sizeSlug),
                "image" to JsonPrimitive("ubuntu-24-04-x64"),
                "user_data" to JsonPrimitive(buildCloudInitScript(authToken, DEFAULT_AGENT_PORT)),
            ),
        ).toString().encodeToByteArray()

        val resp = transport.request("POST", "$base/droplets", bearerHeaders(key), reqBody)
            .requireSuccess("DigitalOcean create droplet")
        val root = parseJsonObject(resp.bodyText, "DigitalOcean create response")
        val droplet = root.objectField("droplet")
            ?: throw CloudApiException(500, "DigitalOcean response omitted droplet")
        val dropletId = droplet.intField("id")?.toString() ?: droplet.stringField("id")
            ?: throw CloudApiException(500, "DigitalOcean droplet omitted id")

        var ip = extractDigitalOceanPublicIpv4(droplet)
        var status = droplet.stringField("status").orEmpty()
        if (ip.isBlank()) {
            for (attempt in 0 until 20) {
                sleepFn(POLL_INTERVAL_MS)
                val poll = transport.request("GET", "$base/droplets/$dropletId", bearerHeaders(key))
                    .requireSuccess("DigitalOcean get droplet")
                val polled = parseJsonObject(poll.bodyText, "DigitalOcean droplet").objectField("droplet")
                if (polled != null) {
                    ip = extractDigitalOceanPublicIpv4(polled)
                    status = polled.stringField("status").orEmpty()
                    if (ip.isNotBlank() && status.equals("active", ignoreCase = true)) break
                }
            }
        }
        if (ip.isBlank()) {
            throw CloudApiException(504, "DigitalOcean droplet $dropletId has not received a public IPv4 yet")
        }
        val sha = tlsProbeFn(ip, DEFAULT_AGENT_PORT.toUShort())
        val profile = buildVpsProfile(account, dropletId, name, ip, authToken, sha)
        return CloudBootstrapResult(
            sandbox = CloudSandboxSummary(
                id = dropletId,
                name = name,
                provider = CloudProviderKind.DIGITALOCEAN,
                state = status.ifBlank { "new" },
                ready = sha != null,
                specsSummary = "$sizeSlug · $region",
                publicEndpoint = profile.endpoint,
                publicIp = ip,
            ),
            profile = profile,
            agentLog = if (sha != null) {
                "Cloud-init ready on wss://$ip:$DEFAULT_AGENT_PORT (SHA-256 ${sha.take(16)}...)."
            } else {
                "Droplet created at $ip; saved to Saved Hosts. Cloud-init takes ~45-90s to start Kairo Agent, " +
                    "then tap Connect (or Edit -> Probe TLS to pin the self-signed certificate)."
            },
            readyForImmediateConnect = sha != null,
        )
    }

    private fun extractDigitalOceanPublicIpv4(droplet: JsonObject): String {
        val v4List = droplet.objectField("networks")?.arrayField("v4") ?: return ""
        return v4List
            .mapNotNull { it as? JsonObject }
            .firstOrNull { it.stringField("type") == "public" }
            ?.stringField("ip_address")
            ?: v4List.mapNotNull { it as? JsonObject }.firstOrNull()?.stringField("ip_address")
            ?: ""
    }

    // -------------------------------------------------------------------------
    // Helpers & Bootstrap scripts
    // -------------------------------------------------------------------------

    private fun buildProxyTlsProfile(
        account: CloudProviderAccount,
        machineId: String,
        machineName: String,
        wsEndpoint: String,
        authToken: String,
    ): HostProfile = HostProfile(
        id = UUID.randomUUID().toString(),
        name = "${account.kind.displayName}: ${machineName.ifBlank { machineId }}",
        endpoint = wsEndpoint,
        authToken = authToken,
        tlsTrustKind = HostProfile.TRUST_SYSTEM_ROOTS,
        providerKind = account.kind.id,
        providerMachineId = machineId,
        providerBaseUrl = account.effectiveBaseUrl(),
    )

    private fun buildVpsProfile(
        account: CloudProviderAccount,
        machineId: String,
        machineName: String,
        ip: String,
        authToken: String,
        sha256: String?,
    ): HostProfile = HostProfile(
        id = UUID.randomUUID().toString(),
        name = "${account.kind.displayName}: ${machineName.ifBlank { machineId }}",
        endpoint = "wss://$ip:$DEFAULT_AGENT_PORT",
        authToken = authToken,
        tlsSha256Hex = sha256.orEmpty(),
        tlsTrustKind = HostProfile.TRUST_PINNED_SHA256,
        providerKind = account.kind.id,
        providerMachineId = machineId,
        providerBaseUrl = account.effectiveBaseUrl(),
    )

    private fun bearerHeaders(token: String): Map<String, String> = mapOf(
        "Authorization" to "Bearer $token",
        "Accept" to "application/json",
    )

    private fun e2bHeaders(apiKey: String): Map<String, String> = mapOf(
        "X-API-Key" to apiKey,
        "Accept" to "application/json",
    )

    private fun parseJsonObject(raw: String, label: String): JsonObject {
        val element = runCatching { jsonParser.parseToJsonElement(raw) }.getOrNull()
        return element as? JsonObject
            ?: throw CloudApiException(502, "Unexpected $label JSON payload")
    }

    internal companion object {
        const val DEFAULT_AGENT_PORT = 9600
        const val DEFAULT_E2B_DOMAIN = "e2b.app"
        private const val POLL_INTERVAL_MS = 2_000L
        private const val MAX_POLL_ATTEMPTS = 45
        private const val RELEASE_BASE = "https://github.com/debaucheryparty/Kairo/releases/latest/download"
        private val jsonParser = Json { ignoreUnknownKeys = true }
        private val random = SecureRandom()

        fun generateAuthToken(): String {
            val bytes = ByteArray(24)
            random.nextBytes(bytes)
            return bytes.joinToString("") { "%02x".format(it) }
        }

        fun sanitizeHostName(raw: String, kind: CloudProviderKind): String {
            val cleaned = raw.trim().lowercase()
                .replace(Regex("[^a-z0-9-]"), "-")
                .trim('-')
            return if (cleaned.isNotEmpty()) cleaned.take(40) else "kairo-${kind.id}-${UUID.randomUUID().toString().take(6)}"
        }

        fun shSingleQuote(value: String): String =
            "'" + value.replace("'", "'\"'\"'") + "'"

        /**
         * POSIX shell script executed inside TLS-proxied cloud sandboxes (InstaBox, Daytona, E2B).
         * Binds to 0.0.0.0:9600 with `--allow-insecure-ws` because the cloud provider edge proxy
         * terminates HTTPS/WSS TLS before forwarding traffic into the microVM.
         */
        fun buildReverseProxiedAgentScript(authToken: String, port: Int): String {
            val tokenQuoted = shSingleQuote(authToken)
            return """
set -e
export PATH="${'$'}HOME/.local/bin:/usr/local/bin:${'$'}HOME/.cargo/bin:${'$'}PATH"
KAIRO_BIN="${'$'}(command -v kairo-agent || true)"
if [ -z "${'$'}KAIRO_BIN" ]; then
  ARCH="${'$'}(uname -m)"
  case "${'$'}ARCH" in
    x86_64|amd64) TARGET="x86_64-unknown-linux-gnu" ;;
    aarch64|arm64) TARGET="aarch64-unknown-linux-gnu" ;;
    *) echo "Unsupported arch: ${'$'}ARCH" >&2; exit 1 ;;
  esac
  URL="$RELEASE_BASE/kairo-agent-${'$'}TARGET.tar.gz"
  mkdir -p "${'$'}HOME/.local/bin"
  TMP_DIR="${'$'}(mktemp -d)"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "${'$'}URL" -o "${'$'}TMP_DIR/kairo-agent.tar.gz" || true
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "${'$'}TMP_DIR/kairo-agent.tar.gz" "${'$'}URL" || true
  fi
  if [ -s "${'$'}TMP_DIR/kairo-agent.tar.gz" ]; then
    tar -xzf "${'$'}TMP_DIR/kairo-agent.tar.gz" -C "${'$'}TMP_DIR"
    install -m 755 "${'$'}TMP_DIR/kairo-agent" "${'$'}HOME/.local/bin/kairo-agent"
    KAIRO_BIN="${'$'}HOME/.local/bin/kairo-agent"
  elif command -v cargo >/dev/null 2>&1; then
    cargo install --git https://github.com/debaucheryparty/Kairo.git --bin kairo-agent --locked --root "${'$'}HOME/.local"
    KAIRO_BIN="${'$'}HOME/.local/bin/kairo-agent"
  fi
  rm -rf "${'$'}TMP_DIR"
fi
[ -x "${'$'}KAIRO_BIN" ] || { echo "kairo-agent binary not installed and release tarball unavailable" >&2; exit 42; }
DATA_DIR="${'$'}HOME/.local/share/kairo"
mkdir -p "${'$'}DATA_DIR"
pkill -x kairo-agent >/dev/null 2>&1 || true
nohup "${'$'}KAIRO_BIN" --bind "0.0.0.0:$port" --allow-insecure-ws --auth-token $tokenQuoted --data-dir "${'$'}DATA_DIR" >"${'$'}DATA_DIR/agent.log" 2>&1 </dev/null &
sleep 1
echo "KAIRO_PROXY_AGENT_OK port=$port"
            """.trimIndent()
        }

        /**
         * Cloud-init `#cloud-config` script for public VPS servers (Hetzner, DigitalOcean).
         * Generates a self-signed TLS cert with SAN matching the public IP and runs kairo-agent over WSS.
         */
        fun buildCloudInitScript(authToken: String, port: Int): String = """
#cloud-config
package_update: true
packages:
  - curl
  - openssl
  - ca-certificates
runcmd:
  - |
    set -e
    ARCH="$(uname -m)"
    case "${'$'}ARCH" in
      x86_64|amd64) TARGET="x86_64-unknown-linux-gnu" ;;
      aarch64|arm64) TARGET="aarch64-unknown-linux-gnu" ;;
      *) exit 1 ;;
    esac
    TMP_DIR="$(mktemp -d)"
    curl -fsSL "$RELEASE_BASE/kairo-agent-${'$'}TARGET.tar.gz" -o "${'$'}TMP_DIR/kairo-agent.tar.gz"
    tar -xzf "${'$'}TMP_DIR/kairo-agent.tar.gz" -C "${'$'}TMP_DIR"
    install -m 755 "${'$'}TMP_DIR/kairo-agent" /usr/local/bin/kairo-agent
    rm -rf "${'$'}TMP_DIR"
    mkdir -p /etc/kairo /var/lib/kairo
    PUB_IP="$(curl -fsSL https://ifconfig.me || hostname -I | awk '{print $1}')"
    openssl req -x509 -newkey rsa:2048 -nodes -days 3650 \
      -keyout /etc/kairo/agent-key.pem -out /etc/kairo/agent-cert.pem \
      -subj "/CN=${'$'}PUB_IP" -addext "subjectAltName=IP:${'$'}PUB_IP,DNS:localhost,IP:127.0.0.1" \
      -addext "basicConstraints=CA:FALSE" -addext "extendedKeyUsage=serverAuth"
    chmod 600 /etc/kairo/agent-key.pem
    cat > /etc/systemd/system/kairo-agent.service <<'UNIT'
    [Unit]
    Description=Kairo Agent Service
    After=network-online.target
    Wants=network-online.target
    [Service]
    Type=simple
    ExecStart=/usr/local/bin/kairo-agent --bind 0.0.0.0:$port --data-dir /var/lib/kairo --auth-token ${shSingleQuote(authToken)} --tls-cert /etc/kairo/agent-cert.pem --tls-key /etc/kairo/agent-key.pem
    Restart=always
    RestartSec=5
    [Install]
    WantedBy=multi-user.target
    UNIT
    systemctl daemon-reload
    systemctl enable --now kairo-agent
        """.trimIndent()

        fun encodeConnectEnvelope(payload: ByteArray): ByteArray {
            val buffer = ByteBuffer.allocate(5 + payload.size).order(ByteOrder.BIG_ENDIAN)
            buffer.put(0.toByte())
            buffer.putInt(payload.size)
            buffer.put(payload)
            return buffer.array()
        }

        fun decodeConnectTextFrames(bytes: ByteArray): String {
            val out = StringBuilder()
            var offset = 0
            while (offset + 5 <= bytes.size) {
                val len = ByteBuffer.wrap(bytes, offset + 1, 4).order(ByteOrder.BIG_ENDIAN).int
                offset += 5
                if (len < 0 || offset + len > bytes.size) break
                out.append(String(bytes, offset, len, Charsets.UTF_8)).append('\n')
                offset += len
            }
            return if (out.isNotEmpty()) out.toString() else bytes.decodeToString()
        }
    }
}

private fun JsonObject.stringField(key: String): String? {
    val prim = this[key] as? JsonPrimitive ?: return null
    if (prim is JsonNull || !prim.isString && prim.content == "null") return null
    return prim.content
}

private fun JsonObject.intField(key: String): Int? =
    (this[key] as? JsonPrimitive)?.intOrNull

private fun JsonObject.boolField(key: String): Boolean? =
    (this[key] as? JsonPrimitive)?.booleanOrNull

private fun JsonObject.objectField(key: String): JsonObject? =
    this[key] as? JsonObject

private fun JsonObject.arrayField(key: String): JsonArray? =
    this[key] as? JsonArray
