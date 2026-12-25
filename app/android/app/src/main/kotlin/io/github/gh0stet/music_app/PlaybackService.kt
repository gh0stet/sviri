package io.github.gh0stet.music_app

import android.app.PendingIntent
import android.content.Intent
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.HttpDataSource
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService

/**
 * Owns the player and the queue, so music keeps going when the app is swiped away or the screen is
 * off. Media3 adds the notification, the lock-screen controls and the headset buttons.
 */
@OptIn(UnstableApi::class)
class PlaybackService : MediaSessionService() {
    lateinit var player: ExoPlayer
        private set
    lateinit var queue: Queue
        private set
    lateinit var plays: Plays
        private set
    private lateinit var session: MediaSession
    private lateinit var lockTest: LockTest

    override fun onCreate() {
        super.onCreate()
        player = ExoPlayer.Builder(this)
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(C.USAGE_MEDIA)
                    .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
                    .build(),
                /* handleAudioFocus = */ true,
            )
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_LOCAL)
            // Loads far ahead in one go: that survives gaps in the Wi-Fi, and in between the radio
            // can sleep.
            .setLoadControl(
                DefaultLoadControl.Builder()
                    .setBufferDurationsMs(60_000, 300_000, 1_000, 2_000)
                    .build(),
            )
            .build()
        player.addListener(listener)
        queue = Queue(player)
        val openApp = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        session = MediaSession.Builder(this, player)
            .setSessionActivity(openApp)
            .build()
        plays = Plays(this, player, ::publish)
        lockTest = LockTest(this, player, ::publish)
        instance = this
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo) = session

    override fun onDestroy() {
        instance = null
        plays.release()
        lockTest.release()
        session.release()
        player.release()
        super.onDestroy()
    }

    fun toggle() {
        if (wantsToPlay()) {
            player.pause()
        } else {
            if (player.playbackState == Player.STATE_ENDED) player.seekToDefaultPosition(0)
            player.prepare()
            player.play()
        }
    }

    /** Closed the song files while they are edited. The music goes on afterwards. */
    private var letGo = false

    /**
     * Closes the file at [path] if the player reads it, because it is about to be written to. The
     * music stops until this is called for a file that the player does not read, or for none.
     */
    fun letGoOf(path: String?) {
        val reads = path != null && queue.isReading(path)
        if (reads && player.playbackState != Player.STATE_IDLE) {
            letGo = true
            player.stop()
        } else if (!reads && letGo) {
            letGo = false
            player.prepare()
        }
    }

    /** Sends the current state to the UI, if there is one. */
    fun publish() {
        val metadata = player.currentMediaItem?.mediaMetadata
        onState?.invoke(
            mapOf(
                "playing" to wantsToPlay(),
                "advancing" to player.isPlaying,
                "trackId" to player.currentMediaItem?.trackId,
                "title" to metadata?.title?.toString(),
                "artist" to metadata?.artist?.toString(),
                "cover" to metadata?.artworkUri?.path,
                "positionMs" to player.currentPosition,
                "durationMs" to player.duration.coerceAtLeast(0),
                "error" to player.playerError?.let {
                    if (it.isUnreachable) "Your computer cannot be reached"
                    else "Can't play this file (${it.errorCodeName})"
                },
                "plays" to plays.waiting,
                "lock" to lockTest.report,
            ),
        )
    }

    /** Also true during the moments when the player is still loading. */
    private fun wantsToPlay() = player.playWhenReady &&
        player.playbackState != Player.STATE_ENDED && (player.playbackState != Player.STATE_IDLE || letGo)

    private val listener = object : Player.Listener {
        override fun onEvents(player: Player, events: Player.Events) = publish()

        override fun onMediaItemTransition(item: MediaItem?, reason: Int) {
            // Streaming also has to keep the Wi-Fi awake.
            val streams = item?.isStreamed == true
            player.setWakeMode(if (streams) C.WAKE_MODE_NETWORK else C.WAKE_MODE_LOCAL)
        }

        override fun onPlayerError(error: PlaybackException) {
            if (error.isUnreachable) {
                // No other song from there will play either.
                val next = (player.currentMediaItemIndex + 1 until player.mediaItemCount)
                    .firstOrNull { !player.getMediaItemAt(it).isStreamed } ?: return
                player.seekToDefaultPosition(next)
                player.prepare()
                return
            }
            // One broken file must not end the music, but do not race through a whole broken queue.
            if (player.hasNextMediaItem() && ++failuresInARow < MAX_FAILURES) {
                player.seekToNextMediaItem()
                player.prepare()
            }
        }

        override fun onIsPlayingChanged(isPlaying: Boolean) {
            if (isPlaying) failuresInARow = 0
        }
    }
    private var failuresInARow = 0

    /** The app's own server on this phone answers this way when it cannot get to the computer. */
    private val PlaybackException.isUnreachable
        get() = (cause as? HttpDataSource.InvalidResponseCodeException)?.responseCode == 502

    companion object {
        private const val MAX_FAILURES = 5

        /** The running service. The UI lives in the same process, so it can call it directly. */
        var instance: PlaybackService? = null
            private set

        var onState: ((Map<String, Any?>) -> Unit)? = null
    }
}
