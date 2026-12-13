package dev.kairo.mobile.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class SnapshotCacheTest {
    @Test
    fun updatesRefreshRecencyAndEvictTheOldestSurface() {
        val cache = SnapshotCache<ByteArray> { it.size }
        repeat(MAX_SNAPSHOTS) { cache.put("surface-$it", ByteArray(1)) }
        val replacement = ByteArray(2)
        cache.put("surface-0", replacement)
        cache.put("surface-new", ByteArray(1))

        val snapshots = cache.snapshots.value
        assertEquals(MAX_SNAPSHOTS, snapshots.size)
        assertSame(replacement, snapshots["surface-0"])
        assertFalse(snapshots.containsKey("surface-1"))
    }

    @Test
    fun byteBudgetAppliesAcrossEntriesAndOversizedFramesAreSkipped() {
        val cache = SnapshotCache<ByteArray> { it.size }
        val half = ByteArray(MAX_SNAPSHOT_BYTES / 2)
        cache.put("first", half)
        cache.put("second", half)
        cache.put("third", ByteArray(1))
        assertEquals(setOf("second", "third"), cache.snapshots.value.keys)

        cache.put("second", ByteArray(MAX_SNAPSHOT_BYTES + 1))
        assertSame(half, cache.snapshots.value["second"])
        cache.put("maximum", ByteArray(MAX_SNAPSHOT_BYTES))
        assertEquals(setOf("maximum"), cache.snapshots.value.keys)
    }

    @Test
    fun replacingRemovingAndClearingEntriesReleasesTheirBudget() {
        val cache = SnapshotCache<ByteArray> { it.size }
        cache.put("first", ByteArray(MAX_SNAPSHOT_BYTES))
        cache.put("first", ByteArray(1))
        cache.put("second", ByteArray(MAX_SNAPSHOT_BYTES - 1))
        assertEquals(setOf("first", "second"), cache.snapshots.value.keys)

        cache.remove("second")
        cache.put("third", ByteArray(MAX_SNAPSHOT_BYTES - 1))
        assertEquals(setOf("first", "third"), cache.snapshots.value.keys)
        cache.clear()
        assertTrue(cache.snapshots.value.isEmpty())
        cache.put("new", ByteArray(1))
        assertEquals(setOf("new"), cache.snapshots.value.keys)
    }
}
