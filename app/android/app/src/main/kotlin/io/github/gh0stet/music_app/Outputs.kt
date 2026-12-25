package io.github.gh0stet.music_app

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import androidx.annotation.OptIn
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer

/** What this phone can be heard from: its speaker, headphones, and what is connected by Bluetooth. */
@OptIn(UnstableApi::class)
class Outputs(context: Context, private val player: ExoPlayer, private val onPick: () -> Unit, private val onChange: () -> Unit) {
    private val audio = context.getSystemService(AudioManager::class.java)

    /** What the user picked here, or null for what Android picks. */
    private var picked: AudioDeviceInfo? = null

    /** For the UI. */
    var list = emptyList<Map<String, Any?>>()
        private set

    private val callback = object : AudioDeviceCallback() {
        override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>) {
            // Somebody who connects a speaker wants to hear it. Android then picks it by itself.
            if (added.any { it.isShown && it.type != AudioDeviceInfo.TYPE_BUILTIN_SPEAKER && it.id != picked?.id }) {
                pick(null)
            }
            refresh()
        }

        override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>) {
            if (removed.any { it.id == picked?.id }) pick(null)
            refresh()
        }
    }

    init {
        list = read()
        // Also tells about those that are there already.
        audio.registerAudioDeviceCallback(callback, Handler(Looper.getMainLooper()))
    }

    fun release() = audio.unregisterAudioDeviceCallback(callback)

    /** Plays on the device with this [id] as long as it is there. */
    fun use(id: Int) {
        val device = devices().firstOrNull { it.id == id } ?: return
        pick(device.takeIf { it.id != standard()?.id })
        refresh()
    }

    /**
     * Android's volume is that of the device it would pick, not of another one that this app uses. So
     * that has a volume of its own then.
     */
    val hasOwnVolume get() = picked != null

    private fun pick(device: AudioDeviceInfo?) {
        if (picked?.id == device?.id) return
        picked = device
        onPick()
        player.setPreferredAudioDevice(device)
    }

    private fun devices() = audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS).filter { it.isShown }

    /** Where Android sends music by itself. */
    private fun standard(): AudioDeviceInfo? {
        val devices = devices()
        if (Build.VERSION.SDK_INT >= 33) {
            val music = AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                .build()
            val used = audio.getAudioDevicesForAttributes(music).map { it.id }
            devices.firstOrNull { it.id in used }?.let { return it }
        }
        return devices.maxByOrNull { WIRELESS.indexOf(it.type) + if (it.type in WIRELESS) 100 else it.wired }
    }

    /** Android prefers what is plugged in to its speaker. */
    private val AudioDeviceInfo.wired get() = if (type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER) 0 else 1

    /** Android does not say when the user picks another device outside of this app. */
    fun refresh() {
        val before = list
        list = read()
        if (list != before) onChange()
    }

    private fun read(): List<Map<String, Any?>> {
        val used = picked?.id ?: standard()?.id
        // Some headphones are there twice, once for each kind of Bluetooth.
        val devices = devices().sortedByDescending { it.id == used }.distinctBy {
            if (it.type in WIRELESS) it.productName.toString() else it.id
        }
        return devices.sortedBy { it.id }.map { device ->
            mapOf(
                "id" to device.id,
                "kind" to device.kind,
                // For what is built in or plugged in, this is the name of the phone.
                "name" to device.productName?.toString().takeIf { device.kind == "bluetooth" || device.kind == "usb" },
                "used" to (device.id == used),
            )
        }
    }

    private val AudioDeviceInfo.isShown get() = kind != null

    private val AudioDeviceInfo.kind
        get() = when (type) {
            AudioDeviceInfo.TYPE_BUILTIN_SPEAKER -> "speaker"
            in WIRELESS -> "bluetooth"
            AudioDeviceInfo.TYPE_WIRED_HEADPHONES,
            AudioDeviceInfo.TYPE_WIRED_HEADSET,
            AudioDeviceInfo.TYPE_LINE_ANALOG,
            -> "wired"
            AudioDeviceInfo.TYPE_USB_DEVICE, AudioDeviceInfo.TYPE_USB_HEADSET -> "usb"
            AudioDeviceInfo.TYPE_HDMI -> "hdmi"
            else -> null
        }

    private companion object {
        /** By how recent the technology is. A device can be there as more than one. */
        val WIRELESS = listOf(
            AudioDeviceInfo.TYPE_HEARING_AID,
            AudioDeviceInfo.TYPE_BLUETOOTH_A2DP,
            AudioDeviceInfo.TYPE_BLE_HEADSET,
            AudioDeviceInfo.TYPE_BLE_SPEAKER,
        )
    }
}
