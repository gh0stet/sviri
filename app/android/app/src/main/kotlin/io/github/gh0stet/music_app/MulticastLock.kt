package io.github.gh0stet.music_app

import android.content.Context
import android.net.wifi.WifiManager

/**
 * Lets answers to the search for the computer through. Phones drop them otherwise to save power, so
 * only hold this while the app is open or downloads.
 */
class MulticastLock(context: Context) {
    private val lock = context.applicationContext.getSystemService(WifiManager::class.java)
        ?.createMulticastLock("music_app:find_computer")
        ?.apply { setReferenceCounted(false) }

    fun acquire() {
        lock?.acquire()
    }

    fun release() {
        lock?.release()
    }
}
