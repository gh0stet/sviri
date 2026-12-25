package io.github.gh0stet.music_app

import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import kotlin.math.pow

/** What the ReplayGain tags of a file say, in dB. NaN when it has none. */
data class Gain(val track: Double, val album: Double)

/**
 * Makes songs with ReplayGain tags equally loud. It turns loud ones down and does not turn quiet
 * ones up, because the volume of a player ends at 1. The mode comes from the UI, with every queue
 * and when the user changes it.
 */
class Levelling(private val player: Player) : Player.Listener {
    /** "off", "track" or "album". */
    var mode = "off"
        set(value) {
            field = value
            apply(player.currentMediaItem)
        }

    /** On top of that, 0 to 1. */
    var scale = 1f
        set(value) {
            field = value
            apply(player.currentMediaItem)
        }

    init {
        player.addListener(this)
    }

    override fun onMediaItemTransition(item: MediaItem?, reason: Int) = apply(item)

    private fun apply(item: MediaItem?) {
        player.volume = scale * volume(mode, item?.localConfiguration?.tag as? Gain)
    }

    companion object {
        fun volume(mode: String, gain: Gain?): Float {
            val (first, second) = when (mode) {
                "track" -> gain?.track to gain?.album
                "album" -> gain?.album to gain?.track
                else -> return 1f
            }
            val db = listOfNotNull(first, second).firstOrNull { !it.isNaN() } ?: return 1f
            return 10.0.pow(db / 20).coerceIn(0.0, 1.0).toFloat()
        }
    }
}
