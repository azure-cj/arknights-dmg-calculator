fn main() {
    // No commands for the page: only the app's own Rust code calls this.
    tauri_plugin::Builder::new(&[]).android_path("android").build();
}
