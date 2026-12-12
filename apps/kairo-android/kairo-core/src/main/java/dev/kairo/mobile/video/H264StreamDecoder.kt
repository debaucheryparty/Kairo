package dev.kairo.mobile.video

import android.media.MediaCodec
import android.media.MediaFormat
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import java.nio.ByteBuffer

private const val MIME_TYPE_H264 = "video/avc"
private const val CSD_KEY_SPS = "csd-0"
private const val CSD_KEY_PPS = "csd-1"
private const val TAG = "H264StreamDecoder"

private const val INPUT_TIMEOUT_US = 10_000L
private const val FRAME_PTS_STEP_US = 16_667L
private const val MAX_INPUT_QUEUE_ATTEMPTS = 8

/**
 * Hardware H.264 (Annex-B) decoder that renders straight into an [android.view.Surface].
 *
 * The decoder never touches pixel data: decoded frames are handed to the platform
 * compositor through `releaseOutputBuffer(index, render = true)`, which keeps CPU copies
 * at zero (important for Snapdragon 662 / Adreno 610 class devices).
 *
 * Lifecycle:
 * ```
 * decoder.attachSurface(surface, 1280, 720)  // SurfaceView created / swapped
 * decoder.feed(annexBByteArray, width, height, isKeyframe)
 * decoder.detachSurface()                    // SurfaceView destroyed
 * decoder.release()                          // screen left for good
 * ```
 *
 * The decoder waits for an IDR before queueing pictures and re-creates the codec
 * when the stream resolution changes. [onRequestKeyframe] lets the host supply
 * an IDR when the decoder needs to resynchronise.
 *
 * Public methods serialise on an internal lock. The size-change callback runs inside
 * the lock and the keyframe request callback runs after the lock is released.
 */
class H264StreamDecoder(
    private val onRequestKeyframe: () -> Unit = {},
    private val onVideoSizeChanged: (width: Int, height: Int) -> Unit = { _, _ -> },
) {

    private val lock = Any()
    private val bufferInfo = MediaCodec.BufferInfo()
    private val syncPolicy = DecoderSyncPolicy(SystemClock::elapsedRealtime)

    private var surface: Surface? = null
    private var codec: MediaCodec? = null

    private var configuredWidth = 0
    private var configuredHeight = 0
    private var streamWidth = 0
    private var streamHeight = 0
    private var pendingSps: ByteArray? = null
    private var pendingPps: ByteArray? = null
    private var released = false

    private var frameCounter = 0L
    private var keyframeRequestPending = false

    /** Width of the stream currently configured on the MediaCodec, or `0`. */
    val videoWidth: Int
        get() = synchronized(lock) { configuredWidth }

    /** Height of the stream currently configured on the MediaCodec, or `0`. */
    val videoHeight: Int
        get() = synchronized(lock) { configuredHeight }

    /** `true` once a MediaCodec instance is configured and running. */
    val isConfigured: Boolean
        get() = synchronized(lock) { codec != null }

    /**
     * Attaches (or replaces) the render target. [width] / [height] are the best known
     * stream dimensions; pass `0` when unknown and the first decoded frame will drive the
     * real configuration.
     */
    fun attachSurface(surface: Surface, width: Int, height: Int) {
        synchronized(lock) {
            if (released) return
            if (this.surface === surface) return
            releaseCodecLocked()
            this.surface = surface
            streamWidth = width
            streamHeight = height
            resetSyncLocked()
            requestKeyframeLocked(force = true)
        }
        dispatchKeyframeRequest()
    }

    /** Detaches the render target and tears the codec down. The [Surface] itself is owned by the caller. */
    fun detachSurface() {
        synchronized(lock) {
            releaseCodecLocked()
            surface = null
            resetSyncLocked()
        }
    }

    /** Releases the decoder. Safe to call more than once. */
    fun release() {
        synchronized(lock) {
            if (released) return
            released = true
            releaseCodecLocked()
            surface = null
            resetSyncLocked()
        }
    }

    /**
     * Feeds one Annex-B access unit.
     *
     * @param width stream width reported with the frame (`0` retains the last known width).
     * @param height stream height reported with the frame (`0` retains the last known height).
     * @param isKeyframe host hint retained for callers. Synchronisation requires an IDR NAL.
     * @param sequence optional stream sequence used to detect missing or reordered frames.
     */
    @Suppress("UNUSED_PARAMETER")
    fun feed(
        data: ByteArray,
        width: Int = 0,
        height: Int = 0,
        isKeyframe: Boolean = false,
        sequence: ULong? = null,
    ) {
        if (data.isEmpty()) return
        synchronized(lock) {
            if (released) return
            feedLocked(data, width, height, sequence)
        }
        dispatchKeyframeRequest()
    }

    private fun feedLocked(data: ByteArray, width: Int, height: Int, sequence: ULong?) {
        val target = surface ?: return
        val frameWidth = if (width > 0) width else streamWidth
        val frameHeight = if (height > 0) height else streamHeight
        if (frameWidth <= 0 || frameHeight <= 0) return

        if (frameWidth != streamWidth || frameHeight != streamHeight) {
            releaseCodecLocked()
            resetSyncLocked()
            streamWidth = frameWidth
            streamHeight = frameHeight
        }

        val canQueue = syncPolicy.shouldQueue(data, sequence)
        if (codec == null) {
            pendingSps = findNalUnit(data, NAL_TYPE_SPS) ?: pendingSps
            pendingPps = findNalUnit(data, NAL_TYPE_PPS) ?: pendingPps
            if (canQueue || (pendingSps != null && pendingPps != null)) {
                if (createCodecLocked(target, frameWidth, frameHeight, pendingSps, pendingPps)) {
                    pendingSps = null
                    pendingPps = null
                    onVideoSizeChanged(frameWidth, frameHeight)
                }
            }
        }

        if (!canQueue || codec == null) {
            requestKeyframeLocked(force = false)
            return
        }

        if (!queueAccessUnitLocked(data)) {
            resetSyncLocked()
            requestKeyframeLocked(force = false)
            return
        }
        syncPolicy.onAccessUnitQueued()
        drainOutputLocked()
    }

    private fun resetSyncLocked() {
        syncPolicy.reset()
        pendingSps = null
        pendingPps = null
    }

    private fun createCodecLocked(
        target: Surface,
        width: Int,
        height: Int,
        sps: ByteArray?,
        pps: ByteArray?,
    ): Boolean {
        var created: MediaCodec? = null
        return try {
            val format = MediaFormat.createVideoFormat(MIME_TYPE_H264, width, height)
            if (sps != null) format.setByteBuffer(CSD_KEY_SPS, ByteBuffer.wrap(sps))
            if (pps != null) format.setByteBuffer(CSD_KEY_PPS, ByteBuffer.wrap(pps))

            created = MediaCodec.createDecoderByType(MIME_TYPE_H264)
            created.configure(format, target, null, 0)
            created.start()

            codec = created
            configuredWidth = width
            configuredHeight = height
            frameCounter = 0L
            true
        } catch (e: Exception) {
            Log.e(TAG, "Unable to start $MIME_TYPE_H264 decoder at ${width}x$height", e)
            runCatching { created?.release() }
            false
        }
    }

    private fun queueAccessUnitLocked(data: ByteArray): Boolean {
        val active = codec ?: return false
        repeat(MAX_INPUT_QUEUE_ATTEMPTS) {
            val inputIndex = try {
                active.dequeueInputBuffer(INPUT_TIMEOUT_US)
            } catch (e: IllegalStateException) {
                return failCodecLocked("dequeueInputBuffer", e)
            }
            if (inputIndex < 0) {
                drainOutputLocked()
                if (codec == null) return false
                return@repeat
            }
            val buffer = try {
                active.getInputBuffer(inputIndex)
            } catch (e: IllegalStateException) {
                return failCodecLocked("getInputBuffer", e)
            } ?: return failCodecLocked("missing input buffer", null)
            buffer.clear()
            if (data.size > buffer.remaining()) {
                return failCodecLocked("access unit exceeds the input buffer capacity", null)
            }
            buffer.put(data)
            frameCounter += 1
            return try {
                active.queueInputBuffer(inputIndex, 0, data.size, frameCounter * FRAME_PTS_STEP_US, 0)
                true
            } catch (e: IllegalStateException) {
                failCodecLocked("queueInputBuffer", e)
            }
        }
        return false
    }

    private fun drainOutputLocked() {
        val active = codec ?: return
        while (true) {
            val outputIndex = try {
                active.dequeueOutputBuffer(bufferInfo, 0L)
            } catch (e: IllegalStateException) {
                failCodecLocked("dequeueOutputBuffer", e)
                return
            }
            when {
                outputIndex == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                    val format = active.outputFormat
                    Log.d(
                        TAG,
                        "decoder output format changed: " +
                            "${format.getString(MediaFormat.KEY_MIME)} " +
                            "${format.getInteger(MediaFormat.KEY_WIDTH)}x" +
                            "${format.getInteger(MediaFormat.KEY_HEIGHT)}",
                    )
                }

                outputIndex >= 0 -> {
                    try {
                        // render = true: the frame is composited straight into the Surface,
                        // no CPU side pixel copy is performed.
                        active.releaseOutputBuffer(outputIndex, true)
                    } catch (e: IllegalStateException) {
                        failCodecLocked("releaseOutputBuffer", e)
                        return
                    }
                }

                else -> return
            }
        }
    }

    private fun failCodecLocked(stage: String, cause: Throwable?): Boolean {
        Log.e(TAG, "MediaCodec failure during $stage", cause)
        releaseCodecLocked()
        resetSyncLocked()
        requestKeyframeLocked(force = false)
        return false
    }

    private fun releaseCodecLocked() {
        val active = codec ?: return
        codec = null
        configuredWidth = 0
        configuredHeight = 0
        try {
            active.stop()
        } catch (e: IllegalStateException) {
            Log.w(TAG, "MediaCodec.stop() failed", e)
        }
        try {
            active.release()
        } catch (e: RuntimeException) {
            Log.w(TAG, "MediaCodec.release() failed", e)
        }
    }

    private fun requestKeyframeLocked(force: Boolean) {
        if (syncPolicy.shouldRequestKeyframe(force)) keyframeRequestPending = true
    }

    private fun dispatchKeyframeRequest() {
        val pending = synchronized(lock) {
            val wasPending = keyframeRequestPending
            keyframeRequestPending = false
            wasPending
        }
        if (pending) {
            runCatching { onRequestKeyframe() }
        }
    }
}
