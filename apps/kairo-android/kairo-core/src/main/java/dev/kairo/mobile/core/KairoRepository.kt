package dev.kairo.mobile.core

import dev.kairo.mobile.data.CloudProviderAccount
import dev.kairo.mobile.data.HostProfile
import dev.kairo.mobile.data.toFfiTrustMode
import dev.kairo.mobile.security.KeystoreProfileStore
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.kairo_client_ffi.FfiActionResult
import uniffi.kairo_client_ffi.FfiAppListScope
import uniffi.kairo_client_ffi.FfiMobileViewport
import uniffi.kairo_client_ffi.FfiOsImageApplyResult
import uniffi.kairo_client_ffi.FfiOsImageUpdateCheck
import uniffi.kairo_client_ffi.FfiClientEvent
import uniffi.kairo_client_ffi.FfiConnectionConfig
import uniffi.kairo_client_ffi.FfiCoreStatus
import uniffi.kairo_client_ffi.FfiFileEntry
import uniffi.kairo_client_ffi.FfiEnsureAppsResponse
import uniffi.kairo_client_ffi.FfiFsScope
import uniffi.kairo_client_ffi.FfiSurfaceSnapshot
import uniffi.kairo_client_ffi.FfiHandshakeInfo
import uniffi.kairo_client_ffi.FfiIssuedToken
import uniffi.kairo_client_ffi.FfiLaunchResult
import uniffi.kairo_client_ffi.FfiLinuxApp
import uniffi.kairo_client_ffi.FfiMediaPlayerInfo
import uniffi.kairo_client_ffi.FfiNotificationInfo
import uniffi.kairo_client_ffi.FfiPackageListResult
import uniffi.kairo_client_ffi.FfiProcessInfo
import uniffi.kairo_client_ffi.FfiProvisionOptions
import uniffi.kairo_client_ffi.FfiProvisionResult
import uniffi.kairo_client_ffi.FfiPtyInfo
import uniffi.kairo_client_ffi.FfiReadFileResult
import uniffi.kairo_client_ffi.FfiRemoteSurface
import uniffi.kairo_client_ffi.FfiServiceAction
import uniffi.kairo_client_ffi.FfiServiceListResult
import uniffi.kairo_client_ffi.FfiSshExecResult
import uniffi.kairo_client_ffi.FfiSshHostKeyInfo
import uniffi.kairo_client_ffi.FfiSshRequest
import uniffi.kairo_client_ffi.FfiSurfaceInput
import uniffi.kairo_client_ffi.FfiSystemMetrics
import uniffi.kairo_client_ffi.FfiTlsProbeInfo
import uniffi.kairo_client_ffi.FfiWriteFileResult
import uniffi.kairo_client_ffi.KairoClient
import uniffi.kairo_client_ffi.KairoEventListener
import uniffi.kairo_client_ffi.kairoProbeTls
import uniffi.kairo_client_ffi.kairoSshExec
import uniffi.kairo_client_ffi.kairoSshProbeHostKey
import uniffi.kairo_client_ffi.kairoSshProvisionAgent

sealed interface ConnectionState {
    data object Disconnected : ConnectionState
    data class Connecting(val hostName: String) : ConnectionState
    data class Connected(val profile: HostProfile, val handshake: FfiHandshakeInfo) : ConnectionState
    data class Error(val message: String) : ConnectionState
}

/**
 * Progress of installing the host apps an OS image declares.
 *
 * [message] is the host's own wording, kept verbatim so a failed install can
 * say why rather than showing a generic error.
 */
data class AppProvisioningState(
    val running: Boolean = false,
    val installed: Int = 0,
    val message: String = "",
    val failed: Boolean = false,
)

class KairoRepository(private val profileStore: KeystoreProfileStore) {
    private val clientRef = lazy { KairoClient() }
    private val client: KairoClient by clientRef
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val events = Channel<FfiClientEvent>(
        capacity = EVENT_BUFFER,
        onBufferOverflow = BufferOverflow.DROP_OLDEST,
    )

    private val _connectionState = MutableStateFlow<ConnectionState>(ConnectionState.Disconnected)
    val connectionState: StateFlow<ConnectionState> = _connectionState.asStateFlow()

    private val _activeProfile = MutableStateFlow<HostProfile?>(null)
    val activeProfile: StateFlow<HostProfile?> = _activeProfile.asStateFlow()

    private val _savedProfiles = MutableStateFlow<List<HostProfile>>(emptyList())
    val savedProfiles: StateFlow<List<HostProfile>> = _savedProfiles.asStateFlow()

    private val _cloudAccounts = MutableStateFlow<List<CloudProviderAccount>>(emptyList())
    val cloudAccounts: StateFlow<List<CloudProviderAccount>> = _cloudAccounts.asStateFlow()

    private val _handshakeInfo = MutableStateFlow<FfiHandshakeInfo?>(null)
    val handshakeInfo: StateFlow<FfiHandshakeInfo?> = _handshakeInfo.asStateFlow()

    private val _apps = MutableStateFlow<List<FfiLinuxApp>>(emptyList())
    val apps: StateFlow<List<FfiLinuxApp>> = _apps.asStateFlow()

    /**
     * Host-side app setup for the active OS image.
     *
     * A new image names the host programs behind Safari, Notes, Calculator and
     * Activity. The host installs anything missing, so the user never has to
     * apt-install an app by hand for a new image.
     */
    private val _appProvisioning = MutableStateFlow(AppProvisioningState())
    val appProvisioning: StateFlow<AppProvisioningState> = _appProvisioning.asStateFlow()
    @Volatile
    private var provisionedRevision: String? = null

    private val _osImageState = MutableStateFlow(OsImageState())
    val osImageState: StateFlow<OsImageState> = _osImageState.asStateFlow()
    private val imageMutex = Mutex()
    private val catalogMutex = Mutex()
    private val imageChanges = Channel<Unit>(Channel.CONFLATED)

    private val _mobileViewportMode = MutableStateFlow(true)
    val mobileViewportMode: StateFlow<Boolean> = _mobileViewportMode.asStateFlow()

    fun setMobileViewportMode(enabled: Boolean) {
        _mobileViewportMode.value = enabled
    }

    private val _surfaces = MutableStateFlow<List<FfiRemoteSurface>>(emptyList())
    val surfaces: StateFlow<List<FfiRemoteSurface>> = _surfaces.asStateFlow()

    private val _metrics = MutableStateFlow<FfiSystemMetrics?>(null)
    val metrics: StateFlow<FfiSystemMetrics?> = _metrics.asStateFlow()

    private val _notifications = MutableStateFlow<List<FfiNotificationInfo>>(emptyList())
    val notifications: StateFlow<List<FfiNotificationInfo>> = _notifications.asStateFlow()

    private val _mediaPlayers = MutableStateFlow<List<FfiMediaPlayerInfo>>(emptyList())
    val mediaPlayers: StateFlow<List<FfiMediaPlayerInfo>> = _mediaPlayers.asStateFlow()

    private val _pinnedAppIds = MutableStateFlow<Set<String>>(emptySet())
    val pinnedAppIds: StateFlow<Set<String>> = _pinnedAppIds.asStateFlow()

    private val _ptys = MutableStateFlow<List<FfiPtyInfo>>(emptyList())
    val ptys: StateFlow<List<FfiPtyInfo>> = _ptys.asStateFlow()

    private val _terminalBacklogs = MutableStateFlow<Map<String, String>>(emptyMap())
    val terminalBacklogs: StateFlow<Map<String, String>> = _terminalBacklogs.asStateFlow()

    private val _ptyOutputEvents = MutableSharedFlow<Pair<String, ByteArray>>(
        replay = 0,
        extraBufferCapacity = PTY_OUTPUT_BUFFER,
        onBufferOverflow = BufferOverflow.DROP_OLDEST,
    )
    val ptyOutputEvents: SharedFlow<Pair<String, ByteArray>> = _ptyOutputEvents.asSharedFlow()

    // Frames are staged in a byte-bounded queue before being relayed to subscribers, so the
    // retained payload cannot grow with the host's frame rate.
    private val _activeSurfaceFrames = MutableSharedFlow<FfiClientEvent.SurfaceFrame>(replay = 0)
    val activeSurfaceFrames: SharedFlow<FfiClientEvent.SurfaceFrame> =
        _activeSurfaceFrames.asSharedFlow()

    private val surfaceFrameLock = Any()
    private val pendingSurfaceFrames = ArrayDeque<FfiClientEvent.SurfaceFrame>()
    private var pendingSurfaceFrameBytes = 0
    private val surfaceFrameSignals = Channel<Unit>(Channel.CONFLATED)

    private val snapshotCache = SnapshotCache<FfiClientEvent.SurfaceFrame> { it.data.size }
    val latestSnapshotBySurface: StateFlow<Map<String, FfiClientEvent.SurfaceFrame>> =
        snapshotCache.snapshots

    private val terminalLock = Any()
    private val pendingTerminalBytes = HashMap<String, ByteArray>()

    @Volatile
    private var intentionalDisconnect = false

    private val eventListener = object : KairoEventListener {
        override fun onEvent(event: FfiClientEvent) {
            if (event is FfiClientEvent.OsImageChanged) {
                imageChanges.trySend(Unit)
            } else {
                events.trySend(event)
            }
        }
    }

    init {
        scope.launch {
            for (change in imageChanges) refreshCatalogAndImage()
        }
        scope.launch {
            for (signal in surfaceFrameSignals) drainSurfaceFrames()
        }
        scope.launch {
            for (event in events) {
                handleEvent(event)
            }
        }
        scope.launch {
            reloadSavedProfiles()
            reloadCloudAccounts()
        }
    }

    private val connectionGate = ConnectionGate()

    suspend fun connect(profile: HostProfile): FfiHandshakeInfo =
        connectionGate.run { connectOnce(profile) }

    private suspend fun connectOnce(profile: HostProfile): FfiHandshakeInfo {
        resetSessionState()
        intentionalDisconnect = false
        _pinnedAppIds.value = profile.pinnedApps.toSet()
        _connectionState.value = ConnectionState.Connecting(profile.name)
        return try {
            _osImageState.value = withContext(Dispatchers.IO) { imageStore(profile).load() }
            val handshake = withContext(Dispatchers.IO) {
                initializeNativeConnection { client.setEventListener(eventListener) }
                client.connect(
                    FfiConnectionConfig(
                        endpoints = listOf(profile.endpoint.trim()),
                        authToken = profile.authToken,
                        clientId = CLIENT_ID,
                        trustMode = profile.toFfiTrustMode(),
                        preferH264 = profile.preferH264,
                        connectTimeoutMs = CONNECT_TIMEOUT_MS,
                    ),
                )
            }
            val connectedProfile = profile.copy(lastConnectedEpochMs = System.currentTimeMillis())
            _activeProfile.value = connectedProfile
            _handshakeInfo.value = handshake
            _savedProfiles.update { current ->
                current.map { if (it.id == connectedProfile.id) connectedProfile else it }
            }
            _connectionState.value = ConnectionState.Connected(connectedProfile, handshake)
            // KairoOsSession refreshes the complete dashboard on Connected.
            persistLastConnected(connectedProfile)
            handshake
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            _activeProfile.value = null
            _connectionState.value = ConnectionState.Error(e.message ?: e.describe())
            throw e
        }
    }

    suspend fun saveProfile(profile: HostProfile) {
        withContext(Dispatchers.IO) {
            profileStore.upsertProfile(profile)
            _savedProfiles.value = profileStore.loadProfiles()
        }
    }

    suspend fun saveAndConnect(profile: HostProfile): FfiHandshakeInfo {
        saveProfile(profile)
        return connect(profile)
    }

    suspend fun deleteProfile(id: String) = withContext(Dispatchers.IO) {
        profileStore.deleteProfile(id)
        _savedProfiles.value = profileStore.loadProfiles()
    }

    suspend fun upsertCloudAccount(account: CloudProviderAccount) = withContext(Dispatchers.IO) {
        profileStore.upsertCloudAccount(account)
        _cloudAccounts.value = profileStore.loadCloudAccounts()
    }

    suspend fun deleteCloudAccount(id: String) = withContext(Dispatchers.IO) {
        profileStore.deleteCloudAccount(id)
        _cloudAccounts.value = profileStore.loadCloudAccounts()
    }

    private suspend fun reloadCloudAccounts() {
        withContext(Dispatchers.IO) {
            _cloudAccounts.value = profileStore.loadCloudAccounts()
        }
    }

    suspend fun disconnect() {
        intentionalDisconnect = true
        withContext(Dispatchers.IO) { client.disconnect() }
        resetSessionState()
        _connectionState.value = ConnectionState.Disconnected
    }

    suspend fun refreshHomeData() {
        withContext(Dispatchers.IO) {
            // The dashboard shows whatever the host answered; one failing section must not blank the rest.
            refreshCatalogAndImage()
            runCatching { client.listSurfaces() }.onSuccess { _surfaces.value = it }
            runCatching { client.getMetrics() }.onSuccess { _metrics.value = it }
            runCatching { client.listNotifications() }.onSuccess { _notifications.value = it }
            runCatching { client.listMediaPlayers() }.onSuccess { _mediaPlayers.value = it }
            runCatching { client.listPtys() }.onSuccess { _ptys.value = it }
        }
    }

    suspend fun listApps(scope: FfiAppListScope = FfiAppListScope.CATALOG): Result<List<FfiLinuxApp>> =
        withContext(Dispatchers.IO) {
            rpcResult {
                catalogMutex.withLock {
                    val session = connectedSession()
                    client.listAppsScoped(scope).also { result ->
                        if (scope == FfiAppListScope.CATALOG && _connectionState.value === session) {
                            _apps.value = result
                        }
                    }
                }
            }
        }

    suspend fun refreshApps() {
        listApps()
    }

    private fun imageStore(profile: HostProfile) = OsImageStore(profileStore.appContext, profile.id)
    private fun connectedSession(): ConnectionState.Connected =
        _connectionState.value as? ConnectionState.Connected ?: error("No connected host")

    suspend fun refreshOsImage(force: Boolean = false) = withContext(Dispatchers.IO) {
        imageMutex.withLock {
            val session = connectedSession()
            val revision = if (force) "" else _osImageState.value.revision
            val response = client.getOsImage(revision)
            if (!response.unchanged && _connectionState.value === session) {
                val state = imageStore(session.profile).install(requireNotNull(response.snapshot) { "Missing OS image snapshot" })
                if (_connectionState.value === session) _osImageState.value = state
            }
        }
    }

    private suspend fun refreshCatalogAndImage() {
        // The catalog and the OS image are independent; fetch them concurrently so the UI waits
        // for the slower of the two instead of their sum.
        coroutineScope {
            val catalog = async { refreshApps() }
            val image = async { rpcResult { refreshOsImage() } }
            catalog.await()
            image.await()
        }
        // One reconcile per image revision. It is deliberately detached from the
        // caller: the home screen must paint while apt works on the host.
        val revision = _osImageState.value.revision
        if (revision.isNotBlank() && provisionedRevision != revision) {
            provisionedRevision = revision
            scope.launch {
                // A dropped session is not a provisioning result: let the next
                // refresh try again instead of marking this revision done.
                if (ensureImageApps() == null) provisionedRevision = null
            }
        }
    }

    private fun clientVersionCode(): ULong {
        val context = profileStore.appContext
        return context.packageManager.getPackageInfo(context.packageName, 0).longVersionCode.toULong()
    }

    suspend fun checkOsImageUpdate(manifestUrl: String = ""): Result<FfiOsImageUpdateCheck> =
        withContext(Dispatchers.IO) {
            rpcResult {
                connectedSession()
                client.checkOsImageUpdate(_osImageState.value.theme.imageId, clientVersionCode(), manifestUrl)
            }
        }

    suspend fun applyOsImageUpdate(
        candidateDigest: String = "",
        manifestUrl: String = "",
        customImageJson: String = "",
    ): Result<FfiOsImageApplyResult> = withContext(Dispatchers.IO) {
        rpcResult {
            val session = connectedSession()
            if (_osImageState.value.activeManifestDigest.isEmpty()) refreshOsImage()
            val image = _osImageState.value
            val candidate = if (candidateDigest.isEmpty() && customImageJson.isEmpty()) {
                val update = checkOsImageUpdate(manifestUrl).getOrThrow()
                check(update.status in setOf("update_available", "up_to_date")) { update.status }
                update.candidateManifestDigest
            } else candidateDigest
            check(_connectionState.value === session) { "Host changed during OS image update" }
            client.applyOsImageUpdate(
                image.theme.imageId, image.activeManifestDigest, candidate, manifestUrl, customImageJson,
            ).also { refreshCatalogAndImage() }
        }
    }

    suspend fun launchApp(
        appId: String,
        exec: String,
        args: List<String> = emptyList(),
        workingDir: String = "",
        viewport: FfiMobileViewport? = null,
    ): FfiLaunchResult = withContext(Dispatchers.IO) {
        val image = _osImageState.value
        val binding = image.bindings[appId.removeSuffix(".desktop")]
        client.launchAppWithViewport(
            appId, exec, args, workingDir, mobileViewportMode.value, viewport,
            binding?.bindingId.orEmpty(), image.revision,
        )
    }

    suspend fun listSurfaces(): List<FfiRemoteSurface> = withContext(Dispatchers.IO) {
        client.listSurfaces().also { _surfaces.value = it }
    }

    suspend fun sendInput(input: FfiSurfaceInput) = withContext(Dispatchers.IO) {
        client.sendSurfaceInput(input)
    }

    suspend fun configureSurface(
        surfaceId: String,
        width: UInt,
        height: UInt,
        scaleDpi: UInt,
        orientation: String,
        x: Int = 0,
        y: Int = 0,
    ): Boolean = withContext(Dispatchers.IO) {
        val dpi = scaleDpi.toULong().coerceAtLeast(1uL)
        val viewport = if (scaleDpi > 0u) FfiMobileViewport(
            widthDp = ((width.toULong() * 160uL + dpi / 2uL) / dpi).coerceIn(1uL, UInt.MAX_VALUE.toULong()).toUInt(),
            heightDp = ((height.toULong() * 160uL + dpi / 2uL) / dpi).coerceIn(1uL, UInt.MAX_VALUE.toULong()).toUInt(),
            scaleMilli = (dpi * 1000uL / 160uL).coerceAtMost(UInt.MAX_VALUE.toULong()).toUInt(),
        ) else null
        client.configureSurfaceWithViewport(surfaceId, x, y, width, height, scaleDpi, orientation, mobileViewportMode.value, viewport).success
    }

    suspend fun focusSurface(surfaceId: String): Boolean = withContext(Dispatchers.IO) {
        client.focusSurface(surfaceId)
    }

    suspend fun closeSurface(surfaceId: String): Boolean = withContext(Dispatchers.IO) {
        client.closeSurface(surfaceId)
    }

    /**
     * One downscaled still of a window, for switcher/recents cards.
     *
     * Live frames only exist for the focused surface, so every other card needs
     * this one-off host capture. [maxDimension] caps the longest edge.
     */
    suspend fun snapshotSurface(
        surfaceId: String,
        maxDimension: UInt = 480u,
    ): FfiSurfaceSnapshot? = withContext(Dispatchers.IO) {
        runCatching { client.snapshotSurface(surfaceId, maxDimension) }.getOrNull()
    }

    /**
     * Installs the host apps the active image declares but the host lacks.
     *
     * Runs once per image revision in the background. A package install is
     * minutes, not milliseconds, so this must never sit in front of first paint.
     */
    suspend fun ensureImageApps(appIds: List<String> = emptyList()): FfiEnsureAppsResponse? =
        withContext(Dispatchers.IO) {
            if (_connectionState.value !is ConnectionState.Connected) return@withContext null
            _appProvisioning.value = AppProvisioningState(running = true)
            val result = runCatching { client.ensureApps(appIds) }.getOrNull()
            _appProvisioning.value = when {
                result == null -> AppProvisioningState(
                    running = false,
                    failed = true,
                    message = "The host did not answer the app setup request.",
                )
                // Nothing to say when the image was already complete: a
                // permanent "4 ready" banner on every launch is noise.
                result.success && result.installed == 0u -> AppProvisioningState()
                else -> AppProvisioningState(
                    running = false,
                    installed = result.installed.toInt(),
                    message = result.message,
                    failed = !result.success,
                )
            }
            if (result != null && result.installed > 0u) refreshApps()
            result
        }

    /** Hides the setup banner without cancelling anything the host is doing. */
    fun dismissAppProvisioning() {
        _appProvisioning.value = AppProvisioningState()
    }

    suspend fun requestKeyframe(surfaceId: String) = withContext(Dispatchers.IO) {
        client.requestKeyframe(surfaceId)
    }

    suspend fun resetSurfaceJitter(surfaceId: String) = withContext(Dispatchers.IO) {
        client.resetSurfaceJitter(surfaceId)
    }

    suspend fun fsList(scope: FfiFsScope, path: String): List<FfiFileEntry> =
        withContext(Dispatchers.IO) { client.fsList(scope, path) }

    suspend fun fsRead(
        scope: FfiFsScope,
        path: String,
        offset: ULong = 0uL,
        length: ULong = 0uL,
    ): FfiReadFileResult = withContext(Dispatchers.IO) {
        client.fsRead(scope, path, offset, length)
    }

    suspend fun fsWrite(
        scope: FfiFsScope,
        path: String,
        content: ByteArray,
        expectedRevision: String = "",
    ): FfiWriteFileResult = withContext(Dispatchers.IO) {
        client.fsWrite(scope, path, content, expectedRevision)
    }

    suspend fun fsDelete(scope: FfiFsScope, path: String): Boolean = withContext(Dispatchers.IO) {
        client.fsDelete(scope, path)
    }

    suspend fun createPty(
        shell: String = "",
        cols: UInt = DEFAULT_PTY_COLS,
        rows: UInt = DEFAULT_PTY_ROWS,
        workingDir: String = "",
    ): String = withContext(Dispatchers.IO) {
        client.createPty(shell, cols, rows, workingDir)
    }

    suspend fun attachPty(ptyId: String): ByteArray = withContext(Dispatchers.IO) {
        client.attachPty(ptyId).also { replaceTerminalBacklog(ptyId, it) }
    }

    suspend fun listPtys(): List<FfiPtyInfo> = withContext(Dispatchers.IO) {
        client.listPtys().also { _ptys.value = it }
    }

    suspend fun ptyInput(ptyId: String, data: ByteArray) = withContext(Dispatchers.IO) {
        client.ptyInput(ptyId, data)
    }

    suspend fun ptyInputText(ptyId: String, text: String) = withContext(Dispatchers.IO) {
        client.ptyInput(ptyId, text.encodeToByteArray())
    }

    suspend fun ptyResize(ptyId: String, cols: UInt, rows: UInt) = withContext(Dispatchers.IO) {
        client.ptyResize(ptyId, cols, rows)
    }

    suspend fun ptyClose(ptyId: String) = withContext(Dispatchers.IO) {
        client.ptyClose(ptyId)
        synchronized(terminalLock) {
            pendingTerminalBytes.remove(ptyId)
            _terminalBacklogs.update { it - ptyId }
        }
    }

    suspend fun listProcesses(): List<FfiProcessInfo> = withContext(Dispatchers.IO) {
        client.listProcesses()
    }

    suspend fun killProcess(processId: String, signal: Int = SIGTERM) = withContext(Dispatchers.IO) {
        client.killProcess(processId, signal)
    }

    suspend fun listServices(): FfiServiceListResult = withContext(Dispatchers.IO) {
        client.listServices()
    }

    suspend fun manageService(name: String, action: FfiServiceAction): FfiActionResult =
        withContext(Dispatchers.IO) { client.manageService(name, action) }

    suspend fun listPackages(filter: String = ""): FfiPackageListResult =
        withContext(Dispatchers.IO) { client.listPackages(filter) }

    suspend fun installPackages(names: List<String>): FfiActionResult =
        withContext(Dispatchers.IO) { client.installPackages(names).also { if (it.success) refreshCatalogAndImage() } }

    suspend fun removePackages(names: List<String>): FfiActionResult =
        withContext(Dispatchers.IO) { client.removePackages(names).also { if (it.success) refreshCatalogAndImage() } }

    suspend fun coreStatus(): FfiCoreStatus = withContext(Dispatchers.IO) {
        client.coreStatus()
    }

    suspend fun coreConfigApply(docJson: String): FfiActionResult = withContext(Dispatchers.IO) {
        client.coreConfigApply(docJson)
    }

    suspend fun coreConfigDrift(docJson: String): FfiActionResult = withContext(Dispatchers.IO) {
        client.coreConfigDrift(docJson)
    }

    suspend fun coreManagedPackages(): String = withContext(Dispatchers.IO) {
        client.coreManagedPackages()
    }

    suspend fun coreManagedServices(): String = withContext(Dispatchers.IO) {
        client.coreManagedServices()
    }

    suspend fun coreManagedServiceAction(name: String, action: FfiServiceAction): FfiActionResult =
        withContext(Dispatchers.IO) { client.coreManagedServiceAction(name, action) }

    suspend fun coreAuditList(limit: UInt = DEFAULT_AUDIT_LIMIT): String =
        withContext(Dispatchers.IO) { client.coreAuditList(limit) }

    suspend fun authIssueToken(label: String, ttlSeconds: ULong = DEFAULT_TOKEN_TTL_SECONDS): FfiIssuedToken =
        withContext(Dispatchers.IO) { client.authIssueToken(label, ttlSeconds) }

    suspend fun authRevokeToken(tokenId: String): Boolean = withContext(Dispatchers.IO) {
        client.authRevokeToken(tokenId)
    }

    suspend fun closeNotification(id: String): Boolean = withContext(Dispatchers.IO) {
        client.closeNotification(id).also { closed ->
            if (closed) {
                _notifications.update { list -> list.filterNot { it.id == id } }
            }
        }
    }

    suspend fun invokeNotificationAction(id: String, actionKey: String): Boolean =
        withContext(Dispatchers.IO) { client.invokeNotificationAction(id, actionKey) }

    suspend fun mediaControl(
        playerId: String,
        action: String,
        seekOffsetUs: Long = 0L,
        volume: Double = 0.0,
    ): FfiActionResult = withContext(Dispatchers.IO) {
        client.mediaControl(playerId, action, seekOffsetUs, volume)
    }

    suspend fun togglePinnedApp(appId: String): Boolean = withContext(Dispatchers.IO) {
        val profile = _activeProfile.value ?: return@withContext false
        val pinned = profile.pinnedApps.toMutableList()
        val nowPinned = if (pinned.remove(appId)) {
            false
        } else {
            pinned.add(appId)
            true
        }
        val updated = profile.copy(pinnedApps = pinned)
        profileStore.updatePinnedApps(profile.id, pinned)
        _activeProfile.value = updated
        _pinnedAppIds.value = pinned.toSet()
        _savedProfiles.update { list -> list.map { if (it.id == updated.id) updated else it } }
        nowPinned
    }

    fun close() {
        scope.cancel()
        if (clientRef.isInitialized()) {
            runCatching { client.setEventListener(null) }
            client.close()
        }
    }

    private suspend fun reloadSavedProfiles() {
        val profiles = withContext(Dispatchers.IO) { profileStore.loadProfiles() }
        _savedProfiles.value = profiles
    }

    private suspend fun persistLastConnected(profile: HostProfile) {
        withContext(Dispatchers.IO) {
            if (_savedProfiles.value.none { it.id == profile.id }) return@withContext
            // Timestamp bookkeeping only; a Keystore write failure must not tear down a live session.
            runCatching { profileStore.upsertProfile(profile) }
        }
    }

    /**
     * Stages a frame for ordered relay to [activeSurfaceFrames]. Whole frames are enqueued under a
     * lock so subscribers never observe reordering; if the byte budget would be exceeded, the
     * oldest buffered frames are dropped first (each frame is either queued in full or not at all).
     */
    private fun enqueueSurfaceFrame(frame: FfiClientEvent.SurfaceFrame) {
        synchronized(surfaceFrameLock) {
            pendingSurfaceFrames.addLast(frame)
            pendingSurfaceFrameBytes += frame.data.size
            while (pendingSurfaceFrames.size > SURFACE_FRAME_BUFFER ||
                pendingSurfaceFrameBytes > MAX_BUFFERED_FRAME_BYTES
            ) {
                val dropped = pendingSurfaceFrames.removeFirst()
                pendingSurfaceFrameBytes -= dropped.data.size
            }
        }
        if (frame.isFullFrame) {
            snapshotCache.put(frame.surfaceId, frame)
        }
        surfaceFrameSignals.trySend(Unit)
    }

    private suspend fun drainSurfaceFrames() {
        while (true) {
            val frame = synchronized(surfaceFrameLock) {
                pendingSurfaceFrames.removeFirstOrNull()?.also {
                    pendingSurfaceFrameBytes -= it.data.size
                }
            } ?: return
            _activeSurfaceFrames.tryEmit(frame)
        }
    }

    private fun resetSessionState() {
        _handshakeInfo.value = null
        _apps.value = emptyList()
        _surfaces.value = emptyList()
        _metrics.value = null
        _notifications.value = emptyList()
        _mediaPlayers.value = emptyList()
        _ptys.value = emptyList()
        _pinnedAppIds.value = emptySet()
        provisionedRevision = null
        _appProvisioning.value = AppProvisioningState()
        snapshotCache.clear()
        synchronized(surfaceFrameLock) {
            pendingSurfaceFrames.clear()
            pendingSurfaceFrameBytes = 0
        }
        synchronized(terminalLock) {
            pendingTerminalBytes.clear()
            _terminalBacklogs.value = emptyMap()
        }
    }

    private fun handleEvent(event: FfiClientEvent) {
        when (event) {
            is FfiClientEvent.SurfaceFrame -> {
                enqueueSurfaceFrame(event)
            }
            is FfiClientEvent.SurfaceLifecycle -> applySurfaceLifecycle(event)
            is FfiClientEvent.TerminalOutput -> {
                if (event.data.isNotEmpty()) {
                    _ptyOutputEvents.tryEmit(event.ptyId to event.data)
                }
                appendTerminalBytes(event.ptyId, event.data)
            }
            is FfiClientEvent.Notification -> upsertNotification(event)
            is FfiClientEvent.MediaState -> upsertMediaPlayer(event)
            is FfiClientEvent.OsImageChanged -> imageChanges.trySend(Unit)
            is FfiClientEvent.KeyframeRequested -> Unit
            is FfiClientEvent.Disconnected -> onHostDisconnected(event.reason)
        }
    }

    private fun applySurfaceLifecycle(event: FfiClientEvent.SurfaceLifecycle) {
        val closed = event.state == "closed" || event.state == "destroyed"
        _surfaces.update { current ->
            if (closed) {
                current.filterNot { it.surfaceId == event.surfaceId }
            } else {
                val existing = current.firstOrNull { surface -> surface.surfaceId == event.surfaceId }
                if (existing == null) {
                    current + FfiRemoteSurface(
                        surfaceId = event.surfaceId,
                        appId = event.appId,
                        title = event.title,
                        width = event.width,
                        height = event.height,
                        backend = "",
                        launchId = event.launchId,
                        geometryRevision = event.geometryRevision,
                        state = event.state,
                    )
                } else {
                    current.map { surface ->
                        if (surface.surfaceId != event.surfaceId) {
                            surface
                        } else {
                            surface.copy(
                                appId = event.appId.ifBlank { surface.appId },
                                title = event.title.ifBlank { surface.title },
                                width = if (event.width > 0u) event.width else surface.width,
                                height = if (event.height > 0u) event.height else surface.height,
                                state = event.state,
                                launchId = event.launchId.ifBlank { surface.launchId },
                                geometryRevision = maxOf(surface.geometryRevision, event.geometryRevision),
                            )
                        }
                    }
                }
            }
        }
        if (closed) {
            snapshotCache.remove(event.surfaceId)
        }
    }

    private fun upsertNotification(event: FfiClientEvent.Notification) {
        val notification = FfiNotificationInfo(
            id = event.id,
            appName = event.appName,
            summary = event.summary,
            body = event.body,
            urgency = "normal",
        )
        _notifications.update { current ->
            (listOf(notification) + current.filterNot { it.id == notification.id })
                .take(MAX_NOTIFICATIONS)
        }
    }

    private fun upsertMediaPlayer(event: FfiClientEvent.MediaState) {
        val player = FfiMediaPlayerInfo(
            playerId = event.playerId,
            playerName = event.playerName,
            status = event.status,
            title = event.title,
            artist = event.artist,
            album = event.album,
        )
        _mediaPlayers.update { current ->
            listOf(player) + current.filterNot { it.playerId == player.playerId }
        }
    }

    private fun onHostDisconnected(reason: String) {
        resetSessionState()
        _connectionState.value = if (intentionalDisconnect) {
            ConnectionState.Disconnected
        } else {
            ConnectionState.Error(reason)
        }
    }

    private fun appendTerminalBytes(ptyId: String, bytes: ByteArray) {
        if (bytes.isEmpty()) return
        synchronized(terminalLock) {
            val pending = pendingTerminalBytes[ptyId] ?: EMPTY_BYTES
            val (text, remainder) = decodeUtf8(pending, bytes)
            pendingTerminalBytes[ptyId] = remainder
            if (text.isEmpty()) return
            _terminalBacklogs.update { current ->
                val merged = current[ptyId].orEmpty() + text
                current + (ptyId to merged.takeLast(TERMINAL_BACKLOG_CHARS))
            }
        }
    }

    private fun replaceTerminalBacklog(ptyId: String, bytes: ByteArray) {
        val (text, remainder) = decodeUtf8(EMPTY_BYTES, bytes)
        synchronized(terminalLock) {
            pendingTerminalBytes[ptyId] = remainder
            _terminalBacklogs.update { it + (ptyId to text.takeLast(TERMINAL_BACKLOG_CHARS)) }
        }
    }

    private fun decodeUtf8(pending: ByteArray, chunk: ByteArray): Pair<String, ByteArray> {
        val combined = pending + chunk
        var end = combined.size
        var index = combined.size - 1
        var continuationBytes = 0
        while (index >= 0 && continuationBytes < MAX_UTF8_SEQUENCE - 1) {
            val byte = combined[index].toInt() and 0xFF
            if (byte and 0xC0 == 0x80) {
                index--
                continuationBytes++
                continue
            }
            val sequenceLength = when {
                byte and 0x80 == 0 -> 1
                byte and 0xE0 == 0xC0 -> 2
                byte and 0xF0 == 0xE0 -> 3
                byte and 0xF8 == 0xF0 -> 4
                else -> 1
            }
            if (combined.size - index < sequenceLength) {
                end = index
            }
            break
        }
        return String(combined, 0, end, Charsets.UTF_8) to combined.copyOfRange(end, combined.size)
    }

    private inline fun <T> rpcResult(block: () -> T): Result<T> = try {
        Result.success(block())
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        Result.failure(e)
    }

    private fun Throwable.describe(): String = this::class.simpleName ?: "unknown failure"

    private companion object {
        const val CLIENT_ID = "kairo-android"
        const val CONNECT_TIMEOUT_MS: ULong = 15_000uL
        const val EVENT_BUFFER = 512
        const val PTY_OUTPUT_BUFFER = 512
        const val SURFACE_FRAME_BUFFER = 64
        // Four 1080p RGBA frames (1920 * 1080 * 4 bytes each); bounds retained frame payload.
        const val MAX_BUFFERED_FRAME_BYTES = 4 * 1920 * 1080 * 4
        const val TERMINAL_BACKLOG_CHARS = 64 * 1024
        const val MAX_NOTIFICATIONS = 64
        const val MAX_UTF8_SEQUENCE = 4
        const val DEFAULT_PTY_COLS: UInt = 80u
        const val DEFAULT_PTY_ROWS: UInt = 24u
        const val DEFAULT_AUDIT_LIMIT: UInt = 50u
        const val DEFAULT_TOKEN_TTL_SECONDS: ULong = 86_400uL
        const val SIGTERM = 15
        val EMPTY_BYTES = ByteArray(0)
    }
}

suspend fun probeTls(
    host: String,
    port: UShort,
    timeoutMs: ULong = DEFAULT_PROBE_TIMEOUT_MS,
): FfiTlsProbeInfo = withContext(Dispatchers.IO) {
    kairoProbeTls(host, port, timeoutMs)
}

suspend fun probeSshHostKey(
    host: String,
    port: UShort,
    timeoutMs: ULong = DEFAULT_PROBE_TIMEOUT_MS,
): FfiSshHostKeyInfo = withContext(Dispatchers.IO) {
    kairoSshProbeHostKey(host, port, timeoutMs)
}

suspend fun execSshCommand(request: FfiSshRequest, command: String): FfiSshExecResult =
    withContext(Dispatchers.IO) { kairoSshExec(request, command) }

suspend fun provisionAgentViaSsh(
    request: FfiSshRequest,
    options: FfiProvisionOptions,
): FfiProvisionResult = withContext(Dispatchers.IO) {
    kairoSshProvisionAgent(request, options)
}

private const val DEFAULT_PROBE_TIMEOUT_MS: ULong = 5_000uL
