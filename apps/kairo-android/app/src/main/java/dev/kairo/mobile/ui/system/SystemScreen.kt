package dev.kairo.mobile.ui.system

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.ui.theme.InsetGroup
import dev.kairo.mobile.ui.theme.ShellTopBar
import dev.kairo.mobile.ui.theme.hostPlatform
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import uniffi.kairo_client_ffi.FfiActionResult
import uniffi.kairo_client_ffi.FfiCoreStatus
import uniffi.kairo_client_ffi.FfiIssuedToken
import uniffi.kairo_client_ffi.FfiPackageInfo
import uniffi.kairo_client_ffi.FfiProcessInfo
import uniffi.kairo_client_ffi.FfiServiceAction
import uniffi.kairo_client_ffi.FfiServiceInfo
import uniffi.kairo_client_ffi.FfiServiceListResult
import uniffi.kairo_client_ffi.FfiSystemMetrics
import uniffi.kairo_client_ffi.FfiSystemProfile

private const val TAB_OVERVIEW = 0
private const val TAB_SERVICES = 1
private const val TAB_PACKAGES = 2

/**
 * System console: core status, declarative config, audit trail, service
 * control, packages and processes exposed by the remote agent.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SystemScreen(repo: KairoRepository, onBack: () -> Unit) {
    var selectedTab by rememberSaveable { mutableStateOf(TAB_OVERVIEW) }

    Scaffold(
        containerColor = Color.Transparent,
        topBar = {
            ShellTopBar("Host Settings", onBack)
        },
    ) { padding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding),
        ) {
            val tabs = listOf("Overview", "Services", "Packages")
            SingleChoiceSegmentedButtonRow(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp),
            ) {
                tabs.forEachIndexed { index, label ->
                    SegmentedButton(
                        selected = selectedTab == index,
                        onClick = { selectedTab = index },
                        shape = SegmentedButtonDefaults.itemShape(index, tabs.size),
                    ) {
                        Text(label)
                    }
                }
            }

            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f),
            ) {
                when (selectedTab) {
                    TAB_OVERVIEW -> OverviewTab(repo)
                    TAB_SERVICES -> ServicesTab(repo)
                    TAB_PACKAGES -> PackagesProcessesTab(repo)
                }
            }
        }
    }
}

// -----------------------------------------------------------------------------
// Overview & core
// -----------------------------------------------------------------------------

@Composable
private fun OverviewTab(repo: KairoRepository) {
    val coroutineScope = rememberCoroutineScope()
    val handshake by repo.handshakeInfo.collectAsStateWithLifecycle()
    val metrics by repo.metrics.collectAsStateWithLifecycle()
    val systemProfile = handshake?.systemProfile

    var coreStatus by remember { mutableStateOf<FfiCoreStatus?>(null) }
    var overviewError by remember { mutableStateOf<String?>(null) }
    var overviewLoading by remember { mutableStateOf(false) }

    var configDocument by remember {
        mutableStateOf(
            """
            {
              "version": "1",
              "packages": [],
              "services": []
            }
            """.trimIndent(),
        )
    }
    var configResult by remember { mutableStateOf<FfiActionResult?>(null) }
    var configError by remember { mutableStateOf<String?>(null) }
    var configBusy by remember { mutableStateOf(false) }
    var showApplyDialog by remember { mutableStateOf(false) }

    var auditRaw by remember { mutableStateOf<String?>(null) }
    var auditError by remember { mutableStateOf<String?>(null) }
    var auditBusy by remember { mutableStateOf(false) }

    var tokenLabel by remember { mutableStateOf("android-session") }
    var tokenTtl by remember { mutableStateOf("3600") }
    var issuedToken by remember { mutableStateOf<FfiIssuedToken?>(null) }
    var revokeTokenId by remember { mutableStateOf("") }
    var tokenError by remember { mutableStateOf<String?>(null) }
    var tokenBusy by remember { mutableStateOf(false) }

    fun loadOverview() {
        coroutineScope.launch {
            overviewLoading = true
            overviewError = null
            runCatching {
                repo.coreStatus()
            }.onSuccess {
                coreStatus = it
            }.onFailure {
                overviewError = it.shortMessage()
            }
            runCatching { repo.refreshHomeData() }
            overviewLoading = false
        }
    }

    fun loadAudit() {
        coroutineScope.launch {
            auditBusy = true
            auditError = null
            runCatching { repo.coreAuditList(50u) }
                .onSuccess { auditRaw = prettyJson(it) }
                .onFailure { auditError = it.shortMessage() }
            auditBusy = false
        }
    }

    LaunchedEffect(Unit) {
        loadOverview()
        loadAudit()
    }

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(vertical = 10.dp),
    ) {
        item {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "Overview & core",
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.weight(1f),
                )
                if (overviewLoading) {
                    CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                }
                IconButton(onClick = { loadOverview() }) {
                    Icon(Icons.Rounded.Refresh, contentDescription = "Refresh system status")
                }
            }
        }

        overviewError?.let { message ->
            item { ErrorText(message) }
        }

        item {
            SectionCard(title = "Platform") {
                val profile = systemProfile
                if (profile == null) {
                    MutedText("System profile not reported by the host yet.")
                } else {
                    ProfileContent(profile)
                }
            }
        }

        item {
            SectionCard(title = "Metrics") {
                val current = metrics
                if (current == null) {
                    MutedText("No metrics sampled yet.")
                } else {
                    MetricsContent(current)
                }
            }
        }

        item {
            SectionCard(title = "Kairo core") {
                val status = coreStatus
                if (status == null) {
                    MutedText("Core status unavailable.")
                } else {
                    CoreStatusContent(status)
                }
            }
        }

        item {
            SectionCard(title = "Declarative config") {
                Text(
                    "Apply a JSON document through the Kairo core configuration engine. " +
                        "Check drift first to preview what would change.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(Modifier.height(8.dp))
                OutlinedTextField(
                    value = configDocument,
                    onValueChange = { configDocument = it },
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 150.dp),
                    textStyle = MaterialTheme.typography.bodySmall.copy(
                        fontFamily = FontFamily.Monospace,
                        fontSize = 12.sp,
                    ),
                    label = { Text("Config JSON") },
                )
                Spacer(Modifier.height(8.dp))
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    OutlinedButton(
                        enabled = !configBusy,
                        onClick = {
                            coroutineScope.launch {
                                configBusy = true
                                configError = null
                                runCatching { repo.coreConfigDrift(configDocument) }
                                    .onSuccess { configResult = it }
                                    .onFailure { configError = it.shortMessage() }
                                configBusy = false
                            }
                        },
                    ) {
                        Text("Check drift")
                    }
                    FilledTonalButton(
                        enabled = !configBusy,
                        onClick = { showApplyDialog = true },
                    ) {
                        Text("Apply config")
                    }
                    if (configBusy) {
                        CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                    }
                }
                configError?.let {
                    Spacer(Modifier.height(6.dp))
                    ErrorText(it)
                }
                configResult?.let {
                    Spacer(Modifier.height(8.dp))
                    ActionResultContent(it)
                }
            }
        }

        item {
            SectionCard(title = "Audit log") {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    MutedText("Latest 50 core mutations.", modifier = Modifier.weight(1f))
                    TextButton(onClick = { loadAudit() }, enabled = !auditBusy) {
                        Text(if (auditBusy) "Loading…" else "Refresh")
                    }
                }
                val raw = auditRaw
                when {
                    auditError != null -> ErrorText(auditError.orEmpty())
                    raw.isNullOrBlank() -> MutedText("No audit events returned.")
                    else -> JsonBlock(raw)
                }
            }
        }

        item {
            SectionCard(title = "Session tokens") {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = tokenLabel,
                        onValueChange = { tokenLabel = it },
                        label = { Text("Label") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        value = tokenTtl,
                        onValueChange = { tokenTtl = it.filter(Char::isDigit) },
                        label = { Text("TTL (s)") },
                        singleLine = true,
                        modifier = Modifier.width(110.dp),
                        keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(
                            keyboardType = KeyboardType.Number,
                        ),
                    )
                }
                Spacer(Modifier.height(8.dp))
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Button(
                        enabled = !tokenBusy,
                        onClick = {
                            val ttl = tokenTtl.toLongOrNull()
                            if (ttl == null || ttl <= 0) {
                                tokenError = "TTL must be a positive number of seconds."
                            } else {
                                coroutineScope.launch {
                                    tokenBusy = true
                                    tokenError = null
                                    runCatching { repo.authIssueToken(tokenLabel.ifBlank { "session" }, ttl.toULong()) }
                                        .onSuccess { issuedToken = it }
                                        .onFailure { tokenError = it.shortMessage() }
                                    tokenBusy = false
                                }
                            }
                        },
                    ) {
                        Text("Issue token")
                    }
                    if (tokenBusy) {
                        CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                    }
                }
                tokenError?.let {
                    Spacer(Modifier.height(6.dp))
                    ErrorText(it)
                }
                issuedToken?.let { token ->
                    Spacer(Modifier.height(8.dp))
                    Surface(
                        shape = MaterialTheme.shapes.small,
                        tonalElevation = 1.dp,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            KeyValue("Token ID", token.tokenId)
                            KeyValue("Expires (unix)", token.expiresAtUnix.toString())
                            SelectionContainer {
                                Text(
                                    token.token,
                                    fontFamily = FontFamily.Monospace,
                                    fontSize = 12.sp,
                                    style = MaterialTheme.typography.bodySmall,
                                )
                            }
                        }
                    }
                }
                Spacer(Modifier.height(10.dp))
                OutlinedTextField(
                    value = revokeTokenId,
                    onValueChange = { revokeTokenId = it },
                    label = { Text("Revoke token ID") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Spacer(Modifier.height(6.dp))
                OutlinedButton(
                    enabled = revokeTokenId.isNotBlank() && !tokenBusy,
                    onClick = {
                        coroutineScope.launch {
                            tokenBusy = true
                            tokenError = null
                            runCatching { repo.authRevokeToken(revokeTokenId.trim()) }
                                .onSuccess { revoked ->
                                    if (revoked) {
                                        issuedToken = null
                                        revokeTokenId = ""
                                    } else {
                                        tokenError = "The agent reported that the token was not revoked."
                                    }
                                }
                                .onFailure { tokenError = it.shortMessage() }
                            tokenBusy = false
                        }
                    },
                ) {
                    Text("Revoke")
                }
            }
        }
    }

    if (showApplyDialog) {
        AlertDialog(
            onDismissRequest = { showApplyDialog = false },
            title = { Text("Apply configuration?") },
            text = {
                Text(
                    "Applying this document mutates the remote host's managed userspace, " +
                        "packages and services. Review drift first. Continue?",
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        showApplyDialog = false
                        coroutineScope.launch {
                            configBusy = true
                            configError = null
                            runCatching { repo.coreConfigApply(configDocument) }
                                .onSuccess { configResult = it }
                                .onFailure { configError = it.shortMessage() }
                            configBusy = false
                            loadOverview()
                        }
                    },
                ) {
                    Text("Apply")
                }
            },
            dismissButton = {
                TextButton(onClick = { showApplyDialog = false }) { Text("Cancel") }
            },
        )
    }
}

@Composable
private fun ProfileContent(profile: FfiSystemProfile) {
    val platform = hostPlatform(profile)
    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.padding(bottom = 5.dp),
        ) {
            Icon(platform.icon, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
            Text(platform.label, style = MaterialTheme.typography.titleMedium)
        }
        KeyValue("OS", profile.osName.ifBlank { platform.label })
        if (profile.distro.isNotBlank()) KeyValue("Distribution", profile.distro)
        KeyValue("Architecture", profile.architecture)
        KeyValue("CPU cores", profile.cpuCores.toString())
        KeyValue("Memory", formatBytes(profile.memoryTotalBytes))
        KeyValue("Display", profile.displayServer.ifBlank { "—" })
        KeyValue("Backends", profile.displayBackends.joinToString().ifBlank { "—" })
        KeyValue("Encoders", profile.videoEncoders.joinToString().ifBlank { "—" })
        KeyValue("Audio", profile.audioBackends.joinToString().ifBlank { "—" })
        KeyValue("Packages", profile.packageManager.ifBlank { "—" })
        KeyValue("Services", profile.serviceManager.ifBlank { "—" })
        KeyValue("Shell", profile.shellProgram.ifBlank { "—" })
        KeyValue("App format", profile.appFormat.ifBlank { "—" })
        KeyValue(
            "OS APIs",
            profile.supportedOsApis.joinToString().ifBlank { "—" },
        )
        KeyValue("Hardware encode", if (profile.hasHardwareEncoder) "Yes" else "No")
    }
}

@Composable
private fun MetricsContent(metrics: FfiSystemMetrics) {
    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
        KeyValue("CPU", String.format("%.1f%%", metrics.cpuUsagePercent))
        KeyValue(
            "Memory",
            "${formatBytes(metrics.memoryUsedBytes)} / ${formatBytes(metrics.memoryTotalBytes)} used" +
                " · ${formatBytes(metrics.memoryAvailableBytes)} free",
        )
        KeyValue(
            "Disk",
            "${formatBytes(metrics.diskUsedBytes)} / ${formatBytes(metrics.diskTotalBytes)} used",
        )
        KeyValue("Load", "%.2f / %.2f / %.2f".format(metrics.load1m, metrics.load5m, metrics.load15m))
        KeyValue("Uptime", formatUptime(metrics.uptimeSeconds))
    }
}

@Composable
private fun CoreStatusContent(status: FfiCoreStatus) {
    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
        KeyValue("Userspace", if (status.userspaceInitialized) "Initialized" else "Not initialized")
        KeyValue("Managed root", status.managedRoot)
        KeyValue("Managed packages", status.managedPackagesCount.toString())
        KeyValue("Managed services", status.managedServicesCount.toString())
        KeyValue("Audit events", status.auditEventsCount.toString())
        KeyValue("Applied config", status.configAppliedVersion.ifBlank { "—" })
    }
}

// -----------------------------------------------------------------------------
// Services
// -----------------------------------------------------------------------------

@Composable
private fun ServicesTab(repo: KairoRepository) {
    val coroutineScope = rememberCoroutineScope()
    var hostServices by remember { mutableStateOf<FfiServiceListResult?>(null) }
    var managedServices by remember { mutableStateOf<List<String>>(emptyList()) }
    var loading by remember { mutableStateOf(false) }
    var actionInFlight by remember { mutableStateOf<String?>(null) }
    var message by remember { mutableStateOf<String?>(null) }
    var errorMessage by remember { mutableStateOf<String?>(null) }

    fun load() {
        coroutineScope.launch {
            loading = true
            errorMessage = null
            runCatching { repo.listServices() }
                .onSuccess { hostServices = it }
                .onFailure { errorMessage = it.shortMessage() }
            runCatching { repo.coreManagedServices() }
                .onSuccess { managedServices = parseManagedServiceNames(it) }
                .onFailure {
                    if (errorMessage == null) errorMessage = it.shortMessage()
                }
            loading = false
        }
    }

    fun actHost(service: FfiServiceInfo, action: FfiServiceAction) {
        coroutineScope.launch {
            actionInFlight = service.name
            message = null
            errorMessage = null
            runCatching { repo.manageService(service.name, action) }
                .onSuccess { message = "${service.name}: ${it.message}" }
                .onFailure { errorMessage = it.shortMessage() }
            actionInFlight = null
            load()
        }
    }

    fun actManaged(name: String, action: FfiServiceAction) {
        coroutineScope.launch {
            actionInFlight = name
            message = null
            errorMessage = null
            runCatching { repo.coreManagedServiceAction(name, action) }
                .onSuccess { message = "$name: ${it.message}" }
                .onFailure { errorMessage = it.shortMessage() }
            actionInFlight = null
            load()
        }
    }

    LaunchedEffect(Unit) {
        load()
    }

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(vertical = 10.dp),
    ) {
        item {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "Services",
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.weight(1f),
                )
                if (loading) {
                    CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                }
                IconButton(onClick = { load() }) {
                    Icon(Icons.Rounded.Refresh, contentDescription = "Refresh services")
                }
            }
        }
        errorMessage?.let { item { ErrorText(it) } }
        message?.let { item { InfoText(it) } }

        item {
            SectionCard(title = "Host services") {
                val result = hostServices
                when {
                    result == null -> MutedText("No service data yet.")
                    !result.serviceManagerAvailable ->
                        MutedText("No supported service manager on the host (${result.managerName}).")
                    result.services.isEmpty() -> MutedText("The host reported no services.")
                    else -> Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        result.services.forEach { service ->
                            HostServiceRow(
                                service = service,
                                busy = actionInFlight != null,
                                onAction = { action -> actHost(service, action) },
                            )
                            HorizontalDivider()
                        }
                    }
                }
            }
        }

        item {
            SectionCard(title = "Managed services") {
                if (managedServices.isEmpty()) {
                    MutedText("No Kairo-managed services registered.")
                } else {
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        managedServices.forEach { name ->
                            ManagedServiceRow(
                                name = name,
                                busy = actionInFlight != null,
                                onAction = { action -> actManaged(name, action) },
                            )
                            HorizontalDivider()
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun HostServiceRow(
    service: FfiServiceInfo,
    busy: Boolean,
    onAction: (FfiServiceAction) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(service.name, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
        if (service.description.isNotBlank()) {
            Text(
                service.description,
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Text(
            "${service.activeState}/${service.subState} · enabled=${service.enabled}",
            style = MaterialTheme.typography.labelSmall,
            fontFamily = FontFamily.Monospace,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            TextButton(onClick = { onAction(FfiServiceAction.START) }, enabled = !busy) {
                Text("Start")
            }
            TextButton(onClick = { onAction(FfiServiceAction.STOP) }, enabled = !busy) {
                Text("Stop")
            }
            TextButton(onClick = { onAction(FfiServiceAction.RESTART) }, enabled = !busy) {
                Text("Restart")
            }
        }
    }
}

@Composable
private fun ManagedServiceRow(
    name: String,
    busy: Boolean,
    onAction: (FfiServiceAction) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(name, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            TextButton(onClick = { onAction(FfiServiceAction.START) }, enabled = !busy) {
                Text("Start")
            }
            TextButton(onClick = { onAction(FfiServiceAction.STOP) }, enabled = !busy) {
                Text("Stop")
            }
            TextButton(onClick = { onAction(FfiServiceAction.RESTART) }, enabled = !busy) {
                Text("Restart")
            }
        }
    }
}

// -----------------------------------------------------------------------------
// Packages & processes
// -----------------------------------------------------------------------------

@Composable
private fun PackagesProcessesTab(repo: KairoRepository) {
    val coroutineScope = rememberCoroutineScope()

    var section by rememberSaveable { mutableStateOf(SECTION_PACKAGES) }

    var packageQuery by remember { mutableStateOf("") }
    var packages by remember { mutableStateOf<List<FfiPackageInfo>>(emptyList()) }
    var packageManager by remember { mutableStateOf("") }
    var packagesLoading by remember { mutableStateOf(false) }
    var packageMessage by remember { mutableStateOf<String?>(null) }
    var packageError by remember { mutableStateOf<String?>(null) }
    var showInstallDialog by remember { mutableStateOf(false) }

    var processes by remember { mutableStateOf<List<FfiProcessInfo>>(emptyList()) }
    var processesLoading by remember { mutableStateOf(false) }
    var processError by remember { mutableStateOf<String?>(null) }
    var killTarget by remember { mutableStateOf<FfiProcessInfo?>(null) }

    fun loadPackages(filter: String) {
        coroutineScope.launch {
            packagesLoading = true
            packageError = null
            runCatching { repo.listPackages(filter) }
                .onSuccess { result ->
                    packages = result.packages
                    packageManager = result.managerName
                }
                .onFailure { packageError = it.shortMessage() }
            packagesLoading = false
        }
    }

    fun loadProcesses() {
        coroutineScope.launch {
            processesLoading = true
            processError = null
            runCatching { repo.listProcesses() }
                .onSuccess { processes = it }
                .onFailure { processError = it.shortMessage() }
            processesLoading = false
        }
    }

    LaunchedEffect(Unit) {
        loadPackages("")
        loadProcesses()
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(
            modifier = Modifier.padding(top = 10.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            FilterChip(
                selected = section == SECTION_PACKAGES,
                onClick = { section = SECTION_PACKAGES },
                label = { Text("Packages") },
            )
            FilterChip(
                selected = section == SECTION_PROCESSES,
                onClick = { section = SECTION_PROCESSES },
                label = { Text("Processes") },
            )
        }

        if (section == SECTION_PACKAGES) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                OutlinedTextField(
                    value = packageQuery,
                    onValueChange = { packageQuery = it },
                    label = { Text("Search packages") },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                )
                FilledTonalButton(
                    enabled = !packagesLoading,
                    onClick = { loadPackages(packageQuery.trim()) },
                ) {
                    Text("Search")
                }
                Button(
                    enabled = !packagesLoading,
                    onClick = { showInstallDialog = true },
                ) {
                    Text("Install")
                }
            }
            if (packageManager.isNotBlank()) {
                Text(
                    "Manager: $packageManager",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            packageMessage?.let { InfoText(it) }
            packageError?.let { ErrorText(it) }

            Box(modifier = Modifier.weight(1f)) {
                if (packages.isEmpty() && !packagesLoading) {
                    EmptyState("No packages matched.")
                } else {
                    LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        items(packages, key = { it.name }) { pkg ->
                            PackageRow(pkg)
                        }
                    }
                }
                if (packagesLoading) {
                    CircularProgressIndicator(
                        modifier = Modifier
                            .align(Alignment.Center)
                            .size(26.dp),
                        strokeWidth = 2.dp,
                    )
                }
            }
        } else {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "Processes",
                    style = MaterialTheme.typography.titleSmall,
                    modifier = Modifier.weight(1f),
                )
                if (processesLoading) {
                    CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                }
                IconButton(onClick = { loadProcesses() }) {
                    Icon(Icons.Rounded.Refresh, contentDescription = "Refresh processes")
                }
            }
            processError?.let { ErrorText(it) }
            Box(modifier = Modifier.weight(1f)) {
                if (processes.isEmpty() && !processesLoading) {
                    EmptyState("No processes reported.")
                } else {
                    LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        items(processes, key = { it.processId }) { process ->
                            ProcessRow(process = process, onKill = { killTarget = process })
                        }
                    }
                }
            }
        }
    }

    if (showInstallDialog) {
        InstallPackageDialog(
            manager = packageManager,
            onDismiss = { showInstallDialog = false },
            onInstall = { packageName ->
                showInstallDialog = false
                coroutineScope.launch {
                    packagesLoading = true
                    packageError = null
                    packageMessage = null
                    runCatching { repo.installPackages(listOf(packageName)) }
                        .onSuccess { result ->
                            packageMessage = result.message.ifBlank {
                                if (result.success) "Installed $packageName." else "Install did not succeed."
                            }
                        }
                        .onFailure { packageError = it.shortMessage() }
                    packagesLoading = false
                    loadPackages(packageQuery.trim())
                }
            },
        )
    }

    killTarget?.let { target ->
        AlertDialog(
            onDismissRequest = { killTarget = null },
            title = { Text("Kill ${target.name}?") },
            text = {
                Text(
                    "Send SIGTERM to PID ${target.pid} (${target.user}). " +
                        "Unsaved work in that process may be lost.",
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        killTarget = null
                        coroutineScope.launch {
                            processError = null
                            runCatching { repo.killProcess(target.processId, 15) }
                                .onFailure { processError = it.shortMessage() }
                            loadProcesses()
                        }
                    },
                ) {
                    Text("Kill")
                }
            },
            dismissButton = {
                TextButton(onClick = { killTarget = null }) { Text("Cancel") }
            },
        )
    }
}

@Composable
private fun PackageRow(pkg: FfiPackageInfo) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.small,
        tonalElevation = 1.dp,
    ) {
        Column(Modifier.padding(horizontal = 10.dp, vertical = 7.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    pkg.name,
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier.weight(1f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    pkg.version,
                    style = MaterialTheme.typography.labelSmall,
                    fontFamily = FontFamily.Monospace,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (pkg.description.isNotBlank()) {
                Text(
                    pkg.description,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun ProcessRow(process: FfiProcessInfo, onKill: () -> Unit) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.small,
        tonalElevation = 1.dp,
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 7.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    "${process.name} · ${process.pid}",
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    "${process.user} · ${process.status} · CPU ${String.format("%.1f%%", process.cpuPercent)}" +
                        " · ${formatBytes(process.memoryBytes)}",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    fontFamily = FontFamily.Monospace,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            TextButton(onClick = onKill) {
                Text("Kill", color = MaterialTheme.colorScheme.error)
            }
        }
    }
}

@Composable
private fun InstallPackageDialog(
    manager: String,
    onDismiss: () -> Unit,
    onInstall: (String) -> Unit,
) {
    var packageName by remember { mutableStateOf("") }
    var validationError by remember { mutableStateOf<String?>(null) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Install package") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "Installing packages runs the host package manager" +
                        (if (manager.isNotBlank()) " ($manager)" else "") +
                        " with elevated privileges. Only install packages you trust.",
                    style = MaterialTheme.typography.bodySmall,
                )
                OutlinedTextField(
                    value = packageName,
                    onValueChange = { packageName = it },
                    label = { Text("Package name") },
                    singleLine = true,
                )
                validationError?.let {
                    Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
            }
        },
        confirmButton = {
            Button(
                onClick = {
                    val candidate = packageName.trim()
                    if (candidate.isEmpty()) {
                        validationError = "Enter a package name."
                    } else if (!PACKAGE_NAME_PATTERN.matches(candidate)) {
                        validationError = "Package names may only contain letters, digits, '.', '+', '-' and '_'."
                    } else {
                        onInstall(candidate)
                    }
                },
            ) {
                Text("Install")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}

// -----------------------------------------------------------------------------
// Shared pieces
// -----------------------------------------------------------------------------

@Composable
private fun SectionCard(title: String, content: @Composable () -> Unit) {
    InsetGroup(Modifier.fillMaxWidth(), title = title) {
        Column(
            modifier = Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            content()
        }
    }
}

@Composable
private fun KeyValue(label: String, value: String) {
    Column {
        Row(
            modifier = Modifier.fillMaxWidth().padding(vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                label,
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.weight(0.4f),
            )
            Text(
                value.ifBlank { "—" },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(0.6f),
            )
        }
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.5f))
    }
}

@Composable
private fun ActionResultContent(result: FfiActionResult) {
    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Text(
            (if (result.success) "OK: " else "Failed: ") + result.message,
            style = MaterialTheme.typography.bodySmall,
            color = if (result.success) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error,
        )
        if (result.detailsJson.isNotBlank()) {
            JsonBlock(prettyJson(result.detailsJson), maxHeight = 180.dp)
        }
    }
}

@Composable
private fun JsonBlock(raw: String, maxHeight: androidx.compose.ui.unit.Dp = 240.dp) {
    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(max = maxHeight),
        shape = MaterialTheme.shapes.small,
        color = MaterialTheme.colorScheme.surfaceVariant,
    ) {
        Box(
            modifier = Modifier
                .verticalScroll(rememberScrollState())
                .horizontalScroll(rememberScrollState())
                .padding(8.dp),
        ) {
            SelectionContainer {
                Text(
                    raw,
                    fontFamily = FontFamily.Monospace,
                    fontSize = 11.sp,
                    lineHeight = 14.sp,
                )
            }
        }
    }
}

@Composable
private fun ErrorText(message: String) {
    Text(message, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
}

@Composable
private fun InfoText(message: String) {
    Text(message, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary)
}

@Composable
private fun MutedText(message: String, modifier: Modifier = Modifier) {
    Text(
        message,
        modifier = modifier,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun EmptyState(message: String) {
    Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Text(message, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

internal fun parseManagedServiceNames(raw: String): List<String> {
    if (raw.isBlank()) return emptyList()
    val element = runCatching { Json.parseToJsonElement(raw) }.getOrNull() ?: return emptyList()
    return collectNames(element).distinct()
}

private fun collectNames(element: JsonElement): List<String> = when (element) {
    is JsonPrimitive -> if (element.isString) listOf(element.content) else emptyList()
    is JsonArray -> element.flatMap(::collectNames)
    is JsonObject -> {
        val named = (element["name"] as? JsonPrimitive)?.contentOrNull
        if (named != null) {
            listOf(named)
        } else {
            element.values.flatMap(::collectNames)
        }
    }
    else -> emptyList()
}

internal fun prettyJson(raw: String): String {
    if (raw.isBlank()) return raw
    return runCatching {
        val element = Json.parseToJsonElement(raw)
        Json { prettyPrint = true }.encodeToString(JsonElement.serializer(), element)
    }.getOrDefault(raw)
}

internal fun formatBytes(bytes: ULong): String {
    if (bytes < 1024uL) return "$bytes B"
    val units = listOf("KiB", "MiB", "GiB", "TiB")
    var value = bytes.toDouble() / 1024.0
    var index = 0
    while (value >= 1024.0 && index < units.lastIndex) {
        value /= 1024.0
        index++
    }
    return String.format("%.1f %s", value, units[index])
}

internal fun formatUptime(seconds: ULong): String {
    val days = seconds / 86_400uL
    val hours = (seconds % 86_400uL) / 3_600uL
    val minutes = (seconds % 3_600uL) / 60uL
    return when {
        days > 0uL -> "${days}d ${hours}h ${minutes}m"
        hours > 0uL -> "${hours}h ${minutes}m"
        else -> "${minutes}m"
    }
}

private val PACKAGE_NAME_PATTERN = Regex("[A-Za-z0-9._+:-]+")
private const val SECTION_PACKAGES = 0
private const val SECTION_PROCESSES = 1

private fun Throwable.shortMessage(): String =
    message?.takeIf { it.isNotBlank() } ?: (this::class.simpleName ?: "Unexpected error")
