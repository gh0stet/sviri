package io.github.gh0stet.music_app

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.core.content.edit
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.Player

/**
 * Counts plays and keeps them until the library has recorded them. The library is only open while
 * the UI is, but music also plays without it.
 */
class Plays(context: Context, private val player: Player, private val onPlay: () -> Unit) : Player.Listener {
    private val prefs = context.getSharedPreferences("plays", Context.MODE_PRIVATE)
    private val handler = Handler(Looper.getMainLooper())

    /** Null when nothing plays, or when the track was already counted. */
    private var track: Long? = null
    private var listenedMs = 0L
    private var playingSince: Long? = null

    /** Track and Unix time of each play that is not in the library yet, one after the other. */
    var waiting: LongArray = prefs.getString(WAITING, null).orEmpty()
        .split(',').filter(String::isNotEmpty).map(String::toLong).toLongArray()
        private set

    init {
        player.addListener(this)
    }

    fun release() = handler.removeCallbacksAndMessages(null)

    /** The library has the first [count] numbers of [waiting]. */
    fun recorded(count: Int) = keep(waiting.copyOfRange(count.coerceAtMost(waiting.size), waiting.size))

    override fun onEvents(player: Player, events: Player.Events) {
        val now = SystemClock.elapsedRealtime()
        playingSince?.let { listenedMs += now - it }
        playingSince = if (player.isPlaying) now else null
        if (events.contains(Player.EVENT_MEDIA_ITEM_TRANSITION)) {
            track = player.currentMediaItem?.trackId
            listenedMs = 0
        }
        handler.removeCallbacksAndMessages(null)
        if (track == null) return
        val missingMs = neededMs() - listenedMs
        when {
            // Music that stutters causes events so fast that a timer would never get to run.
            missingMs <= 0 -> count()
            player.isPlaying -> handler.postDelayed(::count, missingMs)
        }
    }

    /** The same rule as `counts_as_play` in the Rust core: half the track, or four minutes. */
    private fun neededMs(): Long {
        val duration = player.duration
        return if (duration == C.TIME_UNSET) LONGEST_MS else (duration / 2).coerceAtMost(LONGEST_MS)
    }

    private fun count() {
        keep(waiting + longArrayOf(track ?: return, System.currentTimeMillis()))
        track = null
        onPlay()
    }

    private fun keep(plays: LongArray) {
        waiting = plays
        prefs.edit { putString(WAITING, plays.joinToString(",")) }
    }

    private companion object {
        const val WAITING = "waiting"
        const val LONGEST_MS = 4 * 60 * 1000L
    }
}

/** Id in the library. Null for test tracks. */
val MediaItem.trackId get() = mediaId.toLongOrNull()
