package io.github.gh0stet.music_app

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.SystemClock
import androidx.annotation.OptIn
import androidx.core.content.edit
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.analytics.AnalyticsListener

/**
 * Measures whether music really kept playing while the screen was off. Some phone makers stop
 * background apps in spite of Android's rules, and only a real phone shows it.
 */
@OptIn(UnstableApi::class)
class LockTest(
    private val context: Context,
    private val player: ExoPlayer,
    private val onReport: () -> Unit,
) {
    private val prefs = context.getSharedPreferences("lock_test", Context.MODE_PRIVATE)
    private var lockedAt = 0L
    private var silentSince: Long? = null
    private var silentMs = 0L
    private var glitches = 0
    private var locked = false

    var report: Map<String, Any>? = null
        private set

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = when (intent.action) {
            Intent.ACTION_SCREEN_OFF -> screenOff()
            else -> screenOn()
        }
    }

    private val playing = object : Player.Listener {
        override fun onIsPlayingChanged(isPlaying: Boolean) {
            if (!locked) return
            val now = SystemClock.elapsedRealtime()
            if (isPlaying) {
                silentSince?.let { silentMs += now - it }
                silentSince = null
            } else {
                silentSince = now
            }
        }
    }

    private val underruns = object : AnalyticsListener {
        override fun onAudioUnderrun(
            eventTime: AnalyticsListener.EventTime,
            bufferSize: Int,
            bufferSizeMs: Long,
            elapsedSinceLastFeedMs: Long,
        ) {
            if (locked) glitches++
        }
    }

    init {
        // Still set from the last run: the process ended while the screen was off.
        if (prefs.getBoolean(RUNNING, false)) report = report(lockedMs = 0, killed = true)
        setRunning(false)
        // System broadcasts, so no export flag is needed.
        context.registerReceiver(
            receiver,
            IntentFilter(Intent.ACTION_SCREEN_OFF).apply { addAction(Intent.ACTION_SCREEN_ON) },
        )
        player.addListener(playing)
        player.addAnalyticsListener(underruns)
    }

    fun release() {
        // A normal shutdown is not a kill.
        setRunning(false)
        context.unregisterReceiver(receiver)
    }

    private fun screenOff() {
        if (!player.isPlaying) return
        locked = true
        lockedAt = SystemClock.elapsedRealtime()
        silentSince = null
        silentMs = 0
        glitches = 0
        setRunning(true)
    }

    private fun screenOn() {
        if (!locked) return
        locked = false
        val now = SystemClock.elapsedRealtime()
        silentSince?.let { silentMs += now - it }
        report = report(lockedMs = now - lockedAt, killed = false)
        setRunning(false)
        onReport()
    }

    private fun report(lockedMs: Long, killed: Boolean) = mapOf(
        "lockedMs" to lockedMs,
        "silentMs" to silentMs,
        "glitches" to glitches,
        "killed" to killed,
    )

    private fun setRunning(running: Boolean) = prefs.edit { putBoolean(RUNNING, running) }

    private companion object {
        const val RUNNING = "running"
    }
}
