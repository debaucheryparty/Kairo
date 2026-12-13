package dev.kairo.mobile.ui.onboarding

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Cloud
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Key
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ElevatedCard
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.kairo.mobile.core.CloudServerClient
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.data.CloudBootstrapResult
import dev.kairo.mobile.data.CloudProviderAccount
import dev.kairo.mobile.data.CloudProviderKind
import dev.kairo.mobile.data.CloudSandboxSummary
import java.util.UUID
import kotlinx.coroutines.launch

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun CloudProvidersTab(
    repo: KairoRepository,
    onConnected: () -> Unit,
    cloudClient: CloudServerClient = remember { CloudServerClient() },
) {
    val coroutineScope = rememberCoroutineScope()
    val savedAccounts by repo.cloudAccounts.collectAsStateWithLifecycle()

    var selectedProviderId by rememberSaveable { mutableStateOf(CloudProviderKind.INSTABOX.id) }
    val selectedKind = CloudProviderKind.fromId(selectedProviderId) ?: CloudProviderKind.INSTABOX

    var apiKey by rememberSaveable(selectedProviderId) { mutableStateOf("") }
    var apiKeyVisible by remember { mutableStateOf(false) }
    var customBaseUrl by rememberSaveable(selectedProviderId) { mutableStateOf(selectedKind.defaultBaseUrl) }
    var showAdvancedUrl by rememberSaveable { mutableStateOf(false) }

    var newInstanceName by rememberSaveable(selectedProviderId) { mutableStateOf("kairo-dev") }
    var templateOrPlan by rememberSaveable(selectedProviderId) { mutableStateOf(selectedKind.defaultTemplateOrPlan) }
    var regionOrLocation by rememberSaveable(selectedProviderId) { mutableStateOf(selectedKind.defaultRegionOrLocation) }

    var busyAction by remember { mutableStateOf<String?>(null) }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    var sandboxes by remember { mutableStateOf<List<CloudSandboxSummary>>(emptyList()) }
    var latestResult by remember { mutableStateOf<CloudBootstrapResult?>(null) }
    var deletingSandbox by remember { mutableStateOf<CloudSandboxSummary?>(null) }

    // Pre-fill saved Keystore credential when switching providers.
    LaunchedEffect(selectedKind, savedAccounts) {
        val matching = savedAccounts.firstOrNull { it.kind == selectedKind }
        if (matching != null) {
            if (apiKey.isBlank()) apiKey = matching.apiKey
            if (customBaseUrl == selectedKind.defaultBaseUrl) customBaseUrl = matching.baseUrl
        }
    }

    fun buildAccount(): CloudProviderAccount {
        val existing = savedAccounts.firstOrNull { it.kind == selectedKind }
        return CloudProviderAccount(
            id = existing?.id ?: UUID.randomUUID().toString(),
            kind = selectedKind,
            label = selectedKind.displayName,
            apiKey = apiKey.trim(),
            baseUrl = customBaseUrl.trim().ifBlank { selectedKind.defaultBaseUrl },
            updatedAtEpochMs = System.currentTimeMillis(),
        )
    }

    fun refreshList(saveCredentials: Boolean) {
        if (apiKey.isBlank()) {
            errorMessage = "Enter a ${selectedKind.displayName} API key first."
            return
        }
        coroutineScope.launch {
            busyAction = "Loading ${selectedKind.displayName} instances..."
            errorMessage = null
            runCatching {
                val account = buildAccount()
                if (saveCredentials) {
                    repo.upsertCloudAccount(account)
                }
                cloudClient.listSandboxes(account)
            }.onSuccess { list ->
                sandboxes = list
            }.onFailure { err ->
                errorMessage = err.message ?: "${selectedKind.displayName} request failed"
            }
            busyAction = null
        }
    }

    fun createAndConnect() {
        if (apiKey.isBlank()) {
            errorMessage = "Enter a ${selectedKind.displayName} API key first."
            return
        }
        coroutineScope.launch {
            busyAction = "Provisioning ${selectedKind.displayName} server & Kairo Agent..."
            errorMessage = null
            latestResult = null
            runCatching {
                val account = buildAccount()
                repo.upsertCloudAccount(account)
                val outcome = cloudClient.createAndBootstrap(
                    account = account,
                    name = newInstanceName,
                    templateOrPlan = templateOrPlan,
                    regionOrLocation = regionOrLocation,
                )
                latestResult = outcome
                if (outcome.readyForImmediateConnect) {
                    repo.saveAndConnect(outcome.profile)
                } else {
                    repo.saveProfile(outcome.profile)
                }
                outcome
            }.onSuccess { outcome ->
                sandboxes = (listOf(outcome.sandbox) + sandboxes).distinctBy { it.id }
                if (outcome.readyForImmediateConnect) {
                    onConnected()
                }
            }.onFailure { err ->
                errorMessage = err.message ?: "Provisioning failed"
            }
            busyAction = null
        }
    }

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
        contentPadding = PaddingValues(vertical = 12.dp),
    ) {
        item {
            Text(
                "Cloud Sandboxes & VPS APIs",
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                "Create or attach Linux sandboxes via API, bootstrap Kairo Agent automatically, " +
                    "and connect over TLS.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        item {
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                CloudProviderKind.entries.forEach { kind ->
                    val selected = kind == selectedKind
                    FilterChip(
                        selected = selected,
                        onClick = {
                            selectedProviderId = kind.id
                            sandboxes = emptyList()
                            latestResult = null
                            errorMessage = null
                        },
                        label = { Text(kind.displayName) },
                        leadingIcon = if (savedAccounts.any { it.kind == kind }) {
                            {
                                Icon(
                                    Icons.Rounded.Key,
                                    contentDescription = "Saved key",
                                    modifier = Modifier.size(16.dp),
                                )
                            }
                        } else {
                            {
                                Icon(
                                    Icons.Rounded.Cloud,
                                    contentDescription = null,
                                    modifier = Modifier.size(16.dp),
                                )
                            }
                        },
                        modifier = Modifier.defaultMinSize(minHeight = 48.dp),
                    )
                }
            }
        }

        item {
            Card(
                modifier = Modifier.fillMaxWidth(),
                shape = MaterialTheme.shapes.large,
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
            ) {
                Column(
                    modifier = Modifier.padding(12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        selectedKind.displayName,
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Text(
                        selectedKind.subtitle,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )

                    OutlinedTextField(
                        value = apiKey,
                        onValueChange = { apiKey = it },
                        label = { Text("API Key (${selectedKind.apiKeyHint})") },
                        singleLine = true,
                        visualTransformation = if (apiKeyVisible) {
                            VisualTransformation.None
                        } else {
                            PasswordVisualTransformation()
                        },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                        trailingIcon = {
                            IconButton(
                                onClick = { apiKeyVisible = !apiKeyVisible },
                                modifier = Modifier.defaultMinSize(minWidth = 48.dp, minHeight = 48.dp),
                            ) {
                                Icon(
                                    if (apiKeyVisible) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility,
                                    contentDescription = if (apiKeyVisible) "Hide API key" else "Show API key",
                                )
                            }
                        },
                        modifier = Modifier.fillMaxWidth(),
                    )

                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        TextButton(onClick = { showAdvancedUrl = !showAdvancedUrl }) {
                            Text(if (showAdvancedUrl) "Hide custom endpoint" else "Custom endpoint URL")
                        }
                        savedAccounts.firstOrNull { it.kind == selectedKind }?.let { saved ->
                            TextButton(
                                onClick = {
                                    coroutineScope.launch {
                                        repo.deleteCloudAccount(saved.id)
                                        apiKey = ""
                                    }
                                },
                            ) {
                                Text("Forget key")
                            }
                        }
                    }

                    if (showAdvancedUrl) {
                        OutlinedTextField(
                            value = customBaseUrl,
                            onValueChange = { customBaseUrl = it },
                            label = { Text("HTTPS Base URL") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }

                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        FilledTonalButton(
                            onClick = { refreshList(saveCredentials = true) },
                            enabled = busyAction == null,
                            modifier = Modifier
                                .weight(1f)
                                .defaultMinSize(minHeight = 48.dp),
                        ) {
                            Icon(Icons.Rounded.Refresh, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.size(6.dp))
                            Text("List instances")
                        }
                    }
                }
            }
        }

        if (busyAction != null) {
            item {
                Surface(
                    modifier = Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
                    shape = CircleShape,
                    color = MaterialTheme.colorScheme.secondaryContainer,
                    contentColor = MaterialTheme.colorScheme.onSecondaryContainer,
                ) {
                    Row(
                        modifier = Modifier.padding(12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        CircularProgressIndicator(
                            modifier = Modifier.size(20.dp),
                            strokeWidth = 2.dp,
                            color = MaterialTheme.colorScheme.onSecondaryContainer,
                        )
                        Text(
                            busyAction.orEmpty(),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSecondaryContainer,
                        )
                    }
                }
            }
        }

        errorMessage?.let { msg ->
            item {
                Text(
                    text = msg,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }
        }

        latestResult?.let { result ->
            item {
                ElevatedCard(
                    modifier = Modifier.fillMaxWidth(),
                    shape = MaterialTheme.shapes.large,
                    colors = CardDefaults.elevatedCardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerHigh),
                ) {
                    Column(
                        modifier = Modifier.padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Text(
                            text = if (result.readyForImmediateConnect) {
                                "Provisioned & Saved: ${result.profile.name}"
                            } else {
                                "Provisioning Started: ${result.profile.name}"
                            },
                            style = MaterialTheme.typography.titleSmall,
                            fontWeight = FontWeight.SemiBold,
                            color = MaterialTheme.colorScheme.primary,
                        )
                        Text(
                            text = result.profile.endpoint,
                            style = MaterialTheme.typography.labelSmall,
                            fontFamily = FontFamily.Monospace,
                        )
                        if (result.agentLog.isNotBlank()) {
                            Surface(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .heightIn(max = 140.dp),
                                shape = MaterialTheme.shapes.small,
                                color = MaterialTheme.colorScheme.surfaceVariant,
                            ) {
                                SelectionContainer {
                                    Text(
                                        result.agentLog,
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
        }

        if (sandboxes.isNotEmpty()) {
            item {
                Text(
                    "Available ${selectedKind.displayName} Instances (${sandboxes.size})",
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.primary,
                )
            }

            items(sandboxes, key = { "${it.provider.id}:${it.id}" }) { box ->
                Card(
                    modifier = Modifier.fillMaxWidth(),
                    shape = MaterialTheme.shapes.large,
                    colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
                ) {
                    Column(
                        modifier = Modifier.padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    box.name,
                                    style = MaterialTheme.typography.titleSmall,
                                    fontWeight = FontWeight.SemiBold,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                Text(
                                    box.id,
                                    style = MaterialTheme.typography.labelSmall,
                                    fontFamily = FontFamily.Monospace,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                            if (box.specsSummary.isNotBlank()) {
                                Text(
                                    box.specsSummary,
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                        Surface(
                            shape = CircleShape,
                            color = MaterialTheme.colorScheme.secondaryContainer,
                            contentColor = MaterialTheme.colorScheme.onSecondaryContainer,
                        ) {
                            Text(
                                box.state.ifBlank { "Unknown state" },
                                modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                                style = MaterialTheme.typography.labelMedium,
                            )
                        }
                        if (box.publicEndpoint.isNotBlank()) {
                            Text(
                                box.publicEndpoint,
                                style = MaterialTheme.typography.labelSmall,
                                fontFamily = FontFamily.Monospace,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.End,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            TextButton(
                                onClick = { deletingSandbox = box },
                                enabled = busyAction == null,
                                modifier = Modifier
                                    .defaultMinSize(minHeight = 48.dp)
                                    .semantics { contentDescription = "Delete ${box.name}" },
                            ) {
                                Icon(Icons.Rounded.Delete, contentDescription = null, modifier = Modifier.size(16.dp))
                                Text("Delete")
                            }
                            Spacer(Modifier.size(6.dp))
                            FilledTonalButton(
                                onClick = {
                                    coroutineScope.launch {
                                        busyAction = "Bootstrapping ${box.name}..."
                                        errorMessage = null
                                        runCatching {
                                            val account = buildAccount()
                                            repo.upsertCloudAccount(account)
                                            val res = cloudClient.bootstrapAndBuildProfile(account, box)
                                            latestResult = res
                                            if (res.readyForImmediateConnect) {
                                                repo.saveAndConnect(res.profile)
                                            } else {
                                                repo.saveProfile(res.profile)
                                            }
                                            res
                                        }.onSuccess { res ->
                                            if (res.readyForImmediateConnect) onConnected()
                                        }.onFailure { err ->
                                            errorMessage = err.message ?: "Bootstrap failed"
                                        }
                                        busyAction = null
                                    }
                                },
                                enabled = busyAction == null,
                                modifier = Modifier.defaultMinSize(minHeight = 48.dp),
                            ) {
                                Icon(Icons.Rounded.PlayArrow, contentDescription = null, modifier = Modifier.size(16.dp))
                                Text("Connect")
                            }
                        }
                    }
                }
            }
        }

        item {
            HorizontalDivider(modifier = Modifier.padding(vertical = 4.dp))
            Card(
                modifier = Modifier.fillMaxWidth(),
                shape = MaterialTheme.shapes.large,
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
            ) {
                Column(
                    modifier = Modifier.padding(12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        "Launch New ${selectedKind.displayName} Instance",
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                    )

                    OutlinedTextField(
                        value = newInstanceName,
                        onValueChange = { newInstanceName = it },
                        label = { Text("Instance name") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )

                    OutlinedTextField(
                        value = templateOrPlan,
                        onValueChange = { templateOrPlan = it },
                        label = {
                            Text(
                                if (selectedKind.supportsExecBootstrap) "Template / Snapshot" else "Server Plan / Size",
                            )
                        },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )

                    if (selectedKind.templatePresets.isNotEmpty()) {
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            selectedKind.templatePresets.forEach { preset ->
                                FilterChip(
                                    selected = templateOrPlan == preset,
                                    onClick = { templateOrPlan = preset },
                                    label = { Text(preset) },
                                )
                            }
                        }
                    }

                    if (selectedKind.regionPresets.isNotEmpty() || regionOrLocation.isNotBlank()) {
                        OutlinedTextField(
                            value = regionOrLocation,
                            onValueChange = { regionOrLocation = it },
                            label = { Text("Region / Target") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }

                    Button(
                        onClick = ::createAndConnect,
                        enabled = busyAction == null && apiKey.isNotBlank(),
                        modifier = Modifier
                            .fillMaxWidth()
                            .defaultMinSize(minHeight = 48.dp),
                    ) {
                        Icon(Icons.Rounded.Add, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.size(6.dp))
                        Text("Create, Bootstrap & Connect")
                    }
                }
            }
        }
    }

    deletingSandbox?.let { target ->
        AlertDialog(
            onDismissRequest = { deletingSandbox = null },
            title = { Text("Delete ${target.name}?") },
            text = { Text("This terminates ${target.id} on ${selectedKind.displayName}.") },
            confirmButton = {
                Button(
                    onClick = {
                        deletingSandbox = null
                        coroutineScope.launch {
                            busyAction = "Deleting ${target.name}..."
                            errorMessage = null
                            runCatching {
                                cloudClient.deleteSandbox(buildAccount(), target.id)
                            }.onSuccess {
                                sandboxes = sandboxes.filterNot { it.id == target.id }
                            }.onFailure { err ->
                                errorMessage = err.message ?: "Delete failed"
                            }
                            busyAction = null
                        }
                    },
                ) { Text("Delete") }
            },
            dismissButton = {
                TextButton(onClick = { deletingSandbox = null }) { Text("Cancel") }
            },
        )
    }
}
