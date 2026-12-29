package com.veloarch.terminal.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.min
import kotlin.math.roundToInt

data class SelectionUiState(
    val active: Boolean = false,
    val startX: Float = 0f,
    val startY: Float = 0f,
    val endX: Float = 0f,
    val endY: Float = 0f,
    val cellW: Float = 20f,
    val cellH: Float = 40f,
)

private val HandleColor = Color(0xFFF29718)
private val BarBg = Color(0xFF141B22)
private val BarBorder = Color(0xFF39BAE6)
private val BarText = Color(0xFFE6B450)

@Composable
fun SelectionOverlay(
    state: SelectionUiState,
    onDragStartHandle: (Float, Float) -> Unit,
    onDragEndHandle: (Float, Float) -> Unit,
    onCopy: () -> Unit,
    onPaste: () -> Unit,
    onSelectAll: () -> Unit,
    onCancel: () -> Unit,
    modifier: Modifier = Modifier,
) {
    if (!state.active) return

    val density = LocalDensity.current
    val handleTouchPx = with(density) { 44.dp.toPx() }
    val handleHalfPx = handleTouchPx / 2f
    val barHeightPx = with(density) { 42.dp.toPx() }
    val barWidthPx = with(density) { 216.dp.toPx() }
    val marginPx = with(density) { 8.dp.toPx() }

    val latestState by rememberUpdatedState(state)
    val latestStartCb by rememberUpdatedState(onDragStartHandle)
    val latestEndCb by rememberUpdatedState(onDragEndHandle)

    var startDragX by remember { mutableFloatStateOf(0f) }
    var startDragY by remember { mutableFloatStateOf(0f) }
    var endDragX by remember { mutableFloatStateOf(0f) }
    var endDragY by remember { mutableFloatStateOf(0f) }

    BoxWithConstraints(modifier = modifier.fillMaxSize()) {
        val maxW = constraints.maxWidth.toFloat().coerceAtLeast(1f)
        val maxH = constraints.maxHeight.toFloat().coerceAtLeast(1f)

        // Start teardrop handle ("kutip" kiri): tip points to bottom-left of start cell.
        val startTipX = state.startX.coerceIn(0f, maxW)
        val startTipY = (state.startY + state.cellH).coerceIn(0f, maxH)

        Box(
            modifier = Modifier
                .offset {
                    IntOffset(
                        (startTipX - handleTouchPx * 0.72f).roundToInt(),
                        (startTipY - with(density) { 4.dp.toPx() }).roundToInt(),
                    )
                }
                .size(44.dp)
                .pointerInput(Unit) {
                    detectDragGestures(
                        onDragStart = {
                            startDragX = latestState.startX
                            startDragY = latestState.startY
                        },
                        onDrag = { change, dragAmount ->
                            change.consume()
                            startDragX = (startDragX + dragAmount.x).coerceIn(0f, maxW)
                            startDragY = (startDragY + dragAmount.y).coerceIn(0f, maxH)
                            latestStartCb(startDragX, startDragY)
                        },
                    )
                },
        ) {
            Canvas(modifier = Modifier.fillMaxSize()) {
                val r = size.minDimension * 0.27f
                val cx = size.width * 0.45f
                val cy = size.height * 0.56f
                val tipX = size.width * 0.72f
                val tipY = size.height * 0.12f
                val path = Path().apply {
                    moveTo(tipX, tipY)
                    lineTo(cx - r * 0.35f, cy - r * 0.85f)
                    lineTo(cx + r * 0.88f, cy - r * 0.15f)
                    close()
                }
                drawPath(path, HandleColor)
                drawCircle(HandleColor, radius = r, center = Offset(cx, cy))
                drawCircle(Color(0xFF0F1419), radius = r * 0.32f, center = Offset(cx, cy))
            }
        }

        // End teardrop handle ("kutip" kanan): tip points to bottom-right of end cell.
        val endTipX = (state.endX + state.cellW).coerceIn(0f, maxW)
        val endTipY = (state.endY + state.cellH).coerceIn(0f, maxH)

        Box(
            modifier = Modifier
                .offset {
                    IntOffset(
                        (endTipX - handleTouchPx * 0.28f).roundToInt(),
                        (endTipY - with(density) { 4.dp.toPx() }).roundToInt(),
                    )
                }
                .size(44.dp)
                .pointerInput(Unit) {
                    detectDragGestures(
                        onDragStart = {
                            endDragX = latestState.endX
                            endDragY = latestState.endY
                        },
                        onDrag = { change, dragAmount ->
                            change.consume()
                            endDragX = (endDragX + dragAmount.x).coerceIn(0f, maxW)
                            endDragY = (endDragY + dragAmount.y).coerceIn(0f, maxH)
                            latestEndCb(endDragX, endDragY)
                        },
                    )
                },
        ) {
            Canvas(modifier = Modifier.fillMaxSize()) {
                val r = size.minDimension * 0.27f
                val cx = size.width * 0.55f
                val cy = size.height * 0.56f
                val tipX = size.width * 0.28f
                val tipY = size.height * 0.12f
                val path = Path().apply {
                    moveTo(tipX, tipY)
                    lineTo(cx - r * 0.88f, cy - r * 0.15f)
                    lineTo(cx + r * 0.35f, cy - r * 0.85f)
                    close()
                }
                drawPath(path, HandleColor)
                drawCircle(HandleColor, radius = r, center = Offset(cx, cy))
                drawCircle(Color(0xFF0F1419), radius = r * 0.32f, center = Offset(cx, cy))
            }
        }

        // Floating Copy / Paste / All / Close action bar.
        val topY = min(state.startY, state.endY)
        val botY = maxOf(state.startY, state.endY) + state.cellH
        val barY = if (topY - barHeightPx - marginPx > 0f) {
            topY - barHeightPx - marginPx
        } else {
            (botY + handleHalfPx + marginPx).coerceAtMost((maxH - barHeightPx - marginPx).coerceAtLeast(marginPx))
        }
        val centerX = (state.startX + state.endX + state.cellW) * 0.5f
        val barX = (centerX - barWidthPx * 0.5f).coerceIn(marginPx, (maxW - barWidthPx - marginPx).coerceAtLeast(marginPx))

        Row(
            modifier = Modifier
                .offset { IntOffset(barX.roundToInt(), barY.roundToInt()) }
                .shadow(6.dp, RoundedCornerShape(10.dp))
                .clip(RoundedCornerShape(10.dp))
                .background(BarBg)
                .border(1.dp, BarBorder.copy(alpha = 0.7f), RoundedCornerShape(10.dp))
                .padding(horizontal = 6.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            SelAction("Copy", Color(0xFFC2D94C), onCopy)
            SelAction("Paste", Color(0xFF59C2FF), onPaste)
            SelAction("All", BarText, onSelectAll)
            SelAction("✕", Color(0xFFFF6666), onCancel)
        }
    }
}

@Composable
private fun SelAction(label: String, tint: Color, onClick: () -> Unit) {
    Box(
        modifier = Modifier
            .clip(RoundedCornerShape(6.dp))
            .background(Color(0xFF1B242D))
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 6.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            color = tint,
            fontSize = 12.sp,
            fontWeight = FontWeight.Bold,
            fontFamily = FontFamily.Monospace,
        )
    }
}
