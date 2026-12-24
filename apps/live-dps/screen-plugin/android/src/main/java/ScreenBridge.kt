package io.github.azurecj.livedps.screen

import java.nio.ByteBuffer

/**
 * The app's Rust side (`src-tauri/src/screen.rs`), in the library the app has
 * already loaded. Everything carries the session it belongs to, so nothing
 * from an old capture reaches a new one.
 */
object ScreenBridge {
    /** A picture of the screen: RGBA, rows `stride` bytes apart. */
    @JvmStatic external fun frame(session: Long, pixels: ByteBuffer, width: Int, height: Int, stride: Int)

    /**
     * What the panel should show, as JSON, with no more than `room` lines
     * under its top bar; null once the session is over. `place` is where the
     * panel is and how it's built (`Panel.shape`): the reader can't see
     * what's under it.
     */
    @JvmStatic external fun panel(session: Long, room: Int, place: IntArray): String?

    /** The boss's form was tapped on the panel: it's in its next one now. */
    @JvmStatic external fun nextForm(session: Long)

    /** The system or the player turned the capture off. */
    @JvmStatic external fun ended(session: Long)
}
