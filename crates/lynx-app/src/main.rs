//! Lynx Browser entry point.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    app::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!(
        "Lynx Browser {} is Windows-only (it needs the WebView2 runtime).",
        env!("CARGO_PKG_VERSION")
    );
    std::process::exit(1);
}
