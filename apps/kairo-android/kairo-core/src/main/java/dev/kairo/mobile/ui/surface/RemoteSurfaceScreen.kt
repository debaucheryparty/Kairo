package dev.kairo.mobile.ui.surface

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Color as AndroidColor
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Keyboard
import androidx.compose.material.icons.rounded.KeyboardHide
import androidx.compose.material.icons.rounded.Mouse
import androidx.compose.material.icons.rounded.TouchApp
import androidx.compose.material.icons.rounded.ViewCarousel
import androidx.compose.material.icons.rounded.ZoomIn
import androidx.compose.material3.AssistChip
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.kairo.mobile.core.KairoRepository
import dev.kairo.mobile.video.H264StreamDecoder
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.kairo_client_ffi.FfiClientEvent
import uniffi.kairo_client_ffi.FfiRemoteSurface
import uniffi.kairo_client_ffi.FfiSurfaceInput
import java.util.Locale
import kotlin.math.roundToInt

private const val CODEC_H264 = "h264"
private const val CODEC_RAW_RGBA = "raw_rgba"

private const val EVENT_TOUCH_DOWN = "touchstart"
private const val EVENT_TOUCH_MOVE = "touchmove"
private const val EVENT_TOUCH_UP = "touchend"
private const val EVENT_MOUSE_MOVE = "mousemove"
private const val EVENT_MOUSE_DOWN = "mousedown"
private const val EVENT_MOUSE_UP = "mouseup"
private const val EVENT_WHEEL = "wheel"
private const val EVENT_KEY_DOWN = "keydown"
private const val EVENT_KEY_UP = "keyup"
private const val EVENT_TEXT = "text"

private const val BUTTON_LEFT = 0
private const val BUTTON_RIGHT = 2

private const val DPI_DEFAULT = 96
private val DPI_OPTIONS = listOf(96, 144, 192, 240)

private const val MIN_ZOOM = 1f
private const val MAX_ZOOM = 3f
private const val ZOOM_ACTIVE_THRESHOLD = 1.05f

private const val CONFIGURE_DEBOUNCE_MS = 250L
private const val MAX_IME_BUFFER = 64
private const val WHEEL_STEP_PX = 24f
private const val RGBA_BYTES_PER_PIXEL = 4
private const val DEFAULT_ASPECT = 16f / 9f

/**
 * Full screen remote Linux GUI viewer for one `surfaceId`.
 *
 * * `codec == "h264"` – decoded by [H264StreamDecoder] straight into a [SurfaceView].
 * * `codec == "raw_rgba"` – falls back to an [ImageBitmap] (software blit, low fps path).
 *
 * Input is sent through [KairoRepository.sendInput] in either *Direct Touch* mode (absolute
 * widget → remote frame coordinates) or *Virtual Trackpad* mode (relative deltas, tap to
 * click, two finger wheel scrolling). A multi-surface switcher strip, pinch/zoom virtual canvas
 * fallback, floating trackpad cursor overlay, IME bridge, and quick key bar complete the
 * compositor.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RemoteSurfaceScreen(
    surfaceId: String,
    repo: KairoRepository,
    onBack: () -> Unit,
    onSelectSurface: (String) -> Unit = {},
    onOpenOverview: (() -> Unit)? = null,
) {
    val surfaces by repo.surfaces.collectAsStateWithLifecycle()
    val remoteSurface = surfaces.firstOrNull { it.surfaceId == surfaceId }

    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    val orientationLabel = if (configuration.orientation == Configuration.ORIENTATION_LANDSCAPE) {
        "landscape"
    } else {
        "portrait"
    }
    val keyboardController = LocalSoftwareKeyboardController.current
    val scope = rememberCoroutineScope()

    var trackpadMode by rememberSaveable { mutableStateOf(false) }
    var panZoomMode by rememberSaveable { mutableStateOf(false) }
    var dpi by rememberSaveable { mutableStateOf(DPI_DEFAULT) }
    var showImeBar by rememberSaveable { mutableStateOf(false) }

    var zoomScale by remember { mutableFloatStateOf(MIN_ZOOM) }
    var panOffset by remember { mutableStateOf(Offset.Zero) }

    var viewportSize by remember { mutableStateOf(IntSize.Zero) }
    var videoBoxSize by remember { mutableStateOf(IntSize.Zero) }
    var streamSize by remember { mutableStateOf(IntSize.Zero) }
    var codecName by remember { mutableStateOf(CODEC_H264) }
    var hasFrame by remember { mutableStateOf(false) }
    var fallbackBitmap by remember { mutableStateOf<ImageBitmap?>(null) }
    var imeBuffer by remember { mutableStateOf("") }
    var ctrlLatched by remember { mutableStateOf(false) }
    var altLatched by remember { mutableStateOf(false) }
    var dpiMenuExpanded by remember { mutableStateOf(false) }

    val trackpadCursor = remember { mutableStateOf(Offset.Unspecified) }

    val decoder = remember(surfaceId) {
        H264StreamDecoder(
            onRequestKeyframe = {
                scope.launch { runCatching { repo.requestKeyframe(surfaceId) } }
            },
            onVideoSizeChanged = { width, height ->
                if (width > 0 && height > 0) streamSize = IntSize(width, height)
            },
        )
    }

    val hintWidth = remoteSurface?.width?.toInt()?.takeIf { it > 0 } ?: streamSize.width
    val hintHeight = remoteSurface?.height?.toInt()?.takeIf { it > 0 } ?: streamSize.height
    val remoteWidth = streamSize.width.takeIf { it > 0 } ?: hintWidth
    val remoteHeight = streamSize.height.takeIf { it > 0 } ?: hintHeight
    val aspect = if (remoteWidth > 0 && remoteHeight > 0) {
        remoteWidth.toFloat() / remoteHeight.toFloat()
    } else {
        DEFAULT_ASPECT
    }

    val resetZoom: () -> Unit = {
        zoomScale = MIN_ZOOM
        panOffset = Offset.Zero
    }

    // --- lifecycle -------------------------------------------------------------------

    LaunchedEffect(surfaceId) {
        hasFrame = false
        codecName = CODEC_H264
        streamSize = IntSize.Zero
        fallbackBitmap = null
        trackpadCursor.value = Offset.Unspecified
        zoomScale = MIN_ZOOM
        panOffset = Offset.Zero
        runCatching { repo.focusSurface(surfaceId) }
    }

    DisposableEffect(surfaceId, decoder) {
        onDispose { decoder.release() }
    }

    val keepScreenOnActivity = remember(context) { context.findActivity() }
    DisposableEffect(keepScreenOnActivity) {
        val window = keepScreenOnActivity?.window
        window?.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose { window?.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }
    }

    LaunchedEffect(surfaceId, viewportSize, dpi, orientationLabel) {
        if (viewportSize.width <= 0 || viewportSize.height <= 0) return@LaunchedEffect
        delay(CONFIGURE_DEBOUNCE_MS)
        runCatching {
            repo.configureSurface(
                surfaceId,
                viewportSize.width.toUInt(),
                viewportSize.height.toUInt(),
                dpi.toUInt(),
                orientationLabel,
            )
        }
    }

    // --- video pipeline --------------------------------------------------------------

    val surfaceView = remember {
        SurfaceView(context).apply {
            setBackgroundColor(AndroidColor.BLACK)
            holder.setKeepScreenOn(true)
        }
    }

    DisposableEffect(surfaceView, decoder) {
        val attachWidth = hintWidth
        val attachHeight = hintHeight
        val callback = object : SurfaceHolder.Callback {
            override fun surfaceCreated(holder: SurfaceHolder) {
                decoder.attachSurface(holder.surface, attachWidth, attachHeight)
            }

            override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = Unit

            override fun surfaceDestroyed(holder: SurfaceHolder) {
                decoder.detachSurface()
            }
        }
        surfaceView.holder.addCallback(callback)
        val current = surfaceView.holder.surface
        if (current != null && current.isValid) {
            decoder.attachSurface(current, attachWidth, attachHeight)
        }
        onDispose {
            surfaceView.holder.removeCallback(callback)
            decoder.detachSurface()
        }
    }

    LaunchedEffect(surfaceId, decoder) {
        repo.activeSurfaceFrames
            .filter { it.surfaceId == surfaceId }
            .collect { frame ->
                codecName = frame.codec
                hasFrame = true
                when (frame.codec) {
                    CODEC_H264 -> withContext(Dispatchers.Default) {
                        decoder.feed(
                            frame.data,
                            frame.width.toInt(),
                            frame.height.toInt(),
                            frame.isKeyframe,
                        )
                    }

                    CODEC_RAW_RGBA -> {
                        if (frame.isFullFrame) {
                            streamSize = IntSize(frame.width.toInt(), frame.height.toInt())
                        }
                        val bitmap = withContext(Dispatchers.Default) {
                            decodeRgbaFrame(frame, fallbackBitmap?.asAndroidBitmap())
                        }
                        if (bitmap != null) fallbackBitmap = bitmap
                    }
                }
            }
    }

    // --- IME bridging ----------------------------------------------------------------

    LaunchedEffect(showImeBar) {
        if (showImeBar) {
            keyboardController?.show()
        } else {
            keyboardController?.hide()
        }
    }

    BackHandler(enabled = showImeBar) { showImeBar = false }

    val onImeValueChange: (String) -> Unit = { updated ->
        val capped = if (updated.length > MAX_IME_BUFFER) updated.takeLast(MAX_IME_BUFFER) else updated
        when {
            capped.startsWith(imeBuffer) -> {
                val added = capped.substring(imeBuffer.length)
                if (added.isNotEmpty()) {
                    scope.launch { repo.sendSurfaceEvent(surfaceId, EVENT_TEXT, text = added) }
                }
            }

            imeBuffer.startsWith(capped) -> {
                val removed = imeBuffer.length - capped.length
                scope.launch {
                    repeat(removed) {
                        repo.sendKeyStroke(surfaceId, "Backspace", ctrl = false, alt = false)
                    }
                }
            }

            else -> {
                val removed = imeBuffer.length
                scope.launch {
                    repeat(removed) {
                        repo.sendKeyStroke(surfaceId, "Backspace", ctrl = false, alt = false)
                    }
                    repo.sendSurfaceEvent(surfaceId, EVENT_TEXT, text = capped)
                }
            }
        }
        imeBuffer = capped
    }

    val onImeSend: () -> Unit = {
        scope.launch {
            repo.sendKeyStroke(surfaceId, "Enter", ctrl = ctrlLatched, alt = altLatched)
        }
        imeBuffer = ""
        keyboardController?.show()
    }

    val onQuickKey: (String) -> Unit = { key ->
        scope.launch { repo.sendKeyStroke(surfaceId, key, ctrl = ctrlLatched, alt = altLatched) }
    }

    val onRightClick: () -> Unit = {
        val cursor = ensureCursor(trackpadCursor.value, remoteWidth, remoteHeight)
        trackpadCursor.value = cursor
        val x = cursor.x.roundToInt()
        val y = cursor.y.roundToInt()
        scope.launch {
            repo.sendSurfaceEvent(surfaceId, EVENT_MOUSE_DOWN, x = x, y = y, button = BUTTON_RIGHT)
            repo.sendSurfaceEvent(surfaceId, EVENT_MOUSE_UP, x = x, y = y, button = BUTTON_RIGHT)
        }
    }

    val onSyncKeyframe: () -> Unit = {
        scope.launch {
            repo.resetSurfaceJitter(surfaceId)
            runCatching { repo.requestKeyframe(surfaceId) }
        }
    }

    val onCloseSurface: () -> Unit = {
        scope.launch {
            runCatching { repo.closeSurface(surfaceId) }
            onBack()
        }
    }

    val showSurfaceBar = surfaces.size > 1 || onOpenOverview != null

    // --- composition -----------------------------------------------------------------

    Scaffold(
        contentWindowInsets = WindowInsets.safeDrawing,
        topBar = {
            Column {
                TopAppBar(
                    title = {
                        Column {
                            Text(
                                text = remoteSurface?.title?.takeIf { it.isNotBlank() } ?: "Remote surface",
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(
                                text = buildString {
                                    append(if (trackpadMode) "Trackpad" else "Direct touch")
                                    append(" · ")
                                    append(orientationLabel)
                                    if (remoteWidth > 0 && remoteHeight > 0) {
                                        append(" · ")
                                        append(remoteWidth)
                                        append("×")
                                        append(remoteHeight)
                                    }
                                },
                                style = MaterialTheme.typography.labelSmall,
                                maxLines = 1,
                            )
                        }
                    },
                    navigationIcon = {
                        IconButton(onClick = onBack) {
                            Icon(Icons.AutoMirrored.Rounded.ArrowBack, contentDescription = "Back")
                        }
                    },
                    actions = {
                        IconButton(onClick = { trackpadMode = !trackpadMode }) {
                            Icon(
                                imageVector = if (trackpadMode) Icons.Rounded.Mouse else Icons.Rounded.TouchApp,
                                contentDescription = "Toggle pointer mode",
                            )
                        }
                        Box {
                            TextButton(onClick = { dpiMenuExpanded = true }) {
                                Text("$dpi dpi")
                            }
                            DropdownMenu(
                                expanded = dpiMenuExpanded,
                                onDismissRequest = { dpiMenuExpanded = false },
                            ) {
                                DPI_OPTIONS.forEach { option ->
                                    DropdownMenuItem(
                                        text = { Text("$option dpi") },
                                        onClick = {
                                            dpi = option
                                            dpiMenuExpanded = false
                                        },
                                        trailingIcon = {
                                            if (dpi == option) {
                                                Icon(Icons.Rounded.Check, contentDescription = null)
                                            }
                                        },
                                    )
                                }
                            }
                        }
                        IconButton(onClick = { showImeBar = !showImeBar }) {
                            Icon(
                                imageVector = if (showImeBar) Icons.Rounded.KeyboardHide else Icons.Rounded.Keyboard,
                                contentDescription = "Toggle keyboard",
                            )
                        }
                    },
                )
                if (showSurfaceBar) {
                    SurfaceSwitcherBar(
                        surfaces = surfaces,
                        activeSurfaceId = surfaceId,
                        onSelectSurface = onSelectSurface,
                        onOpenOverview = onOpenOverview,
                    )
                }
            }
        },
        bottomBar = {
            Column {
                if (showImeBar) {
                    ImeInputBar(
                        value = imeBuffer,
                        onValueChange = onImeValueChange,
                        onSend = onImeSend,
                    )
                }
                QuickKeyBar(
                    ctrlLatched = ctrlLatched,
                    altLatched = altLatched,
                    panZoomMode = panZoomMode,
                    zoomScale = zoomScale,
                    onToggleCtrl = { ctrlLatched = !ctrlLatched },
                    onToggleAlt = { altLatched = !altLatched },
                    onTogglePanZoom = { panZoomMode = !panZoomMode },
                    onResetZoom = resetZoom,
                    onKey = onQuickKey,
                    onRightClick = onRightClick,
                    onRequestIdr = onSyncKeyframe,
                    onClose = onCloseSurface,
                )
            }
        },
    ) { innerPadding ->
        val viewportTransformModifier = if (panZoomMode) {
            Modifier.pointerInput(panZoomMode, viewportSize) {
                detectTransformGestures { _, pan, zoom, _ ->
                    val nextScale = (zoomScale * zoom).coerceIn(MIN_ZOOM, MAX_ZOOM)
                    val maxPanX = (viewportSize.width * (nextScale - 1f)) / 2f
                    val maxPanY = (viewportSize.height * (nextScale - 1f)) / 2f
                    zoomScale = nextScale
                    panOffset = if (nextScale <= 1.01f) {
                        Offset.Zero
                    } else {
                        Offset(
                            x = (panOffset.x + pan.x).coerceIn(-maxPanX, maxPanX),
                            y = (panOffset.y + pan.y).coerceIn(-maxPanY, maxPanY),
                        )
                    }
                }
            }
        } else {
            Modifier
        }

        Box(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding)
                .background(Color.Black)
                .clipToBounds()
                .onSizeChanged { viewportSize = it }
                .then(viewportTransformModifier),
            contentAlignment = Alignment.Center,
        ) {
            val interactionModifier = if (panZoomMode) {
                Modifier
            } else {
                Modifier.pointerInput(trackpadMode, remoteWidth, remoteHeight) {
                    coroutineScope {
                        val inputQueue = Channel<FfiSurfaceInput>(Channel.UNLIMITED)
                        val senderJob = launch {
                            for (input in inputQueue) {
                                runCatching { repo.sendInput(input) }
                            }
                        }
                        try {
                            val enqueue: (FfiSurfaceInput) -> Unit = { input ->
                                inputQueue.trySend(input)
                            }
                            if (trackpadMode) {
                                handleTrackpadGestures(
                                    enqueueInput = enqueue,
                                    surfaceId = surfaceId,
                                    remoteWidth = remoteWidth,
                                    remoteHeight = remoteHeight,
                                    cursorState = trackpadCursor,
                                )
                            } else {
                                handleDirectTouchGestures(
                                    enqueueInput = enqueue,
                                    surfaceId = surfaceId,
                                    remoteWidth = remoteWidth,
                                    remoteHeight = remoteHeight,
                                )
                            }
                        } finally {
                            inputQueue.close()
                            senderJob.cancel()
                        }
                    }
                }
            }

            Box(
                modifier = Modifier
                    .aspectRatio(aspect)
                    .onSizeChanged { videoBoxSize = it }
                    .graphicsLayer {
                        scaleX = zoomScale
                        scaleY = zoomScale
                        translationX = panOffset.x
                        translationY = panOffset.y
                    },
            ) {
                val videoModifier = Modifier
                    .fillMaxSize()
                    .then(interactionModifier)

                if (codecName == CODEC_H264) {
                    AndroidView(
                        factory = { surfaceView },
                        modifier = videoModifier,
                    )
                } else {
                    val bitmap = fallbackBitmap
                    if (bitmap != null) {
                        Image(
                            bitmap = bitmap,
                            contentDescription = "Remote surface",
                            modifier = videoModifier,
                            contentScale = ContentScale.FillBounds,
                        )
                    } else {
                        Box(modifier = videoModifier.background(Color.Black))
                    }
                }

                if (
                    trackpadMode &&
                    trackpadCursor.value != Offset.Unspecified &&
                    remoteWidth > 0 &&
                    remoteHeight > 0 &&
                    videoBoxSize.width > 0 &&
                    videoBoxSize.height > 0
                ) {
                    val fx = (trackpadCursor.value.x / remoteWidth.toFloat()).coerceIn(0f, 1f)
                    val fy = (trackpadCursor.value.y / remoteHeight.toFloat()).coerceIn(0f, 1f)
                    TrackpadCursorOverlay(
                        xPx = (fx * videoBoxSize.width).roundToInt(),
                        yPx = (fy * videoBoxSize.height).roundToInt(),
                    )
                }
            }

            if (!hasFrame) {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(32.dp),
                        strokeWidth = 3.dp,
                        color = Color.White,
                    )
                    Spacer(modifier = Modifier.height(8.dp))
                    Text(
                        text = "Waiting for video stream…",
                        color = Color.White.copy(alpha = 0.8f),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }

            Row(
                modifier = Modifier
                    .align(Alignment.TopStart)
                    .padding(8.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Surface(
                    color = Color.Black.copy(alpha = 0.55f),
                    shape = MaterialTheme.shapes.small,
                ) {
                    Text(
                        text = if (trackpadMode) "Trackpad" else "Direct touch",
                        color = Color.White,
                        style = MaterialTheme.typography.labelSmall,
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                    )
                }

                Surface(
                    color = if (panZoomMode) {
                        MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.92f)
                    } else {
                        Color.Black.copy(alpha = 0.55f)
                    },
                    shape = MaterialTheme.shapes.small,
                    modifier = Modifier.clickable { panZoomMode = !panZoomMode },
                ) {
                    Row(
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.ZoomIn,
                            contentDescription = null,
                            tint = if (panZoomMode) {
                                MaterialTheme.colorScheme.onPrimaryContainer
                            } else {
                                Color.White
                            },
                            modifier = Modifier.size(14.dp),
                        )
                        Text(
                            text = if (panZoomMode) {
                                "Pan/Zoom ${String.format(Locale.US, "%.1fx", zoomScale)}"
                            } else {
                                "Fit"
                            },
                            color = if (panZoomMode) {
                                MaterialTheme.colorScheme.onPrimaryContainer
                            } else {
                                Color.White
                            },
                            style = MaterialTheme.typography.labelSmall,
                        )
                    }
                }

                if (zoomScale > ZOOM_ACTIVE_THRESHOLD) {
                    Surface(
                        color = MaterialTheme.colorScheme.tertiaryContainer.copy(alpha = 0.92f),
                        shape = CircleShape,
                        modifier = Modifier.clickable(onClick = resetZoom),
                    ) {
                        Text(
                            text = "Reset 1x",
                            color = MaterialTheme.colorScheme.onTertiaryContainer,
                            style = MaterialTheme.typography.labelSmall,
                            modifier = Modifier.padding(horizontal = 9.dp, vertical = 4.dp),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun SurfaceSwitcherBar(
    surfaces: List<FfiRemoteSurface>,
    activeSurfaceId: String,
    onSelectSurface: (String) -> Unit,
    onOpenOverview: (() -> Unit)?,
) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        tonalElevation = 1.dp,
    ) {
        Column {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState())
                    .padding(horizontal = 12.dp, vertical = 4.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                surfaces.forEach { surface ->
                    val selected = surface.surfaceId == activeSurfaceId
                    val label = surface.title.ifBlank {
                        surface.appId.ifBlank { surface.surfaceId.take(8) }
                    }
                    FilterChip(
                        selected = selected,
                        onClick = { onSelectSurface(surface.surfaceId) },
                        label = {
                            Text(
                                text = label,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        },
                    )
                }
                if (onOpenOverview != null) {
                    AssistChip(
                        onClick = onOpenOverview,
                        leadingIcon = {
                            Icon(
                                imageVector = Icons.Rounded.ViewCarousel,
                                contentDescription = null,
                                modifier = Modifier.size(16.dp),
                            )
                        },
                        label = { Text("Overview") },
                    )
                }
            }
            HorizontalDivider()
        }
    }
}

@Composable
private fun TrackpadCursorOverlay(
    xPx: Int,
    yPx: Int,
) {
    Box(modifier = Modifier.fillMaxSize()) {
        Canvas(
            modifier = Modifier
                .offset { IntOffset(xPx, yPx) }
                .size(22.dp),
        ) {
            val pointer = Path().apply {
                moveTo(0f, 0f)
                lineTo(0f, size.height * 0.85f)
                lineTo(size.width * 0.30f, size.height * 0.64f)
                lineTo(size.width * 0.56f, size.height * 0.96f)
                lineTo(size.width * 0.72f, size.height * 0.86f)
                lineTo(size.width * 0.48f, size.height * 0.54f)
                lineTo(size.width * 0.82f, size.height * 0.50f)
                close()
            }
            drawPath(
                path = pointer,
                color = Color(0xFF0B0F14),
                style = Stroke(width = 4.5f),
            )
            drawPath(
                path = pointer,
                color = Color(0xFF8CF7E4),
            )
        }
    }
}

// -------------------------------------------------------------------------------------
// Input gestures
// -------------------------------------------------------------------------------------

/**
 * Direct touch: absolute widget coordinates are mapped onto the remote frame dimensions
 * and streamed as `touch_down` / `touch_move` / `touch_up`.
 */
private suspend fun PointerInputScope.handleDirectTouchGestures(
    enqueueInput: (FfiSurfaceInput) -> Unit,
    surfaceId: String,
    remoteWidth: Int,
    remoteHeight: Int,
) {
    if (size.width <= 0 || size.height <= 0 || remoteWidth <= 0 || remoteHeight <= 0) return
    val maxX = (remoteWidth - 1).coerceAtLeast(0)
    val maxY = (remoteHeight - 1).coerceAtLeast(0)

    fun mapPoint(position: Offset): Pair<Int, Int> {
        val x = (position.x / size.width * remoteWidth).roundToInt().coerceIn(0, maxX)
        val y = (position.y / size.height * remoteHeight).roundToInt().coerceIn(0, maxY)
        return x to y
    }

    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false)
        var last = mapPoint(down.position)
        enqueueInput(surfaceInput(surfaceId, EVENT_TOUCH_DOWN, x = last.first, y = last.second))
        down.consume()

        var upSent = false
        while (!upSent) {
            val event = awaitPointerEvent()
            val change = event.changes.firstOrNull { it.id == down.id } ?: break
            if (!change.pressed) {
                val point = mapPoint(change.position)
                enqueueInput(surfaceInput(surfaceId, EVENT_TOUCH_UP, x = point.first, y = point.second))
                change.consume()
                upSent = true
            } else if (change.positionChanged()) {
                last = mapPoint(change.position)
                enqueueInput(surfaceInput(surfaceId, EVENT_TOUCH_MOVE, x = last.first, y = last.second))
                change.consume()
            }
        }
        if (!upSent) {
            // Pointer was cancelled without an explicit up event.
            enqueueInput(surfaceInput(surfaceId, EVENT_TOUCH_UP, x = last.first, y = last.second))
        }
    }
}

/**
 * Virtual trackpad: one finger sends relative `mouse_move` deltas for a locally tracked
 * remote cursor, a tap becomes a left click and two fingers emit `wheel` scrolling.
 */
private suspend fun PointerInputScope.handleTrackpadGestures(
    enqueueInput: (FfiSurfaceInput) -> Unit,
    surfaceId: String,
    remoteWidth: Int,
    remoteHeight: Int,
    cursorState: MutableState<Offset>,
) {
    if (size.width <= 0 || size.height <= 0 || remoteWidth <= 0 || remoteHeight <= 0) return
    val scaleX = remoteWidth.toFloat() / size.width
    val scaleY = remoteHeight.toFloat() / size.height
    val maxX = (remoteWidth - 1).coerceAtLeast(0).toFloat()
    val maxY = (remoteHeight - 1).coerceAtLeast(0).toFloat()

    fun currentCursor(): Offset {
        val current = cursorState.value
        return if (current == Offset.Unspecified) Offset(maxX / 2f, maxY / 2f) else current
    }

    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false)
        cursorState.value = currentCursor()
        var cursor = cursorState.value
        var lastCentroid = down.position
        var travelled = 0f
        var maxPointers = 1
        var scrollY = 0f
        var scrollX = 0f
        down.consume()

        while (true) {
            val event = awaitPointerEvent()
            val pressed = event.changes.filter { it.pressed }
            if (pressed.isEmpty()) break

            maxPointers = maxOf(maxPointers, pressed.size)
            val centroid = pressed.fold(Offset.Zero) { acc, change -> acc + change.position } /
                pressed.size.toFloat()
            val centroidDelta = centroid - lastCentroid
            lastCentroid = centroid

            if (pressed.size >= 2) {
                scrollY += centroidDelta.y
                scrollX += centroidDelta.x
                while (scrollY <= -WHEEL_STEP_PX) {
                    scrollY += WHEEL_STEP_PX
                    enqueueInput(surfaceInput(surfaceId, EVENT_WHEEL, deltaY = 1))
                }
                while (scrollY >= WHEEL_STEP_PX) {
                    scrollY -= WHEEL_STEP_PX
                    enqueueInput(surfaceInput(surfaceId, EVENT_WHEEL, deltaY = -1))
                }
                while (scrollX <= -WHEEL_STEP_PX) {
                    scrollX += WHEEL_STEP_PX
                    enqueueInput(surfaceInput(surfaceId, EVENT_WHEEL, deltaX = 1))
                }
                while (scrollX >= WHEEL_STEP_PX) {
                    scrollX -= WHEEL_STEP_PX
                    enqueueInput(surfaceInput(surfaceId, EVENT_WHEEL, deltaX = -1))
                }
                travelled += centroidDelta.getDistance()
                event.changes.forEach { it.consume() }
            } else {
                val change = pressed.first()
                if (change.positionChanged()) {
                    val step = change.position - change.previousPosition
                    cursor = Offset(
                        (cursor.x + step.x * scaleX).coerceIn(0f, maxX),
                        (cursor.y + step.y * scaleY).coerceIn(0f, maxY),
                    )
                    cursorState.value = cursor
                    travelled += step.getDistance()
                    enqueueInput(
                        surfaceInput(
                            surfaceId,
                            EVENT_MOUSE_MOVE,
                            x = cursor.x.roundToInt(),
                            y = cursor.y.roundToInt(),
                            deltaX = step.x.roundToInt(),
                            deltaY = step.y.roundToInt(),
                        ),
                    )
                    change.consume()
                }
            }
        }

        if (maxPointers == 1 && travelled < viewConfiguration.touchSlop) {
            val point = currentCursor()
            val x = point.x.roundToInt()
            val y = point.y.roundToInt()
            enqueueInput(surfaceInput(surfaceId, EVENT_MOUSE_DOWN, x = x, y = y, button = BUTTON_LEFT))
            enqueueInput(surfaceInput(surfaceId, EVENT_MOUSE_UP, x = x, y = y, button = BUTTON_LEFT))
        }
    }
}

// -------------------------------------------------------------------------------------
// Input helpers
// -------------------------------------------------------------------------------------

/**
 * Builds a wire ready [FfiSurfaceInput]. Field order mirrors the UniFFI record:
 * `surface_id, event_type, x, y, button, key, delta_x, delta_y, text, pointer_id`.
 */
private fun surfaceInput(
    surfaceId: String,
    eventType: String,
    x: Int = 0,
    y: Int = 0,
    button: Int = 0,
    key: String = "",
    deltaX: Int = 0,
    deltaY: Int = 0,
    text: String = "",
    pointerId: Int = 0,
): FfiSurfaceInput = FfiSurfaceInput(
    surfaceId,
    eventType,
    x,
    y,
    button.toUInt(),
    key,
    deltaX,
    deltaY,
    text,
    pointerId.toUInt(),
)

private suspend fun KairoRepository.sendSurfaceEvent(
    surfaceId: String,
    eventType: String,
    x: Int = 0,
    y: Int = 0,
    button: Int = 0,
    key: String = "",
    deltaX: Int = 0,
    deltaY: Int = 0,
    text: String = "",
    pointerId: Int = 0,
) {
    runCatching {
        sendInput(
            surfaceInput(
                surfaceId = surfaceId,
                eventType = eventType,
                x = x,
                y = y,
                button = button,
                key = key,
                deltaX = deltaX,
                deltaY = deltaY,
                text = text,
                pointerId = pointerId,
            ),
        )
    }
}

/** Sends a key press framed by its latched modifiers (`key_down` / `key_up` pairs). */
private suspend fun KairoRepository.sendKeyStroke(
    surfaceId: String,
    key: String,
    ctrl: Boolean,
    alt: Boolean,
) {
    if (ctrl) sendSurfaceEvent(surfaceId, EVENT_KEY_DOWN, key = "Control")
    if (alt) sendSurfaceEvent(surfaceId, EVENT_KEY_DOWN, key = "Alt")
    sendSurfaceEvent(surfaceId, EVENT_KEY_DOWN, key = key)
    sendSurfaceEvent(surfaceId, EVENT_KEY_UP, key = key)
    if (alt) sendSurfaceEvent(surfaceId, EVENT_KEY_UP, key = "Alt")
    if (ctrl) sendSurfaceEvent(surfaceId, EVENT_KEY_UP, key = "Control")
}

private fun ensureCursor(current: Offset, width: Int, height: Int): Offset {
    if (width <= 0 || height <= 0) return Offset.Zero
    return if (current == Offset.Unspecified) {
        Offset((width - 1).coerceAtLeast(0) / 2f, (height - 1).coerceAtLeast(0) / 2f)
    } else {
        current
    }
}

private fun Context.findActivity(): Activity? {
    var current: Context? = this
    while (current is ContextWrapper) {
        if (current is Activity) return current
        current = current.baseContext
    }
    return current as? Activity
}

/**
 * Converts one BGRA/RGBA frame from the agent into an [ImageBitmap].
 *
 * The host already validates the codec payload as RGBA (`raw_rgba`), so the byte order is
 * `R, G, B, A`. Partial damage rectangles (when [FfiClientEvent.SurfaceFrame.isFullFrame] is
 * false) are blitted into the previous bitmap instead of allocating a new one.
 */
private fun decodeRgbaFrame(
    frame: FfiClientEvent.SurfaceFrame,
    previous: Bitmap?,
): ImageBitmap? {
    val width = frame.width.toInt()
    val height = frame.height.toInt()
    if (width <= 0 || height <= 0) return null
    val required = width * height * RGBA_BYTES_PER_PIXEL
    if (frame.data.size < required) return null

    val pixels = IntArray(width * height)
    var source = 0
    for (index in pixels.indices) {
        val r = frame.data[source].toInt() and 0xFF
        val g = frame.data[source + 1].toInt() and 0xFF
        val b = frame.data[source + 2].toInt() and 0xFF
        val a = frame.data[source + 3].toInt() and 0xFF
        pixels[index] = (a shl 24) or (r shl 16) or (g shl 8) or b
        source += RGBA_BYTES_PER_PIXEL
    }

    val offsetX = frame.x
    val offsetY = frame.y
    val canBlitIntoPrevious = !frame.isFullFrame &&
        previous != null &&
        previous.isMutable &&
        offsetX >= 0 &&
        offsetY >= 0 &&
        offsetX + width <= previous.width &&
        offsetY + height <= previous.height

    if (canBlitIntoPrevious && previous != null) {
        previous.setPixels(pixels, 0, width, offsetX, offsetY, width, height)
        return previous.asImageBitmap()
    }

    val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
    bitmap.setPixels(pixels, 0, width, 0, 0, width, height)
    return bitmap.asImageBitmap()
}

// -------------------------------------------------------------------------------------
// Bars
// -------------------------------------------------------------------------------------

@Composable
private fun ImeInputBar(
    value: String,
    onValueChange: (String) -> Unit,
    onSend: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Surface(
        modifier = modifier.fillMaxWidth(),
        color = MaterialTheme.colorScheme.surfaceVariant,
        tonalElevation = 3.dp,
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 8.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BasicTextField(
                value = value,
                onValueChange = onValueChange,
                modifier = Modifier
                    .weight(1f)
                    .padding(horizontal = 8.dp, vertical = 6.dp),
                singleLine = true,
                textStyle = MaterialTheme.typography.bodyLarge.copy(
                    color = MaterialTheme.colorScheme.onSurface,
                ),
                cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                keyboardActions = KeyboardActions(
                    onSend = { onSend() },
                    onDone = { onSend() },
                ),
                decorationBox = { innerTextField ->
                    Box {
                        if (value.isEmpty()) {
                            Text(
                                text = "Type to send to the remote desktop…",
                                style = MaterialTheme.typography.bodyLarge,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        innerTextField()
                    }
                },
            )
            TextButton(onClick = onSend) {
                Text("Enter")
            }
        }
    }
}

@Composable
private fun QuickKeyBar(
    ctrlLatched: Boolean,
    altLatched: Boolean,
    panZoomMode: Boolean,
    zoomScale: Float,
    onToggleCtrl: () -> Unit,
    onToggleAlt: () -> Unit,
    onTogglePanZoom: () -> Unit,
    onResetZoom: () -> Unit,
    onKey: (String) -> Unit,
    onRightClick: () -> Unit,
    onRequestIdr: () -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Surface(
        modifier = modifier.fillMaxWidth(),
        color = MaterialTheme.colorScheme.surface,
        tonalElevation = 2.dp,
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .padding(horizontal = 8.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            FilterChip(
                selected = panZoomMode,
                onClick = onTogglePanZoom,
                label = { Text(if (panZoomMode) "Pan/Zoom" else "Fit") },
            )
            if (zoomScale > ZOOM_ACTIVE_THRESHOLD) {
                QuickKeyChip(label = "Reset 1x", onClick = onResetZoom)
            }
            QuickKeyChip(label = "Esc") { onKey("Escape") }
            QuickKeyChip(label = "Tab") { onKey("Tab") }
            FilterChip(
                selected = ctrlLatched,
                onClick = onToggleCtrl,
                label = { Text("Ctrl") },
            )
            FilterChip(
                selected = altLatched,
                onClick = onToggleAlt,
                label = { Text("Alt") },
            )
            QuickKeyChip(label = "↑") { onKey("ArrowUp") }
            QuickKeyChip(label = "↓") { onKey("ArrowDown") }
            QuickKeyChip(label = "←") { onKey("ArrowLeft") }
            QuickKeyChip(label = "→") { onKey("ArrowRight") }
            QuickKeyChip(label = "Right-Click", onClick = onRightClick)
            QuickKeyChip(label = "IDR Sync", onClick = onRequestIdr)
            QuickKeyChip(label = "Close", onClick = onClose)
        }
    }
}

@Composable
private fun QuickKeyChip(label: String, onClick: () -> Unit) {
    AssistChip(
        onClick = onClick,
        label = {
            Text(text = label, maxLines = 1)
        },
    )
}
