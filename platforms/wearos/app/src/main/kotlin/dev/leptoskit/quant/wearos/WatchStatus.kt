package dev.leptoskit.quant.wearos

import android.app.KeyguardManager
import android.content.Context
import android.os.UserManager
import java.io.IOException

internal data class WatchStatus(val state: State, val observedAt: Long) {
    val expiresAt: Long get() = observedAt + VALID_FOR_MILLIS

    enum class State(val wire: String, val label: String, val badge: String) {
        RECORDING("recording", "Recording", "REC"),
        PAUSED("paused", "Paused", "Paused"),
    }

    companion object {
        // Wire format from quant_phone::wear_status: a state and Unix milliseconds.
        const val FILE_NAME = "quant-watch-status-v1"
        private const val VALID_FOR_MILLIS = 6 * 60 * 1000L

        fun read(context: Context, now: Long = System.currentTimeMillis()): WatchStatus? {
            if (context.getSystemService(UserManager::class.java)?.isUserUnlocked != true ||
                context.getSystemService(KeyguardManager::class.java)?.isDeviceLocked != false
            ) return null

            val file = context.cacheDir.resolve(FILE_NAME)
            val fields = try {
                if (file.length() !in 1L..40L) return null
                file.readText(Charsets.US_ASCII).split(' ', limit = 2)
            } catch (_: IOException) {
                return null
            }
            val state = State.entries.firstOrNull { it.wire == fields.first() } ?: return null
            val observedAt = fields.getOrNull(1)?.toLongOrNull() ?: return null

            if (observedAt <= 0 || observedAt > now || now - observedAt >= VALID_FOR_MILLIS) return null

            return WatchStatus(state, observedAt)
        }
    }
}
