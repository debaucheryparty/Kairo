package dev.kairo.mobile.video

const val NAL_TYPE_NON_IDR_SLICE = 1
const val NAL_TYPE_IDR_SLICE = 5
const val NAL_TYPE_SPS = 7
const val NAL_TYPE_PPS = 8

private const val NAL_TYPE_MASK = 0x1F

/** Returns the NAL unit types in an Annex-B access unit, in stream order. */
fun findAnnexBNalTypes(data: ByteArray): List<Int> {
    val types = ArrayList<Int>(4)
    forEachAnnexBNal(data) { type, _, _ -> types.add(type) }
    return types
}

internal fun containsAnnexBNal(data: ByteArray, targetType: Int): Boolean {
    forEachAnnexBNal(data) { type, _, _ ->
        if (type == targetType) return true
    }
    return false
}

/** Returns the first NAL unit of the given type with its original start code. */
internal fun findNalUnit(data: ByteArray, targetType: Int): ByteArray? {
    forEachAnnexBNal(data) { type, start, end ->
        if (type == targetType) return data.copyOfRange(start, end)
    }
    return null
}

private inline fun forEachAnnexBNal(data: ByteArray, visit: (Int, Int, Int) -> Unit) {
    var start = findNextStartCode(data, 0)
    while (start < data.size) {
        val header = start + startCodeLengthAt(data, start)
        val end = findNextStartCode(data, header)
        if (header < end) {
            visit(data[header].toInt() and NAL_TYPE_MASK, start, end)
        }
        start = end
    }
}

private fun findNextStartCode(data: ByteArray, from: Int): Int {
    for (index in from..(data.size - 3)) {
        if (startCodeLengthAt(data, index) != 0) return index
    }
    return data.size
}

private fun startCodeLengthAt(data: ByteArray, index: Int): Int {
    if (data[index] != 0.toByte() || data[index + 1] != 0.toByte()) return 0
    if (data[index + 2] == 1.toByte()) return 3
    if (data[index + 2] == 0.toByte() && index < data.size - 3 && data[index + 3] == 1.toByte()) {
        return 4
    }
    return 0
}
