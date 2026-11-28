//! Tauri application entry point.
#![allow(unused_crate_dependencies)]
#![forbid(unsafe_code)]
#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

fn main() {
    huabridge_desktop_lib::run();
}
