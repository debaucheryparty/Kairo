package dev.kairo.mobile.video

import android.media.MediaCodec
import android.media.MediaFormat
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import java.nio.ByteBuffer

/** H.264 NAL unit types that matter for stream synchronisation. */
const val NAL_TYPE_NON_IDR_SLICE = 1

/** Coded slice of an IDR picture (keyframe). */
const val NAL_TYPE_IDR_SLICE = 5

/** Sequence parameter set. */
const val NAL_TYPE_SPS = 7

/** Picture parameter set. */
const val NAL_TYPE_PPS = 8

private const val NAL_TYPE_MASK = 0x1F

private const val MIME_TYPE_H264 = "video/avc"
private const val CSD_KEY_SPS = "csd-0"
private const val CSD_KEY_PPS = "csd-1"
private const val TAG = "H264StreamDecoder"

private const val INPUT_TIMEOUT_US = 10_000L
private const val FRAME_PTS_STEP_US = 16_667L
private const val KEYFRAME_REQUEST_MIN_INTERVAL_MS = 400L
private const val MAX_INPUT_QUEUE_ATTEMPTS = 8

/**
 * Extracts every NAL unit type (`byte & 0x1F`) found after an Annex-B start code.
 *
 * Both the 3-byte (`00 00 01`) and 4-byte (`00 00 00 01`) start code prefixes are
 * recognised, in any mix, and a 4-byte prefix is never reported twice.
 *
 * This function intentionally has **no Android framework dependencies** so it can be
 * covered by plain JVM unit tests.
 */
fun findAnnexBNalTypes(data: ByteArray): List<Int> {
    val nalTypes = ArrayList<Int>(4)
    var index = 0
    val lastStartCodeIndex = data.size - 3
    while (index <= lastStartCodeIndex) {
        if (data[index] != 0.toByte() || data[index + 1] != 0.toByte()) {
            index++
            continue
        }
        val startCodeLength = startCodeLengthAt(data, index)
        if (startCodeLength == 0) {
            index++
            continue
        }
        val headerIndex = index + startCodeLength
        if (headerIndex < data.size) {
            nalTypes.add(data[headerIndex].toInt() and NAL_TYPE_MASK)
        }
        index = headerIndex + 1
    }
    return nalTypes
}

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
 * The decoder waits for a synchronisation point (SPS + PPS, or an IDR slice) before
 * handing data to MediaCodec, and re-creates the codec whenever the stream resolution
 * changes. Every time a fresh synchronisation point is required, [onRequestKeyframe] is
 * invoked so the host can force an IDR frame.
 *
 * All public methods are thread safe and serialise on an internal lock. Callbacks are
 * invoked while that lock is held, therefore they must not call back into the decoder.
 */
class H264StreamDecoder(
    private val onRequestKeyframe: () -> Unit = {},
    private val onVideoSizeChanged: (width: Int, height: Int) -> Unit = { _, _ -> },
) {

    private val lock = Any()
    private val bufferInfo = MediaCodec.BufferInfo()

    private var surface: Surface? = null
    private var codec: MediaCodec? = null

    private var configuredWidth = 0
    private var configuredHeight = 0
    private var awaitingSyncPoint = true
    private var released = false

    private var frameCounter = 0L
    private var lastKeyframeRequestMs = 0L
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
            val alreadyAttached = this.surface === surface && codec != null
            if (!alreadyAttached) {
                releaseCodecLocked()
                this.surface = surface
                awaitingSyncPoint = true
                if (width > 0 && height > 0 && createCodecLocked(surface, width, height, null, null)) {
                    onVideoSizeChanged(configuredWidth, configuredHeight)
                }
            }
            requestKeyframeLocked(force = true)
        }
        dispatchKeyframeRequest()
    }

    /** Detaches the render target and tears the codec down. The [Surface] itself is owned by the caller. */
    fun detachSurface() {
        synchronized(lock) {
            releaseCodecLocked()
            surface = null
            awaitingSyncPoint = true
        }
    }

    /** Releases the decoder. Safe to call more than once. */
    fun release() {
        synchronized(lock) {
            if (released) return
            released = true
            releaseCodecLocked()
            surface = null
        }
    }

    /**
     * Feeds one Annex-B access unit.
     *
     * @param width / [height] stream dimensions reported with the frame (`0` keeps the
     *   currently configured size).
     * @param isKeyframe host hint; used when a partial access unit hides the IDR header.
     */
    fun feed(data: ByteArray, width: Int = 0, height: Int = 0, isKeyframe: Boolean = false) {
        if (data.isEmpty()) return
        synchronized(lock) {
            if (released) return
            feedLocked(data, width, height, isKeyframe)
        }
        dispatchKeyframeRequest()
    }

    // ---------------------------------------------------------------------------------
    // Locked internals
    // ---------------------------------------------------------------------------------

    private fun feedLocked(data: ByteArray, width: Int, height: Int, isKeyframe: Boolean) {
        val target = surface ?: return
        val frameWidth = if (width > 0) width else configuredWidth
        val frameHeight = if (height > 0) height else configuredHeight
        if (frameWidth <= 0 || frameHeight <= 0) return

        val nalTypes = findAnnexBNalTypes(data)
        val hasSps = NAL_TYPE_SPS in nalTypes
        val hasPps = NAL_TYPE_PPS in nalTypes
        val hasKeyframe = NAL_TYPE_IDR_SLICE in nalTypes || isKeyframe

        val resolutionChanged = frameWidth != configuredWidth || frameHeight != configuredHeight
        if (codec == null || resolutionChanged) {
            val sps = if (hasSps) findNalUnit(data, NAL_TYPE_SPS) else null
            val pps = if (hasPps) findNalUnit(data, NAL_TYPE_PPS) else null
            val canInitialise = hasKeyframe || (sps != null && pps != null)
            if (!canInitialise) {
                // Cannot configure the codec from a mid-GOP delta frame: ask for an IDR.
                requestKeyframeLocked(force = false)
                return
            }
            if (!createCodecLocked(target, frameWidth, frameHeight, sps, pps)) {
                requestKeyframeLocked(force = false)
                return
            }
            awaitingSyncPoint = true
            onVideoSizeChanged(frameWidth, frameHeight)
        }

        if (awaitingSyncPoint) {
            if (!hasKeyframe && !(hasSps && hasPps)) {
                requestKeyframeLocked(force = false)
                return
            }
            awaitingSyncPoint = false
        }

        if (!queueAccessUnitLocked(data)) {
            // Back-pressure or a codec failure: restart from the next IDR.
            awaitingSyncPoint = true
            requestKeyframeLocked(force = false)
            return
        }
        drainOutputLocked()
    }

    private fun createCodecLocked(
        target: Surface,
        width: Int,
        height: Int,
        sps: ByteArray?,
        pps: ByteArray?,
    ): Boolean {
        releaseCodecLocked()
        return try {
            val format = MediaFormat.createVideoFormat(MIME_TYPE_H264, width, height)
            if (sps != null) format.setByteBuffer(CSD_KEY_SPS, ByteBuffer.wrap(sps))
            if (pps != null) format.setByteBuffer(CSD_KEY_PPS, ByteBuffer.wrap(pps))

            val created = MediaCodec.createDecoderByType(MIME_TYPE_H264)
            created.configure(format, target, null, 0)
            created.start()

            codec = created
            configuredWidth = width
            configuredHeight = height
            frameCounter = 0L
            true
        } catch (e: Exception) {
            Log.e(TAG, "Unable to start $MIME_TYPE_H264 decoder at ${width}x$height", e)
            releaseCodecLocked()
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
                return@repeat
            }
            val buffer = try {
                active.getInputBuffer(inputIndex)
            } catch (e: IllegalStateException) {
                return failCodecLocked("getInputBuffer", e)
            } ?: return false
            buffer.clear()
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
                    if (format != null) {
                        Log.d(
                            TAG,
                            "decoder output format changed: " +
                                "${format.getString(MediaFormat.KEY_MIME)} " +
                                "${format.getInteger(MediaFormat.KEY_WIDTH)}x" +
                                "${format.getInteger(MediaFormat.KEY_HEIGHT)}",
                        )
                    }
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
        awaitingSyncPoint = true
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
        val now = SystemClock.elapsedRealtime()
        if (!force && now - lastKeyframeRequestMs < KEYFRAME_REQUEST_MIN_INTERVAL_MS) return
        lastKeyframeRequestMs = now
        keyframeRequestPending = true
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

// -------------------------------------------------------------------------------------
// Annex-B helpers
// -------------------------------------------------------------------------------------

private fun startCodeLengthAt(data: ByteArray, index: Int): Int {
    if (index + 2 >= data.size) return 0
    if (data[index] != 0.toByte() || data[index + 1] != 0.toByte()) return 0
    if (data[index + 2] == 1.toByte()) return 3
    if (data[index + 2] == 0.toByte() && index + 3 < data.size && data[index + 3] == 1.toByte()) return 4
    return 0
}

private fun findNextStartCode(data: ByteArray, from: Int): Int {
    var index = from
    val lastStartCodeIndex = data.size - 3
    while (index <= lastStartCodeIndex) {
        if (startCodeLengthAt(data, index) > 0) return index
        index++
    }
    return data.size
}

/** Returns a copy of the first [targetType] NAL unit (start code included), or `null`. */
private fun findNalUnit(data: ByteArray, targetType: Int): ByteArray? {
    var index = 0
    val lastStartCodeIndex = data.size - 3
    while (index <= lastStartCodeIndex) {
        val startCodeLength = startCodeLengthAt(data, index)
        if (startCodeLength == 0) {
            index++
            continue
        }
        val headerIndex = index + startCodeLength
        if (headerIndex >= data.size) return null
        val end = findNextStartCode(data, headerIndex + 1)
        if ((data[headerIndex].toInt() and NAL_TYPE_MASK) == targetType) {
            return data.copyOfRange(index, end)
        }
        index = end
    }
    return null
}
