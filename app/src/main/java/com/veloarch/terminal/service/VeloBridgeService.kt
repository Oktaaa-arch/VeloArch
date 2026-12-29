package com.veloarch.terminal.service

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import com.veloarch.terminal.MainActivity

class VeloBridgeService : Service() {
    companion object {
        const val CHANNEL_ID = "veloarch_session"
        const val NOTIF_ID = 1001
        const val ACTION_START = "com.veloarch.terminal.action.START"
        const val ACTION_SET_WAKELOCK = "com.veloarch.terminal.action.SET_WAKELOCK"
        const val ACTION_STOP = "com.veloarch.terminal.action.STOP"
        const val EXTRA_WAKELOCK = "wakelock"

        fun start(context: Context, wakeLock: Boolean) {
            val intent = Intent(context, VeloBridgeService::class.java).apply {
                action = ACTION_START
                putExtra(EXTRA_WAKELOCK, wakeLock)
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                context.startForegroundService(intent)
            } else {
                context.startService(intent)
            }
        }

        fun setWakeLock(context: Context, enabled: Boolean) {
            val intent = Intent(context, VeloBridgeService::class.java).apply {
                action = ACTION_SET_WAKELOCK
                putExtra(EXTRA_WAKELOCK, enabled)
            }
            context.startService(intent)
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, VeloBridgeService::class.java))
        }
    }

    private var wakeLock: PowerManager.WakeLock? = null
    private var wakeLockHeld: Boolean = false

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        ensureChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> {
                releaseWakeLock()
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
                return START_NOT_STICKY
            }
            ACTION_SET_WAKELOCK -> {
                val want = intent.getBooleanExtra(EXTRA_WAKELOCK, false)
                applyWakeLock(want)
                startForeground(NOTIF_ID, buildNotification())
            }
            else -> {
                val want = intent?.getBooleanExtra(EXTRA_WAKELOCK, false) ?: false
                applyWakeLock(want)
                startForeground(NOTIF_ID, buildNotification())
            }
        }
        return START_STICKY
    }

    override fun onDestroy() {
        releaseWakeLock()
        super.onDestroy()
    }

    private fun applyWakeLock(enable: Boolean) {
        if (enable && !wakeLockHeld) {
            val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
            wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "VeloArch::SessionLock").apply {
                setReferenceCounted(false)
                acquire()
            }
            wakeLockHeld = true
        } else if (!enable && wakeLockHeld) {
            releaseWakeLock()
        }
    }

    private fun releaseWakeLock() {
        try {
            wakeLock?.let { if (it.isHeld) it.release() }
        } catch (_: Throwable) {
        }
        wakeLock = null
        wakeLockHeld = false
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = getSystemService(NotificationManager::class.java)
            val ch = NotificationChannel(
                CHANNEL_ID,
                "VeloArch Sessions",
                NotificationManager.IMPORTANCE_LOW,
            ).apply {
                description = "Keeps Arch Linux ARM terminal sessions active"
                setShowBadge(false)
            }
            nm.createNotificationChannel(ch)
        }
    }

    private fun buildNotification(): Notification {
        val openIntent = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val text = if (wakeLockHeld) "Active · WakeLock ON" else "Active · Background bridge running"
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.ic_menu_manage)
            .setContentTitle("VeloArch")
            .setContentText(text)
            .setOngoing(true)
            .setContentIntent(openIntent)
            .build()
    }
}
