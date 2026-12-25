package io.github.gh0stet.music_app

import android.content.Context
import androidx.core.content.edit

/** Keeps the queue when the app is closed, so that it is there again the next time. */
class LastQueue(context: Context) {
    private val stored = context.getSharedPreferences("last_queue", Context.MODE_PRIVATE)

    fun save(queue: Queue) {
        val current = queue.current() ?: return
        stored.edit {
            putString("ids", (current["ids"] as LongArray).joinToString(","))
            putString("unshuffled", (current["unshuffled"] as LongArray?)?.joinToString(","))
            putInt("index", current["index"] as Int)
            putLong("positionMs", current["positionMs"] as Long)
            putString("source", queue.source)
        }
    }

    /** Like [Queue.current], with the source. */
    fun read(): Map<String, Any?>? = mapOf(
        "ids" to (ids("ids") ?: return null),
        "unshuffled" to ids("unshuffled"),
        "index" to stored.getInt("index", 0),
        "positionMs" to stored.getLong("positionMs", 0),
        "source" to stored.getString("source", ""),
    )

    private fun ids(key: String) = stored.getString(key, null)?.split(',')?.map(String::toLong)?.toLongArray()
}
