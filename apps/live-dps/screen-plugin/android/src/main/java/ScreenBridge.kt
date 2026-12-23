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

    /** What the panel should show, as JSON; null once the session is over. */
    @JvmStatic external fun panel(session: Long): String?

    /** The system or the player turned the capture off. */
    @JvmStatic external fun ended(session: Long)
}
