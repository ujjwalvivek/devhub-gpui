#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod assets;
mod platform;
mod todo;
mod ui;

fn main() {
    #[cfg(target_os = "linux")]
    prefer_x11_on_nvidia();
    app::run();
}

/// GPUI 0.2's Wayland renderer stops presenting after the first frame on
/// NVIDIA (seen under niri): the window stays blank and seems dead until a
/// resize. Its X11 backend, through XWayland, works. So on NVIDIA the app
/// starts itself again without `WAYLAND_DISPLAY`. `DEVHUB_GUI_BACKEND=wayland`
/// or `x11` decides instead.
#[cfg(target_os = "linux")]
fn prefer_x11_on_nvidia() {
    use std::os::unix::process::CommandExt;
    let choice = std::env::var("DEVHUB_GUI_BACKEND").unwrap_or_default();
    let nvidia = std::path::Path::new("/proc/driver/nvidia/version").exists();
    let x11 = match choice.as_str() {
        "wayland" => false,
        "x11" => true,
        _ => nvidia,
    };
    let on_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    if !x11 || !on_wayland || std::env::var_os("DISPLAY").is_none() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    // exec only returns on failure; then stay on Wayland.
    let _ = std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .env_remove("WAYLAND_DISPLAY")
        .env("DEVHUB_GUI_BACKEND", "x11")
        .exec();
}
