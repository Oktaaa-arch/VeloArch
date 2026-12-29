package com.veloarch.terminal.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
fun SettingsSheetContent(
    initialToml: String,
    wakeLockEnabled: Boolean,
    onToggleWakeLock: (Boolean) -> Unit,
    onSaveToml: (String) -> Unit,
    onReextractBuiltIn: () -> Unit,
    onImportLocalTarball: () -> Unit,
    onResetRootfs: () -> Unit,
    onClose: () -> Unit,
) {
    var rawToml by remember(initialToml) { mutableStateOf(initialToml) }
    var selectedTheme by remember(initialToml) {
        mutableStateOf(
            Regex("""theme\s*=\s*"([^"]+)"""").find(initialToml)?.groupValues?.get(1) ?: "ayu"
        )
    }
    var fontSize by remember(initialToml) {
        mutableStateOf(
            Regex("""font_size\s*=\s*([0-9.]+)""").find(initialToml)?.groupValues?.get(1)?.toFloatOrNull() ?: 14f
        )
    }
    var fpsCap by remember(initialToml) {
        mutableStateOf(
            Regex("""fps_cap\s*=\s*(\d+)""").find(initialToml)?.groupValues?.get(1)?.toIntOrNull() ?: 120
        )
    }

    fun patchField(key: String, value: String) {
        val lineRegex = Regex("""(?m)^$key\s*=.*$""")
        rawToml = if (lineRegex.containsMatchIn(rawToml)) {
            lineRegex.replace(rawToml, "$key = $value")
        } else {
            rawToml.trimEnd() + "\n$key = $value\n"
        }
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(Color(0xFF0F1419))
            .padding(16.dp)
            .verticalScroll(rememberScrollState()),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(
            text = "VeloArch Settings",
            color = Color(0xFF39BAE6),
            fontSize = 18.sp,
            fontWeight = FontWeight.Bold,
        )

        Text("Theme", color = Color(0xFFE6B450), fontSize = 13.sp)
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            listOf("ayu", "tokyonight", "catppuccin", "gruvbox").forEach { t ->
                FilterChip(
                    selected = selectedTheme == t,
                    onClick = {
                        selectedTheme = t
                        patchField("theme", "\"$t\"")
                    },
                    label = { Text(t, fontSize = 11.sp) },
                )
            }
        }

        Text("Font size: ${"%.1f".format(fontSize)} sp", color = Color(0xFFC0CAF5), fontSize = 13.sp)
        Slider(
            value = fontSize,
            onValueChange = {
                fontSize = it
                patchField("font_size", "%.1f".format(it))
            },
            valueRange = 8f..32f,
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("Refresh rate cap", color = Color(0xFFC0CAF5), fontSize = 13.sp)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf(60, 120).forEach { fps ->
                    FilterChip(
                        selected = fpsCap == fps,
                        onClick = {
                            fpsCap = fps
                            patchField("fps_cap", "$fps")
                        },
                        label = { Text("${fps}Hz", fontSize = 12.sp) },
                    )
                }
            }
        }

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("Foreground WakeLock", color = Color(0xFFC0CAF5), fontSize = 13.sp)
            Switch(checked = wakeLockEnabled, onCheckedChange = onToggleWakeLock)
        }

        Text("config.toml (live hot-reload)", color = Color(0xFFA9B1D6), fontSize = 12.sp)
        OutlinedTextField(
            value = rawToml,
            onValueChange = { rawToml = it },
            modifier = Modifier
                .fillMaxWidth()
                .height(170.dp),
            textStyle = androidx.compose.ui.text.TextStyle(
                fontFamily = FontFamily.Monospace,
                fontSize = 11.sp,
                color = Color(0xFFC0CAF5),
            ),
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Button(
                onClick = {
                    onSaveToml(rawToml)
                    onClose()
                },
                modifier = Modifier.weight(1f),
                colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF9ECE6A)),
            ) {
                Text("Save & Reload", color = Color(0xFF15161E), fontWeight = FontWeight.Bold)
            }
            Button(
                onClick = onClose,
                colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF292E42)),
            ) {
                Text("Close", color = Color(0xFFC0CAF5))
            }
        }

        HorizontalDivider(color = Color(0xFF292E42))

        Text(
            text = "Rootfs Management",
            color = Color(0xFF7DCFFF),
            fontSize = 14.sp,
            fontWeight = FontWeight.SemiBold,
        )
        OutlinedButton(
            onClick = {
                onClose()
                onReextractBuiltIn()
            },
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text("Re-extract Built-in Arch", color = Color(0xFFC0CAF5))
        }
        OutlinedButton(
            onClick = {
                onClose()
                onImportLocalTarball()
            },
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text("Import Local Tarball (.tar.gz / .tar.zst)", color = Color(0xFFC0CAF5))
        }
        OutlinedButton(
            onClick = {
                onClose()
                onResetRootfs()
            },
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text("Unmount & Reset Rootfs", color = Color(0xFFF7768E))
        }
    }
}
