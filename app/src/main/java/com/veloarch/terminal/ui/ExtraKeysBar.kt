package com.veloarch.terminal.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
fun ExtraKeysBar(
    ctrlSticky: Boolean,
    altSticky: Boolean,
    onToggleCtrl: () -> Unit,
    onToggleAlt: () -> Unit,
    onPaste: () -> Unit,
    onSendSequence: (ByteArray) -> Unit,
    modifier: Modifier = Modifier,
) {
    val rows = listOf(
        listOf("ESC", "/", "-", "|", "HOME", "UP", "END", "PASTE"),
        listOf("TAB", "CTRL", "ALT", "LEFT", "DOWN", "RIGHT", "PGUP", "PGDN"),
    )

    Column(
        modifier = modifier
            .fillMaxWidth()
            .background(Color(0xFF0B0F14))
            .padding(horizontal = 4.dp, vertical = 4.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        rows.forEach { row ->
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                row.forEach { label ->
                    val active = (label == "CTRL" && ctrlSticky) || (label == "ALT" && altSticky)
                    val bg = when {
                        active -> Color(0xFFF29718)
                        label == "PASTE" -> Color(0xFF1A2836)
                        else -> Color(0xFF161E27)
                    }
                    val fg = when {
                        active -> Color(0xFF0B0F14)
                        label == "PASTE" -> Color(0xFF59C2FF)
                        else -> Color(0xFFE6B450)
                    }

                    Box(
                        modifier = Modifier
                            .weight(1f)
                            .height(34.dp)
                            .clip(RoundedCornerShape(6.dp))
                            .background(bg)
                            .clickable {
                                when (label) {
                                    "CTRL" -> onToggleCtrl()
                                    "ALT" -> onToggleAlt()
                                    "PASTE" -> onPaste()
                                    "ESC" -> onSendSequence(byteArrayOf(0x1b))
                                    "TAB" -> onSendSequence(byteArrayOf(0x09))
                                    "UP" -> onSendSequence("\u001b[A".toByteArray())
                                    "DOWN" -> onSendSequence("\u001b[B".toByteArray())
                                    "RIGHT" -> onSendSequence("\u001b[C".toByteArray())
                                    "LEFT" -> onSendSequence("\u001b[D".toByteArray())
                                    "HOME" -> onSendSequence("\u001b[H".toByteArray())
                                    "END" -> onSendSequence("\u001b[F".toByteArray())
                                    "PGUP" -> onSendSequence("\u001b[5~".toByteArray())
                                    "PGDN" -> onSendSequence("\u001b[6~".toByteArray())
                                    else -> onSendSequence(label.toByteArray(Charsets.UTF_8))
                                }
                            },
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = when (label) {
                                "UP" -> "↑"
                                "DOWN" -> "↓"
                                "LEFT" -> "←"
                                "RIGHT" -> "→"
                                else -> label
                            },
                            color = fg,
                            fontSize = 10.sp,
                            fontWeight = FontWeight.SemiBold,
                            fontFamily = FontFamily.Monospace,
                            maxLines = 1,
                        )
                    }
                }
            }
        }
    }
}
