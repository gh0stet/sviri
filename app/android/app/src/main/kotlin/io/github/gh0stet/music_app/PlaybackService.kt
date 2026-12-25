package io.github.gh0stet.music_app

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioManager
import android.os.Handler
import android.os.Looper
import androidx.annotation.OptIn
import androidx.core.content.ContextCompat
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
import org.json.JSONObject

/**
 * Owns the player and the queue, so music keeps going in the background and when the screen is off.
 * It stops when the app is swiped away. Media3 adds the notification, the lock-screen controls and the headset buttons. While the
 * phone is the remote control of the computer, those are for the computer's player.
 */
@OptIn(UnstableApi::class)
class PlaybackService : MediaSessionService() {
    lateinit var player: ExoPlayer
        private set
    lateinit var queue: Queue
        private set
    lateinit var plays: Plays
        private set
    lateinit var levelling: Levelling
        private set
    lateinit var outputs: Outputs
        private set
    private lateinit var session: MediaSession
    private lateinit var lockTest: LockTest
    private lateinit var remote: RemotePlayer
    private lateinit var stayAwake: StayAwake
    private val main = Handler(Looper.getMainLooper())
    val lastQueue by lazy { LastQueue(this) }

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
        levelling = Levelling(player)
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
        outputs = Outputs(this, player, onPick = { levelling.scale = 1f }, onChange = ::publish)
        instance = this
        remote = RemotePlayer(Looper.getMainLooper())
        stayAwake = StayAwake(this)
        registerReceiver(screenOn, IntentFilter(Intent.ACTION_SCREEN_ON))
        ContextCompat.registerReceiver(
            this,
            volumeChanged,
            IntentFilter("android.media.VOLUME_CHANGED_ACTION"),
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        Remote.listen { json ->
            val state = RemoteState(JSONObject(json))
            main.post { if (instance === this) onRemote(state) }
        }
    }

    /** Whether the controls on this phone are for the computer now. */
    val controlsComputer get() = session.player === remote

    /** Gives the lock screen, the notification and the keys to the player that the app shows. */
    private fun onRemote(state: RemoteState) {
        stayAwake.set(state.awake)
        if (state.active) {
            remote.show(state)
            if (session.player !== remote) {
                player.pause()
                session.player = remote
            }
        } else if (session.player === remote) {
            session.player = player
        }
    }

    /** The connection may have died while the phone slept, and somebody looks at the controls now. */
    private val screenOn = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = Remote.command("wake", 0)
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo) = session

    /**
     * The user swiped the app away. What the computer plays goes on there, but the controls for it go
     * away as well.
     */
    override fun onTaskRemoved(rootIntent: Intent?) {
        player.pause()
        lastQueue.save(queue)
        stopSelf()
    }

    override fun onDestroy() {
        instance = null
        Remote.listen(null)
        unregisterReceiver(screenOn)
        unregisterReceiver(volumeChanged)
        stayAwake.set(false)
        outputs.release()
        plays.release()
        lockTest.release()
        session.release()
        player.release()
        remote.release()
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

    private val audio by lazy { getSystemService(AudioManager::class.java) }

    /** Of all music on this phone, 0 to 100. */
    private fun volume() = if (outputs.hasOwnVolume) {
        levelling.scale * 100.0
    } else {
        audio.getStreamVolume(AudioManager.STREAM_MUSIC) * 100.0 / audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
    }

    fun setVolume(volume: Double) {
        if (outputs.hasOwnVolume) {
            levelling.scale = (volume / 100).toFloat()
            return publish()
        }
        val steps = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
        audio.setStreamVolume(AudioManager.STREAM_MUSIC, Math.round(volume / 100 * steps).toInt(), 0)
    }

    /** The volume keys work without this app. */
    private val volumeChanged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            // Each device has its own volume, so another one may be in use now.
            outputs.refresh()
            publish()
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
                "index" to queue.index,
                "queue" to queue.version,
                "source" to queue.source,
                "shuffle" to (queue.unshuffled != null),
                "repeat" to when (queue.repeat) {
                    Player.REPEAT_MODE_ALL -> "all"
                    Player.REPEAT_MODE_ONE -> "one"
                    else -> "off"
                },
                "volume" to volume(),
                "outputs" to outputs.list,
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
