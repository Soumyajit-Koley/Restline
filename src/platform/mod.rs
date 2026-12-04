#[cfg(windows)]
pub mod windows;

#[cfg(windows)]
pub use windows::{
    focus_existing_window, idle_seconds, is_fullscreen_app_active, is_windows_startup_enabled,
    local_time_label, primary_work_area_bottom_right, seconds_until_midnight,
    set_windows_startup_enabled,
};
