#[cfg(windows)]
pub mod windows;

#[cfg(windows)]
pub use windows::{focus_existing_window, idle_seconds};
