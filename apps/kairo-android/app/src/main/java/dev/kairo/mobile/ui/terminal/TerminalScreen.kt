package dev.kairo.mobile.ui.terminal

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Send
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.ui.theme.FrostedPanel
import dev.kairo.mobile.ui.theme.InsetGroup
import dev.kairo.mobile.ui.theme.ShellSquircle
import dev.kairo.mobile.ui.theme.ShellTopBar
import kotlinx.coroutines.launch
import uniffi.kairo_client_ffi.FfiPtyInfo

/**
 * Multi-session PTY terminal backed by [KairoRepository].
 *
 * The repository owns the live output buffers ([KairoRepository.terminalBacklogs])
 * so terminal content survives tab switches and configuration changes.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TerminalScreen(repo: KairoRepository, onBack: () -> Unit) {
    val scope = rememberCoroutineScope()
    val backlogs by repo.terminalBacklogs.collectAsStateWithLifecycle()

    var sessions by remember { mutableStateOf<List<FfiPtyInfo>>(emptyList()) }
    var activePtyId by rememberSaveable { mutableStateOf<String?>(null) }
    var command by rememberSaveable { mutableStateOf("") }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var showCreateDialog by remember { mutableStateOf(false) }

    fun report(failure: Throwable) {
        errorMessage = failure.shortMessage()
    }

    fun refreshSessions(selectFirst: Boolean = false) {
        scope.launch {
            busy = true
            runCatching { repo.listPtys() }
                .onSuccess { list ->
                    sessions = list
                    if (activePtyId == null || (selectFirst && list.none { it.ptyId == activePtyId })) {
                        activePtyId = list.firstOrNull()?.ptyId
                    }
                }
                .onFailure(::report)
            busy = false
        }
    }

    fun sendText(text: String) {
        val ptyId = activePtyId ?: return
        scope.launch {
            runCatching { repo.ptyInputText(ptyId, text) }.onFailure(::report)
        }
    }

    LaunchedEffect(Unit) {
        refreshSessions(selectFirst = true)
    }

    LaunchedEffect(activePtyId) {
        val ptyId = activePtyId ?: return@LaunchedEffect
        runCatching {
            repo.attachPty(ptyId)
            repo.ptyResize(ptyId, DEFAULT_COLS.toUInt(), DEFAULT_ROWS.toUInt())
        }.onFailure(::report)
    }

    val activeSession = sessions.firstOrNull { it.ptyId == activePtyId }
    val terminalText = remember(activePtyId, backlogs) {
        val backlog = activePtyId?.let { backlogs[it] }.orEmpty()
        stripAnsiEscapes(backlog)
    }
    val scrollState = rememberScrollState()

    LaunchedEffect(terminalText) {
        if (scrollState.maxValue > 0) {
            scrollState.animateScrollTo(scrollState.maxValue)
        }
    }

    Scaffold(
        containerColor = Color.Transparent,
        topBar = {
            ShellTopBar(
                title = "Terminal",
                onBack = onBack,
                actions = {
                    IconButton(onClick = { refreshSessions() }) {
                        Icon(Icons.Rounded.Refresh, contentDescription = "Refresh sessions")
                    }
                    IconButton(onClick = { showCreateDialog = true }) {
                        Icon(Icons.Rounded.Add, contentDescription = "New terminal")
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
            if (sessions.isNotEmpty() || busy) {
                InsetGroup(Modifier.fillMaxWidth(), title = "Sessions") {
                    SessionChipRow(
                        sessions = sessions,
                        activePtyId = activePtyId,
                        onSelect = { activePtyId = it },
                        busy = busy,
                    )
                }
            }

            if (activeSession == null) {
                EmptyTerminal(
                    modifier = Modifier.weight(1f),
                    onCreate = { showCreateDialog = true },
                )
            } else {
                TerminalPanel(
                    text = terminalText,
                    scrollModifier = Modifier.weight(1f),
                    scrollState = scrollState,
                )
            }

            QuickKeyBar(
                onKey = ::sendText,
                onClear = { sendText("clear\r") },
                enabled = activeSession != null,
            )

            CommandInputRow(
                value = command,
                onValueChange = { command = it },
                onSend = {
                    if (command.isNotEmpty()) {
                        sendText(command + "\r")
                        command = ""
                    }
                },
                enabled = activeSession != null,
            )

            if (activeSession != null) {
                SessionFooter(
                    session = activeSession,
                    onClose = {
                        scope.launch {
                            runCatching { repo.ptyClose(activeSession.ptyId) }
                                .onFailure(::report)
                            activePtyId = sessions.firstOrNull { it.ptyId != activeSession.ptyId }?.ptyId
                            refreshSessions()
                        }
                    },
                )
            }

            if (errorMessage != null) {
                Text(
                    text = errorMessage.orEmpty(),
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
    }

    if (showCreateDialog) {
        CreateTerminalDialog(
            onDismiss = { showCreateDialog = false },
            onCreate = { shell, cols, rows, workingDirectory ->
                showCreateDialog = false
                scope.launch {
                    busy = true
                    runCatching {
                        repo.createPty(
                            shell = shell,
                            cols = cols.toUInt(),
                            rows = rows.toUInt(),
                            workingDir = workingDirectory,
                        )
                    }.onSuccess { ptyId ->
                        refreshSessions(selectFirst = true)
                        activePtyId = ptyId
                    }.onFailure(::report)
                    busy = false
                }
            },
        )
    }
}

@Composable
private fun SessionChipRow(
    sessions: List<FfiPtyInfo>,
    activePtyId: String?,
    onSelect: (String) -> Unit,
    busy: Boolean,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState())
            .padding(horizontal = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (sessions.isEmpty() && busy) {
            CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
        }
        sessions.forEach { session ->
            FilterChip(
                selected = session.ptyId == activePtyId,
                shape = CircleShape,
                onClick = { onSelect(session.ptyId) },
                label = { Text(session.shell.ifBlank { session.ptyId }) },
                leadingIcon = {
                    Icon(
                        Icons.Rounded.Terminal,
                        contentDescription = null,
                        modifier = Modifier.size(16.dp),
                    )
                },
            )
        }
    }
}

@Composable
private fun EmptyTerminal(modifier: Modifier = Modifier, onCreate: () -> Unit) {
    Surface(
        modifier = modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        tonalElevation = 2.dp,
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            Icon(
                Icons.Rounded.Terminal,
                contentDescription = null,
                modifier = Modifier.size(40.dp),
                tint = MaterialTheme.colorScheme.primary,
            )
            Spacer(Modifier.height(12.dp))
            Text("No terminal sessions", style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.height(4.dp))
            Text(
                "Start a shell on the connected host.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(16.dp))
            FilledTonalButton(onClick = onCreate) {
                Icon(Icons.Rounded.Add, contentDescription = null)
                Spacer(Modifier.width(6.dp))
                Text("New terminal")
            }
        }
    }
}

@Composable
private fun TerminalPanel(
    text: String,
    scrollModifier: Modifier,
    scrollState: androidx.compose.foundation.ScrollState,
) {
    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .then(scrollModifier),
        shape = ShellSquircle,
        color = TerminalBackground,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .verticalScroll(scrollState)
                .padding(10.dp),
        ) {
            if (text.isEmpty()) {
                Text(
                    "Waiting for output…",
                    color = TerminalForeground.copy(alpha = 0.55f),
                    fontFamily = FontFamily.Monospace,
                    fontSize = 12.sp,
                )
            } else {
                SelectionContainer {
                    Text(
                        text = text,
                        color = TerminalForeground,
                        fontFamily = FontFamily.Monospace,
                        fontSize = 12.sp,
                        lineHeight = 16.sp,
                    )
                }
            }
        }
    }
}

@Composable
private fun QuickKeyBar(
    onKey: (String) -> Unit,
    onClear: () -> Unit,
    enabled: Boolean,
) {
    FrostedPanel(Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .padding(horizontal = 10.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            QuickKey("Ctrl+C", "\u0003", enabled, onKey)
            QuickKey("Ctrl+D", "\u0004", enabled, onKey)
            QuickKey("Tab", "\t", enabled, onKey)
            QuickKey("Esc", "\u001B", enabled, onKey)
            QuickKey("Up", "\u001B[A", enabled, onKey)
            QuickKey("Down", "\u001B[B", enabled, onKey)
            AssistChip(
                onClick = onClear,
                shape = CircleShape,
                enabled = enabled,
                label = { Text("Clear") },
            )
        }
    }
}

@Composable
private fun QuickKey(
    label: String,
    sequence: String,
    enabled: Boolean,
    onKey: (String) -> Unit,
) {
    AssistChip(
        onClick = { onKey(sequence) },
        shape = CircleShape,
        enabled = enabled,
        label = { Text(label) },
    )
}

@Composable
private fun CommandInputRow(
    value: String,
    onValueChange: (String) -> Unit,
    onSend: () -> Unit,
    enabled: Boolean,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        OutlinedTextField(
            value = value,
            onValueChange = onValueChange,
            modifier = Modifier.weight(1f),
            enabled = enabled,
            singleLine = true,
            shape = CircleShape,
            label = { Text("Command") },
            textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace),
            keyboardOptions = KeyboardOptions(
                autoCorrectEnabled = false,
                keyboardType = KeyboardType.Ascii,
                imeAction = ImeAction.Send,
            ),
            keyboardActions = KeyboardActions(onSend = { onSend() }),
        )
        IconButton(
            onClick = onSend,
            enabled = enabled && value.isNotEmpty(),
        ) {
            Icon(Icons.Rounded.Send, contentDescription = "Send command")
        }
    }
}

@Composable
private fun SessionFooter(session: FfiPtyInfo, onClose: () -> Unit) {
    HorizontalDivider()
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = "${session.ptyId} · ${session.cols}x${session.rows} · ${session.activeClients} client(s)",
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            fontFamily = FontFamily.Monospace,
            modifier = Modifier.weight(1f),
        )
        TextButton(onClick = onClose) {
            Icon(Icons.Rounded.Close, contentDescription = null, modifier = Modifier.size(16.dp))
            Spacer(Modifier.width(4.dp))
            Text("Close")
        }
    }
}

@Composable
private fun CreateTerminalDialog(
    onDismiss: () -> Unit,
    onCreate: (shell: String, cols: Int, rows: Int, workingDirectory: String) -> Unit,
) {
    var shell by remember { mutableStateOf("") }
    var cols by remember { mutableStateOf(DEFAULT_COLS.toString()) }
    var rows by remember { mutableStateOf(DEFAULT_ROWS.toString()) }
    var workingDirectory by remember { mutableStateOf("") }
    var validationError by remember { mutableStateOf<String?>(null) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("New terminal") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                OutlinedTextField(
                    value = shell,
                    onValueChange = { shell = it },
                    label = { Text("Shell (optional)") },
                    placeholder = { Text("Host default") },
                    singleLine = true,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = cols,
                        onValueChange = { cols = it.filter(Char::isDigit) },
                        label = { Text("Columns") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    )
                    OutlinedTextField(
                        value = rows,
                        onValueChange = { rows = it.filter(Char::isDigit) },
                        label = { Text("Rows") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    )
                }
                OutlinedTextField(
                    value = workingDirectory,
                    onValueChange = { workingDirectory = it },
                    label = { Text("Working directory (optional)") },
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
                    val parsedCols = cols.toIntOrNull()
                    val parsedRows = rows.toIntOrNull()
                    if (parsedCols == null || parsedCols !in 20..500 ||
                        parsedRows == null || parsedRows !in 5..300
                    ) {
                        validationError = "Columns must be 20–500 and rows 5–300."
                    } else {
                        onCreate(shell.trim(), parsedCols, parsedRows, workingDirectory.trim())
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

/**
 * Strips the common ANSI control sequences produced by remote shells so the
 * terminal stays readable without a full VT100 emulator.
 */
internal fun stripAnsiEscapes(raw: String): String {
    var text = raw
    // OSC sequences (window titles, hyperlinks) terminated by BEL or ST.
    text = ANSI_OSC.replace(text, "")
    // CSI sequences (colors, cursor movement, erasure).
    text = ANSI_CSI.replace(text, "")
    // Single-character escapes.
    text = ANSI_SINGLE.replace(text, "")
    // Collapse CRLF / lone CR to newlines.
    text = text.replace("\r\n", "\n").replace('\r', '\n')
    // Apply backspaces to the preceding character.
    text = BACKSPACE_PATTERN.replace(text, "")
    // Drop remaining non-printable control characters except tab/newline.
    return text.filter { char ->
        char == '\n' || char == '\t' || char.code >= 0x20
    }
}

private val ANSI_OSC = Regex("\u001B\\].*?(?:\u0007|\u001B\\\\)", RegexOption.DOT_MATCHES_ALL)
private val ANSI_CSI = Regex("\u001B\\[[0-?]*[ -/]*[@-~]")
private val ANSI_SINGLE = Regex("\u001B[@-Z\\\\-_]")
private val BACKSPACE_PATTERN = Regex("[^\n]\u0008")

private val TerminalBackground = Color(0xFF101418)
private val TerminalForeground = Color(0xFFD7E3EA)

private const val DEFAULT_COLS = 80
private const val DEFAULT_ROWS = 24

private fun Throwable.shortMessage(): String =
    message?.takeIf { it.isNotBlank() } ?: (this::class.simpleName ?: "Unexpected error")
