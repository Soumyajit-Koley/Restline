#[cfg(windows)]
pub mod windows;

#[cfg(not(windows))]
pub fn idle_seconds() -> Option<u64> {
    None
}

#[cfg(windows)]
pub use windows::{focus_existing_window, idle_seconds};
