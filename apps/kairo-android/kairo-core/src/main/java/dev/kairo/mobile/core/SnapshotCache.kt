package dev.kairo.mobile.core

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

internal const val MAX_SNAPSHOTS = 8
internal const val MAX_SNAPSHOT_BYTES = 4 * 1024 * 1024

/** Retains the most recently updated surfaces within a shared payload budget. */
internal class SnapshotCache<T : Any>(private val sizeBytes: (T) -> Int) {
    private val entries = LinkedHashMap<String, T>()
    private var payloadBytes = 0
    private val _snapshots = MutableStateFlow<Map<String, T>>(emptyMap())
    val snapshots: StateFlow<Map<String, T>> = _snapshots.asStateFlow()

    @Synchronized
    fun put(surfaceId: String, snapshot: T) {
        val size = sizeBytes(snapshot)
        if (size > MAX_SNAPSHOT_BYTES) return

        // The update moves a surface to the most recent end of the map.
        entries.remove(surfaceId)?.let { payloadBytes -= sizeBytes(it) }
        entries[surfaceId] = snapshot
        payloadBytes += size

        val oldest = entries.values.iterator()
        while (entries.size > MAX_SNAPSHOTS || payloadBytes > MAX_SNAPSHOT_BYTES) {
            payloadBytes -= sizeBytes(oldest.next())
            oldest.remove()
        }
        _snapshots.value = entries.toMap()
    }

    @Synchronized
    fun remove(surfaceId: String) {
        val snapshot = entries.remove(surfaceId) ?: return
        payloadBytes -= sizeBytes(snapshot)
        _snapshots.value = entries.toMap()
    }

    @Synchronized
    fun clear() {
        entries.clear()
        payloadBytes = 0
        _snapshots.value = emptyMap()
    }
}
