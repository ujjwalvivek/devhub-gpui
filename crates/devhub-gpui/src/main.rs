#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod assets;
mod platform;
mod todo;
mod ui;

fn main() {
    #[cfg(target_os = "linux")]
    x11_if_asked();
    app::run();
}

/// `DEVHUB_GUI_BACKEND=x11` starts the app on X11 (XWayland) instead of
/// Wayland. Not the default: on marchy (NVIDIA, niri, xwayland-satellite) the
/// X11 window never presented a frame, while on Wayland the first frame shows
/// and a resize brings the window to life.
#[cfg(target_os = "linux")]
fn x11_if_asked() {
    use std::os::unix::process::CommandExt;
    let x11 = std::env::var("DEVHUB_GUI_BACKEND").is_ok_and(|choice| choice == "x11");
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
