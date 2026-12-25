package io.github.gh0stet.music_app

import android.net.Uri
import android.os.Looper
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.DeviceInfo
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.common.SimpleBasePlayer
import androidx.media3.common.util.UnstableApi
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import java.io.File
import org.json.JSONObject

/** What the computer plays, as Rust sends it. */
class RemoteState(json: JSONObject) {
    /** The controls on this phone are for the computer. */
    val active = json.getBoolean("active")

    /** The computer needs a song from this phone, now or soon. */
    val awake = json.getBoolean("awake")
    val playing = json.getBoolean("playing")
    val moving = json.getBoolean("moving")

    /** Tells apart the places in the queue. */
    val item = json.optLong("item")
    val title = json.text("title")
    val artist = json.text("artist")
    val cover = json.text("cover")
    val durationMs = json.getLong("durationMs")
    val positionMs = json.getLong("positionMs")
    val volume = json.getInt("volume")
    val muted = json.getBoolean("muted")

    private fun JSONObject.text(name: String) = if (isNull(name)) null else getString(name)
}

/**
 * Stands in for the computer's player, so that Android shows it on the lock screen and in the
 * notification, and the headset and volume keys control it.
 */
@OptIn(UnstableApi::class)
class RemotePlayer(looper: Looper) : SimpleBasePlayer(looper) {
    private var remote: RemoteState? = null

    fun show(state: RemoteState) {
        remote = state
        invalidateState()
    }

    override fun getState(): State {
        val remote = remote ?: return State.Builder().build()
        val metadata = MediaMetadata.Builder().setTitle(remote.title).setArtist(remote.artist)
        remote.cover?.let { metadata.setArtworkUri(Uri.fromFile(File(it))) }
        val current = MediaItemData.Builder("${remote.item}")
            .setMediaItem(MediaItem.Builder().setMediaMetadata(metadata.build()).build())
            .setDurationUs(if (remote.durationMs > 0) remote.durationMs * 1000 else C.TIME_UNSET)
            .setIsSeekable(true)
            .build()
        // The phone does not know the queue. Without neighbours, Media3 would drop the skips.
        val previous = MediaItemData.Builder("before ${remote.item}").build()
        val next = MediaItemData.Builder("after ${remote.item}").build()
        return State.Builder()
            .setAvailableCommands(COMMANDS)
            .setPlaylist(listOf(previous, current, next))
            .setCurrentMediaItemIndex(1)
            .setPlaybackState(if (remote.playing && !remote.moving) STATE_BUFFERING else STATE_READY)
            .setPlayWhenReady(remote.playing, PLAY_WHEN_READY_CHANGE_REASON_REMOTE)
            .setContentPositionMs(
                if (remote.moving) PositionSupplier.getExtrapolating(remote.positionMs, 1f)
                else PositionSupplier.getConstant(remote.positionMs),
            )
            .setDeviceInfo(DEVICE)
            .setDeviceVolume(remote.volume / VOLUME_STEP)
            .setIsDeviceMuted(remote.muted)
            .build()
    }

    /** Rust shows the effect right away, which arrives through [show]. */
    private fun send(command: String, value: Long = 0): ListenableFuture<*> {
        Remote.command(command, value)
        return Futures.immediateVoidFuture()
    }

    override fun handleSetPlayWhenReady(playWhenReady: Boolean) =
        send(if (playWhenReady) "play" else "pause")

    override fun handleSeek(mediaItemIndex: Int, positionMs: Long, seekCommand: Int) =
        when (seekCommand) {
            COMMAND_SEEK_TO_NEXT, COMMAND_SEEK_TO_NEXT_MEDIA_ITEM -> send("next")
            COMMAND_SEEK_TO_PREVIOUS, COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM -> send("previous")
            else -> send("seek", positionMs.coerceAtLeast(0))
        }

    override fun handleSetDeviceVolume(deviceVolume: Int, flags: Int) =
        send("volume", (deviceVolume * VOLUME_STEP).toLong())

    override fun handleIncreaseDeviceVolume(flags: Int) = changeVolume(VOLUME_STEP)

    override fun handleDecreaseDeviceVolume(flags: Int) = changeVolume(-VOLUME_STEP)

    private fun changeVolume(by: Int) =
        send("volume", ((remote?.volume ?: 0) + by).coerceIn(0, 100).toLong())

    override fun handleSetDeviceMuted(muted: Boolean, flags: Int) = send("mute", if (muted) 1 else 0)

    override fun handleStop() = send("pause")

    override fun handleRelease() = Futures.immediateVoidFuture()

    private companion object {
        const val VOLUME_STEP = 5

        val DEVICE = DeviceInfo.Builder(DeviceInfo.PLAYBACK_TYPE_REMOTE)
            .setMinVolume(0)
            .setMaxVolume(100 / VOLUME_STEP)
            .build()

        /** Without the timeline, or Android would show the made-up neighbours. */
        val COMMANDS = Player.Commands.Builder()
            .addAll(
                COMMAND_PLAY_PAUSE,
                COMMAND_STOP,
                COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM,
                COMMAND_SEEK_TO_NEXT,
                COMMAND_SEEK_TO_NEXT_MEDIA_ITEM,
                COMMAND_SEEK_TO_PREVIOUS,
                COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM,
                COMMAND_GET_CURRENT_MEDIA_ITEM,
                COMMAND_GET_METADATA,
                COMMAND_GET_DEVICE_VOLUME,
                COMMAND_SET_DEVICE_VOLUME_WITH_FLAGS,
                COMMAND_ADJUST_DEVICE_VOLUME_WITH_FLAGS,
                COMMAND_RELEASE,
            )
            .build()
    }
}
