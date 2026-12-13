package dev.kairo.mobile

import dev.kairo.mobile.video.findAnnexBNalTypes
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * JVM tests for the pure Kotlin Annex-B NAL scanner that feeds the Android hardware decoder.
 * No Android framework classes are touched, so these run on the regular JVM test task.
 */
class AnnexBParserTest {

    @Test
    fun `extracts sps pps and idr from four byte start codes`() {
        val payload = byteArrayOf(
            0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x1E, // SPS  (7)
            0x00, 0x00, 0x00, 0x01, 0x68, 0x4E, 0x3C, 0x00, // PPS  (8)
            0x00, 0x00, 0x00, 0x01, 0x65, 0x08, 0x04, 0x00, // IDR  (5)
        )

        val nalTypes = findAnnexBNalTypes(payload)

        assertEquals(listOf(7, 8, 5), nalTypes)
        assertTrue(nalTypes.contains(7))
        assertTrue(nalTypes.contains(8))
        assertTrue(nalTypes.contains(5))
    }

    @Test
    fun `extracts nal types from three byte start codes`() {
        val payload = byteArrayOf(
            0x00, 0x00, 0x01, 0x67, 0x64, 0x00, // SPS  (7)
            0x00, 0x00, 0x01, 0x68, 0x1F, 0x2E, // PPS  (8)
            0x00, 0x00, 0x01, 0x65, 0x0A, 0x01, // IDR  (5)
            0x00, 0x00, 0x01, 0x41, 0x1A, 0x02, // non-IDR slice (1)
        )

        assertEquals(listOf(7, 8, 5, 1), findAnnexBNalTypes(payload))
    }

    @Test
    fun `handles mixed three and four byte start codes without duplicates`() {
        val payload = byteArrayOf(
            0x00, 0x00, 0x00, 0x01, 0x09, 0x10, // AUD  (9)
            0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x1E, // SPS  (7)
            0x00, 0x00, 0x00, 0x01, 0x68, 0x4E, 0x3C, // PPS  (8)
            0x00, 0x00, 0x01, 0x65, 0x08, 0x04, // IDR  (5)
            0x00, 0x00, 0x01, 0x41, 0x1A, 0x02, // P slice (1)
        )

        val nalTypes = findAnnexBNalTypes(payload)

        assertEquals(listOf(9, 7, 8, 5, 1), nalTypes)
        assertEquals(1, nalTypes.count { it == 7 })
        assertEquals(1, nalTypes.count { it == 8 })
    }

    @Test
    fun `detects non-idr slices and reports no keyframe`() {
        val deltaFrame = byteArrayOf(
            0x00, 0x00, 0x00, 0x01, 0x41, 0x9A.toByte(), 0x02, // non-IDR slice (1)
        )

        val nalTypes = findAnnexBNalTypes(deltaFrame)

        assertEquals(listOf(1), nalTypes)
        assertFalse(nalTypes.contains(5))
    }

    @Test
    fun `four byte start code is counted exactly once`() {
        val singleNal = byteArrayOf(
            0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x1E, // SPS (7) only
        )

        assertEquals(listOf(7), findAnnexBNalTypes(singleNal))
    }

    @Test
    fun `empty and truncated payloads yield no nal types`() {
        assertTrue(findAnnexBNalTypes(ByteArray(0)).isEmpty())
        assertTrue(findAnnexBNalTypes(byteArrayOf(0x00, 0x00)).isEmpty())
        assertTrue(findAnnexBNalTypes(byteArrayOf(0x00, 0x00, 0x01)).isEmpty())
        assertTrue(findAnnexBNalTypes(byteArrayOf(0x00, 0x00, 0x00)).isEmpty())
    }

    @Test
    fun `primes a decoder from sps pps and idr payload`() {
        // Mirrors the first access unit produced by the x264 encoder: in-band SPS/PPS + IDR.
        val firstAccessUnit = byteArrayOf(
            0x00, 0x00, 0x00, 0x01, 0x67, 0x64, 0x00, 0x1F,
            0x00, 0x00, 0x00, 0x01, 0x68, 0x1F, 0x2E,
            0x00, 0x00, 0x00, 0x01, 0x65, 0x0A, 0x01,
        )

        val nalTypes = findAnnexBNalTypes(firstAccessUnit)

        assertTrue("SPS must be present", nalTypes.contains(7))
        assertTrue("PPS must be present", nalTypes.contains(8))
        assertTrue("IDR must be present", nalTypes.contains(5))
    }
}
