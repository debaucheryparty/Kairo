package dev.kairo.mobile.core

import androidx.compose.ui.unit.IntRect
import dev.kairo.mobile.ui.surface.RgbaFrameBuffer
import kotlinx.coroutines.Job
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.kairo_client_ffi.FfiClientEvent
import kotlin.coroutines.cancellation.CancellationException

class FrameBudgetSoakTest {
    @Test
    fun fullFramesReusePixelsAndDamageBatchesFlushOnce() = runTest {
        val buffer = RgbaFrameBuffer()
        val baseline = frame(32u, 18u, ByteArray(32 * 18 * 4), full = true)
        val color = byteArrayOf(0x12, 0x34, 0x56, 0xFF.toByte())
        val upperPatch = frame(1u, 1u, color, x = 4, y = 3)
        val lowerPatch = frame(1u, 1u, color, x = 9, y = 7)
        var initialPixels: IntArray? = null
        var flushes = 0

        repeat(5_000) {
            assertTrue(buffer.decodeRgbaFrame(baseline, coroutineContext))
            buffer.consumeDamage { pixels, _, _, dirty ->
                if (initialPixels == null) initialPixels = pixels
                assertSame(initialPixels, pixels)
                assertEquals(IntRect(0, 0, 32, 18), dirty)
            }

            repeat(10) {
                assertTrue(buffer.decodeRgbaFrame(upperPatch, coroutineContext))
                assertTrue(buffer.decodeRgbaFrame(lowerPatch, coroutineContext))
            }
            buffer.consumeDamage { pixels, width, height, dirty ->
                assertSame(initialPixels, pixels)
                assertEquals(32, width)
                assertEquals(18, height)
                assertEquals(IntRect(4, 3, 10, 8), dirty)
                assertEquals(0xFF123456.toInt(), pixels[3 * width + 4])
                assertEquals(0xFF123456.toInt(), pixels[7 * width + 9])
                assertEquals(0, pixels[0])
                flushes++
            }
            buffer.consumeDamage { _, _, _, _ -> error("Consumed damage was published twice") }
        }
        assertEquals(5_000, flushes)
    }

    @Test
    fun invalidOrCancelledFramesLeaveNoDamageToPublish() = runTest {
        val buffer = RgbaFrameBuffer()
        val patch = frame(1u, 1u, ByteArray(4))
        assertFalse(buffer.decodeRgbaFrame(patch, coroutineContext))
        assertFalse(buffer.decodeRgbaFrame(frame(2u, 2u, ByteArray(1), full = true), coroutineContext))
        val cancelled = Job().apply { cancel() }
        assertThrows(CancellationException::class.java) {
            buffer.decodeRgbaFrame(patch.copy(isFullFrame = true), coroutineContext + cancelled)
        }
        buffer.consumeDamage { _, _, _, _ -> error("Invalid damage was published") }
    }

    private fun frame(
        width: UInt,
        height: UInt,
        data: ByteArray,
        x: Int = 0,
        y: Int = 0,
        full: Boolean = false,
    ) = FfiClientEvent.SurfaceFrame(
        surfaceId = "frame-budget",
        sequence = 0uL,
        width = width,
        height = height,
        codec = "raw_rgba",
        data = data,
        x = x,
        y = y,
        timestampUs = 0uL,
        isFullFrame = full,
        isKeyframe = full,
        fpsHint = 30u,
        geometryRevision = 0uL,
    )
}
