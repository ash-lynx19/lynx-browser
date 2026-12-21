//! Lynx Browser entry point.
//!
//! Currently runs the WebView2 architecture spike on Windows; see
//! `docs/spike.md`.

#[cfg(windows)]
mod spike;

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    spike::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!(
        "Lynx Browser {} is Windows-only (it needs the WebView2 runtime).",
        env!("CARGO_PKG_VERSION")
    );
    std::process::exit(1);
}
