package com.veloarch.terminal.ui

import android.app.Application
import android.net.Uri
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.veloarch.terminal.util.DnsResolver
import com.veloarch.terminal.util.RootUtils
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream

data class TabInfo(
    val id: Long,
    val title: String,
)

data class SetupState(
    val rootGranted: Boolean? = null,
    val rootfsReady: Boolean = false,
    val installing: Boolean = false,
    val progress: Float = 0f,
    val statusText: String = "Checking root access...",
    val errorMessage: String? = null,
    val logs: List<String> = emptyList(),
)

class TerminalViewModel(app: Application) : AndroidViewModel(app) {
    private val _setup = MutableStateFlow(SetupState())
    val setup: StateFlow<SetupState> = _setup.asStateFlow()

    private val _tabs = MutableStateFlow<List<TabInfo>>(emptyList())
    val tabs: StateFlow<List<TabInfo>> = _tabs.asStateFlow()

    private val _activeTabId = MutableStateFlow(0L)
    val activeTabId: StateFlow<Long> = _activeTabId.asStateFlow()

    private val _wakeLock = MutableStateFlow(false)
    val wakeLock: StateFlow<Boolean> = _wakeLock.asStateFlow()

    private val _ctrlSticky = MutableStateFlow(false)
    val ctrlSticky: StateFlow<Boolean> = _ctrlSticky.asStateFlow()

    private val _altSticky = MutableStateFlow(false)
    val altSticky: StateFlow<Boolean> = _altSticky.asStateFlow()

    private val _selection = MutableStateFlow(SelectionUiState())
    val selection: StateFlow<SelectionUiState> = _selection.asStateFlow()

    @Volatile
    private var installRunning = false

    init {
        refreshEnvironment()
    }

    fun refreshEnvironment() {
        if (installRunning) return
        viewModelScope.launch(Dispatchers.IO) {
            _setup.value = _setup.value.copy(
                rootGranted = null,
                errorMessage = null,
                statusText = "Checking root access...",
            )
            val root = RootUtils.checkRoot()
            if (!root) {
                _setup.value = _setup.value.copy(
                    rootGranted = false,
                    rootfsReady = false,
                    installing = false,
                    statusText = "Root access denied",
                )
                return@launch
            }
            val app = getApplication<Application>()
            val ready = RootUtils.isRootfsReady(app.filesDir)
            if (ready) {
                if (!RootUtils.isSudoInstalled(app.filesDir)) {
                    ensureSudoInstalledOnExistingRootfsSync()
                }
                _setup.value = _setup.value.copy(
                    rootGranted = true,
                    rootfsReady = true,
                    installing = false,
                    progress = 1f,
                    errorMessage = null,
                    statusText = "Ready",
                )
            } else {
                _setup.value = _setup.value.copy(
                    rootGranted = true,
                    rootfsReady = false,
                    errorMessage = null,
                )
                installFromBuiltInBundleSync()
            }
        }
    }

    fun retryBuiltInExtract() {
        if (installRunning) return
        viewModelScope.launch(Dispatchers.IO) {
            installFromBuiltInBundleSync()
        }
    }

    fun setWakeLock(enabled: Boolean) {
        _wakeLock.value = enabled
    }

    fun toggleCtrl() {
        _ctrlSticky.value = !_ctrlSticky.value
    }

    fun toggleAlt() {
        _altSticky.value = !_altSticky.value
    }

    fun consumeModifiers(input: ByteArray): ByteArray {
        val useCtrl = _ctrlSticky.value
        val useAlt = _altSticky.value
        if (!useCtrl && !useAlt) return input
        _ctrlSticky.value = false
        _altSticky.value = false
        var out = input
        if (useCtrl && out.size == 1) {
            val b = out[0].toInt() and 0xff
            val mapped = when {
                b in 'a'.code..'z'.code -> b - 'a'.code + 1
                b in 'A'.code..'Z'.code -> b - 'A'.code + 1
                b == ' '.code -> 0
                else -> b
            }
            out = byteArrayOf(mapped.toByte())
        }
        if (useAlt) {
            out = byteArrayOf(0x1b) + out
        }
        return out
    }

    fun updateTabs(ids: List<Long>, activeId: Long) {
        val prevMap = _tabs.value.associateBy { it.id }
        _tabs.value = ids.mapIndexed { idx, id ->
            prevMap[id] ?: TabInfo(id, "Arch ${idx + 1}")
        }
        _activeTabId.value = activeId
    }

    fun updateTabTitle(tabId: Long, title: String) {
        _tabs.value = _tabs.value.map {
            if (it.id == tabId) it.copy(title = title.take(18)) else it
        }
    }

    fun updateSelection(state: SelectionUiState) {
        _selection.value = state
    }

    fun clearSelection() {
        _selection.value = SelectionUiState(active = false)
    }

    fun reextractBuiltIn() {
        if (installRunning) return
        viewModelScope.launch(Dispatchers.IO) {
            unmountAndCleanSync()
            installFromBuiltInBundleSync()
        }
    }

    fun resetAndUnmountRootfs() {
        if (installRunning) return
        viewModelScope.launch(Dispatchers.IO) {
            _setup.value = _setup.value.copy(
                rootfsReady = false,
                installing = true,
                progress = 0.1f,
                errorMessage = null,
                statusText = "Unmounting & removing rootfs...",
                logs = listOf("Resetting Arch Linux ARM rootfs..."),
            )
            unmountAndCleanSync()
            _setup.value = _setup.value.copy(
                installing = false,
                progress = 0f,
                errorMessage = "Rootfs reset complete. Tap Retry to re-extract built-in Arch Linux ARM.",
                statusText = "Rootfs removed",
                logs = _setup.value.logs + "Done.",
            )
        }
    }

    fun installFromLocalUri(uri: Uri) {
        if (installRunning) return
        viewModelScope.launch(Dispatchers.IO) {
            val app = getApplication<Application>()
            val tmpFile = File(app.cacheDir, "local_arch_rootfs.tar")
            _setup.value = _setup.value.copy(
                rootfsReady = false,
                installing = true,
                progress = 0.02f,
                errorMessage = null,
                statusText = "Copying selected tarball...",
                logs = listOf("Copying archive from picker..."),
            )
            try {
                app.contentResolver.openInputStream(uri)?.use { input ->
                    FileOutputStream(tmpFile).use { output ->
                        input.copyTo(output, bufferSize = 128 * 1024)
                    }
                } ?: error("Cannot open selected archive")
                unmountAndCleanSync()
                runBootstrapAndKeyringSync(
                    srcFlag = "--tarball ${RootUtils.shellQuote(tmpFile.absolutePath)}",
                    startLabel = "Extracting local tarball...",
                )
            } catch (e: Throwable) {
                _setup.value = _setup.value.copy(
                    installing = false,
                    errorMessage = e.message ?: "Local import failed",
                    statusText = "Error: ${e.message}",
                    logs = _setup.value.logs + "ERROR: ${e.message}",
                )
            } finally {
                tmpFile.delete()
            }
        }
    }

    private fun unmountAndCleanSync() {
        val app = getApplication<Application>()
        val filesDir = app.filesDir
        val rootfs = File(filesDir, "rootfs")
        val marker = File(filesDir, ".velo_ready")
        val enterBin = File(app.applicationInfo.nativeLibraryDir, "libveloarch_enter.so").absolutePath
        val cmd = "${RootUtils.shellQuote(enterBin)} --rootfs ${RootUtils.shellQuote(rootfs.absolutePath)} --unmount; " +
            "rm -rf ${RootUtils.shellQuote(rootfs.absolutePath)} ${RootUtils.shellQuote(marker.absolutePath)}"
        RootUtils.runSuStreaming(cmd) { line ->
            _setup.value = _setup.value.copy(
                logs = (_setup.value.logs + line).takeLast(120),
            )
        }
    }

    private fun installFromBuiltInBundleSync() {
        val app = getApplication<Application>()
        val bundle = File(app.applicationInfo.nativeLibraryDir, "libveloarch_bootstrap.so")
        if (!bundle.exists()) {
            _setup.value = _setup.value.copy(
                installing = false,
                errorMessage = "Built-in bundle missing at ${bundle.absolutePath}",
                statusText = "Bundle missing",
            )
            return
        }
        runBootstrapAndKeyringSync(
            srcFlag = "--bundle ${RootUtils.shellQuote(bundle.absolutePath)}",
            startLabel = "Extracting built-in Arch Linux ARM...",
        )
    }

    private fun runBootstrapAndKeyringSync(srcFlag: String, startLabel: String) {
        if (installRunning) return
        installRunning = true
        try {
            val app = getApplication<Application>()
            val filesDir = app.filesDir
            val rootfs = File(filesDir, "rootfs")
            val marker = File(filesDir, ".velo_ready")
            val nativeDir = app.applicationInfo.nativeLibraryDir
            val pkgBin = File(nativeDir, "libveloarch_pkg.so").absolutePath
            val enterBin = File(nativeDir, "libveloarch_enter.so").absolutePath
            val dns = DnsResolver.getDnsCsv(app)

            _setup.value = _setup.value.copy(
                rootfsReady = false,
                installing = true,
                progress = 0.02f,
                errorMessage = null,
                statusText = startLabel,
                logs = listOf(startLabel),
            )

            // Phase 1: Extract rootfs (0.02 -> 0.72)
            val extractCmd = "${RootUtils.shellQuote(pkgBin)} bootstrap " +
                "--rootfs ${RootUtils.shellQuote(rootfs.absolutePath)} " +
                "$srcFlag --dns ${RootUtils.shellQuote(dns)}"
            val extractCode = RootUtils.runSuStreaming(extractCmd) { line ->
                val trimmed = line.trim()
                if (trimmed.startsWith("{") && trimmed.endsWith("}")) {
                    try {
                        val obj = JSONObject(trimmed)
                        val pct = obj.optInt("percent", 0).coerceIn(0, 100)
                        val msg = obj.optString("message", trimmed)
                        val stage = obj.optString("stage", "")
                        val mapped = 0.02f + (pct / 100f) * 0.70f
                        _setup.value = _setup.value.copy(
                            progress = mapped,
                            statusText = msg,
                            logs = (_setup.value.logs + "[$stage] $msg").takeLast(120),
                        )
                        return@runSuStreaming
                    } catch (_: Throwable) {
                    }
                }
                if (trimmed.isNotEmpty()) {
                    _setup.value = _setup.value.copy(
                        logs = (_setup.value.logs + trimmed).takeLast(120),
                    )
                }
            }
            if (extractCode != 0) {
                _setup.value = _setup.value.copy(
                    installing = false,
                    errorMessage = "Extraction failed (exit code $extractCode)",
                    statusText = "Extraction failed",
                )
                return
            }

            // Phase 2: Blocking pacman keyring initialization inside chroot (0.75 -> 0.88)
            _setup.value = _setup.value.copy(
                progress = 0.75f,
                statusText = "Initializing Arch Linux ARM keyring...",
                logs = (_setup.value.logs + "[keyring] Running pacman-key --init && --populate archlinuxarm...").takeLast(120),
            )
            var keyLines = 0
            val keyCmd = "${RootUtils.shellQuote(enterBin)} " +
                "--rootfs ${RootUtils.shellQuote(rootfs.absolutePath)} " +
                "--files-dir ${RootUtils.shellQuote(filesDir.absolutePath)} " +
                "--pkg-bin ${RootUtils.shellQuote(pkgBin)} " +
                "--dns ${RootUtils.shellQuote(dns)} " +
                "--exec ${RootUtils.shellQuote("pacman-key --init && pacman-key --populate archlinuxarm")}"
            val keyCode = RootUtils.runSuStreaming(keyCmd) { line ->
                val trimmed = line.trim()
                if (trimmed.isNotEmpty()) {
                    keyLines++
                    val mapped = (0.75f + (keyLines.coerceAtMost(40) / 40f) * 0.13f).coerceAtMost(0.88f)
                    _setup.value = _setup.value.copy(
                        progress = mapped,
                        logs = (_setup.value.logs + "[keyring] $trimmed").takeLast(120),
                    )
                }
            }
            if (keyCode != 0) {
                _setup.value = _setup.value.copy(
                    installing = false,
                    errorMessage = "pacman-key initialization failed (exit code $keyCode)",
                    statusText = "Keyring initialization failed",
                )
                return
            }

            // Phase 3: Install official Arch Linux ARM `sudo` package (0.89 -> 0.98)
            installSudoPackageInsideChrootSync(
                enterBin = enterBin,
                pkgBin = pkgBin,
                rootfs = rootfs,
                filesDir = filesDir,
                dns = dns,
                startProgress = 0.89f,
                endProgress = 0.98f,
            )

            // Phase 4: Write ready marker and enter shell automatically.
            val markCmd = "touch ${RootUtils.shellQuote(marker.absolutePath)} && chmod 644 ${RootUtils.shellQuote(marker.absolutePath)}"
            RootUtils.runSuStreaming(markCmd) {}

            _setup.value = _setup.value.copy(
                installing = false,
                rootfsReady = true,
                progress = 1f,
                errorMessage = null,
                statusText = "Arch Linux ARM ready!",
                logs = (_setup.value.logs + "[done] Ready.").takeLast(120),
            )
        } finally {
            installRunning = false
        }
    }

    private fun ensureSudoInstalledOnExistingRootfsSync() {
        if (installRunning) return
        installRunning = true
        try {
            val app = getApplication<Application>()
            val filesDir = app.filesDir
            val rootfs = File(filesDir, "rootfs")
            val nativeDir = app.applicationInfo.nativeLibraryDir
            val pkgBin = File(nativeDir, "libveloarch_pkg.so").absolutePath
            val enterBin = File(nativeDir, "libveloarch_enter.so").absolutePath
            val dns = DnsResolver.getDnsCsv(app)

            _setup.value = _setup.value.copy(
                rootGranted = true,
                rootfsReady = false,
                installing = true,
                progress = 0.15f,
                errorMessage = null,
                statusText = "Installing sudo package...",
                logs = listOf("[sudo] Official sudo not found; installing via pacman..."),
            )

            installSudoPackageInsideChrootSync(
                enterBin = enterBin,
                pkgBin = pkgBin,
                rootfs = rootfs,
                filesDir = filesDir,
                dns = dns,
                startProgress = 0.15f,
                endProgress = 0.95f,
            )
        } finally {
            installRunning = false
        }
    }

    private fun installSudoPackageInsideChrootSync(
        enterBin: String,
        pkgBin: String,
        rootfs: File,
        filesDir: File,
        dns: String,
        startProgress: Float,
        endProgress: Float,
    ): Boolean {
        _setup.value = _setup.value.copy(
            progress = startProgress,
            statusText = "Installing sudo package...",
            logs = (_setup.value.logs + "[sudo] Running pacman -Sy --noconfirm --needed sudo...").takeLast(120),
        )
        var sudoLines = 0
        val sudoCmd = "${RootUtils.shellQuote(enterBin)} " +
            "--rootfs ${RootUtils.shellQuote(rootfs.absolutePath)} " +
            "--files-dir ${RootUtils.shellQuote(filesDir.absolutePath)} " +
            "--pkg-bin ${RootUtils.shellQuote(pkgBin)} " +
            "--dns ${RootUtils.shellQuote(dns)} " +
            "--exec ${RootUtils.shellQuote("pacman -Sy --noconfirm --needed sudo")}"
        val sudoCode = RootUtils.runSuStreaming(sudoCmd) { line ->
            val trimmed = line.trim()
            if (trimmed.isNotEmpty()) {
                sudoLines++
                val span = (endProgress - startProgress).coerceAtLeast(0.01f)
                val mapped = (startProgress + (sudoLines.coerceAtMost(35) / 35f) * span).coerceAtMost(endProgress)
                _setup.value = _setup.value.copy(
                    progress = mapped,
                    logs = (_setup.value.logs + "[sudo] $trimmed").takeLast(120),
                )
            }
        }
        return if (sudoCode == 0) {
            _setup.value = _setup.value.copy(
                progress = endProgress,
                logs = (_setup.value.logs + "[sudo] Installed /usr/bin/sudo.").takeLast(120),
            )
            true
        } else {
            _setup.value = _setup.value.copy(
                logs = (_setup.value.logs + "[sudo] Warning: pacman -Sy sudo failed (exit $sudoCode, offline?); using fallback shim.").takeLast(120),
            )
            false
        }
    }
}
