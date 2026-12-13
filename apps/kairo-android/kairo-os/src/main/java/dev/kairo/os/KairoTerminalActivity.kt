package dev.kairo.os

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.graphics.Typeface
import android.net.Uri
import android.os.Bundle
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.CloudOff
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material.icons.rounded.Keyboard
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.rounded.KeyboardArrowLeft
import androidx.compose.material.icons.rounded.KeyboardArrowRight
import androidx.compose.material.icons.rounded.KeyboardArrowUp
import androidx.compose.material.icons.rounded.MoreVert
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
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
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.kairo.mobile.core.ConnectionState
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.ui.theme.KairoTheme
import dev.kairo.mobile.ui.theme.Wire
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import org.connectbot.terminal.ModifierManager
import org.connectbot.terminal.Terminal
import org.connectbot.terminal.TerminalEmulator
import org.connectbot.terminal.TerminalEmulatorFactory
import org.connectbot.terminal.VTermKey
import uniffi.kairo_client_ffi.FfiPtyInfo
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Real VT100 / xterm-256color multi-session terminal activity backed by
 * `org.connectbot:termlib` (`libvterm`) and [KairoRepository]'s raw PTY streams.
 */
class KairoTerminalActivity : ComponentActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        KairoOsSession.initialize(this)
        val repo = KairoOsSession.repo(this)
        val initialPtyId = intent.getStringExtra(EXTRA_PTY_ID)?.takeIf { it.isNotBlank() }

        setContent {
            KairoTheme {
                KairoTerminalScreen(
                    repo = repo,
                    initialPtyId = initialPtyId,
                    onBack = { finish() },
                )
            }
        }
    }

    companion object {
        const val EXTRA_PTY_ID = "dev.kairo.os.EXTRA_PTY_ID"

        fun createIntent(context: Context, initialPtyId: String? = null): Intent =
            Intent(context, KairoTerminalActivity::class.java).apply {
                if (!initialPtyId.isNullOrBlank()) {
                    putExtra(EXTRA_PTY_ID, initialPtyId)
                }
                if (context !is Activity) {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
            }
    }
}

private enum class ModifierKeyState {
    OFF,
    LATCHED,
    LOCKED,
    ;

    fun next(): ModifierKeyState = when (this) {
        OFF -> LATCHED
        LATCHED -> LOCKED
        LOCKED -> OFF
    }
}

private class TerminalModifierState : ModifierManager {
    var ctrlState by mutableStateOf(ModifierKeyState.OFF)
        private set
    var altState by mutableStateOf(ModifierKeyState.OFF)
        private set
    var shiftState by mutableStateOf(ModifierKeyState.OFF)
        private set

    fun toggleCtrl() {
        ctrlState = ctrlState.next()
    }

    fun toggleAlt() {
        altState = altState.next()
    }

    fun currentMask(): Int {
        var mask = 0
        if (isShiftActive()) mask = mask or MODIFIER_SHIFT
        if (isAltActive()) mask = mask or MODIFIER_ALT
        if (isCtrlActive()) mask = mask or MODIFIER_CTRL
        return mask
    }

    override fun isCtrlActive(): Boolean = ctrlState != ModifierKeyState.OFF

    override fun isAltActive(): Boolean = altState != ModifierKeyState.OFF

    override fun isShiftActive(): Boolean = shiftState != ModifierKeyState.OFF

    override fun clearTransients() {
        if (ctrlState == ModifierKeyState.LATCHED) ctrlState = ModifierKeyState.OFF
        if (altState == ModifierKeyState.LATCHED) altState = ModifierKeyState.OFF
        if (shiftState == ModifierKeyState.LATCHED) shiftState = ModifierKeyState.OFF
    }

    companion object {
        const val MODIFIER_SHIFT = 1
        const val MODIFIER_ALT = 2
        const val MODIFIER_CTRL = 4
    }
}

private class PtyTerminalSession(
    val ptyId: String,
    private val repo: KairoRepository,
    clipboardManager: ClipboardManager?,
    onError: (String) -> Unit,
    onClipboardCopied: () -> Unit,
) {
    private val sessionScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val inputChannel = Channel<ByteArray>(Channel.UNLIMITED)
    private val closed = AtomicBoolean(false)

    val emulator: TerminalEmulator = TerminalEmulatorFactory.create(
        looper = Looper.getMainLooper(),
        initialRows = DEFAULT_PTY_ROWS,
        initialCols = DEFAULT_PTY_COLS,
        defaultForeground = TerminalForegroundColor,
        defaultBackground = TerminalBackgroundColor,
        onKeyboardInput = { data ->
            if (!closed.get() && data.isNotEmpty()) {
                inputChannel.trySend(data)
            }
        },
        onResize = { dimensions ->
            if (!closed.get() && dimensions.columns > 0 && dimensions.rows > 0) {
                sessionScope.launch {
                    runCatching {
                        repo.ptyResize(
                            ptyId = ptyId,
                            cols = dimensions.columns.toUInt(),
                            rows = dimensions.rows.toUInt(),
                        )
                    }.onFailure { err ->
                        onError(err.shortMessage())
                    }
                }
            }
        },
        onClipboardCopy = { text ->
            if (text.isNotEmpty()) {
                clipboardManager?.setPrimaryClip(ClipData.newPlainText("Kairo Terminal", text))
                onClipboardCopied()
            }
        },
        autoDetectUrls = true,
        boldAsBright = true,
    )

    init {
        sessionScope.launch(Dispatchers.IO) {
            for (chunk in inputChannel) {
                if (closed.get()) break
                runCatching { repo.ptyInput(ptyId, chunk) }
                    .onFailure { err -> onError(err.shortMessage()) }
            }
        }
        startStreaming(onError)
    }

    private fun startStreaming(onError: (String) -> Unit) {
        sessionScope.launch {
            val pendingBeforeAttach = ArrayList<ByteArray>()
            var attached = false

            val outputJob: Job = launch {
                repo.ptyOutputEvents.collect { (eventPtyId, bytes) ->
                    if (closed.get() || eventPtyId != ptyId || bytes.isEmpty()) return@collect
                    if (!attached) {
                        pendingBeforeAttach.add(bytes)
                    } else {
                        runCatching { emulator.writeInput(bytes) }
                    }
                }
            }

            val attachResult = runCatching { repo.attachPty(ptyId) }
            attached = true
            attachResult
                .onSuccess { backlog ->
                    if (!closed.get()) {
                        if (backlog.isNotEmpty()) {
                            runCatching { emulator.writeInput(backlog) }
                        }
                        for (buffered in pendingBeforeAttach) {
                            runCatching { emulator.writeInput(buffered) }
                        }
                        pendingBeforeAttach.clear()
                    }
                }
                .onFailure { err ->
                    pendingBeforeAttach.clear()
                    outputJob.cancel()
                    onError(err.shortMessage())
                }
        }
    }

    /** Sends clipboard text to the host PTY. Paste is host-side input, not a local buffer edit. */
    fun paste(text: String) {
        if (closed.get() || text.isEmpty()) return
        inputChannel.trySend(text.toByteArray(Charsets.UTF_8))
    }

    fun close() {
        if (!closed.compareAndSet(false, true)) return
        inputChannel.close()
        sessionScope.cancel()
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun KairoTerminalScreen(
    repo: KairoRepository,
    initialPtyId: String?,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val clipboardManager = remember(context) {
        context.getSystemService(ClipboardManager::class.java)
    }

    val connectionState by repo.connectionState.collectAsStateWithLifecycle()
    val repoPtys by repo.ptys.collectAsStateWithLifecycle()

    var activePtyId by rememberSaveable { mutableStateOf(initialPtyId) }
    var busy by remember { mutableStateOf(false) }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    var showCreateDialog by remember { mutableStateOf(false) }
    var showSoftKeyboard by rememberSaveable { mutableStateOf(true) }
    var fontSizeSp by rememberSaveable { mutableFloatStateOf(DEFAULT_FONT_SIZE_SP) }
    // Destructive PTY teardown always goes through a confirmation dialog (R5.11).
    var closeTargetPtyId by remember { mutableStateOf<String?>(null) }
    var overflowExpanded by remember { mutableStateOf(false) }

    val snackbarHostState = remember { SnackbarHostState() }

    val terminalSessions = remember { mutableStateMapOf<String, PtyTerminalSession>() }
    val modifierState = remember { TerminalModifierState() }
    val focusRequester = remember { FocusRequester() }

    val isConnected = connectionState is ConnectionState.Connected

    fun refreshPtys(preferredPtyId: String? = null) {
        if (!isConnected) return
        scope.launch {
            busy = true
            errorMessage = null
            runCatching { repo.listPtys() }
                .onSuccess { list ->
                    val currentId = preferredPtyId ?: activePtyId
                    activePtyId = when {
                        currentId != null && list.any { it.ptyId == currentId } -> currentId
                        else -> list.firstOrNull()?.ptyId
                    }
                }
                .onFailure { errorMessage = it.shortMessage() }
            busy = false
        }
    }

    fun createPtySession(
        shell: String = "",
        workingDir: String = "",
        cols: Int = DEFAULT_PTY_COLS,
        rows: Int = DEFAULT_PTY_ROWS,
    ) {
        if (!isConnected) return
        scope.launch {
            busy = true
            errorMessage = null
            runCatching {
                repo.createPty(
                    shell = shell,
                    cols = cols.toUInt(),
                    rows = rows.toUInt(),
                    workingDir = workingDir,
                )
            }.onSuccess { createdPtyId ->
                refreshPtys(preferredPtyId = createdPtyId)
            }.onFailure {
                errorMessage = it.shortMessage()
            }
            busy = false
        }
    }

    fun closePtySession(ptyId: String) {
        scope.launch {
            busy = true
            errorMessage = null
            terminalSessions.remove(ptyId)?.close()
            runCatching { repo.ptyClose(ptyId) }
                .onFailure { errorMessage = it.shortMessage() }
            val fallback = repoPtys.firstOrNull { it.ptyId != ptyId }?.ptyId
            if (activePtyId == ptyId) {
                activePtyId = fallback
            }
            refreshPtys(preferredPtyId = activePtyId)
            busy = false
        }
    }

    LaunchedEffect(isConnected) {
        if (isConnected) {
            refreshPtys(preferredPtyId = activePtyId ?: initialPtyId)
        } else {
            terminalSessions.values.toList().forEach { it.close() }
            terminalSessions.clear()
            activePtyId = null
        }
    }

    LaunchedEffect(repoPtys, isConnected) {
        if (!isConnected) return@LaunchedEffect
        val liveIds = repoPtys.mapTo(HashSet()) { it.ptyId }
        val stale = terminalSessions.keys.filter { it !in liveIds }
        stale.forEach { staleId ->
            terminalSessions.remove(staleId)?.close()
        }
        if (activePtyId != null && activePtyId !in liveIds) {
            activePtyId = repoPtys.firstOrNull()?.ptyId
        } else if (activePtyId == null && repoPtys.isNotEmpty()) {
            activePtyId = repoPtys.first().ptyId
        }
    }

    DisposableEffect(Unit) {
        onDispose {
            terminalSessions.values.toList().forEach { it.close() }
            terminalSessions.clear()
        }
    }

    val activePtyInfo = repoPtys.firstOrNull { it.ptyId == activePtyId }
    val activeSession = remember(activePtyId, isConnected) {
        val id = activePtyId
        if (!isConnected || id == null) {
            null
        } else {
            terminalSessions.getOrPut(id) {
                PtyTerminalSession(
                    ptyId = id,
                    repo = repo,
                    clipboardManager = clipboardManager,
                    onError = { msg -> errorMessage = msg },
                    onClipboardCopied = {
                        scope.launch {
                            snackbarHostState.showSnackbar(
                                message = "Copied to clipboard",
                                duration = SnackbarDuration.Short,
                            )
                        }
                    },
                )
            }
        }
    }

    Scaffold(
        modifier = Modifier
            .fillMaxSize()
            .imePadding(),
        snackbarHost = { SnackbarHost(hostState = snackbarHostState) },
        topBar = {
            TopAppBar(
                title = {
                    Column {
                        Text(
                            text = "Terminal",
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        val subtitle = when (val state = connectionState) {
                            is ConnectionState.Connected -> {
                                val dims = activeSession?.emulator?.dimensions
                                if (activePtyInfo != null && dims != null) {
                                    "${state.profile.name} · ${dims.columns}x${dims.rows}"
                                } else {
                                    state.profile.name
                                }
                            }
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
                        if (activeSession != null) {
                            IconButton(
                                onClick = {
                                    showSoftKeyboard = !showSoftKeyboard
                                    if (showSoftKeyboard) {
                                        focusRequester.requestFocus()
                                    }
                                },
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.Keyboard,
                                    contentDescription = if (showSoftKeyboard) {
                                        "Hide soft keyboard"
                                    } else {
                                        "Show soft keyboard"
                                    },
                                    tint = if (showSoftKeyboard) {
                                        MaterialTheme.colorScheme.primary
                                    } else {
                                        MaterialTheme.colorScheme.onSurfaceVariant
                                    },
                                )
                            }
                        }
                        IconButton(onClick = { refreshPtys() }, enabled = !busy) {
                            Icon(Icons.Rounded.Refresh, contentDescription = "Refresh PTYs")
                        }
                        // R5.7: keep the bar at <= 3 direct icons; overflow the rest.
                        Box {
                            IconButton(onClick = { overflowExpanded = true }) {
                                Icon(
                                    imageVector = Icons.Rounded.MoreVert,
                                    contentDescription = "More terminal actions",
                                )
                            }
                            DropdownMenu(
                                expanded = overflowExpanded,
                                onDismissRequest = { overflowExpanded = false },
                            ) {
                                DropdownMenuItem(
                                    text = { Text("New terminal") },
                                    leadingIcon = {
                                        Icon(Icons.Rounded.Add, contentDescription = null)
                                    },
                                    onClick = {
                                        overflowExpanded = false
                                        showCreateDialog = true
                                    },
                                )
                                DropdownMenuItem(
                                    text = {
                                        Text(
                                            text = "Close active PTY",
                                            color = MaterialTheme.colorScheme.error,
                                        )
                                    },
                                    leadingIcon = {
                                        Icon(
                                            imageVector = Icons.Rounded.Close,
                                            contentDescription = null,
                                            tint = MaterialTheme.colorScheme.error,
                                        )
                                    },
                                    enabled = activePtyId != null,
                                    onClick = {
                                        overflowExpanded = false
                                        closeTargetPtyId = activePtyId
                                    },
                                )
                            }
                        }
                    }
                },
            )
        },
    ) { padding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding),
        ) {
            if (!isConnected) {
                DisconnectedTerminalState(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxWidth(),
                    connectionState = connectionState,
                    onOpenGateway = { KairoAppsBridge.openGateway(context) },
                )
            } else {
                PtySessionStrip(
                    sessions = repoPtys,
                    activePtyId = activePtyId,
                    busy = busy,
                    onSelect = { activePtyId = it },
                    onClose = { closeTargetPtyId = it },
                    onCreate = { showCreateDialog = true },
                )

                errorMessage?.let { msg ->
                    Surface(
                        color = MaterialTheme.colorScheme.errorContainer,
                        modifier = Modifier
                            .fillMaxWidth()
                            // R6.1/R6.8: announce errors to TalkBack without color-only meaning.
                            .semantics(mergeDescendants = true) {
                                liveRegion = LiveRegionMode.Polite
                            },
                    ) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 12.dp, vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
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
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                            )
                            TextButton(onClick = { errorMessage = null }) {
                                Text("Dismiss")
                            }
                        }
                    }
                }

                if (activeSession == null) {
                    EmptyPtyState(
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxWidth(),
                        busy = busy,
                        onStartShell = { createPtySession() },
                        onCustomShell = { showCreateDialog = true },
                    )
                } else {
                    Box(
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxWidth(),
                    ) {
                        Terminal(
                            terminalEmulator = activeSession.emulator,
                            modifier = Modifier.fillMaxSize(),
                            typeface = Typeface.MONOSPACE,
                            initialFontSize = fontSizeSp.sp,
                            minFontSize = MIN_FONT_SIZE_SP.sp,
                            maxFontSize = MAX_FONT_SIZE_SP.sp,
                            backgroundColor = TerminalBackgroundColor,
                            foregroundColor = TerminalForegroundColor,
                            keyboardEnabled = true,
                            showSoftKeyboard = showSoftKeyboard,
                            focusRequester = focusRequester,
                            onTerminalTap = {
                                focusRequester.requestFocus()
                            },
                            modifierManager = modifierState,
                            onHyperlinkClick = { url ->
                                runCatching {
                                    context.startActivity(
                                        Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
                                            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                                        },
                                    )
                                }
                            },
                            onPasteRequest = {
                                val text = clipboardManager?.primaryClip
                                    ?.takeIf { it.itemCount > 0 }
                                    ?.getItemAt(0)
                                    ?.coerceToText(context)
                                    ?.toString()
                                if (!text.isNullOrEmpty()) {
                                    activeSession.paste(text)
                                }
                            },
                        )
                    }

                    TerminalAccessoryBar(
                        modifierState = modifierState,
                        fontSizeSp = fontSizeSp,
                        onEsc = {
                            dispatchKeySafe(activeSession.emulator, modifierState, VTermKey.ESCAPE)
                        },
                        onTab = {
                            dispatchKeySafe(activeSession.emulator, modifierState, VTermKey.TAB)
                        },
                        onToggleCtrl = { modifierState.toggleCtrl() },
                        onToggleAlt = { modifierState.toggleAlt() },
                        onUp = {
                            dispatchKeySafe(activeSession.emulator, modifierState, VTermKey.UP)
                        },
                        onDown = {
                            dispatchKeySafe(activeSession.emulator, modifierState, VTermKey.DOWN)
                        },
                        onLeft = {
                            dispatchKeySafe(activeSession.emulator, modifierState, VTermKey.LEFT)
                        },
                        onRight = {
                            dispatchKeySafe(activeSession.emulator, modifierState, VTermKey.RIGHT)
                        },
                        onCtrlC = {
                            runCatching {
                                activeSession.emulator.dispatchCharacter(
                                    TerminalModifierState.MODIFIER_CTRL,
                                    'c'.code,
                                )
                            }
                            modifierState.clearTransients()
                        },
                        onCtrlD = {
                            runCatching {
                                activeSession.emulator.dispatchCharacter(
                                    TerminalModifierState.MODIFIER_CTRL,
                                    'd'.code,
                                )
                            }
                            modifierState.clearTransients()
                        },
                        onDecreaseFont = {
                            fontSizeSp = (fontSizeSp - FONT_SIZE_STEP_SP)
                                .coerceIn(MIN_FONT_SIZE_SP, MAX_FONT_SIZE_SP)
                        },
                        onIncreaseFont = {
                            fontSizeSp = (fontSizeSp + FONT_SIZE_STEP_SP)
                                .coerceIn(MIN_FONT_SIZE_SP, MAX_FONT_SIZE_SP)
                        },
                    )
                }
            }
        }
    }

    if (showCreateDialog) {
        val dims = activeSession?.emulator?.dimensions
        CreatePtyDialog(
            defaultCols = dims?.columns ?: DEFAULT_PTY_COLS,
            defaultRows = dims?.rows ?: DEFAULT_PTY_ROWS,
            onDismiss = { showCreateDialog = false },
            onCreate = { shell, workingDir, cols, rows ->
                showCreateDialog = false
                createPtySession(
                    shell = shell,
                    workingDir = workingDir,
                    cols = cols,
                    rows = rows,
                )
            },
        )
    }

    closeTargetPtyId?.let { targetId ->
        val targetInfo = repoPtys.firstOrNull { it.ptyId == targetId }
        val targetLabel = targetInfo?.let { info ->
            info.title.ifBlank {
                info.shell.substringAfterLast('/').ifBlank { info.ptyId }
            }
        } ?: targetId
        AlertDialog(
            onDismissRequest = { closeTargetPtyId = null },
            icon = {
                Icon(
                    imageVector = Icons.Rounded.Close,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.error,
                )
            },
            title = { Text("Close terminal session?") },
            text = {
                Text(
                    "This closes the live PTY for \"$targetLabel\" on the host. " +
                        "Any command still running in that shell is terminated.",
                )
            },
            confirmButton = {
                // R5.12: destructive confirmation is a text button, tinted with the error role.
                TextButton(
                    onClick = {
                        closeTargetPtyId = null
                        closePtySession(targetId)
                    },
                ) {
                    Text("Close session", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = {
                TextButton(onClick = { closeTargetPtyId = null }) { Text("Cancel") }
            },
        )
    }
}

private fun dispatchKeySafe(
    emulator: TerminalEmulator,
    modifierState: TerminalModifierState,
    vtermKey: Int,
) {
    val modifiers = modifierState.currentMask()
    runCatching { emulator.dispatchKey(modifiers, vtermKey) }
    modifierState.clearTransients()
}

@Composable
private fun DisconnectedTerminalState(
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
            border = BorderStroke(1.dp, Wire),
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
                    else -> "Connect to a Linux host in Kairo Gateway to open real VT100 shell sessions."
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
private fun PtySessionStrip(
    sessions: List<FfiPtyInfo>,
    activePtyId: String?,
    busy: Boolean,
    onSelect: (String) -> Unit,
    onClose: (String) -> Unit,
    onCreate: () -> Unit,
) {
    Surface(
        tonalElevation = 1.dp,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState())
                    .padding(horizontal = 10.dp, vertical = 4.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (busy && sessions.isEmpty()) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(18.dp),
                        strokeWidth = 2.dp,
                    )
                }
                sessions.forEach { session ->
                    val selected = session.ptyId == activePtyId
                    val label = session.title.ifBlank {
                        session.shell.substringAfterLast('/').ifBlank { session.ptyId }
                    }
                    FilterChip(
                        selected = selected,
                        onClick = { onSelect(session.ptyId) },
                        modifier = if (selected) {
                            // R6.4: TalkBack reaches the close action even though the chip
                            // merges its trailing icon into one focus unit.
                            Modifier.semantics {
                                customActions = listOf(
                                    CustomAccessibilityAction(
                                        label = "Close $label",
                                        action = {
                                            onClose(session.ptyId)
                                            true
                                        },
                                    ),
                                )
                            }
                        } else {
                            Modifier
                        },
                        label = {
                            Text(
                                text = label,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        },
                        leadingIcon = {
                            Icon(
                                imageVector = Icons.Rounded.Terminal,
                                contentDescription = null,
                                modifier = Modifier.size(16.dp),
                            )
                        },
                        trailingIcon = if (selected) {
                            {
                                // R6.5: 48dp touch target even though the glyph stays compact.
                                Box(
                                    modifier = Modifier
                                        .sizeIn(minWidth = 48.dp, minHeight = 48.dp)
                                        .clip(MaterialTheme.shapes.small)
                                        .clickable { onClose(session.ptyId) }
                                        .focusProperties { canFocus = false },
                                    contentAlignment = Alignment.Center,
                                ) {
                                    Icon(
                                        imageVector = Icons.Rounded.Close,
                                        contentDescription = "Close $label",
                                        modifier = Modifier.size(16.dp),
                                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                            }
                        } else {
                            null
                        },
                    )
                }
                AssistChip(
                    onClick = onCreate,
                    label = { Text("New") },
                    leadingIcon = {
                        Icon(
                            imageVector = Icons.Rounded.Add,
                            contentDescription = null,
                            modifier = Modifier.size(16.dp),
                        )
                    },
                )
            }
            HorizontalDivider()
        }
    }
}

@Composable
private fun EmptyPtyState(
    modifier: Modifier = Modifier,
    busy: Boolean,
    onStartShell: () -> Unit,
    onCustomShell: () -> Unit,
) {
    Box(
        modifier = modifier.padding(24.dp),
        contentAlignment = Alignment.Center,
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Icon(
                imageVector = Icons.Rounded.Terminal,
                contentDescription = null,
                modifier = Modifier.size(44.dp),
                tint = MaterialTheme.colorScheme.primary,
            )
            Text(
                text = "No active shells",
                style = MaterialTheme.typography.titleMedium,
            )
            Text(
                text = "Start a remote VT100 / xterm-256color shell on the connected Linux host.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Button(onClick = onStartShell, enabled = !busy) {
                    if (busy) {
                        CircularProgressIndicator(
                            modifier = Modifier.size(16.dp),
                            strokeWidth = 2.dp,
                            color = MaterialTheme.colorScheme.onPrimary,
                        )
                        Spacer(Modifier.width(8.dp))
                    }
                    Text("Start Shell")
                }
                OutlinedButton(onClick = onCustomShell, enabled = !busy) {
                    Text("Custom…")
                }
            }
        }
    }
}

@Composable
private fun TerminalAccessoryBar(
    modifierState: TerminalModifierState,
    fontSizeSp: Float,
    onEsc: () -> Unit,
    onTab: () -> Unit,
    onToggleCtrl: () -> Unit,
    onToggleAlt: () -> Unit,
    onUp: () -> Unit,
    onDown: () -> Unit,
    onLeft: () -> Unit,
    onRight: () -> Unit,
    onCtrlC: () -> Unit,
    onCtrlD: () -> Unit,
    onDecreaseFont: () -> Unit,
    onIncreaseFont: () -> Unit,
) {
    Surface(
        tonalElevation = 3.dp,
        modifier = Modifier
            .fillMaxWidth()
            .focusProperties { canFocus = false },
    ) {
        Column {
            HorizontalDivider()
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState())
                    .padding(horizontal = 8.dp, vertical = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                AccessoryKeyButton(label = "Esc", onClick = onEsc)
                AccessoryKeyButton(label = "Tab", onClick = onTab)
                AccessoryModifierButton(
                    label = "Ctrl",
                    state = modifierState.ctrlState,
                    onClick = onToggleCtrl,
                )
                AccessoryModifierButton(
                    label = "Alt",
                    state = modifierState.altState,
                    onClick = onToggleAlt,
                )
                AccessoryIconButton(
                    icon = Icons.Rounded.KeyboardArrowLeft,
                    contentDescription = "Left arrow",
                    onClick = onLeft,
                )
                AccessoryIconButton(
                    icon = Icons.Rounded.KeyboardArrowDown,
                    contentDescription = "Down arrow",
                    onClick = onDown,
                )
                AccessoryIconButton(
                    icon = Icons.Rounded.KeyboardArrowUp,
                    contentDescription = "Up arrow",
                    onClick = onUp,
                )
                AccessoryIconButton(
                    icon = Icons.Rounded.KeyboardArrowRight,
                    contentDescription = "Right arrow",
                    onClick = onRight,
                )
                AccessoryKeyButton(label = "^C", onClick = onCtrlC)
                AccessoryKeyButton(label = "^D", onClick = onCtrlD)
                AccessoryKeyButton(
                    label = "A-",
                    enabled = fontSizeSp > MIN_FONT_SIZE_SP,
                    onClick = onDecreaseFont,
                )
                AccessoryKeyButton(
                    label = "A+",
                    enabled = fontSizeSp < MAX_FONT_SIZE_SP,
                    onClick = onIncreaseFont,
                )
            }
        }
    }
}

@Composable
private fun AccessoryKeyButton(
    label: String,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    // R6.5/R6.6: the tap area is a >= 48dp surface while the visible pill stays 34dp tall.
    Surface(
        onClick = onClick,
        enabled = enabled,
        shape = MaterialTheme.shapes.small,
        color = Color.Transparent,
        modifier = Modifier
            .heightIn(min = 48.dp)
            .focusProperties { canFocus = false },
    ) {
        Box(
            contentAlignment = Alignment.Center,
            modifier = Modifier.padding(vertical = 7.dp),
        ) {
            Box(
                contentAlignment = Alignment.Center,
                modifier = Modifier
                    .height(34.dp)
                    .clip(MaterialTheme.shapes.small)
                    .background(MaterialTheme.colorScheme.surfaceContainerHigh)
                    .border(
                        width = 1.dp,
                        color = MaterialTheme.colorScheme.outlineVariant,
                        shape = MaterialTheme.shapes.small,
                    )
                    .padding(horizontal = 12.dp),
            ) {
                Text(
                    text = label,
                    style = MaterialTheme.typography.labelMedium,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Medium,
                    color = if (enabled) {
                        MaterialTheme.colorScheme.onSurface
                    } else {
                        MaterialTheme.colorScheme.onSurface.copy(alpha = 0.38f)
                    },
                )
            }
        }
    }
}

@Composable
private fun AccessoryModifierButton(
    label: String,
    state: ModifierKeyState,
    onClick: () -> Unit,
) {
    val containerColor = when (state) {
        ModifierKeyState.OFF -> MaterialTheme.colorScheme.surfaceContainerHigh
        ModifierKeyState.LATCHED -> MaterialTheme.colorScheme.primaryContainer
        ModifierKeyState.LOCKED -> MaterialTheme.colorScheme.primary
    }
    val contentColor = when (state) {
        ModifierKeyState.OFF -> MaterialTheme.colorScheme.onSurface
        ModifierKeyState.LATCHED -> MaterialTheme.colorScheme.onPrimaryContainer
        ModifierKeyState.LOCKED -> MaterialTheme.colorScheme.onPrimary
    }
    val borderColor = if (state == ModifierKeyState.OFF) {
        MaterialTheme.colorScheme.outlineVariant
    } else {
        MaterialTheme.colorScheme.primary
    }
    val displayText = when (state) {
        ModifierKeyState.OFF -> label
        ModifierKeyState.LATCHED -> "$label*"
        ModifierKeyState.LOCKED -> "$label!"
    }
    // H3: spoken state, so latched/locked never rely on the "*"/"!" glyph alone.
    val spokenState = when (state) {
        ModifierKeyState.OFF -> "Off"
        ModifierKeyState.LATCHED -> "Latched"
        ModifierKeyState.LOCKED -> "Locked"
    }
    Surface(
        onClick = onClick,
        shape = MaterialTheme.shapes.small,
        color = Color.Transparent,
        modifier = Modifier
            .semantics(mergeDescendants = true) {
                stateDescription = spokenState
            }
            .heightIn(min = 48.dp)
            .focusProperties { canFocus = false },
    ) {
        Box(
            contentAlignment = Alignment.Center,
            modifier = Modifier.padding(vertical = 7.dp),
        ) {
            Box(
                contentAlignment = Alignment.Center,
                modifier = Modifier
                    .height(34.dp)
                    .clip(MaterialTheme.shapes.small)
                    .background(containerColor)
                    .border(width = 1.dp, color = borderColor, shape = MaterialTheme.shapes.small)
                    .padding(horizontal = 12.dp),
            ) {
                Text(
                    text = displayText,
                    style = MaterialTheme.typography.labelMedium,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.SemiBold,
                    color = contentColor,
                )
            }
        }
    }
}

@Composable
private fun AccessoryIconButton(
    icon: ImageVector,
    contentDescription: String,
    onClick: () -> Unit,
) {
    Surface(
        onClick = onClick,
        shape = MaterialTheme.shapes.small,
        color = Color.Transparent,
        modifier = Modifier
            .heightIn(min = 48.dp)
            .focusProperties { canFocus = false },
    ) {
        Box(
            contentAlignment = Alignment.Center,
            modifier = Modifier.padding(vertical = 7.dp),
        ) {
            Box(
                contentAlignment = Alignment.Center,
                modifier = Modifier
                    .size(width = 40.dp, height = 34.dp)
                    .clip(MaterialTheme.shapes.small)
                    .background(MaterialTheme.colorScheme.surfaceContainerHigh)
                    .border(
                        width = 1.dp,
                        color = MaterialTheme.colorScheme.outlineVariant,
                        shape = MaterialTheme.shapes.small,
                    ),
            ) {
                Icon(
                    imageVector = icon,
                    contentDescription = contentDescription,
                    modifier = Modifier.size(18.dp),
                    tint = MaterialTheme.colorScheme.onSurface,
                )
            }
        }
    }
}

@Composable
private fun CreatePtyDialog(
    defaultCols: Int,
    defaultRows: Int,
    onDismiss: () -> Unit,
    onCreate: (shell: String, workingDir: String, cols: Int, rows: Int) -> Unit,
) {
    var shell by remember { mutableStateOf("/bin/bash") }
    var workingDir by remember { mutableStateOf("") }
    var cols by remember { mutableStateOf(defaultCols.coerceIn(20, 500).toString()) }
    var rows by remember { mutableStateOf(defaultRows.coerceIn(5, 300).toString()) }
    var validationError by remember { mutableStateOf<String?>(null) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("New Terminal Session") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                OutlinedTextField(
                    value = shell,
                    onValueChange = { shell = it },
                    label = { Text("Shell (blank for default)") },
                    placeholder = { Text("/bin/bash") },
                    singleLine = true,
                )
                OutlinedTextField(
                    value = workingDir,
                    onValueChange = { workingDir = it },
                    label = { Text("Working directory (optional)") },
                    placeholder = { Text("/home/user") },
                    singleLine = true,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = cols,
                        onValueChange = { cols = it.filter(Char::isDigit) },
                        label = { Text("Cols") },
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
                    val parsedCols = cols.toIntOrNull()
                    val parsedRows = rows.toIntOrNull()
                    if (parsedCols == null || parsedCols !in 20..500 ||
                        parsedRows == null || parsedRows !in 5..300
                    ) {
                        validationError = "Columns must be 20–500 and rows 5–300."
                    } else {
                        onCreate(shell.trim(), workingDir.trim(), parsedCols, parsedRows)
                    }
                },
            ) {
                Text("Start")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}

private fun Throwable.shortMessage(): String =
    message?.takeIf { it.isNotBlank() } ?: (this::class.simpleName ?: "Unexpected error")

// Intentional, theme-independent VT100 canvas colors: the terminal emulator must keep
// stable ANSI/256-color contrast (and avoid Material surface tonal shifts) so shell output
// stays legible and unchanged across light/dark themes and dynamic color. These are NOT
// component colors, so they intentionally bypass MaterialTheme.colorScheme roles.
private val TerminalBackgroundColor = Color(0xFF0E1319)
private val TerminalForegroundColor = Color(0xFFE6EDF3)

private const val DEFAULT_PTY_COLS = 80
private const val DEFAULT_PTY_ROWS = 24
private const val DEFAULT_FONT_SIZE_SP = 12f
private const val MIN_FONT_SIZE_SP = 7f
private const val MAX_FONT_SIZE_SP = 24f
private const val FONT_SIZE_STEP_SP = 1f
