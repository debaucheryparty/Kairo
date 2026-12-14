package dev.kairo.os

import android.app.Activity
import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Bundle
import android.view.PixelCopy
import android.view.Window
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Computer
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.Hub
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material.icons.rounded.ViewCarousel
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ElevatedCard
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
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
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.kairo.mobile.core.ConnectionState
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.ui.theme.KairoTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.kairo_client_ffi.FfiClientEvent
import uniffi.kairo_client_ffi.FfiRemoteSurface
import kotlin.math.ceil
import kotlin.math.max

/**
 * Active Surfaces Overview / Recents switcher for Kairo OS.
 */
class KairoRecentsActivity : ComponentActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        KairoOsSession.initialize(this)
        val repo = KairoOsSession.repo(this)

        setContent {
            KairoTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    ActiveSurfacesOverviewScreen(
                        repo = repo,
                        onBack = { finish() },
                        onOpenSurface = { surfaceId ->
                            val intent = KairoSurfaceActivity.createIntent(this, surfaceId).apply {
                                addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                            }
                            startActivity(intent)
                            finish()
                        },
                        onOpenTerminal = { KairoAppsBridge.openTerminal(this) },
                        onOpenFiles = { KairoAppsBridge.openFiles(this) },
                        onOpenSystem = { KairoAppsBridge.openSystemCenter(this) },
                        onOpenGateway = { KairoAppsBridge.openGateway(this) },
                    )
                }
            }
        }
    }

    private var taskThumbnailCaptured = false

    override fun onStop() {
        // Capture exactly one snapshot of the Recents surface for the system task switcher
        // before this window is torn down. `onStop` is the last point where the window is
        // still valid; the decorated view is already gone in `onDestroy`.
        val window = window
        if (!taskThumbnailCaptured && window != null) {
            taskThumbnailCaptured = true
            captureTaskThumbnail(window)
        }
        super.onStop()
    }

    private fun captureTaskThumbnail(window: Window) {
        val decor = window.decorView
        val width = decor.width
        val height = decor.height
        if (width <= 0 || height <= 0) return
        val bitmap = runCatching {
            Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        }.getOrNull() ?: return
        runCatching {
            PixelCopy.request(
                window,
                bitmap,
                { result ->
                    if (result == PixelCopy.SUCCESS) {
                        runCatching {
                            setTaskDescription(ActivityManager.TaskDescription("Recents", bitmap))
                        }
                    }
                },
                android.os.Handler(mainLooper),
            )
        }
    }

    companion object {
        fun createIntent(context: Context): Intent =
            Intent(context, KairoRecentsActivity::class.java).apply {
                addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
                if (context !is Activity) {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
            }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ActiveSurfacesOverviewScreen(
    repo: KairoRepository,
    onBack: () -> Unit,
    onOpenSurface: (String) -> Unit,
    onOpenTerminal: () -> Unit,
    onOpenFiles: () -> Unit,
    onOpenSystem: () -> Unit,
    onOpenGateway: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val connectionState by repo.connectionState.collectAsStateWithLifecycle()
    val surfaces by repo.surfaces.collectAsStateWithLifecycle()
    val snapshots by repo.latestSnapshotBySurface.collectAsStateWithLifecycle()
    var closeTarget by remember { mutableStateOf<FfiRemoteSurface?>(null) }

    LaunchedEffect(connectionState) {
        if (connectionState is ConnectionState.Connected) {
            runCatching { repo.listSurfaces() }
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Column {
                        Text(
                            text = "Active Surfaces",
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            text = when (val state = connectionState) {
                                is ConnectionState.Connected ->
                                    "${surfaces.size} running · ${state.profile.name}"
                                is ConnectionState.Connecting -> "Connecting to ${state.hostName}…"
                                is ConnectionState.Error -> "Connection error"
                                ConnectionState.Disconnected -> "Not connected"
                            },
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(Icons.AutoMirrored.Rounded.ArrowBack, contentDescription = "Back")
                    }
                },
                actions = {
                    IconButton(
                        onClick = {
                            scope.launch { runCatching { repo.listSurfaces() } }
                        },
                    ) {
                        Icon(Icons.Rounded.Refresh, contentDescription = "Refresh active surfaces")
                    }
                },
            )
        },
    ) { innerPadding ->
        LazyVerticalGrid(
            columns = GridCells.Adaptive(minSize = 260.dp),
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding),
            contentPadding = PaddingValues(16.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item(span = { GridItemSpan(maxLineSpan) }) {
                QuickLaunchBar(
                    onOpenTerminal = onOpenTerminal,
                    onOpenFiles = onOpenFiles,
                    onOpenSystem = onOpenSystem,
                    onOpenGateway = onOpenGateway,
                )
            }

            if (surfaces.isEmpty()) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    EmptySurfacesCard(
                        connected = connectionState is ConnectionState.Connected,
                        onOpenGateway = onOpenGateway,
                        onOpenTerminal = onOpenTerminal,
                    )
                }
            } else {
                items(
                    items = surfaces,
                    key = { it.surfaceId },
                ) { surface ->
                    val frame = snapshots[surface.surfaceId]
                    val preview = rememberSurfacePreview(repo, surface.surfaceId, frame)
                    SurfaceOverviewCard(
                        surface = surface,
                        preview = preview.bitmap,
                        frameCodec = frame?.codec,
                        hasFrame = frame != null,
                        fromSnapshot = preview.fromSnapshot,
                        onOpen = {
                            scope.launch {
                                runCatching { repo.focusSurface(surface.surfaceId) }
                                onOpenSurface(surface.surfaceId)
                            }
                        },
                        onClose = { closeTarget = surface },
                    )
                }
            }
        }
    }

    closeTarget?.let { target ->
        val label = target.title.ifBlank {
            target.appId.ifBlank { target.surfaceId }
        }
        AlertDialog(
            onDismissRequest = { closeTarget = null },
            icon = {
                Icon(
                    imageVector = Icons.Rounded.Close,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.error,
                )
            },
            title = { Text("Close remote surface?") },
            text = {
                Text(
                    "\"$label\" stops streaming on the Linux host. " +
                        "Unsaved work inside that app may be lost.",
                )
            },
            confirmButton = {
                // C3/R5.12: closing a surface is destructive and interrupts the user on purpose.
                TextButton(
                    onClick = {
                        val surfaceId = target.surfaceId
                        closeTarget = null
                        scope.launch {
                            runCatching { repo.closeSurface(surfaceId) }
                        }
                    },
                ) {
                    Text("Close surface", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = {
                TextButton(onClick = { closeTarget = null }) { Text("Cancel") }
            },
        )
    }
}

/**
 * Decodes a snapshot only when a new frame identity arrives and keeps the previously
 * decoded bitmap visible while the next one is produced, so cards never flicker back
 * to the placeholder between frames (M7).
 */
/** A card preview plus where it came from, so the label can stay honest. */
private data class SurfacePreview(val bitmap: ImageBitmap?, val fromSnapshot: Boolean)

@Composable
private fun rememberSurfacePreview(
    repo: KairoRepository,
    surfaceId: String,
    frame: FfiClientEvent.SurfaceFrame?,
): SurfacePreview {
    val preview = remember(surfaceId) { mutableStateOf<SurfacePreview?>(null) }
    val stillRequested = remember(surfaceId) { mutableStateOf(false) }
    LaunchedEffect(surfaceId, frame) {
        val latest = frame
        if (latest != null) {
            val decoded = withContext(Dispatchers.Default) { decodeRgbaSnapshot(latest) }
            if (decoded != null) {
                preview.value = SurfacePreview(decoded, fromSnapshot = false)
                return@LaunchedEffect
            }
        }
        // Only the focused surface streams, and H.264 frames cannot be decoded
        // here, so the host is asked for a single still instead of the card
        // pretending there is nothing to show. Once per surface: H.264 frames
        // arrive continuously and must not re-trigger a capture each time.
        if (stillRequested.value) return@LaunchedEffect
        stillRequested.value = true
        val still = repo.snapshotSurface(surfaceId)
        if (still != null && still.success && still.rgba.isNotEmpty()) {
            val decoded = withContext(Dispatchers.Default) {
                decodeRgbaBitmap(still.width.toInt(), still.height.toInt(), still.rgba)
            }
            if (decoded != null) preview.value = SurfacePreview(decoded, fromSnapshot = true)
        }
    }
    return preview.value ?: SurfacePreview(null, fromSnapshot = false)
}

@Composable
private fun QuickLaunchBar(
    onOpenTerminal: () -> Unit,
    onOpenFiles: () -> Unit,
    onOpenSystem: () -> Unit,
    onOpenGateway: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        QuickToolChip(
            icon = Icons.Rounded.Terminal,
            label = "Terminal",
            onClick = onOpenTerminal,
        )
        QuickToolChip(
            icon = Icons.Rounded.Folder,
            label = "Files",
            onClick = onOpenFiles,
        )
        QuickToolChip(
            icon = Icons.Rounded.Tune,
            label = "Control Center",
            onClick = onOpenSystem,
        )
        QuickToolChip(
            icon = Icons.Rounded.Hub,
            label = "Gateway",
            onClick = onOpenGateway,
        )
    }
}

@Composable
private fun QuickToolChip(
    icon: ImageVector,
    label: String,
    onClick: () -> Unit,
) {
    AssistChip(
        onClick = onClick,
        leadingIcon = {
            Icon(
                imageVector = icon,
                contentDescription = null,
                modifier = Modifier.size(18.dp),
            )
        },
        label = { Text(label) },
    )
}

@Composable
private fun SurfaceOverviewCard(
    surface: FfiRemoteSurface,
    preview: ImageBitmap?,
    frameCodec: String?,
    hasFrame: Boolean,
    fromSnapshot: Boolean,
    onOpen: () -> Unit,
    onClose: () -> Unit,
) {
    ElevatedCard(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onOpen),
        shape = RoundedCornerShape(22.dp),
        elevation = CardDefaults.elevatedCardElevation(defaultElevation = 3.dp),
    ) {
        Column {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(172.dp)
                    .background(
                        brush = Brush.linearGradient(
                            listOf(
                                MaterialTheme.colorScheme.surfaceContainerHighest,
                                MaterialTheme.colorScheme.surfaceContainerLow,
                            ),
                        ),
                    ),
                contentAlignment = Alignment.Center,
            ) {
                if (preview != null) {
                    Image(
                        bitmap = preview,
                        contentDescription = "Preview of ${surface.title}",
                        modifier = Modifier.fillMaxSize(),
                        // Show the whole host window; cropping would hide part of what
                        // the Linux host is actually displaying.
                        contentScale = ContentScale.Fit,
                    )
                } else {
                    Column(
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Surface(
                            shape = RoundedCornerShape(16.dp),
                            color = MaterialTheme.colorScheme.primaryContainer,
                            modifier = Modifier.size(48.dp),
                        ) {
                            Box(contentAlignment = Alignment.Center) {
                                Icon(
                                    imageVector = Icons.Rounded.Computer,
                                    contentDescription = null,
                                    tint = MaterialTheme.colorScheme.onPrimaryContainer,
                                )
                            }
                        }
                        Text(
                            // Honest label: report the real codec when a frame exists,
                            // otherwise say there is no frame instead of claiming "live".
                            text = when {
                                // A still wins the label even when an undecodable
                                // H.264 frame also exists, because the picture the
                                // user is looking at came from the snapshot.
                                fromSnapshot -> "SNAPSHOT"
                                hasFrame && !frameCodec.isNullOrBlank() -> frameCodec.uppercase()
                                else -> "NO FRAME"
                            },
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }

                Surface(
                    shape = CircleShape,
                    color = MaterialTheme.colorScheme.inverseSurface,
                    modifier = Modifier
                        .align(Alignment.TopStart)
                        .padding(10.dp),
                ) {
                    Text(
                        text = surface.state.ifBlank { "active" },
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.inverseOnSurface,
                        modifier = Modifier.padding(horizontal = 9.dp, vertical = 3.dp),
                    )
                }

                IconButton(
                    onClick = onClose,
                    // H1: 48dp touch target around a compact 32dp visual disc.
                    modifier = Modifier
                        .align(Alignment.TopEnd)
                        .padding(4.dp)
                        .size(48.dp),
                ) {
                    Box(
                        modifier = Modifier
                            .size(32.dp)
                            .background(MaterialTheme.colorScheme.inverseSurface, CircleShape),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.Close,
                            contentDescription = "Close ${surface.title}",
                            tint = MaterialTheme.colorScheme.inverseOnSurface,
                            modifier = Modifier.size(18.dp),
                        )
                    }
                }
            }

            Column(
                modifier = Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Text(
                    text = surface.title.ifBlank { surface.appId.ifBlank { "Remote Surface" } },
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = buildString {
                        append("${surface.width}×${surface.height}")
                        if (surface.backend.isNotBlank()) {
                            append(" · ")
                            append(surface.backend)
                        }
                        if (surface.appId.isNotBlank()) {
                            append(" · ")
                            append(surface.appId)
                        }
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = "ID: ${surface.surfaceId}",
                    style = MaterialTheme.typography.labelSmall,
                    fontFamily = FontFamily.Monospace,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun EmptySurfacesCard(
    connected: Boolean,
    onOpenGateway: () -> Unit,
    onOpenTerminal: () -> Unit,
) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(22.dp),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        tonalElevation = 1.dp,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 20.dp, vertical = 32.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Icon(
                imageVector = Icons.Rounded.ViewCarousel,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.primary,
                modifier = Modifier.size(40.dp),
            )
            Text(
                text = if (connected) "No active remote surfaces" else "Host disconnected",
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                text = if (connected) {
                    "Launch any Linux desktop app from Kairo OS or open a terminal session to get started."
                } else {
                    "Connect to a Linux host in Kairo Gateway to launch and switch remote GUI surfaces."
                },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(modifier = Modifier.height(4.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (!connected) {
                    FilledTonalButton(onClick = onOpenGateway) {
                        Icon(Icons.Rounded.Hub, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Open Gateway")
                    }
                } else {
                    FilledTonalButton(onClick = onOpenTerminal) {
                        Icon(Icons.Rounded.Terminal, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Open Terminal")
                    }
                }
            }
        }
    }
}

private suspend fun decodeRgbaSnapshot(
    frame: FfiClientEvent.SurfaceFrame,
    maxDimension: Int = 512,
): ImageBitmap? {
    return when {
        frame.codec.equals("raw_rgba", ignoreCase = true) -> decodeRawRgbaSnapshot(frame, maxDimension)
        isH264Codec(frame.codec) -> decodeH264Snapshot(frame)
        else -> null
    }
}

private fun isH264Codec(codec: String): Boolean {
    val normalized = codec.lowercase().replace('-', '_')
    return normalized == "h264" ||
        normalized == "avc" ||
        normalized == "avc1" ||
        normalized.contains("h264") ||
        normalized.contains("avc")
}

/** Decodes a host snapshot (raw RGBA from `SurfaceSnapshot`) into a bitmap. */
private suspend fun decodeRgbaBitmap(
    width: Int,
    height: Int,
    rgba: ByteArray,
): ImageBitmap? {
    if (width <= 0 || height <= 0) return null
    return decodeRawRgbaSnapshot(
        FfiClientEvent.SurfaceFrame(
            surfaceId = "",
            sequence = 0uL,
            width = width.toUInt(),
            height = height.toUInt(),
            codec = "raw_rgba",
            data = rgba,
            x = 0,
            y = 0,
            timestampUs = 0uL,
            isFullFrame = true,
            isKeyframe = true,
            fpsHint = 0u,
            geometryRevision = 0uL,
        ),
        maxDimension = 512,
    )
}

/** Decodes an encoded H.264 keyframe into a bitmap; null when the codec or decode fails. */
private fun decodeH264Snapshot(frame: FfiClientEvent.SurfaceFrame): ImageBitmap? {
    // Only keyframes carry a complete picture; inter-frames depend on prior frames.
    if (!frame.isKeyframe) return null
    if (frame.data.isEmpty()) return null
    return runCatching {
        BitmapFactory.decodeByteArray(frame.data, 0, frame.data.size)
    }.getOrNull()?.asImageBitmap()
}

private suspend fun decodeRawRgbaSnapshot(
    frame: FfiClientEvent.SurfaceFrame,
    maxDimension: Int,
): ImageBitmap? {
    if (!frame.codec.equals("raw_rgba", ignoreCase = true)) return null
    // Delta/partial frames are patches against the previous image and cannot be decoded
    // standalone; only full frames are safe to turn into a preview bitmap.
    if (!frame.isFullFrame) return null
    val width = frame.width.toLong()
    val height = frame.height.toLong()
    if (width <= 0L || height <= 0L || maxDimension <= 0) return null
    val pixelCount = width * height
    if (pixelCount <= 0L || pixelCount > Int.MAX_VALUE / 4) return null
    if (frame.data.size.toLong() < pixelCount * 4L) return null

    val step = max(1, ceil(max(width, height).toDouble() / maxDimension).toInt())
    val outWidth = (width / step).toInt().coerceAtLeast(1)
    val outHeight = (height / step).toInt().coerceAtLeast(1)
    val pixels = IntArray(outWidth * outHeight)

    val rowStride = step * width.toInt()
    var sourceRow = 0
    for (y in 0 until outHeight) {
        // Abandon superseded frames instead of finishing a stale downsample.
        currentCoroutineContext().ensureActive()
        var sourcePixel = sourceRow
        val targetRow = y * outWidth
        for (x in 0 until outWidth) {
            val offset = sourcePixel * 4
            val r = frame.data[offset].toInt() and 0xFF
            val g = frame.data[offset + 1].toInt() and 0xFF
            val b = frame.data[offset + 2].toInt() and 0xFF
            val a = frame.data[offset + 3].toInt() and 0xFF
            pixels[targetRow + x] = (a shl 24) or (r shl 16) or (g shl 8) or b
            sourcePixel += step
        }
        sourceRow += rowStride
    }

    return runCatching {
        Bitmap.createBitmap(pixels, outWidth, outHeight, Bitmap.Config.ARGB_8888)
    }.getOrNull()?.asImageBitmap()
}
