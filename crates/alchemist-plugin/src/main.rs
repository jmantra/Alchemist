// (no console window beside the app on Windows)
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    alchemist::app::run();
}
