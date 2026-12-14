package dev.kairo.mobile.core

import kotlinx.coroutines.sync.Mutex

/** Concurrent attempts would replace the shared native listener and disconnect each other. */
internal class ConnectionGate {
    private val mutex = Mutex()

    suspend fun <T> run(connect: suspend () -> T): T {
        check(mutex.tryLock()) { "A connection is already in progress." }
        try {
            return connect()
        } finally {
            mutex.unlock()
        }
    }
}

internal fun <T> initializeNativeConnection(block: () -> T): T = try {
    block()
} catch (error: LinkageError) {
    throw IllegalStateException("Cannot load the Kairo connection library (${error.javaClass.simpleName}).", error)
}
