package dev.kairo.os

import android.content.Context
import android.database.Cursor
import android.database.MatrixCursor
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Handler
import android.os.HandlerThread
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.DocumentsContract.Root
import android.provider.DocumentsProvider
import android.util.Log
import android.webkit.MimeTypeMap
import dev.kairo.mobile.R
import dev.kairo.mobile.core.ConnectionState
import dev.kairo.mobile.core.KairoRepository
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import uniffi.kairo_client_ffi.FfiFileEntry
import uniffi.kairo_client_ffi.FfiFsScope
import java.io.File
import java.io.FileNotFoundException

/**
 * Rootless Android Storage Access Framework ([DocumentsProvider]) exposing
 * Kairo's three remote filesystem roots (`SESSION`, `MANAGED`, `HOST`) to
 * both [KairoFilesActivity] and the system Android Files app.
 */
class KairoDocumentsProvider : DocumentsProvider() {

    private val handlerLock = Any()

    @Volatile
    private var ioThread: HandlerThread? = null

    @Volatile
    private var ioHandler: Handler? = null

    override fun onCreate(): Boolean {
        context?.applicationContext?.let { KairoOsSession.initialize(it) }
        return true
    }

    override fun queryRoots(projection: Array<out String>?): Cursor {
        val ctx = providerContext()
        val repo = KairoOsSession.repo(ctx)
        val connectionState = repo.connectionState.value
        val summarySuffix = when (connectionState) {
            is ConnectionState.Connected -> connectionState.profile.name
            is ConnectionState.Connecting -> "Connecting (${connectionState.hostName})"
            is ConnectionState.Error -> "Disconnected (${connectionState.message})"
            ConnectionState.Disconnected -> "Not connected"
        }
        val iconRes = ctx.applicationInfo.icon.takeIf { it != 0 }
            ?: android.R.drawable.sym_def_app_icon

        val result = MatrixCursor(resolveRootProjection(projection))
        FfiFsScope.entries.forEach { scope ->
            result.newRow().apply {
                add(Root.COLUMN_ROOT_ID, rootId(scope))
                add(Root.COLUMN_MIME_TYPES, "*/*")
                add(
                    Root.COLUMN_FLAGS,
                    Root.FLAG_SUPPORTS_CREATE or Root.FLAG_SUPPORTS_IS_CHILD,
                )
                add(Root.COLUMN_ICON, iconRes)
                add(Root.COLUMN_TITLE, scope.rootTitle())
                add(Root.COLUMN_SUMMARY, "${scope.rootSummary()} · $summarySuffix")
                add(Root.COLUMN_DOCUMENT_ID, buildDocumentId(scope, rootPath(scope)))
            }
        }
        return result
    }

    override fun queryDocument(documentId: String, projection: Array<out String>?): Cursor {
        val result = MatrixCursor(resolveDocumentProjection(projection))
        val (scope, path) = parseDocumentId(documentId)

        if (isRootPath(scope, path)) {
            addRootDocumentRow(result, scope, documentId)
            return result
        }

        val repo = requireConnectedRepo()
        val parentPath = parentPath(scope, path)
        val name = fileName(path)
        val entries = try {
            runBlocking(Dispatchers.IO) { repo.fsList(scope, parentPath) }
        } catch (t: Throwable) {
            throw FileNotFoundException("Unable to stat $documentId: ${t.message ?: t::class.simpleName}")
        }
        val entry = entries.firstOrNull { it.name == name }
            ?: throw FileNotFoundException("Document not found: $documentId")
        addEntryRow(result, scope, parentPath, entry)
        return result
    }

    override fun queryChildDocuments(
        parentDocumentId: String,
        projection: Array<out String>?,
        sortOrder: String?,
    ): Cursor {
        val ctx = providerContext()
        val (scope, parentPath) = parseDocumentId(parentDocumentId)
        val result = MatrixCursor(resolveDocumentProjection(projection))
        result.setNotificationUri(
            ctx.contentResolver,
            DocumentsContract.buildChildDocumentsUri(authority(ctx), parentDocumentId),
        )

        val repo = KairoOsSession.repo(ctx)
        if (repo.connectionState.value !is ConnectionState.Connected) {
            result.extras = Bundle().apply {
                putString(
                    DocumentsContract.EXTRA_ERROR,
                    "Connect to a Linux host in Kairo Gateway to browse remote files.",
                )
            }
            return result
        }

        val entries = try {
            runBlocking(Dispatchers.IO) { repo.fsList(scope, parentPath) }
        } catch (t: Throwable) {
            throw FileNotFoundException(
                "Unable to list $parentDocumentId: ${t.message ?: t::class.simpleName}",
            )
        }

        entries.forEach { entry ->
            addEntryRow(result, scope, parentPath, entry)
        }
        return result
    }

    override fun isChildDocument(parentDocumentId: String, documentId: String): Boolean {
        val (parentScope, parentPath) = runCatching { parseDocumentId(parentDocumentId) }
            .getOrElse { return false }
        val (childScope, childPath) = runCatching { parseDocumentId(documentId) }
            .getOrElse { return false }

        if (parentScope != childScope) return false
        if (parentPath == childPath) return false
        return when {
            parentScope == FfiFsScope.HOST && parentPath == "/" ->
                childPath.startsWith("/") && childPath != "/"
            parentPath.isEmpty() -> childPath.isNotEmpty()
            else -> childPath.startsWith("$parentPath/")
        }
    }

    override fun openDocument(
        documentId: String,
        mode: String,
        signal: CancellationSignal?,
    ): ParcelFileDescriptor {
        signal?.throwIfCanceled()
        val ctx = providerContext()
        val (scope, path) = parseDocumentId(documentId)
        if (isRootPath(scope, path)) {
            throw FileNotFoundException("Cannot open root directory as a file: $documentId")
        }

        val repo = requireConnectedRepo()
        val isWrite = mode.contains('w')
        val pfdMode = ParcelFileDescriptor.parseMode(mode)
        val cacheRoot = safCacheDir(ctx)
        val handler = ensureIoHandler()

        if (!isWrite) {
            val readResult = try {
                runBlocking(Dispatchers.IO) { repo.fsRead(scope, path) }
            } catch (t: Throwable) {
                throw FileNotFoundException("Read failed for $documentId: ${t.message}")
            }
            signal?.throwIfCanceled()

            val tempFile = File.createTempFile("kairo-read-", ".tmp", cacheRoot)
            return try {
                tempFile.writeBytes(readResult.content)
                ParcelFileDescriptor.open(tempFile, ParcelFileDescriptor.MODE_READ_ONLY, handler) {
                    tempFile.delete()
                }
            } catch (t: Throwable) {
                tempFile.delete()
                throw FileNotFoundException("Failed to open read descriptor: ${t.message}")
            }
        }

        val tempFile = File.createTempFile("kairo-write-", ".tmp", cacheRoot)
        var expectedRevision = ""
        val shouldPrefill = mode.contains('a') || (mode.contains('r') && !mode.contains('t'))
        if (shouldPrefill) {
            runCatching { runBlocking(Dispatchers.IO) { repo.fsRead(scope, path) } }
                .onSuccess { existing ->
                    tempFile.writeBytes(existing.content)
                    expectedRevision = existing.revision
                }
        }
        signal?.throwIfCanceled()

        val parentDocId = buildDocumentId(scope, parentPath(scope, path))
        return try {
            ParcelFileDescriptor.open(tempFile, pfdMode, handler) { closeError ->
                try {
                    if (closeError == null) {
                        val bytes = tempFile.readBytes()
                        runBlocking(Dispatchers.IO) {
                            repo.fsWrite(
                                scope = scope,
                                path = path,
                                content = bytes,
                                expectedRevision = expectedRevision,
                            )
                        }
                        val auth = authority(ctx)
                        ctx.contentResolver?.notifyChange(
                            DocumentsContract.buildChildDocumentsUri(auth, parentDocId),
                            null,
                        )
                        ctx.contentResolver?.notifyChange(
                            DocumentsContract.buildDocumentUri(auth, documentId),
                            null,
                        )
                    } else {
                        Log.w(TAG, "Write aborted for $documentId: ${closeError.message}")
                    }
                } catch (t: Throwable) {
                    Log.e(TAG, "Failed to flush remote write for $documentId", t)
                } finally {
                    tempFile.delete()
                }
            }
        } catch (t: Throwable) {
            tempFile.delete()
            throw FileNotFoundException("Failed to open write descriptor: ${t.message}")
        }
    }

    override fun createDocument(
        parentDocumentId: String,
        mimeType: String,
        displayName: String,
    ): String {
        val ctx = providerContext()
        val (scope, parentPath) = parseDocumentId(parentDocumentId)
        val cleanName = displayName.trim()
        if (cleanName.isEmpty() || cleanName.contains('/') || cleanName.contains('\\') ||
            cleanName == "." || cleanName == ".."
        ) {
            throw IllegalArgumentException("Invalid document name: $displayName")
        }
        if (mimeType == Document.MIME_TYPE_DIR) {
            throw UnsupportedOperationException(
                "Creating empty directories is not supported by the Kairo filesystem RPC.",
            )
        }

        val repo = requireConnectedRepo()
        val targetPath = joinPath(scope, parentPath, cleanName)
        try {
            runBlocking(Dispatchers.IO) {
                repo.fsWrite(
                    scope = scope,
                    path = targetPath,
                    content = ByteArray(0),
                    expectedRevision = "",
                )
            }
        } catch (t: Throwable) {
            throw FileNotFoundException(
                "Unable to create $cleanName in $parentDocumentId: ${t.message ?: t::class.simpleName}",
            )
        }

        val docId = buildDocumentId(scope, targetPath)
        ctx.contentResolver?.notifyChange(
            DocumentsContract.buildChildDocumentsUri(authority(ctx), parentDocumentId),
            null,
        )
        return docId
    }

    override fun deleteDocument(documentId: String) {
        val ctx = providerContext()
        val (scope, path) = parseDocumentId(documentId)
        if (isRootPath(scope, path)) {
            throw FileNotFoundException("Cannot delete root directory: $documentId")
        }

        val repo = requireConnectedRepo()
        val deleted = try {
            runBlocking(Dispatchers.IO) { repo.fsDelete(scope, path) }
        } catch (t: Throwable) {
            throw FileNotFoundException(
                "Unable to delete $documentId: ${t.message ?: t::class.simpleName}",
            )
        }
        if (!deleted) {
            throw FileNotFoundException("Remote host refused deletion of $documentId")
        }

        val parentDocId = buildDocumentId(scope, parentPath(scope, path))
        ctx.contentResolver?.notifyChange(
            DocumentsContract.buildChildDocumentsUri(authority(ctx), parentDocId),
            null,
        )
    }

    private fun providerContext(): Context =
        checkNotNull(context) { "DocumentsProvider context is not attached" }

    private fun requireConnectedRepo(): KairoRepository {
        val repo = KairoOsSession.repo(providerContext())
        if (repo.connectionState.value !is ConnectionState.Connected) {
            throw FileNotFoundException("Not connected to a Kairo host")
        }
        return repo
    }

    private fun ensureIoHandler(): Handler {
        ioHandler?.let { return it }
        return synchronized(handlerLock) {
            ioHandler ?: run {
                val thread = HandlerThread("KairoDocumentsIo").apply { start() }
                ioThread = thread
                Handler(thread.looper).also { ioHandler = it }
            }
        }
    }

    private fun safCacheDir(ctx: Context): File =
        File(ctx.cacheDir, "kairo-saf").apply { mkdirs() }

    private fun addRootDocumentRow(
        cursor: MatrixCursor,
        scope: FfiFsScope,
        documentId: String,
    ) {
        cursor.newRow().apply {
            add(Document.COLUMN_DOCUMENT_ID, documentId)
            add(Document.COLUMN_MIME_TYPE, Document.MIME_TYPE_DIR)
            add(Document.COLUMN_DISPLAY_NAME, scope.rootTitle())
            add(Document.COLUMN_LAST_MODIFIED, 0L)
            add(Document.COLUMN_FLAGS, Document.FLAG_DIR_SUPPORTS_CREATE)
            add(Document.COLUMN_SIZE, 0L)
        }
    }

    private fun addEntryRow(
        cursor: MatrixCursor,
        scope: FfiFsScope,
        parentPath: String,
        entry: FfiFileEntry,
    ) {
        val isDir = entry.fileType == "directory"
        val docPath = joinPath(scope, parentPath, entry.name)
        val docId = buildDocumentId(scope, docPath)
        val mimeType = if (isDir) Document.MIME_TYPE_DIR else guessMimeType(entry.name)
        val flags = if (isDir) {
            Document.FLAG_DIR_SUPPORTS_CREATE or Document.FLAG_SUPPORTS_DELETE
        } else {
            Document.FLAG_SUPPORTS_WRITE or Document.FLAG_SUPPORTS_DELETE
        }
        val modifiedMs = if (entry.modifiedAt > 0L) entry.modifiedAt * 1000L else 0L
        val sizeBytes = if (isDir) 0L else entry.size.toLong().coerceAtLeast(0L)

        cursor.newRow().apply {
            add(Document.COLUMN_DOCUMENT_ID, docId)
            add(Document.COLUMN_MIME_TYPE, mimeType)
            add(Document.COLUMN_DISPLAY_NAME, entry.name)
            add(Document.COLUMN_LAST_MODIFIED, modifiedMs)
            add(Document.COLUMN_FLAGS, flags)
            add(Document.COLUMN_SIZE, sizeBytes)
        }
    }

    companion object {
        private const val TAG = "KairoDocumentsProvider"
        private const val ROOT_SESSION = "session"
        private const val ROOT_MANAGED = "managed"
        private const val ROOT_HOST = "host"

        private val DEFAULT_ROOT_PROJECTION = arrayOf(
            Root.COLUMN_ROOT_ID,
            Root.COLUMN_MIME_TYPES,
            Root.COLUMN_FLAGS,
            Root.COLUMN_ICON,
            Root.COLUMN_TITLE,
            Root.COLUMN_SUMMARY,
            Root.COLUMN_DOCUMENT_ID,
        )

        private val DEFAULT_DOCUMENT_PROJECTION = arrayOf(
            Document.COLUMN_DOCUMENT_ID,
            Document.COLUMN_MIME_TYPE,
            Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_LAST_MODIFIED,
            Document.COLUMN_FLAGS,
            Document.COLUMN_SIZE,
        )

        fun authority(context: Context): String = "${context.packageName}.documents"

        internal fun rootId(scope: FfiFsScope): String = when (scope) {
            FfiFsScope.SESSION -> ROOT_SESSION
            FfiFsScope.MANAGED -> ROOT_MANAGED
            FfiFsScope.HOST -> ROOT_HOST
        }

        internal fun rootPath(scope: FfiFsScope): String = when (scope) {
            FfiFsScope.HOST -> "/"
            FfiFsScope.SESSION, FfiFsScope.MANAGED -> ""
        }

        internal fun buildDocumentId(scope: FfiFsScope, path: String): String =
            "${rootId(scope)}:${normalizePath(scope, path)}"

        private fun parseDocumentId(documentId: String): Pair<FfiFsScope, String> {
            val separatorIndex = documentId.indexOf(':')
            if (separatorIndex <= 0) {
                throw FileNotFoundException("Invalid documentId: $documentId")
            }
            val prefix = documentId.substring(0, separatorIndex)
            val rawPath = documentId.substring(separatorIndex + 1)
            val scope = when (prefix) {
                ROOT_SESSION -> FfiFsScope.SESSION
                ROOT_MANAGED -> FfiFsScope.MANAGED
                ROOT_HOST -> FfiFsScope.HOST
                else -> throw FileNotFoundException("Unknown root in documentId: $documentId")
            }
            return scope to normalizePath(scope, rawPath)
        }

        private fun normalizePath(scope: FfiFsScope, rawPath: String): String = when (scope) {
            FfiFsScope.HOST -> {
                val withLeadingSlash = if (rawPath.startsWith("/")) rawPath else "/$rawPath"
                val trimmed = withLeadingSlash.trimEnd('/')
                if (trimmed.isEmpty()) "/" else trimmed
            }
            FfiFsScope.SESSION, FfiFsScope.MANAGED -> rawPath.trim('/')
        }

        private fun isRootPath(scope: FfiFsScope, normalizedPath: String): Boolean = when (scope) {
            FfiFsScope.HOST -> normalizedPath == "/"
            FfiFsScope.SESSION, FfiFsScope.MANAGED -> normalizedPath.isEmpty()
        }

        private fun joinPath(scope: FfiFsScope, base: String, name: String): String {
            val cleanBase = normalizePath(scope, base)
            val cleanName = name.trim('/')
            if (cleanName.isEmpty()) return cleanBase
            return when {
                cleanBase.isEmpty() -> cleanName
                cleanBase == "/" -> "/$cleanName"
                else -> "$cleanBase/$cleanName"
            }
        }

        private fun parentPath(scope: FfiFsScope, path: String): String {
            val clean = normalizePath(scope, path)
            if (isRootPath(scope, clean)) return rootPath(scope)
            val lastSlash = clean.lastIndexOf('/')
            return when {
                lastSlash < 0 -> rootPath(scope)
                lastSlash == 0 -> "/"
                else -> clean.substring(0, lastSlash)
            }
        }

        private fun fileName(path: String): String =
            path.trimEnd('/').substringAfterLast('/')

        private fun resolveRootProjection(projection: Array<out String>?): Array<out String> =
            if (projection.isNullOrEmpty()) DEFAULT_ROOT_PROJECTION else projection

        private fun resolveDocumentProjection(projection: Array<out String>?): Array<out String> =
            if (projection.isNullOrEmpty()) DEFAULT_DOCUMENT_PROJECTION else projection

        private fun FfiFsScope.rootTitle(): String = when (this) {
            FfiFsScope.SESSION -> "Kairo Session"
            FfiFsScope.MANAGED -> "Kairo Managed"
            FfiFsScope.HOST -> "Kairo Host"
        }

        private fun FfiFsScope.rootSummary(): String = when (this) {
            FfiFsScope.SESSION -> "Session workspace"
            FfiFsScope.MANAGED -> "Managed userspace"
            FfiFsScope.HOST -> "Linux host filesystem"
        }

        private fun guessMimeType(name: String): String {
            val ext = name.substringAfterLast('.', missingDelimiterValue = "").lowercase()
            if (ext.isEmpty()) return "application/octet-stream"
            MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)?.let { return it }
            return when (ext) {
                "md", "markdown" -> "text/markdown"
                "json" -> "application/json"
                "yaml", "yml" -> "text/yaml"
                "toml", "ini", "cfg", "conf", "log", "txt",
                "rs", "kt", "kts", "java", "py", "sh", "bash", "zsh",
                "c", "h", "cpp", "hpp", "js", "ts", "tsx", "jsx", "css",
                -> "text/plain"
                else -> "application/octet-stream"
            }
        }
    }
}
