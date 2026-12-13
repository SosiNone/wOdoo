#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod desktop;

#[cfg(windows)]
fn main() {
    // Runs first: Velopack's install, update and uninstall hooks start
    // wodoo.exe and expect it to exit here, and a downloaded update is applied
    // before the window opens. Builds that were not installed skip all of it.
    velopack::VelopackApp::build().run();
    desktop::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("wOdoo Desktop currently targets Windows 11.");
}
