package dev.kairo.mobile.video

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

class AnnexBScannerTest {
    @Test
    fun mixedStartCodesPreserveNalBoundaries() {
        val sps = byteArrayOf(0, 0, 1, 0x67, 0x42, 0, 0, 3, 1)
        val pps = byteArrayOf(0, 0, 0, 1, 0x68, 0x11)
        val idr = byteArrayOf(0, 0, 1, 0x65, 0x12)
        val data = sps + pps + idr

        assertEquals(listOf(NAL_TYPE_SPS, NAL_TYPE_PPS, NAL_TYPE_IDR_SLICE), findAnnexBNalTypes(data))
        assertArrayEquals(sps, findNalUnit(data, NAL_TYPE_SPS))
        assertArrayEquals(pps, findNalUnit(data, NAL_TYPE_PPS))
        assertArrayEquals(idr, findNalUnit(data, NAL_TYPE_IDR_SLICE))
    }

    @Test
    fun emptyUnitsAndTrailingStartCodesAreSkipped() {
        val emptyNal = byteArrayOf(0, 0, 0, 1)
        val sps = byteArrayOf(0, 0, 0, 1, 0x67)
        val data = emptyNal + sps + emptyNal

        assertEquals(listOf(NAL_TYPE_SPS), findAnnexBNalTypes(data))
        assertArrayEquals(sps, findNalUnit(data, NAL_TYPE_SPS))
        assertNull(findNalUnit(data, NAL_TYPE_PPS))
        assertFalse(containsAnnexBNal(emptyNal, NAL_TYPE_IDR_SLICE))
        assertEquals(emptyList<Int>(), findAnnexBNalTypes(byteArrayOf(0, 0)))
    }
}
