package io.github.gh0stet.music_app

import androidx.annotation.Keep

/** The remote control of the computer's player, which lives in Rust. Defined in `app/rust/src/android.rs`. */
object Remote {
    init {
        System.loadLibrary("music_bridge")
    }

    /** Rust finds the method by its name, so it must keep it. */
    @Keep
    fun interface Listener {
        /** JSON, see `screen_state`. Called from background threads. */
        @Keep
        fun onState(state: String)
    }

    /** Sends the state now and after every change. Null ends that. */
    external fun listen(listener: Listener?)

    /** [value] is the position in milliseconds, the volume from 0 to 100, or 1 to mute. */
    external fun command(command: String, value: Long)
}
