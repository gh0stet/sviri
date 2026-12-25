package io.github.gh0stet.music_app

/** The songs on their way to or from the computer, which Rust is working on. Defined in `app/rust/src/android.rs`. */
object Downloads {
    init {
        System.loadLibrary("music_bridge")
    }

    /** Songs that are not finished. 0 when nothing is running. */
    external fun left(): Int

    /** 0 to 100. */
    external fun percent(): Int

    /** The computer is out of reach, and will be tried again. */
    external fun waiting(): Boolean

    /** Songs are only copied to the computer, and none are downloaded. */
    external fun onlyUploads(): Boolean

    /** Stops until the next sync. */
    external fun pause()

    /** Forgets what is not finished. */
    external fun cancel()
}
