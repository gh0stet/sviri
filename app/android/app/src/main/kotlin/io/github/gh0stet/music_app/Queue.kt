package io.github.gh0stet.music_app

import android.net.Uri
import androidx.annotation.OptIn
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import java.io.File

/** A list of tracks, one list per field. */
class Tracks(
    /** Ids in the library. Empty for test tracks. */
    val ids: LongArray,
    private val paths: List<String>,
    private val titles: List<String>,
    private val artists: List<String>,
    private val covers: List<String>,
    private val trackGains: DoubleArray,
    private val albumGains: DoubleArray,
) {
    val size get() = paths.size

    fun items(range: IntRange): List<MediaItem> = range.map { i ->
        val metadata = MediaMetadata.Builder().setTitle(titles[i]).setArtist(artists[i])
        if (covers[i].isNotEmpty()) metadata.setArtworkUri(Uri.fromFile(File(covers[i])))
        MediaItem.Builder()
            .setMediaId(ids.getOrNull(i)?.toString().orEmpty())
            .setUri(uri(paths[i]))
            .setTag(Gain(trackGains[i], albumGains[i]))
            .setMediaMetadata(metadata.build())
            .build()
    }

    /** The same list with the titles, artists and covers of [changed]. */
    fun updated(changed: Tracks): Tracks {
        val rows = changed.ids.withIndex().associate { (row, id) -> id to row }
        fun merge(old: List<String>, new: List<String>) = old.mapIndexed { i, value ->
            ids.getOrNull(i)?.let(rows::get)?.let(new::get) ?: value
        }
        return Tracks(
            ids,
            paths,
            merge(titles, changed.titles),
            merge(artists, changed.artists),
            merge(covers, changed.covers),
            trackGains,
            albumGains,
        )
    }

    /** Songs that are streamed have a URL instead of a path. */
    private fun uri(path: String) =
        if (path.startsWith("http://")) Uri.parse(path) else Uri.fromFile(File(path))
}

/** Comes from the computer while it plays. */
val MediaItem.isStreamed get() = localConfiguration?.uri?.scheme == "http"

/**
 * Plays a list of any length while the player itself only knows the tracks around the current one.
 * Handing ExoPlayer thousands of items blocks the main thread, and Media3 would copy them all to
 * the system on every change.
 */
@OptIn(UnstableApi::class)
class Queue(private val player: Player) : Player.Listener {
    private var tracks = NO_TRACKS

    /** Position in [tracks] of the player's first item. */
    private var start = 0

    /** What the list was started from, such as the name of an album. For the UI. */
    var source = ""
        private set

    /** The ids in the order from before they were shuffled, or null if they are not. */
    var unshuffled: LongArray? = null
        private set

    /** Goes up when the list changes, not when another song of it plays. */
    var version = 0
        private set

    /** Position in the list of what plays. */
    val index get() = start + player.currentMediaItemIndex

    /** One of the player's repeat modes, for the whole list and not just for what the player knows. */
    var repeat = Player.REPEAT_MODE_OFF
        set(value) {
            field = value
            applyRepeat()
        }

    init {
        player.addListener(this)
    }

    /**
     * From [positionMs] in the song at [index]. Only gets ready if [playing] is false, and not even
     * that if [ready] is: then there is no notification before the user wants to hear something.
     */
    fun play(
        tracks: Tracks,
        index: Int,
        source: String,
        unshuffled: LongArray?,
        positionMs: Long = 0,
        playing: Boolean = true,
        ready: Boolean = true,
    ) {
        this.tracks = tracks
        this.source = source
        this.unshuffled = unshuffled
        version++
        load(index, positionMs, playing, ready)
    }

    /**
     * Replaces the list around the current song, which plays on. [index] is where that is in the new
     * list. Does nothing if another song plays by now and is not in it.
     */
    fun change(tracks: Tracks, index: Int, unshuffled: LongArray?) {
        val current = player.currentMediaItem?.trackId ?: return
        val place = if (tracks.ids.getOrNull(index) == current) index else tracks.ids.indexOf(current)
        if (place < 0) return
        this.tracks = tracks
        this.unshuffled = unshuffled
        version++
        player.removeMediaItems(player.currentMediaItemIndex + 1, player.mediaItemCount)
        player.removeMediaItems(0, player.currentMediaItemIndex)
        start = place
        extend()
    }

    /** Skips. Starts over behind the last song if the list repeats. */
    fun next() {
        if (!player.hasNextMediaItem() && repeat == Player.REPEAT_MODE_ALL) load(0) else player.seekToNext()
    }

    private fun applyRepeat() {
        player.repeatMode = when {
            repeat != Player.REPEAT_MODE_ALL -> repeat
            // Only then does the player know what comes after the last song.
            player.mediaItemCount == tracks.size -> Player.REPEAT_MODE_ALL
            else -> Player.REPEAT_MODE_OFF
        }
    }

    override fun onPlaybackStateChanged(state: Int) {
        if (state == Player.STATE_ENDED && repeat == Player.REPEAT_MODE_ALL) load(0)
    }

    /** Shows edited tags. Does not interrupt the music. */
    fun update(changed: Tracks) {
        tracks = tracks.updated(changed)
        tracks.items(start..<start + player.mediaItemCount).forEachIndexed { i, item ->
            if (item != player.getMediaItemAt(i)) player.replaceMediaItem(i, item)
        }
    }

    /** Whether the player may have the file at [path] open: it loads the next songs early. */
    fun isReading(path: String): Boolean {
        val uri = Uri.fromFile(File(path))
        val current = player.currentMediaItemIndex
        return (current..current + LOADED_EARLY).any {
            it < player.mediaItemCount && player.getMediaItemAt(it).localConfiguration?.uri == uri
        }
    }

    fun jumpTo(index: Int) {
        if (index !in 0 until tracks.size) return
        if (index - start in 0 until player.mediaItemCount) {
            player.seekToDefaultPosition(index - start)
            player.prepare() // Does nothing unless an earlier track failed.
            player.play()
        } else {
            load(index)
        }
    }

    /** What plays and what else is in the list, for another device to go on with. */
    fun current(): Map<String, Any?>? {
        if (tracks.ids.isEmpty() || player.mediaItemCount == 0) return null
        return mapOf(
            "ids" to tracks.ids,
            "index" to start + player.currentMediaItemIndex,
            "positionMs" to player.currentPosition,
            "unshuffled" to unshuffled,
        )
    }

    private fun load(index: Int, positionMs: Long = 0, playing: Boolean = true, ready: Boolean = true) {
        if (index !in 0 until tracks.size) return
        start = (index - AHEAD).coerceAtLeast(0)
        val end = (index + AHEAD).coerceAtMost(tracks.size - 1)
        player.setMediaItems(tracks.items(start..end), index - start, positionMs)
        applyRepeat()
        if (ready) player.prepare() else player.stop()
        player.playWhenReady = playing
    }

    /** Extends the window when playback gets close to either end of it. */
    override fun onMediaItemTransition(item: MediaItem?, reason: Int) = extend()

    private fun extend() {
        val end = start + player.mediaItemCount
        val current = start + player.currentMediaItemIndex
        if (end - current <= AHEAD / 2 && end < tracks.size) {
            player.addMediaItems(tracks.items(end..(end + AHEAD - 1).coerceAtMost(tracks.size - 1)))
        }
        if (current - start <= AHEAD / 2 && start > 0) {
            val newStart = (start - AHEAD).coerceAtLeast(0)
            player.addMediaItems(0, tracks.items(newStart..<start))
            start = newStart
        }
        // Drop what is far away, so that hours of playing do not grow the window without end.
        val surplus = current - start - 2 * AHEAD
        if (surplus > 0) {
            player.removeMediaItems(0, surplus)
            start += surplus
        }
        val extra = start + player.mediaItemCount - (current + 2 * AHEAD)
        if (extra > 0) player.removeMediaItems(player.mediaItemCount - extra, player.mediaItemCount)
        applyRepeat()
    }

    private companion object {
        val NO_TRACKS = Tracks(
            LongArray(0), emptyList(), emptyList(), emptyList(), emptyList(), DoubleArray(0), DoubleArray(0),
        )
        const val AHEAD = 50

        /** More than fit in the five minutes that the player loads ahead, unless they are tiny. */
        const val LOADED_EARLY = 10
    }
}
