package com.veloarch.terminal.ui

import android.content.Context
import android.os.SystemClock
import android.view.GestureDetector
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.OverScroller
import com.veloarch.terminal.nativebridge.VeloNative
import kotlin.math.abs

class TerminalSurfaceView(
    context: Context,
    private val engineHandleProvider: () -> Long,
    private val modifierConsumer: (ByteArray) -> ByteArray,
    private val isSelectionActiveProvider: () -> Boolean,
    private val onCancelSelection: () -> Unit,
    private val onOpenDrawer: () -> Unit,
    private val onMultiTouchChanged: (Boolean) -> Unit = {},
    private val onUrlTapped: (String) -> Unit,
) : SurfaceView(context), SurfaceHolder.Callback {

    private var surfaceReady = false
    private var surfaceAttachedHandle = 0L
    private var drawerOpenedForGesture = false
    private var isMultiTouchGesture = false
    private var isScaling = false
    private var lastMultiTouchEndTimeMs = 0L
    private val scroller = OverScroller(context)
    private var lastFlingY = 0
    private var scrollAccumPx = 0f

    private fun isInMultiTouchCooldown(): Boolean =
        SystemClock.uptimeMillis() - lastMultiTouchEndTimeMs < 350L

    private fun setMultiTouchActive(active: Boolean) {
        if (isMultiTouchGesture != active) {
            isMultiTouchGesture = active
            onMultiTouchChanged(active)
            if (!active) {
                lastMultiTouchEndTimeMs = SystemClock.uptimeMillis()
            }
        }
    }

    private val scaleDetector = ScaleGestureDetector(
        context,
        object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
            override fun onScaleBegin(detector: ScaleGestureDetector): Boolean {
                isScaling = true
                setMultiTouchActive(true)
                parent?.requestDisallowInterceptTouchEvent(true)
                return true
            }

            override fun onScale(detector: ScaleGestureDetector): Boolean {
                if (abs(detector.scaleFactor - 1f) < 0.03f) {
                    return false
                }
                val h = engineHandleProvider()
                if (h != 0L) {
                    VeloNative.nativeZoomFont(h, detector.scaleFactor)
                }
                return true
            }

            override fun onScaleEnd(detector: ScaleGestureDetector) {
                isScaling = false
                lastMultiTouchEndTimeMs = SystemClock.uptimeMillis()
            }
        },
    ).apply {
        isQuickScaleEnabled = false
    }

    private val gestureDetector = GestureDetector(
        context,
        object : GestureDetector.SimpleOnGestureListener() {
            override fun onDown(e: MotionEvent): Boolean {
                scroller.forceFinished(true)
                scrollAccumPx = 0f
                drawerOpenedForGesture = false
                return true
            }

            override fun onSingleTapConfirmed(e: MotionEvent): Boolean {
                if (isSelectionActiveProvider()) {
                    onCancelSelection()
                    return true
                }
                val h = engineHandleProvider()
                if (h != 0L) {
                    VeloNative.nativeFocusPaneAt(h, e.x, e.y)
                    val url = VeloNative.nativeTapUrlAt(h, e.x, e.y)
                    if (url.isNotEmpty()) {
                        onUrlTapped(url)
                        return true
                    }
                }
                requestFocus()
                val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
                imm.showSoftInput(this@TerminalSurfaceView, InputMethodManager.SHOW_IMPLICIT)
                return true
            }

            override fun onLongPress(e: MotionEvent) {
                val h = engineHandleProvider()
                if (h != 0L) {
                    // Persistent word selection — user lifts finger and drags the two teardrop handles.
                    VeloNative.nativeSelectionStart(h, e.x, e.y)
                }
            }

            override fun onScroll(
                e1: MotionEvent?,
                e2: MotionEvent,
                distanceX: Float,
                distanceY: Float,
            ): Boolean {
                if (
                    e1 != null &&
                    !isMultiTouchGesture &&
                    !isScaling &&
                    !scaleDetector.isInProgress &&
                    !isInMultiTouchCooldown() &&
                    e2.pointerCount == 1 &&
                    !isSelectionActiveProvider() &&
                    !drawerOpenedForGesture
                ) {
                    val density = resources.displayMetrics.density
                    val dx = e2.x - e1.x
                    val dy = e2.y - e1.y
                    val elapsedMs = e2.eventTime - e1.downTime
                    if (
                        e1.x <= 40f * density &&
                        dx >= 64f * density &&
                        elapsedMs >= 70L &&
                        abs(dx) > abs(dy) * 1.8f
                    ) {
                        drawerOpenedForGesture = true
                        onOpenDrawer()
                        return true
                    }
                }
                if (drawerOpenedForGesture) return true
                val h = engineHandleProvider()
                if (h == 0L) return false
                // Dragging finger down (distanceY < 0) pulls older scrollback down into view (+lines).
                scrollAccumPx -= distanceY
                val linePx = (20f * resources.displayMetrics.density).coerceAtLeast(16f)
                val lines = (scrollAccumPx / linePx).toInt()
                if (lines != 0) {
                    scrollAccumPx -= lines * linePx
                    VeloNative.nativeScroll(h, lines)
                }
                return true
            }

            override fun onFling(
                e1: MotionEvent?,
                e2: MotionEvent,
                velocityX: Float,
                velocityY: Float,
            ): Boolean {
                if (drawerOpenedForGesture) return true
                if (
                    e1 != null &&
                    !isMultiTouchGesture &&
                    !isScaling &&
                    !scaleDetector.isInProgress &&
                    !isInMultiTouchCooldown() &&
                    e2.pointerCount == 1 &&
                    !isSelectionActiveProvider()
                ) {
                    val density = resources.displayMetrics.density
                    val dx = e2.x - e1.x
                    val dy = e2.y - e1.y
                    val elapsedMs = e2.eventTime - e1.downTime
                    if (
                        e1.x <= 40f * density &&
                        dx >= 56f * density &&
                        elapsedMs >= 70L &&
                        velocityX > 450f &&
                        abs(dx) > abs(dy) * 1.8f
                    ) {
                        drawerOpenedForGesture = true
                        onOpenDrawer()
                        return true
                    }
                }
                if (abs(velocityY) < 250f) return false
                lastFlingY = 0
                // Flinging finger down (velocityY > 0) coasts up into older scrollback (+lines).
                scroller.fling(0, 0, 0, velocityY.toInt(), 0, 0, -50000, 50000)
                postOnAnimation(flingRunnable)
                return true
            }
        },
    )

    private val flingRunnable = object : Runnable {
        override fun run() {
            if (!scroller.computeScrollOffset()) return
            val y = scroller.currY
            val dy = y - lastFlingY
            lastFlingY = y
            val h = engineHandleProvider()
            if (h != 0L) {
                val linePx = (20f * resources.displayMetrics.density).coerceAtLeast(16f)
                val lines = (dy / linePx).toInt()
                if (lines != 0) {
                    VeloNative.nativeScroll(h, lines)
                }
            }
            if (!scroller.isFinished) {
                postOnAnimation(this)
            }
        }
    }

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        holder.addCallback(this)
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        surfaceReady = true
        attachSurfaceIfReady()
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        val h = engineHandleProvider()
        if (h != 0L && surfaceReady) {
            if (surfaceAttachedHandle != h) {
                surfaceAttachedHandle = h
                VeloNative.nativeOnSurfaceCreated(h, holder.surface, width.coerceAtLeast(1), height.coerceAtLeast(1))
            } else {
                VeloNative.nativeOnSurfaceChanged(h, width.coerceAtLeast(1), height.coerceAtLeast(1))
            }
        }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        surfaceReady = false
        surfaceAttachedHandle = 0L
        val h = engineHandleProvider()
        if (h != 0L) {
            VeloNative.nativeOnSurfaceDestroyed(h)
        }
    }

    fun attachSurfaceIfReady() {
        if (!surfaceReady) return
        val h = engineHandleProvider()
        if (h != 0L && surfaceAttachedHandle != h && holder.surface.isValid) {
            surfaceAttachedHandle = h
            VeloNative.nativeOnSurfaceCreated(
                h,
                holder.surface,
                width.coerceAtLeast(1),
                height.coerceAtLeast(1),
            )
        }
    }

    fun sendBytes(bytes: ByteArray) {
        val h = engineHandleProvider()
        if (h != 0L && bytes.isNotEmpty()) {
            VeloNative.nativeSendBytes(h, bytes)
        }
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_DOWN) {
            setMultiTouchActive(false)
            isScaling = false
            drawerOpenedForGesture = false
            scrollAccumPx = 0f
        }
        if (action == MotionEvent.ACTION_POINTER_DOWN || event.pointerCount > 1) {
            parent?.requestDisallowInterceptTouchEvent(true)
            if (!isMultiTouchGesture) {
                setMultiTouchActive(true)
                drawerOpenedForGesture = false
                scroller.forceFinished(true)
                val cancel = MotionEvent.obtain(event)
                cancel.action = MotionEvent.ACTION_CANCEL
                gestureDetector.onTouchEvent(cancel)
                cancel.recycle()
            }
        }
        if (action == MotionEvent.ACTION_POINTER_UP && isMultiTouchGesture) {
            lastMultiTouchEndTimeMs = SystemClock.uptimeMillis()
        }
        scaleDetector.onTouchEvent(event)
        if (isMultiTouchGesture || isScaling || scaleDetector.isInProgress) {
            if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
                setMultiTouchActive(false)
                isScaling = false
                parent?.requestDisallowInterceptTouchEvent(false)
            }
            return true
        }
        val handled = gestureDetector.onTouchEvent(event) || super.onTouchEvent(event)
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
            parent?.requestDisallowInterceptTouchEvent(false)
        }
        return handled
    }

    override fun onCheckIsTextEditor(): Boolean = true

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection {
        outAttrs.inputType = EditorInfo.TYPE_CLASS_TEXT or EditorInfo.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        outAttrs.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_ACTION_NONE
        return object : BaseInputConnection(this, false) {
            override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
                if (!text.isNullOrEmpty()) {
                    val out = modifierConsumer(text.toString().toByteArray(Charsets.UTF_8))
                    sendBytes(out)
                }
                return true
            }

            override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
                if (beforeLength > 0) {
                    sendBytes(ByteArray(beforeLength) { 0x7f.toByte() })
                }
                return true
            }

            override fun sendKeyEvent(event: KeyEvent): Boolean {
                if (event.action == KeyEvent.ACTION_DOWN) {
                    return handleKeyDown(event)
                }
                return true
            }
        }
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (handleKeyDown(event)) return true
        return super.onKeyDown(keyCode, event)
    }

    private fun handleKeyDown(event: KeyEvent): Boolean {
        val bytes: ByteArray? = when (event.keyCode) {
            KeyEvent.KEYCODE_ENTER -> byteArrayOf(0x0d)
            KeyEvent.KEYCODE_DEL -> byteArrayOf(0x7f)
            KeyEvent.KEYCODE_FORWARD_DEL -> "\u001b[3~".toByteArray()
            KeyEvent.KEYCODE_TAB -> byteArrayOf(0x09)
            KeyEvent.KEYCODE_ESCAPE -> byteArrayOf(0x1b)
            KeyEvent.KEYCODE_DPAD_UP -> "\u001b[A".toByteArray()
            KeyEvent.KEYCODE_DPAD_DOWN -> "\u001b[B".toByteArray()
            KeyEvent.KEYCODE_DPAD_RIGHT -> "\u001b[C".toByteArray()
            KeyEvent.KEYCODE_DPAD_LEFT -> "\u001b[D".toByteArray()
            KeyEvent.KEYCODE_MOVE_HOME -> "\u001b[H".toByteArray()
            KeyEvent.KEYCODE_MOVE_END -> "\u001b[F".toByteArray()
            KeyEvent.KEYCODE_PAGE_UP -> "\u001b[5~".toByteArray()
            KeyEvent.KEYCODE_PAGE_DOWN -> "\u001b[6~".toByteArray()
            else -> {
                val uni = event.getUnicodeChar(event.metaState)
                if (uni > 0) {
                    val raw = String(Character.toChars(uni)).toByteArray(Charsets.UTF_8)
                    when {
                        event.isCtrlPressed && uni in 'a'.code..'z'.code ->
                            byteArrayOf((uni - 'a'.code + 1).toByte())
                        event.isCtrlPressed && uni in 'A'.code..'Z'.code ->
                            byteArrayOf((uni - 'A'.code + 1).toByte())
                        event.isAltPressed -> byteArrayOf(0x1b) + raw
                        else -> modifierConsumer(raw)
                    }
                } else {
                    null
                }
            }
        }
        if (bytes != null) {
            sendBytes(bytes)
            return true
        }
        return false
    }
}
