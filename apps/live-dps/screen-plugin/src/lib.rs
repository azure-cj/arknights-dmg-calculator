//! Android side of live mode. The Kotlin code in `android/` asks for the
//! permissions, captures the screen from a foreground service and draws the
//! panel over the game. The pictures and the panel's contents go through
//! native functions the app itself defines (`src-tauri/src/screen.rs`), so
//! they work while the app is in the background.
#![cfg(target_os = "android")]

use serde::Serialize;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{Manager, Runtime};

pub struct LiveScreen<R: Runtime>(PluginHandle<R>);

#[derive(Serialize)]
struct Start {
    session: i64,
    panel: bool,
}

impl<R: Runtime> LiveScreen<R> {
    /// Asks the player for what's needed and starts the capture. Returns
    /// once pictures are on their way, or with why they aren't. The player's
    /// answers can take a while: not for the main thread.
    ///
    /// `session` goes with everything the capture sends. `panel` says
    /// whether the panel is wanted, which needs a permission of its own.
    pub fn start(&self, session: i64, panel: bool) -> Result<(), String> {
        self.0.run_mobile_plugin::<serde_json::Value>("start", Start { session, panel }).map(|_| ()).map_err(|e| e.to_string())
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("live-screen")
        .setup(|app, api| {
            let handle = api.register_android_plugin("io.github.azurecj.livedps.screen", "ScreenPlugin")?;
            app.manage(LiveScreen(handle));
            Ok(())
        })
        .build()
}
