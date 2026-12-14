package dev.kairo.mobile.core

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Test

class ConnectionGateTest {
    @Test fun rejectsOverlappingAttemptsAndAllowsRetry() = runBlocking {
        val gate = ConnectionGate()
        gate.run {
            val failure = runCatching { gate.run { "second" } }.exceptionOrNull()
            assertEquals("A connection is already in progress.", failure?.message)
        }
        runCatching { gate.run { error("unreachable host") } }
        assertEquals("retry", gate.run { "retry" })
    }

    @Test fun linkageFailureBecomesDisplayableWithoutRawDetails() {
        val failure = assertThrows(IllegalStateException::class.java) {
            initializeNativeConnection { throw UnsatisfiedLinkError("private path") }
        }
        assertFalse(failure.message.orEmpty().contains("private path"))
        assertEquals(UnsatisfiedLinkError::class.java, failure.cause?.javaClass)
    }
}
