package dev.kairo.mobile

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CrashReportTest {
    @Test fun omitsMessagesAndRetainsCauseLocations() {
        val report = CrashReport.summary(IllegalStateException("private host", Exception("private token")))
        assertFalse(report.contains("private"))
        assertTrue(report.contains("java.lang.Exception"))
        assertTrue(report.contains("CrashReportTest.omitsMessages"))
    }
}
