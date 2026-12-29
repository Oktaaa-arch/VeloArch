package com.veloarch.terminal.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
fun SetupWizardScreen(
    rootGranted: Boolean?,
    installing: Boolean,
    progress: Float,
    statusText: String,
    errorMessage: String?,
    logs: List<String>,
    onRetryRoot: () -> Unit,
    onRetryExtract: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(Color(0xFF0F1419))
            .padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Spacer(modifier = Modifier.height(12.dp))
        Text(
            text = "VeloArch",
            color = Color(0xFF39BAE6),
            fontSize = 30.sp,
            fontWeight = FontWeight.Bold,
            fontFamily = FontFamily.Monospace,
        )
        Text(
            text = "Built-in Arch Linux ARM · Root-native · Rust & wgpu",
            color = Color(0xFFE6B450),
            fontSize = 13.sp,
        )

        val rootColor = when (rootGranted) {
            true -> Color(0xFF9ECE6A)
            false -> Color(0xFFF7768E)
            null -> Color(0xFFE0AF68)
        }
        val rootLabel = when (rootGranted) {
            true -> "Root access: GRANTED (uid=0)"
            false -> "Root access: DENIED — grant su in Magisk/KernelSU"
            null -> "Checking root access..."
        }
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .border(1.dp, rootColor.copy(alpha = 0.5f), RoundedCornerShape(8.dp))
                .padding(12.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = rootLabel,
                color = rootColor,
                fontSize = 12.sp,
                fontFamily = FontFamily.Monospace,
                modifier = Modifier.weight(1f),
            )
            if (rootGranted == false) {
                OutlinedButton(onClick = onRetryRoot) {
                    Text("Retry", fontSize = 12.sp, color = Color(0xFFC0CAF5))
                }
            }
        }

        if (rootGranted == null || installing) {
            if (installing && progress > 0f) {
                LinearProgressIndicator(
                    progress = { progress.coerceIn(0f, 1f) },
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(6.dp),
                    color = Color(0xFF7DCFFF),
                    trackColor = Color(0xFF292E42),
                )
            } else {
                LinearProgressIndicator(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(6.dp),
                    color = Color(0xFF7AA2F7),
                    trackColor = Color(0xFF292E42),
                )
            }
            Text(
                text = statusText,
                color = Color(0xFFC0CAF5),
                fontSize = 12.sp,
                fontFamily = FontFamily.Monospace,
            )
        }

        if (errorMessage != null && !installing && rootGranted == true) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .border(1.dp, Color(0xFFF7768E).copy(alpha = 0.6f), RoundedCornerShape(8.dp))
                    .background(Color(0xFF241B24), RoundedCornerShape(8.dp))
                    .padding(12.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(
                    text = errorMessage,
                    color = Color(0xFFF7768E),
                    fontSize = 12.sp,
                    fontFamily = FontFamily.Monospace,
                )
                Button(
                    onClick = onRetryExtract,
                    modifier = Modifier.fillMaxWidth(),
                    colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF7AA2F7)),
                ) {
                    Text(
                        "Retry Built-in Extract",
                        color = Color(0xFF15161E),
                        fontWeight = FontWeight.Bold,
                    )
                }
            }
        }

        if (logs.isNotEmpty()) {
            val scroll = rememberScrollState()
            LaunchedEffect(logs.size) {
                scroll.animateScrollTo(scroll.maxValue)
            }
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .background(Color(0xFF15161E), RoundedCornerShape(8.dp))
                    .border(1.dp, Color(0xFF292E42), RoundedCornerShape(8.dp))
                    .padding(10.dp)
                    .verticalScroll(scroll),
            ) {
                logs.takeLast(80).forEach { line ->
                    Text(
                        text = line,
                        color = Color(0xFFA9B1D6),
                        fontSize = 11.sp,
                        fontFamily = FontFamily.Monospace,
                    )
                }
            }
        } else {
            Spacer(modifier = Modifier.weight(1f))
        }
    }
}
