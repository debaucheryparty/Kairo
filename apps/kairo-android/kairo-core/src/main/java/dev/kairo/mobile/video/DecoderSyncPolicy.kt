package dev.kairo.mobile.video

private const val KEYFRAME_REQUEST_MIN_INTERVAL_MS = 400L

/** Tracks the decoder's IDR requirement and throttles automatic keyframe requests. */
internal class DecoderSyncPolicy(private val elapsedRealtimeMs: () -> Long) {
    private var awaitingIdr = true
    private var lastSequence: ULong? = null
    private var lastRequestMs: Long? = null

    fun reset() {
        awaitingIdr = true
        lastSequence = null
    }

    fun shouldQueue(data: ByteArray, sequence: ULong? = null): Boolean {
        val previous = lastSequence
        lastSequence = sequence
        if (previous != null && sequence != null &&
            (sequence <= previous || sequence - previous != 1uL)
        ) {
            awaitingIdr = true
        }
        return !awaitingIdr || containsAnnexBNal(data, NAL_TYPE_IDR_SLICE)
    }

    fun onAccessUnitQueued() {
        awaitingIdr = false
    }

    fun shouldRequestKeyframe(force: Boolean = false): Boolean {
        val now = elapsedRealtimeMs()
        val previous = lastRequestMs
        if (!force && previous != null && now - previous < KEYFRAME_REQUEST_MIN_INTERVAL_MS) {
            return false
        }
        lastRequestMs = now
        return true
    }
}
