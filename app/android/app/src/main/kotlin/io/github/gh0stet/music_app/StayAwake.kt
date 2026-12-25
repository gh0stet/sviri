package io.github.gh0stet.music_app

import android.annotation.SuppressLint
import android.content.Context
import android.net.wifi.WifiManager
import android.os.PowerManager

/** Keeps the processor and the Wi-Fi on while the computer plays songs from this phone. */
class StayAwake(context: Context) {
    private val processor = context.getSystemService(PowerManager::class.java)
        .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "music_app:send_songs")
        .apply { setReferenceCounted(false) }

    @Suppress("DEPRECATION") // The replacement does nothing while the screen is off.
    private val wifi = context.applicationContext.getSystemService(WifiManager::class.java)
        ?.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "music_app:send_songs")
        ?.apply { setReferenceCounted(false) }

    @SuppressLint("WakelockTimeout") // Ends with the music.
    fun set(on: Boolean) {
        if (on == processor.isHeld) return
        if (on) {
            processor.acquire()
            wifi?.acquire()
        } else {
            processor.release()
            wifi?.release()
        }
    }
}
