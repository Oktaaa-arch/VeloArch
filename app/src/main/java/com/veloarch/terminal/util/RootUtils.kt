package com.veloarch.terminal.util

import java.io.BufferedReader
import java.io.File
import java.io.InputStreamReader

object RootUtils {
    private val suCandidates = listOf(
        "/system/bin/su",
        "/debug_ramdisk/su",
        "/sbin/su",
        "/system/xbin/su",
        "su",
    )

    fun findSu(): String {
        for (c in suCandidates) {
            if (c == "su" || File(c).canExecute()) {
                return c
            }
        }
        return "su"
    }

    fun checkRoot(): Boolean {
        return try {
            val proc = ProcessBuilder(findSu(), "-c", "id")
                .redirectErrorStream(true)
                .start()
            val out = proc.inputStream.bufferedReader().readText()
            proc.waitFor() == 0 && out.contains("uid=0")
        } catch (_: Throwable) {
            false
        }
    }

    /**
     * Checks both rootfs/bin/bash and the `.velo_ready` marker so an interrupted first-launch
     * extraction or keyring init resumes cleanly instead of entering a half-initialized rootfs.
     */
    fun isRootfsReady(filesDir: File): Boolean {
        return try {
            val bash = File(filesDir, "rootfs/bin/bash")
            val marker = File(filesDir, ".velo_ready")
            if (bash.exists() && marker.exists()) return true
            val cmd = "test -x ${shellQuote(bash.absolutePath)} && test -f ${shellQuote(marker.absolutePath)} && echo OK"
            val proc = ProcessBuilder(findSu(), "-c", cmd)
                .redirectErrorStream(true)
                .start()
            val out = proc.inputStream.bufferedReader().readText()
            proc.waitFor() == 0 && out.contains("OK")
        } catch (_: Throwable) {
            false
        }
    }

    fun isSudoInstalled(filesDir: File): Boolean {
        return try {
            val sudoBin = File(filesDir, "rootfs/usr/bin/sudo")
            if (sudoBin.exists() && sudoBin.canExecute()) return true
            val cmd = "test -x ${shellQuote(sudoBin.absolutePath)} && echo OK"
            val proc = ProcessBuilder(findSu(), "-c", cmd)
                .redirectErrorStream(true)
                .start()
            val out = proc.inputStream.bufferedReader().readText()
            proc.waitFor() == 0 && out.contains("OK")
        } catch (_: Throwable) {
            false
        }
    }

    fun runSuStreaming(command: String, onLine: (String) -> Unit): Int {
        val proc = ProcessBuilder(findSu(), "-c", command)
            .redirectErrorStream(true)
            .start()
        BufferedReader(InputStreamReader(proc.inputStream)).use { reader ->
            var line: String?
            while (reader.readLine().also { line = it } != null) {
                line?.let(onLine)
            }
        }
        return proc.waitFor()
    }

    fun shellQuote(s: String): String = "'" + s.replace("'", "'\\''") + "'"
}
