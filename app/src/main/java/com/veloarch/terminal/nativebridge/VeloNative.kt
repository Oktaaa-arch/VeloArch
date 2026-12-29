package com.veloarch.terminal.nativebridge

import android.view.Surface

object VeloNative {
    init {
        System.loadLibrary("veloarch_core")
    }

    external fun nativeCreateEngine(
        filesDir: String,
        nativeLibDir: String,
        fontBytes: ByteArray,
        density: Float,
    ): Long

    external fun nativeDestroyEngine(handle: Long)

    external fun nativeOnSurfaceCreated(handle: Long, surface: Surface, width: Int, height: Int)
    external fun nativeOnSurfaceChanged(handle: Long, width: Int, height: Int)
    external fun nativeOnSurfaceDestroyed(handle: Long)

    external fun nativeCreateTab(handle: Long, dnsCsv: String): Long
    external fun nativeCloseTab(handle: Long, tabId: Long)
    external fun nativeSelectTab(handle: Long, tabId: Long)
    external fun nativeGetTabCount(handle: Long): Int

    external fun nativeSplitActivePane(handle: Long, vertical: Boolean, dnsCsv: String): Long
    external fun nativeCloseActivePane(handle: Long)
    external fun nativeFocusPaneAt(handle: Long, x: Float, y: Float)

    external fun nativeSendBytes(handle: Long, data: ByteArray)
    external fun nativePasteText(handle: Long, text: String)
    external fun nativeScroll(handle: Long, deltaLines: Int)
    external fun nativeZoomFont(handle: Long, scaleFactor: Float): Float

    external fun nativeSelectionStart(handle: Long, x: Float, y: Float)
    external fun nativeSelectionUpdate(handle: Long, x: Float, y: Float)
    external fun nativeSelectionMoveStart(handle: Long, x: Float, y: Float)
    external fun nativeSelectionMoveEnd(handle: Long, x: Float, y: Float)
    external fun nativeSelectionSelectAll(handle: Long)
    external fun nativeSelectionClear(handle: Long)
    external fun nativeSelectionExtractAndClear(handle: Long): String
    external fun nativeTapUrlAt(handle: Long, x: Float, y: Float): String

    external fun nativeReloadConfig(handle: Long)
    external fun nativeDeliverClipGet(handle: Long, reqId: Long, text: String?)
    external fun nativePollEvents(handle: Long): String
}
