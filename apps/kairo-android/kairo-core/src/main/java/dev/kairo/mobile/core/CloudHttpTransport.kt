package dev.kairo.mobile.core

import dev.kairo.mobile.data.CloudApiException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL

data class CloudHttpResponse(
    val statusCode: Int,
    val bodyBytes: ByteArray,
) {
    val bodyText: String
        get() = bodyBytes.decodeToString()
}

/**
 * Minimal HTTP client abstraction so cloud server provider logic can be exercised
 * both against live HTTPS APIs via [HttpURLConnection] and in fast deterministic unit tests.
 */
interface CloudHttpTransport {
    suspend fun request(
        method: String,
        url: String,
        headers: Map<String, String> = emptyMap(),
        bodyBytes: ByteArray? = null,
        contentType: String = "application/json",
    ): CloudHttpResponse
}

class UrlConnectionCloudHttpTransport(
    private val connectTimeoutMs: Int = 15_000,
    private val readTimeoutMs: Int = 35_000,
) : CloudHttpTransport {

    override suspend fun request(
        method: String,
        url: String,
        headers: Map<String, String>,
        bodyBytes: ByteArray?,
        contentType: String,
    ): CloudHttpResponse = withContext(Dispatchers.IO) {
        val conn = (URL(url).openConnection() as? HttpURLConnection)
            ?: throw IOException("Unsupported URL protocol for $url")
        try {
            conn.requestMethod = method.uppercase()
            conn.connectTimeout = connectTimeoutMs
            conn.readTimeout = readTimeoutMs
            conn.instanceFollowRedirects = true
            headers.forEach { (k, v) -> conn.setRequestProperty(k, v) }
            if (!headers.keys.any { it.equals("Accept", ignoreCase = true) }) {
                conn.setRequestProperty("Accept", "application/json")
            }

            if (bodyBytes != null) {
                conn.doOutput = true
                conn.setRequestProperty("Content-Type", contentType)
                conn.setFixedLengthStreamingMode(bodyBytes.size)
                conn.outputStream.use { it.write(bodyBytes) }
            }

            val code = conn.responseCode
            val stream = if (code in 200..299) conn.inputStream else (conn.errorStream ?: conn.inputStream)
            val bytes = stream?.use { it.readBytes() } ?: ByteArray(0)
            CloudHttpResponse(statusCode = code, bodyBytes = bytes)
        } finally {
            conn.disconnect()
        }
    }
}

internal fun CloudHttpResponse.requireSuccess(context: String): CloudHttpResponse {
    if (statusCode in 200..299) return this
    val detail = bodyText.trim().take(280)
    val message = if (detail.isNotEmpty()) {
        "$context failed (HTTP $statusCode): $detail"
    } else {
        "$context failed (HTTP $statusCode)"
    }
    throw CloudApiException(statusCode, message)
}
