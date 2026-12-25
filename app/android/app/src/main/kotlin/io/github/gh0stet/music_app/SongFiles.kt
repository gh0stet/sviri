package io.github.gh0stet.music_app

import android.content.ContentUris
import android.content.Context
import android.content.IntentSender
import android.net.Uri
import android.os.Build
import android.os.ParcelFileDescriptor
import android.provider.MediaStore
import androidx.annotation.RequiresApi

/** Songs in the system media index, which is also the only way to change those of other apps. */
class SongFiles(context: Context) {
    private val resolver = context.contentResolver

    fun paths(): List<String> = query("${MediaStore.Audio.Media.IS_MUSIC} != 0", null) { _, path -> path }

    /**
     * A dialog in which the user lets this app change the songs at [paths]. Null if Android knows
     * none of them.
     */
    @RequiresApi(30)
    fun askToWrite(paths: List<String>): IntentSender? {
        val wanted = paths.toSet()
        val songs = query(null, null) { uri, path -> uri.takeIf { path in wanted } }
        check(songs.size <= MOST_AT_ONCE) { "Android allows at most $MOST_AT_ONCE songs at once" }
        if (songs.isEmpty()) return null
        return MediaStore.createWriteRequest(resolver, songs).intentSender
    }

    /** Opens a song for reading and writing, and closes the one before. Returns its descriptor. */
    fun open(path: String): Int {
        close()
        val uri = query("$PATH = ?", arrayOf(path)) { uri, _ -> uri }.firstOrNull()
        val file = resolver.openFileDescriptor(checkNotNull(uri) { "Android does not find this song" }, "rw")
        opened = checkNotNull(file) { "Android does not open this song" }
        return file.fd
    }

    /** Android reads the tags again when a song is closed. */
    fun close() {
        opened?.close()
        opened = null
    }

    private fun <T : Any> query(
        condition: String?,
        arguments: Array<String>?,
        convert: (uri: Uri, path: String) -> T?,
    ): List<T> {
        val volume = if (Build.VERSION.SDK_INT >= 29) MediaStore.VOLUME_EXTERNAL else "external"
        val songs = MediaStore.Audio.Media.getContentUri(volume)
        val columns = arrayOf(MediaStore.Audio.Media._ID, PATH)
        return resolver.query(songs, columns, condition, arguments, null).use { cursor ->
            checkNotNull(cursor) { "The media index did not answer" }
            buildList {
                while (cursor.moveToNext()) {
                    val path = cursor.getString(1) ?: continue
                    convert(ContentUris.withAppendedId(songs, cursor.getLong(0)), path)?.let(::add)
                }
            }
        }
    }

    private companion object {
        /** The limit of [MediaStore.createWriteRequest]. */
        const val MOST_AT_ONCE = 2000

        // Deprecated for opening files, but still the only way to get a path for the Rust core.
        @Suppress("DEPRECATION")
        const val PATH = MediaStore.Audio.Media.DATA

        /**
         * Here, so that it outlives an activity that is destroyed during an edit. The Rust side
         * may still use the descriptor, and its number must not go to another file.
         */
        var opened: ParcelFileDescriptor? = null
    }
}
