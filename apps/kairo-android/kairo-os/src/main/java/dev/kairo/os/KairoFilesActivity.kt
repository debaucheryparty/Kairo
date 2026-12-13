package dev.kairo.os

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.provider.DocumentsContract
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.ArrowUpward
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.CloudOff
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.FolderOpen
import androidx.compose.material.icons.rounded.InsertDriveFile
import androidx.compose.material.icons.rounded.Link
import androidx.compose.material.icons.rounded.OpenInNew
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Save
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.SwapVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.kairo.mobile.core.ConnectionState
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.ui.theme.KairoTheme
import kotlinx.coroutines.launch
import uniffi.kairo_client_ffi.FfiFileEntry
import uniffi.kairo_client_ffi.FfiFsScope
import java.text.DateFormat
import java.util.Date
import java.util.Locale

/**
 * Material 3 remote file browser modeled on AOSP DocumentsUI, backed by
 * [KairoRepository] and integrated with [KairoDocumentsProvider].
 */
class KairoFilesActivity : ComponentActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        KairoOsSession.initialize(this)
        val repo = KairoOsSession.repo(this)
        val initialScope = intent.getStringExtra(EXTRA_SCOPE)
            ?.let { raw -> FfiFsScope.entries.firstOrNull { it.name == raw } }
            ?: FfiFsScope.SESSION

        setContent {
            KairoTheme {
                KairoFilesScreen(
                    repo = repo,
                    initialScope = initialScope,
                    onBack = { finish() },
                )
            }
        }
    }

    companion object {
        const val EXTRA_SCOPE = "dev.kairo.os.EXTRA_SCOPE"

        fun createIntent(context: Context, initialScope: FfiFsScope = FfiFsScope.SESSION): Intent =
            Intent(context, KairoFilesActivity::class.java).apply {
                putExtra(EXTRA_SCOPE, initialScope.name)
                if (context !is Activity) {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
            }
    }
}

private enum class FileSortMode(val label: String) {
    NAME_ASC("Name (A–Z)"),
    NAME_DESC("Name (Z–A)"),
    MODIFIED_DESC("Newest first"),
    SIZE_DESC("Largest first"),
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun KairoFilesScreen(
    repo: KairoRepository,
    initialScope: FfiFsScope,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val coroutineScope = rememberCoroutineScope()
    val connectionState by repo.connectionState.collectAsStateWithLifecycle()
    val isConnected = connectionState is ConnectionState.Connected

    val snackbarHostState = remember { SnackbarHostState() }
    val searchFocusRequester = remember { FocusRequester() }

    var fsScope by rememberSaveable { mutableStateOf(initialScope) }
    var currentPath by rememberSaveable { mutableStateOf(scopeRootPath(initialScope)) }
    var entries by remember { mutableStateOf<List<FfiFileEntry>>(emptyList()) }
    var loading by remember { mutableStateOf(false) }
    var errorMessage by remember { mutableStateOf<String?>(null) }

    var searchExpanded by rememberSaveable { mutableStateOf(false) }
    var searchQuery by rememberSaveable { mutableStateOf("") }
    var sortMode by rememberSaveable { mutableStateOf(FileSortMode.NAME_ASC) }
    var sortMenuExpanded by remember { mutableStateOf(false) }

    var showCreateDialog by remember { mutableStateOf(false) }
    var deleteTarget by remember { mutableStateOf<FfiFileEntry?>(null) }
    var viewTarget by remember { mutableStateOf<FfiFileEntry?>(null) }

    val canNavigateUp = currentPath != scopeRootPath(fsScope)

    BackHandler(enabled = canNavigateUp) {
        currentPath = navigateParentPath(fsScope, currentPath)
    }

    fun reload() {
        if (!isConnected) {
            entries = emptyList()
            return
        }
        coroutineScope.launch {
            loading = true
            errorMessage = null
            runCatching { repo.fsList(fsScope, currentPath) }
                .onSuccess { list -> entries = list }
                .onFailure { errorMessage = it.shortMessage() }
            loading = false
        }
    }

    LaunchedEffect(isConnected, fsScope, currentPath) {
        reload()
    }

    val displayedEntries = remember(entries, searchQuery, sortMode) {
        val query = searchQuery.trim()
        val filtered = if (query.isEmpty()) {
            entries
        } else {
            entries.filter { it.name.contains(query, ignoreCase = true) }
        }
        val baseComparator = compareByDescending<FfiFileEntry> { it.fileType == "directory" }
        val sortedComparator = when (sortMode) {
            FileSortMode.NAME_ASC -> baseComparator.thenBy { it.name.lowercase(Locale.ROOT) }
            FileSortMode.NAME_DESC -> baseComparator.thenByDescending { it.name.lowercase(Locale.ROOT) }
            FileSortMode.MODIFIED_DESC -> baseComparator
                .thenByDescending { it.modifiedAt }
                .thenBy { it.name.lowercase(Locale.ROOT) }
            FileSortMode.SIZE_DESC -> baseComparator
                .thenByDescending { it.size }
                .thenBy { it.name.lowercase(Locale.ROOT) }
        }
        filtered.sortedWith(sortedComparator)
    }

    Scaffold(
        snackbarHost = { SnackbarHost(hostState = snackbarHostState) },
        topBar = {
            TopAppBar(
                title = {
                    Column {
                        Text(
                            text = "Kairo Files",
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        val subtitle = when (val state = connectionState) {
                            is ConnectionState.Connected -> "${state.profile.name} · ${fsScope.label()}"
                            is ConnectionState.Connecting -> "Connecting to ${state.hostName}…"
                            is ConnectionState.Error -> "Disconnected (${state.message})"
                            ConnectionState.Disconnected -> "Not connected"
                        }
                        Text(
                            text = subtitle,
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(
                            imageVector = Icons.AutoMirrored.Rounded.ArrowBack,
                            contentDescription = "Back",
                        )
                    }
                },
                actions = {
                    if (isConnected) {
                        IconButton(
                            onClick = { currentPath = navigateParentPath(fsScope, currentPath) },
                            enabled = canNavigateUp,
                        ) {
                            Icon(Icons.Rounded.ArrowUpward, contentDescription = "Up one level")
                        }
                        IconButton(
                            onClick = {
                                searchExpanded = !searchExpanded
                                if (!searchExpanded) searchQuery = ""
                            },
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.Search,
                                contentDescription = "Filter files",
                                tint = if (searchExpanded) {
                                    MaterialTheme.colorScheme.primary
                                } else {
                                    MaterialTheme.colorScheme.onSurfaceVariant
                                },
                            )
                        }
                        Box {
                            IconButton(onClick = { sortMenuExpanded = true }) {
                                Icon(Icons.Rounded.SwapVert, contentDescription = "Sort")
                            }
                            DropdownMenu(
                                expanded = sortMenuExpanded,
                                onDismissRequest = { sortMenuExpanded = false },
                            ) {
                                FileSortMode.entries.forEach { mode ->
                                    DropdownMenuItem(
                                        text = {
                                            Text(
                                                text = mode.label,
                                                fontWeight = if (mode == sortMode) {
                                                    FontWeight.SemiBold
                                                } else {
                                                    FontWeight.Normal
                                                },
                                                color = if (mode == sortMode) {
                                                    MaterialTheme.colorScheme.primary
                                                } else {
                                                    MaterialTheme.colorScheme.onSurface
                                                },
                                            )
                                        },
                                        onClick = {
                                            sortMode = mode
                                            sortMenuExpanded = false
                                        },
                                    )
                                }
                            }
                        }
                        IconButton(onClick = { reload() }, enabled = !loading) {
                            Icon(Icons.Rounded.Refresh, contentDescription = "Refresh")
                        }
                    }
                },
            )
        },
        floatingActionButton = {
            if (isConnected) {
                ExtendedFloatingActionButton(
                    onClick = { showCreateDialog = true },
                    icon = { Icon(Icons.Rounded.Add, contentDescription = null) },
                    text = { Text("New file") },
                )
            }
        },
    ) { padding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding),
        ) {
            if (!isConnected) {
                DisconnectedFilesState(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxWidth(),
                    connectionState = connectionState,
                    onOpenGateway = { KairoAppsBridge.openGateway(context) },
                )
            } else {
                DocumentsHeaderStrip(
                    selectedScope = fsScope,
                    currentPath = currentPath,
                    onSelectScope = { nextScope ->
                        if (nextScope != fsScope) {
                            fsScope = nextScope
                            currentPath = scopeRootPath(nextScope)
                            entries = emptyList()
                            searchQuery = ""
                        }
                    },
                    onNavigateBreadcrumb = { currentPath = it },
                    onOpenAndroidFiles = {
                        val launchError = launchAndroidFiles(context, fsScope, currentPath)
                        if (launchError != null) {
                            errorMessage = launchError
                        }
                    },
                )

                // P3.6: reveal → focus the filter box so the keyboard opens ready to type.
                LaunchedEffect(searchExpanded) {
                    if (searchExpanded) {
                        searchFocusRequester.requestFocus()
                    }
                }

                AnimatedVisibility(visible = searchExpanded) {
                    OutlinedTextField(
                        value = searchQuery,
                        onValueChange = { searchQuery = it },
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 12.dp, vertical = 6.dp)
                            .focusRequester(searchFocusRequester),
                        placeholder = { Text("Filter in ${currentPath.ifBlank { "/" }}") },
                        leadingIcon = { Icon(Icons.Rounded.Search, contentDescription = null) },
                        trailingIcon = {
                            if (searchQuery.isNotEmpty()) {
                                IconButton(onClick = { searchQuery = "" }) {
                                    Icon(Icons.Rounded.Close, contentDescription = "Clear filter")
                                }
                            }
                        },
                        singleLine = true,
                    )
                }

                errorMessage?.let { msg ->
                    Surface(
                        color = MaterialTheme.colorScheme.errorContainer,
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 12.dp, vertical = 4.dp)
                            .semantics(mergeDescendants = true) {
                                liveRegion = LiveRegionMode.Polite
                            },
                        shape = MaterialTheme.shapes.small,
                    ) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 12.dp, vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            // R6.8: icon + text, never color alone.
                            Icon(
                                imageVector = Icons.Rounded.ErrorOutline,
                                contentDescription = null,
                                tint = MaterialTheme.colorScheme.onErrorContainer,
                                modifier = Modifier.size(18.dp),
                            )
                            Spacer(Modifier.width(8.dp))
                            Text(
                                text = msg,
                                color = MaterialTheme.colorScheme.onErrorContainer,
                                style = MaterialTheme.typography.bodySmall,
                                modifier = Modifier.weight(1f),
                            )
                            TextButton(onClick = { errorMessage = null }) {
                                Text("Dismiss")
                            }
                        }
                    }
                }

                Box(modifier = Modifier.weight(1f)) {
                    // M11: never stack the "empty directory" panel under a live error banner.
                    if (displayedEntries.isEmpty() && !loading && errorMessage == null) {
                        EmptyFilesDirectory(
                            scope = fsScope,
                            path = currentPath,
                            filtered = searchQuery.isNotBlank(),
                            onClearFilter = { searchQuery = "" },
                        )
                    } else {
                        LazyColumn(
                            modifier = Modifier.fillMaxSize(),
                            contentPadding = PaddingValues(
                                start = 12.dp,
                                end = 12.dp,
                                top = 6.dp,
                                bottom = 88.dp,
                            ),
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            items(
                                items = displayedEntries,
                                key = { entry -> "${entry.fileType}:${entry.name}" },
                            ) { entry ->
                                DocumentsListRow(
                                    entry = entry,
                                    onClick = {
                                        if (entry.fileType == "directory") {
                                            currentPath = joinFsPath(fsScope, currentPath, entry.name)
                                            searchQuery = ""
                                        } else {
                                            viewTarget = entry
                                        }
                                    },
                                    onDelete = { deleteTarget = entry },
                                )
                            }
                        }
                    }

                    if (loading) {
                        CircularProgressIndicator(
                            modifier = Modifier
                                .align(Alignment.Center)
                                .size(30.dp),
                            strokeWidth = 2.5.dp,
                        )
                    }
                }
            }
        }
    }

    if (showCreateDialog) {
        CreateFileDialog(
            scope = fsScope,
            directory = currentPath,
            onDismiss = { showCreateDialog = false },
            onCreate = { name ->
                showCreateDialog = false
                if (entries.any { it.name == name }) {
                    errorMessage = "$name already exists in this directory."
                } else {
                    val targetPath = joinFsPath(fsScope, currentPath, name)
                    coroutineScope.launch {
                        loading = true
                        runCatching {
                            repo.fsWrite(
                                scope = fsScope,
                                path = targetPath,
                                content = ByteArray(0),
                                expectedRevision = "",
                            )
                        }.onSuccess {
                            coroutineScope.launch {
                                snackbarHostState.showSnackbar(
                                    message = "Created $name",
                                    duration = SnackbarDuration.Short,
                                )
                            }
                            reload()
                        }.onFailure {
                            errorMessage = it.shortMessage()
                        }
                        loading = false
                    }
                }
            },
        )
    }

    deleteTarget?.let { target ->
        AlertDialog(
            onDismissRequest = { deleteTarget = null },
            icon = {
                Icon(
                    imageVector = Icons.Rounded.Delete,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.error,
                )
            },
            title = { Text("Delete ${target.name}?") },
            text = {
                Text(
                    "This permanently deletes the ${target.fileType} from the ${fsScope.label().lowercase(Locale.ROOT)} root.",
                )
            },
            confirmButton = {
                // R5.12: destructive confirmation uses a text button, tinted with the error role.
                TextButton(
                    onClick = {
                        deleteTarget = null
                        coroutineScope.launch {
                            loading = true
                            val targetPath = joinFsPath(fsScope, currentPath, target.name)
                            runCatching { repo.fsDelete(fsScope, targetPath) }
                                .onSuccess {
                                    coroutineScope.launch {
                                        snackbarHostState.showSnackbar(
                                            message = "Deleted ${target.name}",
                                            duration = SnackbarDuration.Short,
                                        )
                                    }
                                }
                                .onFailure { errorMessage = it.shortMessage() }
                            reload()
                            loading = false
                        }
                    },
                ) {
                    Text("Delete", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = {
                TextButton(onClick = { deleteTarget = null }) { Text("Cancel") }
            },
        )
    }

    viewTarget?.let { target ->
        FileEditorDialog(
            repo = repo,
            scope = fsScope,
            directoryPath = currentPath,
            entry = target,
            onDismiss = {
                viewTarget = null
                reload()
            },
        )
    }
}

private fun launchAndroidFiles(
    context: Context,
    scope: FfiFsScope,
    currentPath: String,
): String? {
    val authority = KairoDocumentsProvider.authority(context)
    val rootUri = DocumentsContract.buildRootUri(
        authority,
        KairoDocumentsProvider.rootId(scope),
    )
    val docUri = DocumentsContract.buildDocumentUri(
        authority,
        KairoDocumentsProvider.buildDocumentId(scope, currentPath),
    )

    val viewRootIntent = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(rootUri, DocumentsContract.Root.MIME_TYPE_ITEM)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        if (context !is Activity) addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
    try {
        context.startActivity(viewRootIntent)
        return null
    } catch (_: ActivityNotFoundException) {
        // Fallback to ACTION_OPEN_DOCUMENT pre-positioned on the active SAF document.
    }

    val openDocIntent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
        addCategory(Intent.CATEGORY_OPENABLE)
        type = "*/*"
        putExtra(DocumentsContract.EXTRA_INITIAL_URI, docUri)
        if (context !is Activity) addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
    return try {
        context.startActivity(openDocIntent)
        null
    } catch (_: ActivityNotFoundException) {
        "No Android Files / DocumentsUI app is available on this device."
    }
}

@Composable
private fun DisconnectedFilesState(
    modifier: Modifier = Modifier,
    connectionState: ConnectionState,
    onOpenGateway: () -> Unit,
) {
    Box(
        modifier = modifier.padding(24.dp),
        contentAlignment = Alignment.Center,
    ) {
        Surface(
            shape = MaterialTheme.shapes.large,
            tonalElevation = 2.dp,
            border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(
                modifier = Modifier.padding(24.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Icon(
                    imageVector = Icons.Rounded.CloudOff,
                    contentDescription = null,
                    modifier = Modifier.size(40.dp),
                    tint = MaterialTheme.colorScheme.primary,
                )
                Text(
                    text = "Linux Host Disconnected",
                    style = MaterialTheme.typography.titleMedium,
                )
                val description = when (connectionState) {
                    is ConnectionState.Error -> "Session error: ${connectionState.message}"
                    is ConnectionState.Connecting -> "Connecting to ${connectionState.hostName}…"
                    else -> "Connect to a Linux host in Kairo Gateway to browse Session, Managed, and Host files."
                }
                Text(
                    text = description,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Button(onClick = onOpenGateway) {
                    Text("Open Kairo Gateway")
                }
            }
        }
    }
}

@Composable
private fun DocumentsHeaderStrip(
    selectedScope: FfiFsScope,
    currentPath: String,
    onSelectScope: (FfiFsScope) -> Unit,
    onNavigateBreadcrumb: (String) -> Unit,
    onOpenAndroidFiles: () -> Unit,
) {
    Surface(
        tonalElevation = 1.dp,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                FfiFsScope.entries.forEach { scope ->
                    FilterChip(
                        selected = scope == selectedScope,
                        onClick = { onSelectScope(scope) },
                        label = { Text(scope.label()) },
                    )
                }
                Spacer(Modifier.width(4.dp))
                AssistChip(
                    onClick = onOpenAndroidFiles,
                    label = { Text("Open in Android Files") },
                    leadingIcon = {
                        Icon(
                            imageVector = Icons.Rounded.OpenInNew,
                            contentDescription = null,
                            modifier = Modifier.size(16.dp),
                        )
                    },
                )
            }

            val crumbs = buildBreadcrumbs(selectedScope, currentPath)
            Surface(
                shape = MaterialTheme.shapes.small,
                color = MaterialTheme.colorScheme.surfaceContainerLow,
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(
                    modifier = Modifier
                        .horizontalScroll(rememberScrollState())
                        .padding(horizontal = 6.dp, vertical = 0.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    crumbs.forEachIndexed { index, (targetPath, label) ->
                        if (index > 0) {
                            Icon(
                                imageVector = Icons.Rounded.ChevronRight,
                                contentDescription = null,
                                modifier = Modifier
                                    .padding(horizontal = 2.dp)
                                    .size(16.dp),
                                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        val isLast = index == crumbs.lastIndex
                        // R6.5: breadcrumb segments keep a 48dp touch target.
                        Box(
                            modifier = Modifier
                                .sizeIn(minWidth = 48.dp, minHeight = 48.dp)
                                .clip(MaterialTheme.shapes.extraSmall)
                                .clickable { onNavigateBreadcrumb(targetPath) }
                                .padding(horizontal = 6.dp, vertical = 4.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                text = label,
                                style = MaterialTheme.typography.labelLarge,
                                fontFamily = if (index == 0) FontFamily.Default else FontFamily.Monospace,
                                fontWeight = if (isLast) FontWeight.SemiBold else FontWeight.Normal,
                                color = if (isLast) {
                                    MaterialTheme.colorScheme.primary
                                } else {
                                    MaterialTheme.colorScheme.onSurfaceVariant
                                },
                                maxLines = 1,
                            )
                        }
                    }
                }
            }
        }
    }
    HorizontalDivider()
}

@Composable
private fun DocumentsListRow(
    entry: FfiFileEntry,
    onClick: () -> Unit,
    onDelete: () -> Unit,
) {
    val isDir = entry.fileType == "directory"
    val isSymlink = entry.fileType == "symlink"
    val badgeBg = when {
        isDir -> MaterialTheme.colorScheme.primaryContainer
        isSymlink -> MaterialTheme.colorScheme.tertiaryContainer
        else -> MaterialTheme.colorScheme.surfaceContainerHigh
    }
    val badgeTint = when {
        isDir -> MaterialTheme.colorScheme.onPrimaryContainer
        isSymlink -> MaterialTheme.colorScheme.onTertiaryContainer
        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }

    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        color = MaterialTheme.colorScheme.surfaceContainerLow,
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // R6.3: name, type, size and timestamp read as one TalkBack node; the trailing
            // delete icon button stays a separate, independently focusable action.
            Row(
                modifier = Modifier
                    .weight(1f)
                    .heightIn(min = 56.dp)
                    .clip(MaterialTheme.shapes.medium)
                    .clickable(
                        onClickLabel = if (isDir) "Open folder" else "Open file",
                        onClick = onClick,
                    )
                    .semantics(mergeDescendants = true) {}
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(
                    modifier = Modifier
                        .size(40.dp)
                        .clip(CircleShape)
                        .background(badgeBg),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = when {
                            isDir -> Icons.Rounded.Folder
                            isSymlink -> Icons.Rounded.Link
                            else -> Icons.Rounded.InsertDriveFile
                        },
                        contentDescription = fileTypeDescription(entry),
                        tint = badgeTint,
                        modifier = Modifier.size(20.dp),
                    )
                }
                Spacer(Modifier.width(12.dp))
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = entry.name,
                        style = MaterialTheme.typography.bodyLarge,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        text = formatEntrySubtitle(entry),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        fontFamily = FontFamily.Monospace,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            IconButton(onClick = onDelete) {
                Icon(
                    imageVector = Icons.Rounded.Delete,
                    contentDescription = "Delete ${entry.name}",
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.size(18.dp),
                )
            }
        }
    }
}

@Composable
private fun EmptyFilesDirectory(
    scope: FfiFsScope,
    path: String,
    filtered: Boolean,
    onClearFilter: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Icon(
            imageVector = Icons.Rounded.FolderOpen,
            contentDescription = null,
            modifier = Modifier.size(44.dp),
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.height(10.dp))
        Text(
            text = if (filtered) "No matching files" else "Empty directory",
            style = MaterialTheme.typography.titleMedium,
        )
        Spacer(Modifier.height(4.dp))
        Text(
            text = "${scope.label()}:${path.ifBlank { "/" }}",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            fontFamily = FontFamily.Monospace,
        )
        if (filtered) {
            Spacer(Modifier.height(12.dp))
            OutlinedButton(onClick = onClearFilter) {
                Text("Clear filter")
            }
        }
    }
}

@Composable
private fun CreateFileDialog(
    scope: FfiFsScope,
    directory: String,
    onDismiss: () -> Unit,
    onCreate: (String) -> Unit,
) {
    var name by remember { mutableStateOf("") }
    var validationError by remember { mutableStateOf<String?>(null) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Create file") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    text = "${scope.label()}:${directory.ifBlank { "/" }}",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    fontFamily = FontFamily.Monospace,
                )
                OutlinedTextField(
                    value = name,
                    onValueChange = {
                        name = it
                        validationError = null
                    },
                    label = { Text("File name") },
                    placeholder = { Text("notes.txt") },
                    singleLine = true,
                )
                validationError?.let {
                    Text(
                        text = it,
                        color = MaterialTheme.colorScheme.error,
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        },
        confirmButton = {
            Button(
                onClick = {
                    val candidate = name.trim()
                    when {
                        candidate.isEmpty() -> validationError = "A file name is required."
                        candidate.contains('/') || candidate.contains('\\') ->
                            validationError = "File names cannot contain path separators."
                        candidate == "." || candidate == ".." ->
                            validationError = "That name is not allowed."
                        else -> onCreate(candidate)
                    }
                },
            ) {
                Text("Create")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}

@Composable
private fun FileEditorDialog(
    repo: KairoRepository,
    scope: FfiFsScope,
    directoryPath: String,
    entry: FfiFileEntry,
    onDismiss: () -> Unit,
) {
    val coroutineScope = rememberCoroutineScope()
    val filePath = remember(scope, directoryPath, entry) {
        val raw = entry.path.ifBlank { entry.name }
        if (raw.contains('/')) raw else joinFsPath(scope, directoryPath, raw)
    }

    var content by remember { mutableStateOf("") }
    var revision by remember { mutableStateOf(entry.revision) }
    var loading by remember { mutableStateOf(true) }
    var saving by remember { mutableStateOf(false) }
    var isBinary by remember { mutableStateOf(false) }
    var statusMessage by remember { mutableStateOf<String?>(null) }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    var dirty by remember { mutableStateOf(false) }
    var showDiscardConfirm by remember { mutableStateOf(false) }

    // H4: never drop unsaved edits silently — route every dismiss path past the guard.
    fun requestDismiss() {
        if (dirty && !loading) {
            showDiscardConfirm = true
        } else {
            onDismiss()
        }
    }

    fun readFile() {
        coroutineScope.launch {
            loading = true
            errorMessage = null
            statusMessage = null
            runCatching { repo.fsRead(scope, filePath) }
                .onSuccess { result ->
                    isBinary = result.content.any { it == 0.toByte() }
                    content = if (isBinary) {
                        "<binary file: ${result.totalSize} bytes>"
                    } else {
                        result.content.toString(Charsets.UTF_8)
                    }
                    revision = result.revision
                    dirty = false
                }
                .onFailure {
                    errorMessage = it.shortMessage()
                }
            loading = false
        }
    }

    LaunchedEffect(filePath) {
        readFile()
    }

    fun save() {
        coroutineScope.launch {
            saving = true
            errorMessage = null
            statusMessage = null
            runCatching {
                repo.fsWrite(
                    scope = scope,
                    path = filePath,
                    content = content.encodeToByteArray(),
                    expectedRevision = revision,
                )
            }.onSuccess { result ->
                revision = result.revision
                dirty = false
                statusMessage = "Saved ${result.bytesWritten} B · rev ${result.revision.take(12)}"
            }.onFailure {
                errorMessage = "Save failed: ${it.shortMessage()} (reload if modified remotely)"
            }
            saving = false
        }
    }

    Dialog(
        onDismissRequest = { requestDismiss() },
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Surface(
            modifier = Modifier
                // H4: reserve the IME inset first so the dialog shrinks above the keyboard
                // and the Reload/Save row never hides underneath it.
                .imePadding()
                .fillMaxWidth(0.95f)
                .fillMaxHeight(0.88f),
            shape = MaterialTheme.shapes.large,
            tonalElevation = 6.dp,
        ) {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = entry.name,
                            style = MaterialTheme.typography.titleMedium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            text = "${scope.label()}:$filePath",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            fontFamily = FontFamily.Monospace,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    IconButton(onClick = { requestDismiss() }) {
                        Icon(Icons.Rounded.Close, contentDescription = "Close")
                    }
                }

                if (loading) {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .weight(1f),
                        contentAlignment = Alignment.Center,
                    ) {
                        CircularProgressIndicator()
                    }
                } else if (isBinary) {
                    Surface(
                        modifier = Modifier
                            .fillMaxWidth()
                            .weight(1f),
                        shape = MaterialTheme.shapes.small,
                        tonalElevation = 1.dp,
                    ) {
                        SelectionContainer {
                            Text(
                                text = content,
                                modifier = Modifier.padding(12.dp),
                                fontFamily = FontFamily.Monospace,
                                fontSize = 12.sp,
                            )
                        }
                    }
                } else {
                    OutlinedTextField(
                        value = content,
                        onValueChange = {
                            content = it
                            dirty = true
                        },
                        modifier = Modifier
                            .fillMaxWidth()
                            .weight(1f),
                        textStyle = MaterialTheme.typography.bodySmall.copy(
                            fontFamily = FontFamily.Monospace,
                            fontSize = 13.sp,
                        ),
                    )
                }

                statusMessage?.let {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(
                            imageVector = Icons.Rounded.CheckCircle,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.size(16.dp),
                        )
                        Spacer(Modifier.width(6.dp))
                        Text(
                            text = it,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.primary,
                        )
                    }
                }
                errorMessage?.let {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        // R6.8: status is never conveyed by color alone.
                        Icon(
                            imageVector = Icons.Rounded.ErrorOutline,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.error,
                            modifier = Modifier.size(16.dp),
                        )
                        Spacer(Modifier.width(6.dp))
                        Text(
                            text = it,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                }

                HorizontalDivider()
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        text = "rev ${revision.take(16).ifBlank { "—" }}",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        fontFamily = FontFamily.Monospace,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedButton(
                        onClick = { readFile() },
                        enabled = !loading && !saving,
                    ) {
                        Text("Reload")
                    }
                    FilledTonalButton(
                        onClick = { save() },
                        enabled = !loading && !saving && !isBinary && dirty,
                    ) {
                        if (saving) {
                            CircularProgressIndicator(
                                modifier = Modifier.size(16.dp),
                                strokeWidth = 2.dp,
                            )
                        } else {
                            Icon(
                                imageVector = Icons.Rounded.Save,
                                contentDescription = null,
                                modifier = Modifier.size(18.dp),
                            )
                        }
                        Spacer(Modifier.width(6.dp))
                        Text("Save")
                    }
                }
            }
        }
    }

    if (showDiscardConfirm) {
        AlertDialog(
            onDismissRequest = { showDiscardConfirm = false },
            icon = {
                Icon(
                    imageVector = Icons.Rounded.ErrorOutline,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.error,
                )
            },
            title = { Text("Discard unsaved changes?") },
            text = {
                Text(
                    "\"${entry.name}\" has edits that were not saved to the host. " +
                        "Closing now discards them.",
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        showDiscardConfirm = false
                        onDismiss()
                    },
                ) {
                    Text("Discard", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = {
                TextButton(onClick = { showDiscardConfirm = false }) { Text("Keep editing") }
            },
        )
    }
}

private fun FfiFsScope.label(): String = when (this) {
    FfiFsScope.SESSION -> "Session"
    FfiFsScope.MANAGED -> "Managed"
    FfiFsScope.HOST -> "Host"
}

private fun scopeRootPath(scope: FfiFsScope): String = when (scope) {
    FfiFsScope.HOST -> "/"
    FfiFsScope.SESSION, FfiFsScope.MANAGED -> ""
}

private fun joinFsPath(scope: FfiFsScope, base: String, name: String): String {
    val cleanName = name.trim('/')
    if (cleanName.isEmpty()) return base
    return when {
        base.isBlank() -> if (scope == FfiFsScope.HOST) "/$cleanName" else cleanName
        base == "/" -> "/$cleanName"
        else -> "${base.trimEnd('/')}/$cleanName"
    }
}

private fun navigateParentPath(scope: FfiFsScope, path: String): String {
    val trimmed = path.trimEnd('/')
    if (trimmed.isEmpty()) return scopeRootPath(scope)
    val lastSlash = trimmed.lastIndexOf('/')
    return when {
        lastSlash < 0 -> scopeRootPath(scope)
        lastSlash == 0 -> "/"
        else -> trimmed.substring(0, lastSlash)
    }
}

private fun buildBreadcrumbs(scope: FfiFsScope, path: String): List<Pair<String, String>> {
    val root = scopeRootPath(scope)
    val crumbs = mutableListOf(root to scope.label())
    val segments = path.split('/').filter { it.isNotBlank() }
    var current = root
    segments.forEach { segment ->
        current = joinFsPath(scope, current, segment)
        crumbs += current to segment
    }
    return crumbs
}

private fun formatEntrySubtitle(entry: FfiFileEntry): String {
    val size = if (entry.fileType == "directory") "Folder" else formatSizeBytes(entry.size)
    val modified = if (entry.modifiedAt > 0L) {
        // P3.4: reuse a single formatter instead of building one per visible row.
        EntryModifiedDateFormat.format(Date(entry.modifiedAt * 1000L))
    } else {
        "—"
    }
    val rev = entry.revision.take(8).ifBlank { "—" }
    return "$size · $modified · $rev"
}

private fun fileTypeDescription(entry: FfiFileEntry): String = when (entry.fileType) {
    "directory" -> "Folder"
    "symlink" -> "Symlink"
    else -> "File"
}

/** Cached for the list rows; touched only from the main-thread Compose composition. */
private val EntryModifiedDateFormat: DateFormat =
    DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.SHORT)

private fun formatSizeBytes(bytes: ULong): String {
    if (bytes < 1024uL) return "$bytes B"
    val units = listOf("KiB", "MiB", "GiB", "TiB")
    var value = bytes.toDouble() / 1024.0
    var unitIndex = 0
    while (value >= 1024.0 && unitIndex < units.lastIndex) {
        value /= 1024.0
        unitIndex++
    }
    return String.format(Locale.US, "%.1f %s", value, units[unitIndex])
}

private fun Throwable.shortMessage(): String =
    message?.takeIf { it.isNotBlank() } ?: (this::class.simpleName ?: "Unexpected error")
