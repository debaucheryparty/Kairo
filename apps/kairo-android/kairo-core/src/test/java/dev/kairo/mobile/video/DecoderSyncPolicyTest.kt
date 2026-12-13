package dev.kairo.mobile.video

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DecoderSyncPolicyTest {
    private val parameterSets = byteArrayOf(0, 0, 1, 0x67, 0, 0, 1, 0x68)
    private val delta = byteArrayOf(0, 0, 1, 0x41)
    private val idr = byteArrayOf(0, 0, 0, 1, 0x65)

    @Test
    fun freshAndResetCodecsWaitForAQueuedIdr() {
        val policy = DecoderSyncPolicy { 0L }
        assertFalse(policy.shouldQueue(parameterSets))
        assertFalse(policy.shouldQueue(delta))
        assertTrue(policy.shouldQueue(idr))
        assertFalse(policy.shouldQueue(delta))
        assertTrue(policy.shouldQueue(idr))
        policy.onAccessUnitQueued()
        assertTrue(policy.shouldQueue(delta))

        policy.reset()
        assertFalse(policy.shouldQueue(parameterSets + delta))
        assertTrue(policy.shouldQueue(parameterSets + idr))
    }

    @Test
    fun gapsBackwardsSequencesAndDuplicatesRequireIdr() {
        val policy = DecoderSyncPolicy { 0L }
        assertTrue(policy.shouldQueue(idr, 0uL))
        policy.onAccessUnitQueued()
        assertTrue(policy.shouldQueue(delta, 1uL))
        assertFalse(policy.shouldQueue(delta, 3uL))
        assertFalse(policy.shouldQueue(delta, 4uL))

        assertTrue(policy.shouldQueue(idr, 5uL))
        policy.onAccessUnitQueued()
        assertFalse(policy.shouldQueue(delta, 0uL))
        assertTrue(policy.shouldQueue(idr, 1uL))
        policy.onAccessUnitQueued()
        assertFalse(policy.shouldQueue(delta, 1uL))
    }

    @Test
    fun omittedSequenceBreaksContinuityComparison() {
        val policy = DecoderSyncPolicy { 0L }
        assertTrue(policy.shouldQueue(idr, 5uL))
        policy.onAccessUnitQueued()
        assertTrue(policy.shouldQueue(delta))
        assertTrue(policy.shouldQueue(delta, 10uL))
        assertFalse(policy.shouldQueue(delta, 12uL))
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun requestsAreThrottledFor400Milliseconds() = runTest {
        val policy = DecoderSyncPolicy { testScheduler.currentTime }
        assertTrue(policy.shouldRequestKeyframe())
        assertFalse(policy.shouldRequestKeyframe())
        advanceTimeBy(399)
        assertFalse(policy.shouldRequestKeyframe())
        advanceTimeBy(1)
        assertTrue(policy.shouldRequestKeyframe())
        assertTrue(policy.shouldRequestKeyframe(force = true))
        policy.reset()
        assertFalse(policy.shouldRequestKeyframe())
    }
}
