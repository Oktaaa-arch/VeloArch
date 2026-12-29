package com.veloarch.terminal

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.lifecycleScope
import com.veloarch.terminal.nativebridge.VeloNative
import com.veloarch.terminal.service.VeloBridgeService
import com.veloarch.terminal.ui.ExtraKeysBar
import com.veloarch.terminal.ui.SelectionOverlay
import com.veloarch.terminal.ui.SelectionUiState
import com.veloarch.terminal.ui.SettingsSheetContent
import com.veloarch.terminal.ui.SetupWizardScreen
import com.veloarch.terminal.ui.TerminalSurfaceView
import com.veloarch.terminal.ui.TerminalViewModel
import com.veloarch.terminal.util.DnsResolver
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import java.io.File

class MainActivity : ComponentActivity() {
    private val vm: TerminalViewModel by viewModels()

    @Volatile
    private var engineHandle: Long = 0L

    @Volatile
    private var engineInitializing = false

    private var terminalView: TerminalSurfaceView? = null

    @OptIn(ExperimentalMaterial3Api::class)
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        migrateDefaultThemeToAyuOnce()

        // Keep system bars visible (not fullscreen) with crisp white icons on dark Ayu bars.
        WindowCompat.setDecorFitsSystemWindows(window, true)
        WindowInsetsControllerCompat(window, window.decorView).apply {
            show(WindowInsetsCompat.Type.statusBars() or WindowInsetsCompat.Type.navigationBars())
            isAppearanceLightStatusBars = false
            isAppearanceLightNavigationBars = false
        }

        startEventPoller()

        setContent {
            MaterialTheme(
                colorScheme = darkColorScheme(
                    primary = Color(0xFF39BAE6),
                    secondary = Color(0xFFF29718),
                    background = Color(0xFF0F1419),
                    surface = Color(0xFF0B0F14),
                )
            ) {
                val setup by vm.setup.collectAsState()
                var showSettings by remember { mutableStateOf(false) }

                val tarballPicker = rememberLauncherForActivityResult(
                    ActivityResultContracts.OpenDocument()
                ) { uri ->
                    if (uri != null) {
                        destroyEngineAsync()
                        vm.installFromLocalUri(uri)
                    }
                }

                LaunchedEffect(setup.rootfsReady) {
                    if (setup.rootfsReady) {
                        ensureEngineAsync()
                    }
                }

                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .background(Color(0xFF0B0F14))
                        .windowInsetsPadding(WindowInsets.safeDrawing),
                ) {
                    if (!setup.rootfsReady) {
                        SetupWizardScreen(
                            rootGranted = setup.rootGranted,
                            installing = setup.installing,
                            progress = setup.progress,
                            statusText = setup.statusText,
                            errorMessage = setup.errorMessage,
                            logs = setup.logs,
                            onRetryRoot = { vm.refreshEnvironment() },
                            onRetryExtract = { vm.retryBuiltInExtract() },
                        )
                    } else {
                        val tabs by vm.tabs.collectAsState()
                        val activeTabId by vm.activeTabId.collectAsState()
                        val wakeLock by vm.wakeLock.collectAsState()
                        val ctrlSticky by vm.ctrlSticky.collectAsState()
                        val altSticky by vm.altSticky.collectAsState()
                        val selState by vm.selection.collectAsState()
                        val drawerState = rememberDrawerState(DrawerValue.Closed)
                        var multiTouchActive by remember { mutableStateOf(false) }
                        val scope = rememberCoroutineScope()

                        ModalNavigationDrawer(
                            drawerState = drawerState,
                            gesturesEnabled = !selState.active && !multiTouchActive && (drawerState.isOpen || drawerState.targetValue == DrawerValue.Open),
                            scrimColor = Color.Black.copy(alpha = 0.55f),
                            drawerContent = {
                                ModalDrawerSheet(
                                    drawerContainerColor = Color(0xFF0B0F14),
                                    modifier = Modifier.width(270.dp),
                                ) {
                                    SessionDrawerContent(
                                        tabs = tabs.map { it.id to it.title },
                                        activeTabId = activeTabId,
                                        wakeLock = wakeLock,
                                        onToggleWakeLock = {
                                            val next = !wakeLock
                                            vm.setWakeLock(next)
                                            VeloBridgeService.setWakeLock(this@MainActivity, next)
                                        },
                                        onSelectTab = { id ->
                                            val h = engineHandle
                                            if (h != 0L) {
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    VeloNative.nativeSelectTab(h, id)
                                                }
                                            }
                                            scope.launch { drawerState.close() }
                                        },
                                        onCloseTab = { id ->
                                            val h = engineHandle
                                            if (h != 0L) {
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    VeloNative.nativeCloseTab(h, id)
                                                }
                                            }
                                        },
                                        onNewTab = {
                                            val h = engineHandle
                                            if (h != 0L) {
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    VeloNative.nativeCreateTab(
                                                        h,
                                                        DnsResolver.getDnsCsv(this@MainActivity),
                                                    )
                                                }
                                            }
                                            scope.launch { drawerState.close() }
                                        },
                                        onSplitH = {
                                            val h = engineHandle
                                            if (h != 0L) {
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    VeloNative.nativeSplitActivePane(
                                                        h,
                                                        false,
                                                        DnsResolver.getDnsCsv(this@MainActivity),
                                                    )
                                                }
                                            }
                                            scope.launch { drawerState.close() }
                                        },
                                        onSplitV = {
                                            val h = engineHandle
                                            if (h != 0L) {
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    VeloNative.nativeSplitActivePane(
                                                        h,
                                                        true,
                                                        DnsResolver.getDnsCsv(this@MainActivity),
                                                    )
                                                }
                                            }
                                            scope.launch { drawerState.close() }
                                        },
                                        onClosePane = {
                                            val h = engineHandle
                                            if (h != 0L) {
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    VeloNative.nativeCloseActivePane(h)
                                                }
                                            }
                                            scope.launch { drawerState.close() }
                                        },
                                        onOpenSettings = {
                                            scope.launch { drawerState.close() }
                                            showSettings = true
                                        },
                                    )
                                }
                            },
                        ) {
                            Column(
                                modifier = Modifier
                                    .fillMaxSize()
                                    .background(Color(0xFF0F1419)),
                            ) {
                                Box(modifier = Modifier.weight(1f).fillMaxWidth()) {
                                    AndroidView(
                                        modifier = Modifier.fillMaxSize(),
                                        factory = { ctx ->
                                            TerminalSurfaceView(
                                                context = ctx,
                                                engineHandleProvider = { engineHandle },
                                                modifierConsumer = { vm.consumeModifiers(it) },
                                                isSelectionActiveProvider = { vm.selection.value.active },
                                                onCancelSelection = {
                                                    val h = engineHandle
                                                    if (h != 0L) VeloNative.nativeSelectionClear(h)
                                                    vm.clearSelection()
                                                },
                                                onOpenDrawer = {
                                                    if (!multiTouchActive) {
                                                        scope.launch { drawerState.open() }
                                                    }
                                                },
                                                onMultiTouchChanged = { active ->
                                                    multiTouchActive = active
                                                },
                                                onUrlTapped = { url -> openUrl(url) },
                                            ).also { view ->
                                                terminalView = view
                                                view.attachSurfaceIfReady()
                                            }
                                        },
                                    )

                                    SelectionOverlay(
                                        state = selState,
                                        onDragStartHandle = { x, y ->
                                            val h = engineHandle
                                            if (h != 0L) VeloNative.nativeSelectionMoveStart(h, x, y)
                                        },
                                        onDragEndHandle = { x, y ->
                                            val h = engineHandle
                                            if (h != 0L) VeloNative.nativeSelectionMoveEnd(h, x, y)
                                        },
                                        onCopy = {
                                            val h = engineHandle
                                            if (h != 0L) {
                                                val text = VeloNative.nativeSelectionExtractAndClear(h)
                                                vm.clearSelection()
                                                if (text.isNotEmpty()) {
                                                    copyToClipboard(text)
                                                    Toast.makeText(
                                                        this@MainActivity,
                                                        "Copied ${text.length} chars",
                                                        Toast.LENGTH_SHORT,
                                                    ).show()
                                                }
                                            }
                                        },
                                        onPaste = {
                                            pasteFromClipboard()
                                            val h = engineHandle
                                            if (h != 0L) VeloNative.nativeSelectionClear(h)
                                            vm.clearSelection()
                                        },
                                        onSelectAll = {
                                            val h = engineHandle
                                            if (h != 0L) VeloNative.nativeSelectionSelectAll(h)
                                        },
                                        onCancel = {
                                            val h = engineHandle
                                            if (h != 0L) VeloNative.nativeSelectionClear(h)
                                            vm.clearSelection()
                                        },
                                    )
                                }

                                ExtraKeysBar(
                                    ctrlSticky = ctrlSticky,
                                    altSticky = altSticky,
                                    onToggleCtrl = { vm.toggleCtrl() },
                                    onToggleAlt = { vm.toggleAlt() },
                                    onPaste = { pasteFromClipboard() },
                                    onSendSequence = { seq -> terminalView?.sendBytes(seq) },
                                )
                            }
                        }

                        if (showSettings) {
                            val cfgFile = File(filesDir, "config.toml")
                            val currentToml = if (cfgFile.exists()) cfgFile.readText() else ""
                            ModalBottomSheet(
                                onDismissRequest = { showSettings = false },
                                containerColor = Color(0xFF0F1419),
                            ) {
                                SettingsSheetContent(
                                    initialToml = currentToml,
                                    wakeLockEnabled = wakeLock,
                                    onToggleWakeLock = { enabled ->
                                        vm.setWakeLock(enabled)
                                        VeloBridgeService.setWakeLock(this@MainActivity, enabled)
                                    },
                                    onSaveToml = { updated ->
                                        lifecycleScope.launch(Dispatchers.IO) {
                                            cfgFile.writeText(updated)
                                            val h = engineHandle
                                            if (h != 0L) {
                                                VeloNative.nativeReloadConfig(h)
                                            }
                                            withContext(Dispatchers.Main) {
                                                Toast.makeText(
                                                    this@MainActivity,
                                                    "config.toml reloaded",
                                                    Toast.LENGTH_SHORT,
                                                ).show()
                                            }
                                        }
                                    },
                                    onReextractBuiltIn = {
                                        destroyEngineAsync()
                                        vm.reextractBuiltIn()
                                    },
                                    onImportLocalTarball = {
                                        tarballPicker.launch(arrayOf("*/*"))
                                    },
                                    onResetRootfs = {
                                        destroyEngineAsync()
                                        vm.resetAndUnmountRootfs()
                                    },
                                    onClose = { showSettings = false },
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    private fun migrateDefaultThemeToAyuOnce() {
        val prefs = getSharedPreferences("velo_prefs", Context.MODE_PRIVATE)
        if (prefs.getBoolean("migrated_ayu_v1", false)) return
        prefs.edit().putBoolean("migrated_ayu_v1", true).apply()
        val cfgFile = File(filesDir, "config.toml")
        if (cfgFile.exists()) {
            try {
                var content = cfgFile.readText()
                if (content.contains("""theme = "tokyonight"""")) {
                    content = content.replace("""theme = "tokyonight"""", """theme = "ayu"""")
                    content = content.replace("""cursor_style = "block"""", """cursor_style = "underline"""")
                    cfgFile.writeText(content)
                }
            } catch (_: Throwable) {
            }
        }
    }

    private suspend fun ensureEngineAsync() {
        if (engineHandle != 0L || engineInitializing) return
        engineInitializing = true
        try {
            val density = resources.displayMetrics.density
            val filesPath = filesDir.absolutePath
            val nativeLibDir = applicationInfo.nativeLibraryDir
            val wakeLock = vm.wakeLock.value

            val handle = withContext(Dispatchers.IO) {
                val fontBytes = try {
                    assets.open("fonts/velo_nerd.ttf").use { it.readBytes() }
                } catch (_: Throwable) {
                    ByteArray(0)
                }
                val h = VeloNative.nativeCreateEngine(filesPath, nativeLibDir, fontBytes, density)
                val dns = DnsResolver.getDnsCsv(this@MainActivity)
                VeloNative.nativeCreateTab(h, dns)
                h
            }
            engineHandle = handle
            VeloBridgeService.start(this, wakeLock)
            terminalView?.attachSurfaceIfReady()
        } finally {
            engineInitializing = false
        }
    }

    private fun destroyEngineAsync() {
        val h = engineHandle
        engineHandle = 0L
        terminalView = null
        VeloBridgeService.stop(this)
        if (h != 0L) {
            Thread {
                VeloNative.nativeDestroyEngine(h)
            }.start()
        }
    }

    private fun startEventPoller() {
        lifecycleScope.launch(Dispatchers.Default) {
            while (isActive) {
                val h = engineHandle
                if (h != 0L) {
                    val json = VeloNative.nativePollEvents(h)
                    if (json.length > 2) {
                        withContext(Dispatchers.Main) {
                            handleEventsJson(json)
                        }
                    }
                }
                delay(32)
            }
        }
    }

    private fun handleEventsJson(raw: String) {
        try {
            val arr = JSONArray(raw)
            for (i in 0 until arr.length()) {
                val obj = arr.getJSONObject(i)
                when (obj.optString("type")) {
                    "clipboard_set" -> copyToClipboard(obj.optString("text", ""))
                    "open_url" -> openUrl(obj.optString("url", ""))
                    "title_changed" -> vm.updateTabTitle(
                        obj.optLong("tab_id"),
                        obj.optString("title", "Arch"),
                    )
                    "tabs_changed" -> {
                        val idsArr = obj.optJSONArray("tab_ids")
                        val ids = buildList {
                            if (idsArr != null) {
                                for (j in 0 until idsArr.length()) {
                                    add(idsArr.getLong(j))
                                }
                            }
                        }
                        vm.updateTabs(ids, obj.optLong("active_tab_id"))
                    }
                    "selection_changed" -> {
                        vm.updateSelection(
                            SelectionUiState(
                                active = obj.optBoolean("active", false),
                                startX = obj.optDouble("start_x", 0.0).toFloat(),
                                startY = obj.optDouble("start_y", 0.0).toFloat(),
                                endX = obj.optDouble("end_x", 0.0).toFloat(),
                                endY = obj.optDouble("end_y", 0.0).toFloat(),
                                cellW = obj.optDouble("cell_w", 20.0).toFloat(),
                                cellH = obj.optDouble("cell_h", 40.0).toFloat(),
                            )
                        )
                    }
                    "all_tabs_closed" -> {
                        destroyEngineAsync()
                        finishAndRemoveTask()
                        return
                    }
                    "bridge_clip_get" -> {
                        val reqId = obj.optLong("req_id")
                        val clip = readFromClipboard()
                        val h = engineHandle
                        if (h != 0L) {
                            VeloNative.nativeDeliverClipGet(h, reqId, clip)
                        }
                    }
                    "render_error" -> {
                        Toast.makeText(this, "Renderer: ${obj.optString("message")}", Toast.LENGTH_LONG).show()
                    }
                }
            }
        } catch (_: Throwable) {
        }
    }

    private fun copyToClipboard(text: String) {
        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        cm.setPrimaryClip(ClipData.newPlainText("VeloArch", text))
    }

    private fun readFromClipboard(): String {
        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        return cm.primaryClip?.getItemAt(0)?.coerceToText(this)?.toString().orEmpty()
    }

    private fun pasteFromClipboard() {
        val text = readFromClipboard()
        val h = engineHandle
        if (h != 0L && text.isNotEmpty()) {
            VeloNative.nativePasteText(h, text)
        }
    }

    private fun openUrl(url: String) {
        if (url.isBlank()) return
        try {
            val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            startActivity(intent)
        } catch (_: Throwable) {
            Toast.makeText(this, "Cannot open URL: $url", Toast.LENGTH_SHORT).show()
        }
    }

    override fun onDestroy() {
        destroyEngineAsync()
        super.onDestroy()
    }
}

@Composable
private fun SessionDrawerContent(
    tabs: List<Pair<Long, String>>,
    activeTabId: Long,
    wakeLock: Boolean,
    onToggleWakeLock: () -> Unit,
    onSelectTab: (Long) -> Unit,
    onCloseTab: (Long) -> Unit,
    onNewTab: () -> Unit,
    onSplitH: () -> Unit,
    onSplitV: () -> Unit,
    onClosePane: () -> Unit,
    onOpenSettings: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxHeight()
            .fillMaxWidth()
            .background(Color(0xFF0B0F14))
            .padding(horizontal = 14.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column {
                Text(
                    text = "VeloArch",
                    color = Color(0xFF39BAE6),
                    fontSize = 18.sp,
                    fontWeight = FontWeight.Bold,
                    fontFamily = FontFamily.Monospace,
                )
                Text(
                    text = "Arch Linux ARM",
                    color = Color(0xFF6B7785),
                    fontSize = 11.sp,
                    fontFamily = FontFamily.Monospace,
                )
            }
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(6.dp))
                    .background(if (wakeLock) Color(0xFF2B2214) else Color(0xFF161E27))
                    .border(
                        1.dp,
                        if (wakeLock) Color(0xFFF29718) else Color(0xFF24303C),
                        RoundedCornerShape(6.dp),
                    )
                    .clickable(onClick = onToggleWakeLock)
                    .padding(horizontal = 8.dp, vertical = 4.dp),
            ) {
                Text(
                    text = if (wakeLock) "WL ON" else "WL OFF",
                    color = if (wakeLock) Color(0xFFF29718) else Color(0xFF8A97A6),
                    fontSize = 10.sp,
                    fontWeight = FontWeight.Bold,
                    fontFamily = FontFamily.Monospace,
                )
            }
        }

        HorizontalDivider(color = Color(0xFF1C242C))

        LazyColumn(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            items(tabs, key = { it.first }) { (id, title) ->
                val active = id == activeTabId
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(if (active) Color(0xFF1A232E) else Color(0xFF11171F))
                        .border(
                            1.dp,
                            if (active) Color(0xFFF29718).copy(alpha = 0.7f) else Color.Transparent,
                            RoundedCornerShape(8.dp),
                        )
                        .clickable { onSelectTab(id) }
                        .padding(horizontal = 10.dp, vertical = 10.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Row(
                        modifier = Modifier.weight(1f),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Box(
                            modifier = Modifier
                                .width(4.dp)
                                .height(16.dp)
                                .clip(RoundedCornerShape(2.dp))
                                .background(if (active) Color(0xFFF29718) else Color(0xFF2E3A47)),
                        )
                        Text(
                            text = title,
                            color = if (active) Color(0xFFE6B450) else Color(0xFF8A97A6),
                            fontSize = 13.sp,
                            fontWeight = if (active) FontWeight.Bold else FontWeight.Normal,
                            fontFamily = FontFamily.Monospace,
                            maxLines = 1,
                        )
                    }
                    Box(
                        modifier = Modifier
                            .clip(RoundedCornerShape(5.dp))
                            .clickable { onCloseTab(id) }
                            .padding(horizontal = 6.dp, vertical = 2.dp),
                    ) {
                        Text(
                            text = "✕",
                            color = Color(0xFFFF6666),
                            fontSize = 12.sp,
                            fontWeight = FontWeight.Bold,
                        )
                    }
                }
            }
        }

        HorizontalDivider(color = Color(0xFF1C242C))

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            DrawerMiniBtn("◫ H", Color(0xFF39BAE6), Modifier.weight(1f), onSplitH)
            DrawerMiniBtn("⬓ V", Color(0xFF39BAE6), Modifier.weight(1f), onSplitV)
            DrawerMiniBtn("✕ Pane", Color(0xFFFF6666), Modifier.weight(1f), onClosePane)
        }

        Spacer(modifier = Modifier.height(2.dp))

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Button(
                onClick = onNewTab,
                modifier = Modifier.weight(1f),
                colors = ButtonDefaults.buttonColors(containerColor = Color(0xFFC2D94C)),
                shape = RoundedCornerShape(8.dp),
            ) {
                Text(
                    text = "NEW SESSION",
                    color = Color(0xFF0B0F14),
                    fontSize = 11.sp,
                    fontWeight = FontWeight.Bold,
                    fontFamily = FontFamily.Monospace,
                    maxLines = 1,
                )
            }
            OutlinedButton(
                onClick = onOpenSettings,
                shape = RoundedCornerShape(8.dp),
            ) {
                Text(
                    text = "⚙",
                    color = Color(0xFF39BAE6),
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Bold,
                )
            }
        }
    }
}

@Composable
private fun DrawerMiniBtn(
    label: String,
    tint: Color,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(6.dp))
            .background(Color(0xFF161E27))
            .clickable(onClick = onClick)
            .padding(vertical = 8.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            color = tint,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            fontFamily = FontFamily.Monospace,
            maxLines = 1,
        )
    }
}
