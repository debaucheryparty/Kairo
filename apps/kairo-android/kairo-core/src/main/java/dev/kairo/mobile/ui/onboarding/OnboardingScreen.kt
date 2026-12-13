package dev.kairo.mobile.ui.onboarding

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Edit
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ElevatedCard
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBarDefaults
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
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.kairo.mobile.core.ConnectionState
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.core.probeSshHostKey
import dev.kairo.mobile.core.probeTls
import dev.kairo.mobile.core.provisionAgentViaSsh
import dev.kairo.mobile.data.HostProfile
import dev.kairo.mobile.data.normalizedTlsSha256
import java.net.URI
import java.text.DateFormat
import java.util.Date
import java.util.UUID
import kotlinx.coroutines.launch
import uniffi.kairo_client_ffi.FfiProvisionOptions
import uniffi.kairo_client_ffi.FfiProvisionResult
import uniffi.kairo_client_ffi.FfiSshHostKeyInfo
import uniffi.kairo_client_ffi.FfiSshRequest
import uniffi.kairo_client_ffi.FfiTlsProbeInfo

private const val TAB_SAVED = 0
private const val TAB_DIRECT = 1
private const val TAB_CLOUD = 2
private const val TAB_SSH = 3

private const val STEP_HOST = 1
private const val STEP_VERIFY = 2
private const val STEP_AUTH = 3
private const val STEP_DONE = 4

private const val AUTH_KEY = 0
private const val AUTH_PASSWORD = 1

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun OnboardingScreen(
    repo: KairoRepository,
    onConnected: () -> Unit,
    onEnterKairoOs: (() -> Unit)? = null,
) {
    var selectedTab by rememberSaveable { mutableStateOf(TAB_SAVED) }
    val connectionState by repo.connectionState.collectAsStateWithLifecycle()
    val gatewayScope = rememberCoroutineScope()

    Scaffold(
        topBar = {
            CenterAlignedTopAppBar(
                colors = TopAppBarDefaults.topAppBarColors(
                    containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
                ),
                title = {
                    Text(if (onEnterKairoOs != null) "Kairo Gateway" else "Connect to Kairo")
                },
                navigationIcon = {
                    if (selectedTab != TAB_SAVED) {
                        IconButton(onClick = { selectedTab = TAB_SAVED }) {
                            Icon(Icons.Rounded.ArrowBack, contentDescription = "Saved hosts")
                        }
                    }
                },
            )
        },
    ) { padding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
                .consumeWindowInsets(padding)
                .imePadding(),
        ) {
            val connected = connectionState as? ConnectionState.Connected
            if (connected != null && onEnterKairoOs != null) {
                Surface(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    shape = MaterialTheme.shapes.medium,
                    color = MaterialTheme.colorScheme.primaryContainer,
                    contentColor = MaterialTheme.colorScheme.onPrimaryContainer,
                ) {
                    Column(
                        modifier = Modifier.padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text(
                            text = "Connected: ${connected.profile.name}",
                            style = MaterialTheme.typography.titleSmall,
                            fontWeight = FontWeight.SemiBold,
                            color = MaterialTheme.colorScheme.onPrimaryContainer,
                        )
                        Text(
                            text = connected.profile.endpoint,
                            style = MaterialTheme.typography.labelSmall,
                            fontFamily = FontFamily.Monospace,
                            color = MaterialTheme.colorScheme.onPrimaryContainer,
                        )
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Button(onClick = onEnterKairoOs) {
                                Text("Enter Kairo OS")
                            }
                            OutlinedButton(
                                onClick = { gatewayScope.launch { runCatching { repo.disconnect() } } },
                            ) {
                                Text("Disconnect")
                            }
                        }
                    }
                }
            }
            PrimaryTabRow(
                selectedTabIndex = selectedTab,
                containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
                contentColor = MaterialTheme.colorScheme.primary,
            ) {
                Tab(
                    selected = selectedTab == TAB_SAVED,
                    onClick = { selectedTab = TAB_SAVED },
                    text = { Text("Saved") },
                )
                Tab(
                    selected = selectedTab == TAB_DIRECT,
                    onClick = { selectedTab = TAB_DIRECT },
                    text = { Text("Direct") },
                )
                Tab(
                    selected = selectedTab == TAB_CLOUD,
                    onClick = { selectedTab = TAB_CLOUD },
                    text = { Text("Cloud API") },
                )
                Tab(
                    selected = selectedTab == TAB_SSH,
                    onClick = { selectedTab = TAB_SSH },
                    text = { Text("SSH") },
                )
            }

            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f),
            ) {
                when (selectedTab) {
                    TAB_SAVED -> SavedHostsTab(
                        repo = repo,
                        onConnected = onConnected,
                        onAddDirect = { selectedTab = TAB_DIRECT },
                        onAddCloud = { selectedTab = TAB_CLOUD },
                        onAddSsh = { selectedTab = TAB_SSH },
                    )
                    TAB_DIRECT -> DirectConnectTab(repo = repo, onConnected = onConnected)
                    TAB_CLOUD -> CloudProvidersTab(repo = repo, onConnected = onConnected)
                    TAB_SSH -> SshProvisionTab(repo = repo, onConnected = onConnected)
                }
            }
        }
    }
}

// -----------------------------------------------------------------------------
// Saved hosts
// -----------------------------------------------------------------------------

@Composable
private fun SavedHostsTab(
    repo: KairoRepository,
    onConnected: () -> Unit,
    onAddDirect: () -> Unit,
    onAddCloud: () -> Unit,
    onAddSsh: () -> Unit,
) {
    val coroutineScope = rememberCoroutineScope()
    val profiles by repo.savedProfiles.collectAsStateWithLifecycle()

    var busyProfileId by remember { mutableStateOf<String?>(null) }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    var editingProfile by remember { mutableStateOf<HostProfile?>(null) }
    var deletingProfile by remember { mutableStateOf<HostProfile?>(null) }

    fun connect(profile: HostProfile) {
        coroutineScope.launch {
            busyProfileId = profile.id
            errorMessage = null
            runCatching { repo.connect(profile) }
                .onSuccess { onConnected() }
                .onFailure { errorMessage = it.shortMessage() }
            busyProfileId = null
        }
    }

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(vertical = 12.dp),
    ) {
        errorMessage?.let { item { ErrorText(it) } }

        if (profiles.isEmpty()) {
            item {
                EmptySavedHosts(onAddDirect = onAddDirect, onAddCloud = onAddCloud, onAddSsh = onAddSsh)
            }
        } else {
            items(profiles, key = { it.id }) { profile ->
                SavedProfileCard(
                    profile = profile,
                    busy = busyProfileId == profile.id,
                    onConnect = { connect(profile) },
                    onEdit = { editingProfile = profile },
                    onDelete = { deletingProfile = profile },
                )
            }
        }

        item {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = onAddDirect) { Text("Direct") }
                OutlinedButton(onClick = onAddCloud) { Text("Cloud API") }
                OutlinedButton(onClick = onAddSsh) { Text("SSH") }
            }
        }
    }

    editingProfile?.let { profile ->
        HostProfileEditorDialog(
            profile = profile,
            onDismiss = { editingProfile = null },
            onSave = { updated ->
                editingProfile = null
                coroutineScope.launch {
                    busyProfileId = updated.id
                    errorMessage = null
                    runCatching { repo.saveAndConnect(updated) }
                        .onSuccess { onConnected() }
                        .onFailure { errorMessage = it.shortMessage() }
                    busyProfileId = null
                }
            },
        )
    }

    deletingProfile?.let { profile ->
        AlertDialog(
            onDismissRequest = { deletingProfile = null },
            title = { Text("Delete ${profile.name}?") },
            text = {
                Text(
                    "The encrypted credential for this host is removed from the Android Keystore " +
                        "store. The remote agent is not touched.",
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        deletingProfile = null
                        coroutineScope.launch {
                            errorMessage = null
                            runCatching { repo.deleteProfile(profile.id) }
                                .onFailure { errorMessage = it.shortMessage() }
                        }
                    },
                ) {
                    Text("Delete")
                }
            },
            dismissButton = {
                TextButton(onClick = { deletingProfile = null }) { Text("Cancel") }
            },
        )
    }
}

@Composable
private fun SavedProfileCard(
    profile: HostProfile,
    busy: Boolean,
    onConnect: () -> Unit,
    onEdit: () -> Unit,
    onDelete: () -> Unit,
) {
    ElevatedCard(
        onClick = onConnect,
        enabled = !busy,
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.large,
        colors = CardDefaults.elevatedCardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
    ) {
        Column(
            modifier = Modifier.padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        profile.name,
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        profile.endpoint,
                        style = MaterialTheme.typography.labelSmall,
                        fontFamily = FontFamily.Monospace,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                if (busy) {
                    CircularProgressIndicator(modifier = Modifier.size(20.dp), strokeWidth = 2.dp)
                }
            }

            Text(
                trustSummary(profile),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                fontFamily = FontFamily.Monospace,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            if (profile.lastConnectedEpochMs > 0) {
                Text(
                    "Last connected " + formatTimestamp(profile.lastConnectedEpochMs),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TextButton(onClick = onEdit, enabled = !busy) {
                    Icon(Icons.Rounded.Edit, contentDescription = null, modifier = Modifier.size(16.dp))
                    Spacer(Modifier.width(4.dp))
                    Text("Edit")
                }
                TextButton(onClick = onDelete, enabled = !busy) {
                    Icon(Icons.Rounded.Delete, contentDescription = null, modifier = Modifier.size(16.dp))
                    Spacer(Modifier.width(4.dp))
                    Text("Delete")
                }
                Spacer(Modifier.weight(1f))
                FilledTonalButton(onClick = onConnect, enabled = !busy) {
                    Text("Connect")
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun EmptySavedHosts(onAddDirect: () -> Unit, onAddCloud: () -> Unit, onAddSsh: () -> Unit) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.large,
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerHigh),
    ) {
        Column(
            modifier = Modifier.padding(20.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text("No saved hosts", style = MaterialTheme.typography.titleMedium)
            Text(
                "Add a host with a token and pinned TLS fingerprint, provision a cloud sandbox " +
                    "(InstaBox, Daytona, E2B, Hetzner, DigitalOcean), or bootstrap via SSH.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilledTonalButton(onClick = onAddDirect) { Text("Direct") }
                Button(onClick = onAddCloud) { Text("Cloud API") }
                OutlinedButton(onClick = onAddSsh) { Text("SSH") }
            }
        }
    }
}

@Composable
private fun HostProfileEditorDialog(
    profile: HostProfile,
    onDismiss: () -> Unit,
    onSave: (HostProfile) -> Unit,
) {
    var name by remember { mutableStateOf(profile.name) }
    var endpoint by remember { mutableStateOf(profile.endpoint) }
    var token by remember { mutableStateOf(profile.authToken) }
    var tokenVisible by remember { mutableStateOf(false) }
    var validationError by remember { mutableStateOf<String?>(null) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Edit host") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text("Display name") },
                    singleLine = true,
                )
                OutlinedTextField(
                    value = endpoint,
                    onValueChange = { endpoint = it },
                    label = { Text("Endpoint") },
                    singleLine = true,
                    textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                )
                OutlinedTextField(
                    value = token,
                    onValueChange = { token = it },
                    label = { Text("Auth token") },
                    singleLine = true,
                    visualTransformation = if (tokenVisible) {
                        VisualTransformation.None
                    } else {
                        PasswordVisualTransformation()
                    },
                    trailingIcon = {
                        IconButton(onClick = { tokenVisible = !tokenVisible }) {
                            Icon(
                                if (tokenVisible) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility,
                                contentDescription = if (tokenVisible) "Hide token" else "Show token",
                            )
                        }
                    },
                )
                Text(
                    "Saving re-encrypts the profile with the Android Keystore key and connects immediately.",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                validationError?.let { ErrorText(it) }
            }
        },
        confirmButton = {
            Button(
                onClick = {
                    when {
                        name.isBlank() -> validationError = "A display name is required."
                        endpoint.isBlank() -> validationError = "An endpoint is required."
                        token.isBlank() -> validationError = "An auth token is required."
                        !endpoint.startsWith("ws://") && !endpoint.startsWith("wss://") ->
                            validationError = "The endpoint must start with ws:// or wss://."
                        else -> onSave(
                            profile.copy(
                                name = name.trim(),
                                endpoint = endpoint.trim(),
                                authToken = token,
                                lastConnectedEpochMs = System.currentTimeMillis(),
                            ),
                        )
                    }
                },
            ) {
                Text("Save & connect")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}

// -----------------------------------------------------------------------------
// Direct connect
// -----------------------------------------------------------------------------

@Composable
private fun DirectConnectTab(repo: KairoRepository, onConnected: () -> Unit) {
    val coroutineScope = rememberCoroutineScope()

    var name by rememberSaveable { mutableStateOf("") }
    var address by rememberSaveable { mutableStateOf("") }
    var port by rememberSaveable { mutableStateOf("8787") }
    var token by rememberSaveable { mutableStateOf("") }
    var tokenVisible by remember { mutableStateOf(false) }
    var trustChoice by rememberSaveable { mutableStateOf(TrustChoice.PINNED) }
    var pinnedSha by rememberSaveable { mutableStateOf("") }
    var customCaPem by rememberSaveable { mutableStateOf("") }

    var tlsProbe by remember { mutableStateOf<FfiTlsProbeInfo?>(null) }
    var probing by remember { mutableStateOf(false) }
    var connecting by remember { mutableStateOf(false) }
    var errorMessage by remember { mutableStateOf<String?>(null) }

    val isEndpoint = address.contains("://")
    val parsed = remember(address, port, trustChoice) {
        parseAddress(address, port, insecure = trustChoice == TrustChoice.INSECURE)
    }

    fun probe() {
        val parts = parsed
        if (parts == null) {
            errorMessage = "Enter a host and port, or a valid ws:// / wss:// endpoint."
            return
        }
        coroutineScope.launch {
            probing = true
            errorMessage = null
            tlsProbe = null
            runCatching { probeTls(parts.host, parts.port.toUShort()) }
                .onSuccess { info ->
                    tlsProbe = info
                    pinnedSha = normalizeSha256(info.sha256Hex)
                }
                .onFailure { errorMessage = it.shortMessage() }
            probing = false
        }
    }

    fun connect() {
        val parts = parsed
        val validationError = when {
            parts == null -> "Enter a shell host and port, or a valid ws:// / wss:// endpoint."
            token.isBlank() -> "An agent auth token is required."
            trustChoice == TrustChoice.PINNED &&
                normalizeSha256(pinnedSha).length != HostProfile.SHA256_HEX_LENGTH ->
                "Pinned mode requires a 64-character SHA-256 fingerprint. Probe the host first."
            trustChoice == TrustChoice.CUSTOM_CA && customCaPem.isBlank() ->
                "Paste the custom CA certificate in PEM format."
            else -> null
        }
        if (validationError != null) {
            errorMessage = validationError
            return
        }
        val profile = HostProfile(
            id = UUID.randomUUID().toString(),
            name = name.trim().ifBlank { parts!!.host },
            endpoint = parts!!.endpoint,
            authToken = token,
            tlsSha256Hex = if (trustChoice == TrustChoice.PINNED) normalizeSha256(pinnedSha) else "",
            tlsTrustKind = trustChoice.kind,
            customCaPem = if (trustChoice == TrustChoice.CUSTOM_CA) customCaPem else "",
            lastConnectedEpochMs = System.currentTimeMillis(),
        )
        coroutineScope.launch {
            connecting = true
            errorMessage = null
            runCatching { repo.saveAndConnect(profile) }
                .onSuccess { onConnected() }
                .onFailure { errorMessage = it.shortMessage() }
            connecting = false
        }
    }

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(vertical = 12.dp),
    ) {
        item {
            Text(
                "Connect directly to an already-running kairo-agent. Traffic is verified with " +
                    "certificate pinning unless another trust mode is selected.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        item {
            OutlinedTextField(
                value = name,
                onValueChange = { name = it },
                label = { Text("Display name (optional)") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
        }

        item {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = address,
                    onValueChange = { address = it },
                    label = { Text("Host or wss:// endpoint") },
                    placeholder = { Text("vps.example.com") },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                    textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace),
                    keyboardOptions = KeyboardOptions(
                        keyboardType = KeyboardType.Uri,
                        autoCorrectEnabled = false,
                    ),
                )
                OutlinedTextField(
                    value = port,
                    onValueChange = { port = it.filter(Char::isDigit) },
                    label = { Text("Port") },
                    singleLine = true,
                    enabled = !isEndpoint,
                    modifier = Modifier.width(96.dp),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                )
            }
        }

        item {
            OutlinedTextField(
                value = token,
                onValueChange = { token = it },
                label = { Text("Agent auth token") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
                visualTransformation = if (tokenVisible) {
                    VisualTransformation.None
                } else {
                    PasswordVisualTransformation()
                },
                trailingIcon = {
                    IconButton(onClick = { tokenVisible = !tokenVisible }) {
                        Icon(
                            if (tokenVisible) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility,
                            contentDescription = if (tokenVisible) "Hide token" else "Show token",
                        )
                    }
                },
            )
        }

        item {
            Text(
                "TLS trust",
                style = MaterialTheme.typography.titleSmall,
                fontWeight = FontWeight.SemiBold,
            )
        }

        items(TrustChoice.entries.toList()) { choice ->
            TrustChoiceRow(
                choice = choice,
                selected = trustChoice == choice,
                onSelect = { trustChoice = choice },
            )
        }

        when (trustChoice) {
            TrustChoice.PINNED -> item {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(
                            value = pinnedSha,
                            onValueChange = { pinnedSha = it },
                            label = { Text("Pinned SHA-256 fingerprint") },
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                            textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                        )
                        OutlinedButton(enabled = !probing, onClick = { probe() }) {
                            Text(if (probing) "Probing…" else "Probe TLS Fingerprint")
                        }
                    }
                    tlsProbe?.let { info ->
                        Text(
                            "Certificate for ${info.host}:${info.port} · CNs: " +
                                info.commonNames.joinToString().ifBlank { "—" },
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.primary,
                            fontFamily = FontFamily.Monospace,
                        )
                    }
                }
            }
            TrustChoice.SYSTEM -> item {
                Text(
                    "The agent certificate must chain to the Android system trust store.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            TrustChoice.CUSTOM_CA -> item {
                OutlinedTextField(
                    value = customCaPem,
                    onValueChange = { customCaPem = it },
                    label = { Text("Custom CA certificate (PEM)") },
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 140.dp),
                    textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                )
            }
            TrustChoice.INSECURE -> item {
                Surface(
                    shape = MaterialTheme.shapes.small,
                    color = MaterialTheme.colorScheme.errorContainer,
                ) {
                    Text(
                        "Plaintext ws:// disables certificate verification. Only use this on an " +
                            "isolated network for initial debugging.",
                        modifier = Modifier.padding(10.dp),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onErrorContainer,
                    )
                }
            }
        }

        errorMessage?.let { item { ErrorText(it) } }

        item {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (connecting) {
                    CircularProgressIndicator(modifier = Modifier.size(20.dp), strokeWidth = 2.dp)
                    Spacer(Modifier.width(8.dp))
                }
                Button(onClick = { connect() }, enabled = !connecting) {
                    Text("Connect")
                }
            }
        }
    }
}

@Composable
private fun TrustChoiceRow(
    choice: TrustChoice,
    selected: Boolean,
    onSelect: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .selectable(selected = selected, role = Role.RadioButton, onClick = onSelect)
            .padding(vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RadioButton(selected = selected, onClick = null)
        Spacer(Modifier.width(4.dp))
        Column {
            Text(choice.label, style = MaterialTheme.typography.bodyMedium)
            Text(
                choice.description,
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

// -----------------------------------------------------------------------------
// SSH provisioning wizard
// -----------------------------------------------------------------------------

@Composable
private fun SshProvisionTab(
    repo: KairoRepository,
    onConnected: () -> Unit,
) {
    val coroutineScope = rememberCoroutineScope()

    var step by rememberSaveable { mutableStateOf(STEP_HOST) }
    var host by rememberSaveable { mutableStateOf("") }
    var sshPort by rememberSaveable { mutableStateOf("22") }
    var username by rememberSaveable { mutableStateOf("") }

    var hostKey by remember { mutableStateOf<FfiSshHostKeyInfo?>(null) }
    var probing by remember { mutableStateOf(false) }

    var fingerprintConfirmed by rememberSaveable { mutableStateOf(false) }
    var authMode by rememberSaveable { mutableStateOf(AUTH_KEY) }
    var privateKeyPem by rememberSaveable { mutableStateOf("") }
    var passphrase by rememberSaveable { mutableStateOf("") }
    var password by rememberSaveable { mutableStateOf("") }
    var passwordVisible by remember { mutableStateOf(false) }
    var agentPort by rememberSaveable { mutableStateOf("8787") }
    var enableSystemd by rememberSaveable { mutableStateOf(true) }

    var showDeployConfirmation by remember { mutableStateOf(false) }
    var deploying by remember { mutableStateOf(false) }
    var provisionResult by remember { mutableStateOf<FfiProvisionResult?>(null) }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    var savingAndConnecting by remember { mutableStateOf(false) }

    fun probeHostKey() {
        val port = sshPort.toIntOrNull()
        when {
            host.isBlank() -> errorMessage = "SSH host is required."
            username.isBlank() -> errorMessage = "SSH username is required."
            port == null || port !in 1..65535 -> errorMessage = "SSH port must be between 1 and 65535."
            else -> {
                coroutineScope.launch {
                    probing = true
                    errorMessage = null
                    hostKey = null
                    fingerprintConfirmed = false
                    runCatching { probeSshHostKey(host.trim(), port.toUShort()) }
                        .onSuccess {
                            hostKey = it
                            step = STEP_VERIFY
                        }
                        .onFailure { errorMessage = it.shortMessage() }
                    probing = false
                }
            }
        }
    }

    fun deploy() {
        val key = hostKey
        val port = sshPort.toIntOrNull()
        val bindPort = agentPort.toIntOrNull()
        val credentialError = when {
            key == null -> "Probe and verify the SSH host key first."
            !fingerprintConfirmed -> "Confirm the SSH fingerprint before authenticating."
            port == null -> "Invalid SSH port."
            bindPort == null || bindPort !in 1..65535 -> "Agent port must be between 1 and 65535."
            authMode == AUTH_KEY && privateKeyPem.isBlank() -> "Paste an OpenSSH private key."
            authMode == AUTH_PASSWORD && password.isBlank() -> "Enter the SSH password."
            else -> null
        }
        if (credentialError != null) {
            errorMessage = credentialError
            return
        }

        val request = FfiSshRequest(
            host = host.trim(),
            port = port!!.toUShort(),
            username = username.trim(),
            expectedFingerprint = key!!.sha256Fingerprint,
            password = if (authMode == AUTH_PASSWORD) password else "",
            opensshPrivateKeyPem = if (authMode == AUTH_KEY) privateKeyPem else "",
            passphrase = if (authMode == AUTH_KEY) passphrase else "",
            timeoutMs = 60_000uL,
        )
        val options = FfiProvisionOptions(
            bindPort = bindPort!!.toUShort(),
            authToken = "",
            useSudo = false,
            sudoPassword = "",
            enableSystemd = enableSystemd,
            installScriptUrl = "",
        )

        coroutineScope.launch {
            deploying = true
            errorMessage = null
            runCatching { provisionAgentViaSsh(request, options) }
                .onSuccess {
                    provisionResult = it
                    step = STEP_DONE
                }
                .onFailure { errorMessage = it.shortMessage() }
            deploying = false
        }
    }

    fun saveAndConnect() {
        val result = provisionResult ?: return
        val key = hostKey
        if (result.tlsCertSha256.isBlank()) {
            errorMessage = "Provisioning did not return a TLS certificate fingerprint."
            return
        }
        val requestPort = sshPort.toIntOrNull() ?: 22
        val profile = HostProfile(
            id = UUID.randomUUID().toString(),
            name = "${username.trim()}@${host.trim()}",
            endpoint = result.endpointUrl,
            authToken = result.authToken,
            tlsSha256Hex = normalizeSha256(result.tlsCertSha256),
            tlsTrustKind = HostProfile.TRUST_PINNED_SHA256,
            sshHost = host.trim(),
            sshPort = requestPort,
            sshUsername = username.trim(),
            sshFingerprint = key?.sha256Fingerprint.orEmpty(),
            lastConnectedEpochMs = System.currentTimeMillis(),
        )
        coroutineScope.launch {
            savingAndConnecting = true
            errorMessage = null
            runCatching { repo.saveAndConnect(profile) }
                .onSuccess { onConnected() }
                .onFailure { errorMessage = it.shortMessage() }
            savingAndConnecting = false
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 12.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        StepIndicator(step = step)

        when (step) {
            STEP_HOST -> {
                Text(
                    "Step 1 · SSH host",
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    "Kairo opens a real SSH connection and captures the host key before any " +
                        "credential is sent. Nothing is deployed in this step.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                OutlinedTextField(
                    value = host,
                    onValueChange = { host = it },
                    label = { Text("Host") },
                    placeholder = { Text("203.0.113.10") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = sshPort,
                        onValueChange = { sshPort = it.filter(Char::isDigit) },
                        label = { Text("Port") },
                        singleLine = true,
                        modifier = Modifier.width(120.dp),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    )
                    OutlinedTextField(
                        value = username,
                        onValueChange = { username = it },
                        label = { Text("Username") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
                    )
                }
                errorMessage?.let { ErrorText(it) }
                Row(horizontalArrangement = Arrangement.End, modifier = Modifier.fillMaxWidth()) {
                    Button(enabled = !probing, onClick = { probeHostKey() }) {
                        if (probing) {
                            CircularProgressIndicator(modifier = Modifier.size(16.dp), strokeWidth = 2.dp)
                            Spacer(Modifier.width(8.dp))
                        }
                        Text("Probe SSH Host Key")
                    }
                }
            }

            STEP_VERIFY -> {
                val key = hostKey
                Text(
                    "Step 2 · Verify the host key",
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    "Compare this fingerprint against a trusted out-of-band source (provider " +
                        "console or an existing known_hosts entry) before continuing.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (key == null) {
                    ErrorText("No host key captured. Go back and probe again.")
                } else {
                    FingerprintBlock(key)
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable { fingerprintConfirmed = !fingerprintConfirmed },
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Checkbox(
                            checked = fingerprintConfirmed,
                            onCheckedChange = { fingerprintConfirmed = it },
                        )
                        Text(
                            "I verified this SSH fingerprint matches my host",
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                }
                errorMessage?.let { ErrorText(it) }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    TextButton(onClick = { step = STEP_HOST }) { Text("Back") }
                    Button(
                        enabled = fingerprintConfirmed && key != null,
                        onClick = { step = STEP_AUTH },
                    ) {
                        Text("Continue")
                    }
                }
            }

            STEP_AUTH -> {
                Text(
                    "Step 3 · Credentials and deployment",
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    "Credentials are used only for this verified SSH session and are never " +
                        "persisted. The agent is written to ~/.config/kairo on the host.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )

                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(
                        selected = authMode == AUTH_KEY,
                        onClick = { authMode = AUTH_KEY },
                        label = { Text("Private key") },
                    )
                    FilterChip(
                        selected = authMode == AUTH_PASSWORD,
                        onClick = { authMode = AUTH_PASSWORD },
                        label = { Text("Password") },
                    )
                }

                if (authMode == AUTH_KEY) {
                    OutlinedTextField(
                        value = privateKeyPem,
                        onValueChange = { privateKeyPem = it },
                        label = { Text("OpenSSH private key (PEM)") },
                        placeholder = { Text("-----BEGIN OPENSSH PRIVATE KEY-----") },
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(min = 140.dp),
                        textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                    )
                    OutlinedTextField(
                        value = passphrase,
                        onValueChange = { passphrase = it },
                        label = { Text("Key passphrase (optional)") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                        visualTransformation = PasswordVisualTransformation(),
                    )
                } else {
                    OutlinedTextField(
                        value = password,
                        onValueChange = { password = it },
                        label = { Text("SSH password") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                        visualTransformation = if (passwordVisible) {
                            VisualTransformation.None
                        } else {
                            PasswordVisualTransformation()
                        },
                        trailingIcon = {
                            IconButton(onClick = { passwordVisible = !passwordVisible }) {
                                Icon(
                                    if (passwordVisible) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility,
                                    contentDescription = if (passwordVisible) "Hide password" else "Show password",
                                )
                            }
                        },
                    )
                }

                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = agentPort,
                        onValueChange = { agentPort = it.filter(Char::isDigit) },
                        label = { Text("Agent port") },
                        singleLine = true,
                        modifier = Modifier.width(140.dp),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    )
                    Row(
                        modifier = Modifier
                            .weight(1f)
                            .clickable { enableSystemd = !enableSystemd },
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Switch(checked = enableSystemd, onCheckedChange = { enableSystemd = it })
                        Spacer(Modifier.width(6.dp))
                        Text("Systemd user service", style = MaterialTheme.typography.bodySmall)
                    }
                }

                errorMessage?.let { ErrorText(it) }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    TextButton(onClick = { step = STEP_VERIFY }) { Text("Back") }
                    Button(
                        enabled = !deploying,
                        onClick = { showDeployConfirmation = true },
                    ) {
                        if (deploying) {
                            CircularProgressIndicator(modifier = Modifier.size(16.dp), strokeWidth = 2.dp)
                            Spacer(Modifier.width(8.dp))
                        }
                        Text("Deploy kairo-agent")
                    }
                }
            }

            STEP_DONE -> {
                val result = provisionResult
                Text(
                    "Step 4 · Provisioning result",
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                )
                if (result == null) {
                    ErrorText("No provisioning result available.")
                } else {
                    ProvisionResultCard(result)
                    errorMessage?.let { ErrorText(it) }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.End,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (savingAndConnecting) {
                            CircularProgressIndicator(modifier = Modifier.size(20.dp), strokeWidth = 2.dp)
                            Spacer(Modifier.width(8.dp))
                        }
                        Button(
                            enabled = !savingAndConnecting && result.tlsCertSha256.isNotBlank(),
                            onClick = { saveAndConnect() },
                        ) {
                            Text("Save & Connect")
                        }
                    }
                }
            }
        }
    }

    if (showDeployConfirmation) {
        AlertDialog(
            onDismissRequest = { showDeployConfirmation = false },
            title = { Text("Deploy kairo-agent?") },
            text = {
                Text(
                    "Deploying kairo-agent writes ~/.config/kairo and starts the remote listener — Proceed?",
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        showDeployConfirmation = false
                        deploy()
                    },
                ) {
                    Text("Proceed")
                }
            },
            dismissButton = {
                TextButton(onClick = { showDeployConfirmation = false }) { Text("Cancel") }
            },
        )
    }
}

@Composable
private fun StepIndicator(step: Int) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .semantics {
                progressBarRangeInfo = ProgressBarRangeInfo(
                    current = step.toFloat(),
                    range = STEP_HOST.toFloat()..STEP_DONE.toFloat(),
                    steps = STEP_DONE - STEP_HOST - 1,
                )
            },
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        (STEP_HOST..STEP_DONE).forEach { index ->
            Box(
                modifier = Modifier
                    .weight(1f)
                    .height(4.dp)
                    .background(
                        color = if (index <= step) {
                            MaterialTheme.colorScheme.primary
                        } else {
                            MaterialTheme.colorScheme.surfaceVariant
                        },
                        shape = RoundedCornerShape(2.dp),
                    ),
            )
        }
    }
}

@Composable
private fun FingerprintBlock(key: FfiSshHostKeyInfo) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerHigh),
    ) {
        Column(
            modifier = Modifier.padding(10.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text("Algorithm", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(
                key.algorithm,
                style = MaterialTheme.typography.bodyMedium,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.SemiBold,
            )
            Text("SHA-256 fingerprint", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            SelectionContainer {
                Text(
                    key.sha256Fingerprint,
                    style = MaterialTheme.typography.bodyMedium,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.SemiBold,
                    color = MaterialTheme.colorScheme.primary,
                )
            }
            Text("OpenSSH public key", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            SelectionContainer {
                Text(
                    key.opensshPublicKey,
                    style = MaterialTheme.typography.bodySmall,
                    fontFamily = FontFamily.Monospace,
                    maxLines = 6,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun ProvisionResultCard(result: FfiProvisionResult) {
    ElevatedCard(
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.large,
        colors = CardDefaults.elevatedCardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
    ) {
        Column(
            modifier = Modifier.padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Text(
                if (result.success) "Agent deployed" else "Deployment reported a problem",
                style = MaterialTheme.typography.titleSmall,
                fontWeight = FontWeight.SemiBold,
                color = if (result.success) {
                    MaterialTheme.colorScheme.primary
                } else {
                    MaterialTheme.colorScheme.error
                },
            )
            if (result.statusMessage.isNotBlank()) {
                Text(result.statusMessage, style = MaterialTheme.typography.bodySmall)
            }
            HorizontalDivider(modifier = Modifier.padding(vertical = 4.dp))
            ResultRow("Endpoint", result.endpointUrl)
            ResultRow("TLS SHA-256", result.tlsCertSha256)
            ResultRow("Auth token", result.authToken)
            ResultRow("Distro", result.distro)
            ResultRow("Architecture", result.arch)
            if (result.logOutput.isNotBlank()) {
                Text(
                    "Log output",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Surface(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(max = 220.dp),
                    shape = MaterialTheme.shapes.small,
                    color = MaterialTheme.colorScheme.surfaceVariant,
                ) {
                    SelectionContainer {
                        Text(
                            result.logOutput,
                            modifier = Modifier
                                .verticalScroll(rememberScrollState())
                                .padding(8.dp),
                            style = MaterialTheme.typography.bodySmall,
                            fontFamily = FontFamily.Monospace,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun ResultRow(label: String, value: String) {
    Row(modifier = Modifier.fillMaxWidth()) {
        Text(
            label,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.width(100.dp),
        )
        SelectionContainer {
            Text(
                value.ifBlank { "—" },
                style = MaterialTheme.typography.bodySmall,
                fontFamily = FontFamily.Monospace,
            )
        }
    }
}

// -----------------------------------------------------------------------------
// Helpers
// -----------------------------------------------------------------------------

private enum class TrustChoice(
    val label: String,
    val description: String,
    val kind: String,
) {
    PINNED(
        label = "Pinned SHA-256",
        description = "Trust exactly the certificate fingerprint you verified.",
        kind = HostProfile.TRUST_PINNED_SHA256,
    ),
    SYSTEM(
        label = "System roots",
        description = "Require a certificate anchored in the Android system trust store.",
        kind = HostProfile.TRUST_SYSTEM_ROOTS,
    ),
    CUSTOM_CA(
        label = "Custom CA (PEM)",
        description = "Trust certificates issued by your own CA.",
        kind = HostProfile.TRUST_CUSTOM_CA_PEM,
    ),
    INSECURE(
        label = "Allow insecure plaintext",
        description = "No TLS. Debugging on isolated networks only.",
        kind = HostProfile.TRUST_INSECURE_PLAINTEXT,
    ),
}

private data class AddressParts(val endpoint: String, val host: String, val port: Int)

private fun parseAddress(address: String, portText: String, insecure: Boolean): AddressParts? {
    val trimmed = address.trim()
    if (trimmed.isEmpty()) return null

    if (trimmed.contains("://")) {
        val uri = runCatching { URI(trimmed) }.getOrNull() ?: return null
        val scheme = uri.scheme?.lowercase() ?: return null
        val endpointScheme = when (scheme) {
            "ws", "http" -> "ws"
            "wss", "https" -> "wss"
            else -> return null
        }
        val host = uri.host?.takeIf { it.isNotBlank() } ?: return null
        val port = if (uri.port > 0) uri.port else if (endpointScheme == "wss") 443 else 80
        val path = uri.rawPath.orEmpty()
        val query = uri.rawQuery?.let { "?$it" }.orEmpty()
        val effectiveScheme = if (insecure) "ws" else endpointScheme
        val endpoint = "$effectiveScheme://$host:$port$path$query"
        return AddressParts(endpoint = endpoint, host = host, port = port)
    }

    val host = trimmed
    val port = portText.toIntOrNull()?.takeIf { it in 1..65535 } ?: return null
    val scheme = if (insecure) "ws" else "wss"
    val endpointHost = if (host.contains(':') && !host.startsWith("[")) "[$host]" else host
    return AddressParts(endpoint = "$scheme://$endpointHost:$port", host = host, port = port)
}

private fun normalizeSha256(raw: String): String {
    val hex = raw.trim()
        .removePrefix("sha256:")
        .removePrefix("SHA256:")
        .filter { it.isDigit() || it.lowercaseChar() in 'a'..'f' }
        .lowercase()
    return hex
}

private fun trustSummary(profile: HostProfile): String = when (profile.tlsTrustKind) {
    HostProfile.TRUST_SYSTEM_ROOTS -> "TLS: system roots"
    HostProfile.TRUST_CUSTOM_CA_PEM -> "TLS: custom CA"
    HostProfile.TRUST_INSECURE_PLAINTEXT -> "TLS: insecure plaintext"
    else -> "TLS: pinned " + profile.normalizedTlsSha256().take(24).ifBlank { "—" }
}

private fun formatTimestamp(epochMs: Long): String =
    DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.SHORT).format(Date(epochMs))

@Composable
private fun ErrorText(message: String) {
    Text(message, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
}

private fun Throwable.shortMessage(): String =
    message?.takeIf { it.isNotBlank() } ?: (this::class.simpleName ?: "Unexpected error")
