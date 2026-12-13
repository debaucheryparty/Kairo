package dev.kairo.mobile.ui.files

import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.ArrowUpward
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.FolderOpen
import androidx.compose.material.icons.rounded.InsertDriveFile
import androidx.compose.material.icons.rounded.Link
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Save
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.ui.theme.FrostedPanel
import dev.kairo.mobile.ui.theme.ShellTopBar
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.launch
import uniffi.kairo_client_ffi.FfiFileEntry
import uniffi.kairo_client_ffi.FfiFsScope

/**
 * Remote file browser for the session sandbox, managed userspace and host
 * filesystem. Edits carry the revision returned by the read so the agent can
 * reject concurrent modifications instead of silently overwriting them.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FilesScreen(repo: KairoRepository, onBack: () -> Unit) {
    val coroutineScope = rememberCoroutineScope()
    val connectionState by repo.connectionState.collectAsStateWithLifecycle()

    var fsScope by remember { mutableStateOf(FfiFsScope.SESSION) }
    var path by rememberSaveable { mutableStateOf("") }
    var entries by remember { mutableStateOf<List<FfiFileEntry>>(emptyList()) }
    var loading by remember { mutableStateOf(false) }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    var showCreateDialog by remember { mutableStateOf(false) }
    var deleteTarget by remember { mutableStateOf<FfiFileEntry?>(null) }
    var viewTarget by remember { mutableStateOf<FfiFileEntry?>(null) }

    fun report(failure: Throwable) {
        errorMessage = failure.shortMessage()
    }

    fun reload() {
        coroutineScope.launch {
            loading = true
            errorMessage = null
            runCatching { repo.fsList(fsScope, path) }
                .onSuccess { list ->
                    entries = list.sortedWith(
                        compareByDescending<FfiFileEntry> { it.fileType == "directory" }
                            .thenBy { it.name.lowercase() },
                    )
                }
                .onFailure(::report)
            loading = false
        }
    }

    LaunchedEffect(fsScope, path) {
        reload()
    }

    Scaffold(
        containerColor = Color.Transparent,
        topBar = {
            ShellTopBar(
                title = "Files",
                onBack = onBack,
                actions = {
                    IconButton(
                        onClick = { path = parentPath(path) },
                        enabled = path != rootPath(fsScope),
                    ) {
                        Icon(Icons.Rounded.ArrowUpward, contentDescription = "Up one level")
                    }
                    IconButton(onClick = { reload() }) {
                        Icon(Icons.Rounded.Refresh, contentDescription = "Refresh")
                    }
                    IconButton(onClick = { showCreateDialog = true }) {
                        Icon(Icons.Rounded.Add, contentDescription = "Create file")
                    }
                },
            )
        },
    ) { padding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
                .padding(horizontal = 12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            ScopeRow(
                selected = fsScope,
                onSelect = { selected ->
                    if (selected != fsScope) {
                        fsScope = selected
                        path = rootPath(selected)
                        entries = emptyList()
                    }
                },
            )

            BreadcrumbBar(
                scope = fsScope,
                path = path,
                onNavigate = { path = it },
            )

            if (connectionState !is dev.kairo.mobile.core.ConnectionState.Connected) {
                Text(
                    "Not connected — file operations require an active session.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }

            errorMessage?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            }

            Box(modifier = Modifier.weight(1f)) {
                if (entries.isEmpty() && !loading) {
                    EmptyDirectory(scope = fsScope, path = path)
                } else {
                    LazyColumn(
                        modifier = Modifier.fillMaxSize(),
                    ) {
                        itemsIndexed(entries, key = { _, entry -> "${entry.fileType}:${entry.name}" }) { index, entry ->
                            FileRow(
                                entry = entry,
                                first = index == 0,
                                last = index == entries.lastIndex,
                                onClick = {
                                    if (entry.fileType == "directory") {
                                        path = joinPath(path, entry.name)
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
                            .size(28.dp),
                        strokeWidth = 2.dp,
                    )
                }
            }
        }
    }

    if (showCreateDialog) {
        CreateFileDialog(
            directory = path,
            onDismiss = { showCreateDialog = false },
            onCreate = { name ->
                showCreateDialog = false
                if (entries.any { it.name == name }) {
                    errorMessage = "$name already exists in this directory."
                } else {
                    val targetPath = joinPath(path, name)
                    coroutineScope.launch {
                        loading = true
                        runCatching {
                            repo.fsWrite(fsScope, targetPath, ByteArray(0), expectedRevision = "")
                        }.onSuccess {
                            reload()
                        }.onFailure(::report)
                        loading = false
                    }
                }
            },
        )
    }

    deleteTarget?.let { target ->
        AlertDialog(
            onDismissRequest = { deleteTarget = null },
            title = { Text("Delete ${target.name}?") },
            text = {
                Text(
                    "This permanently removes the ${target.fileType} from the " +
                        "${fsScope.displayName().lowercase()} scope.",
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        deleteTarget = null
                        coroutineScope.launch {
                            loading = true
                            runCatching { repo.fsDelete(fsScope, joinPath(path, target.name)) }
                                .onFailure(::report)
                            reload()
                            loading = false
                        }
                    },
                ) {
                    Text("Delete")
                }
            },
            dismissButton = {
                TextButton(onClick = { deleteTarget = null }) { Text("Cancel") }
            },
        )
    }

    viewTarget?.let { target ->
        FileViewerDialog(
            repo = repo,
            scope = fsScope,
            directoryPath = path,
            entry = target,
            onDismiss = {
                viewTarget = null
                reload()
            },
        )
    }
}

@Composable
private fun ScopeRow(selected: FfiFsScope, onSelect: (FfiFsScope) -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        FfiFsScope.entries.forEach { scope ->
            FilterChip(
                selected = scope == selected,
                shape = CircleShape,
                onClick = { onSelect(scope) },
                label = { Text(scope.displayName()) },
            )
        }
    }
}

@Composable
private fun BreadcrumbBar(
    scope: FfiFsScope,
    path: String,
    onNavigate: (String) -> Unit,
) {
    val crumbs = breadcrumbs(path)
    FrostedPanel(Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .horizontalScroll(rememberScrollState())
                .padding(horizontal = 8.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = scope.displayName(),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.primary,
            )
            Spacer(Modifier.width(6.dp))
            crumbs.forEachIndexed { index, crumb ->
                if (index > 0) {
                    Text(
                        text = "/",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                TextButton(onClick = { onNavigate(crumb.first) }) {
                    Text(crumb.second.ifBlank { "/" }, maxLines = 1)
                }
            }
        }
    }
}

@Composable
private fun FileRow(
    entry: FfiFileEntry,
    first: Boolean,
    last: Boolean,
    onClick: () -> Unit,
    onDelete: () -> Unit,
) {
    val top = if (first) 22.dp else 0.dp
    val bottom = if (last) 22.dp else 0.dp
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(top, top, bottom, bottom),
        color = MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.88f),
    ) {
        Column {
            FileRowContent(entry, onClick, onDelete)
            if (!last) HorizontalDivider(Modifier.padding(start = 45.dp))
        }
    }
}

@Composable
private fun FileRowContent(entry: FfiFileEntry, onClick: () -> Unit, onDelete: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 52.dp)
            .clickable(onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            imageVector = when (entry.fileType) {
                "directory" -> Icons.Rounded.Folder
                "symlink" -> Icons.Rounded.Link
                else -> Icons.Rounded.InsertDriveFile
            },
            contentDescription = entry.fileType,
            modifier = Modifier.size(20.dp),
            tint = when (entry.fileType) {
                "directory" -> MaterialTheme.colorScheme.primary
                "symlink" -> MaterialTheme.colorScheme.tertiary
                else -> MaterialTheme.colorScheme.onSurfaceVariant
            },
        )
        Spacer(Modifier.width(10.dp))
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = entry.name,
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = entryDetail(entry),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                fontFamily = FontFamily.Monospace,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (entry.fileType != "directory") {
            IconButton(onClick = onDelete) {
                Icon(
                    Icons.Rounded.Delete,
                    contentDescription = "Delete ${entry.name}",
                    modifier = Modifier.size(18.dp),
                )
            }
        }
    }
}

@Composable
private fun EmptyDirectory(scope: FfiFsScope, path: String) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Icon(
            Icons.Rounded.FolderOpen,
            contentDescription = null,
            modifier = Modifier.size(40.dp),
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.height(10.dp))
        Text("Empty directory", style = MaterialTheme.typography.titleSmall)
        Text(
            "${scope.displayName()}:${path.ifBlank { "/" }}",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            fontFamily = FontFamily.Monospace,
        )
    }
}

@Composable
private fun CreateFileDialog(
    directory: String,
    onDismiss: () -> Unit,
    onCreate: (String) -> Unit,
) {
    var name by remember { mutableStateOf("") }
    var validationError by remember { mutableStateOf<String?>(null) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Create new file") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "In ${directory.ifBlank { "/" }}",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    fontFamily = FontFamily.Monospace,
                )
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text("File name") },
                    placeholder = { Text("notes.txt") },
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
private fun FileViewerDialog(
    repo: KairoRepository,
    scope: FfiFsScope,
    directoryPath: String,
    entry: FfiFileEntry,
    onDismiss: () -> Unit,
) {
    val coroutineScope = rememberCoroutineScope()
    val filePath = remember(directoryPath, entry) {
        val raw = entry.path.ifBlank { entry.name }
        if (raw.contains('/')) raw else joinPath(directoryPath, raw)
    }

    var content by remember { mutableStateOf("") }
    var revision by remember { mutableStateOf(entry.revision) }
    var loading by remember { mutableStateOf(true) }
    var saving by remember { mutableStateOf(false) }
    var isBinary by remember { mutableStateOf(false) }
    var statusMessage by remember { mutableStateOf<String?>(null) }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    var dirty by remember { mutableStateOf(false) }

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
                statusMessage = "Saved ${result.bytesWritten} bytes · revision ${result.revision.take(12)}"
            }.onFailure {
                errorMessage = "Save failed: ${it.shortMessage()} (reload if the file changed remotely)"
            }
            saving = false
        }
    }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Surface(
            modifier = Modifier
                .fillMaxWidth(0.96f)
                .fillMaxHeight(0.9f),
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
                            entry.name,
                            style = MaterialTheme.typography.titleMedium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            text = "${scope.displayName()}:$filePath",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            fontFamily = FontFamily.Monospace,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    IconButton(onClick = onDismiss) {
                        Icon(Icons.Rounded.Close, contentDescription = "Close")
                    }
                }

                if (isBinary) {
                    Surface(
                        modifier = Modifier
                            .fillMaxWidth()
                            .weight(1f),
                        shape = MaterialTheme.shapes.small,
                        tonalElevation = 1.dp,
                    ) {
                        SelectionContainer {
                            Text(
                                content,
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
                    Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary)
                }
                errorMessage?.let {
                    Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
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
                            CircularProgressIndicator(modifier = Modifier.size(16.dp), strokeWidth = 2.dp)
                        } else {
                            Icon(Icons.Rounded.Save, contentDescription = null, modifier = Modifier.size(18.dp))
                        }
                        Spacer(Modifier.width(6.dp))
                        Text("Save")
                    }
                }
            }
        }
    }
}

internal fun joinPath(base: String, name: String): String {
    if (name.isBlank()) return base
    if (base.isBlank()) return name
    return if (base.endsWith("/")) base + name else "$base/$name"
}

internal fun parentPath(path: String): String {
    if (path.isBlank()) return ""
    val trimmed = path.trimEnd('/')
    if (trimmed.isEmpty()) return ""
    val lastSlash = trimmed.lastIndexOf('/')
    return if (lastSlash <= 0) {
        if (trimmed.startsWith("/")) "/" else ""
    } else {
        trimmed.substring(0, lastSlash)
    }
}

internal fun rootPath(scope: FfiFsScope): String = when (scope) {
    FfiFsScope.HOST -> "/"
    FfiFsScope.SESSION, FfiFsScope.MANAGED -> ""
}

/** Root-to-leaf breadcrumb pairs of (navigable path, label). */
internal fun breadcrumbs(path: String): List<Pair<String, String>> {
    if (path.isBlank()) return listOf("" to "root")
    val absolute = path.startsWith("/")
    val segments = path.split('/').filter { it.isNotBlank() }
    val crumbs = mutableListOf<Pair<String, String>>()
    var current = if (absolute) "/" else ""
    crumbs += current to "root"
    segments.forEach { segment ->
        current = when {
            current.isEmpty() -> segment
            current == "/" -> "/$segment"
            else -> "$current/$segment"
        }
        crumbs += current to segment
    }
    return crumbs
}

internal fun FfiFsScope.displayName(): String = when (this) {
    FfiFsScope.SESSION -> "Session"
    FfiFsScope.MANAGED -> "Managed"
    FfiFsScope.HOST -> "Host"
}

internal fun entryDetail(entry: FfiFileEntry): String {
    val size = if (entry.fileType == "directory") "—" else formatBytes(entry.size)
    val modified = if (entry.modifiedAt > 0) {
        DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.SHORT)
            .format(Date(entry.modifiedAt * 1000L))
    } else {
        "—"
    }
    val revision = entry.revision.take(8).ifBlank { "—" }
    return "${entry.fileType} · $size · $modified · $revision"
}

internal fun formatBytes(bytes: ULong): String {
    if (bytes < 1024uL) return "$bytes B"
    val units = listOf("KiB", "MiB", "GiB", "TiB")
    var value = bytes.toDouble() / 1024.0
    var unitIndex = 0
    while (value >= 1024.0 && unitIndex < units.lastIndex) {
        value /= 1024.0
        unitIndex++
    }
    return String.format("%.1f %s", value, units[unitIndex])
}

private fun Throwable.shortMessage(): String =
    message?.takeIf { it.isNotBlank() } ?: (this::class.simpleName ?: "Unexpected error")
