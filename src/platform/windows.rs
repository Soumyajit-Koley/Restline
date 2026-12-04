use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, RECT, SYSTEMTIME};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegDeleteValueW,
    RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetTickCount};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetDesktopWindow, GetForegroundWindow, GetShellWindow, GetSystemMetrics,
    GetWindowRect, GetWindowThreadProcessId, SM_CXSCREEN, SM_CYSCREEN, SPI_GETWORKAREA, SW_RESTORE,
    SetForegroundWindow, ShowWindow, SystemParametersInfoW,
};

/// Returns seconds since the last input event in the current interactive session.
/// This is a lightweight OS query; the caller should invoke it only at a modest interval.
pub fn idle_seconds() -> Option<u64> {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    let ok = unsafe { GetLastInputInfo(&mut info) };
    if ok == 0 {
        return None;
    }
    let now = unsafe { GetTickCount() };
    Some(now.wrapping_sub(info.dwTime) as u64 / 1_000)
}

/// Returns the current local wall-clock time formatted as `12:38 PM` for the break overlay.
pub fn local_time_label() -> String {
    let mut st: SYSTEMTIME = unsafe { zeroed() };
    unsafe { GetLocalTime(&mut st) };
    let (hour_12, suffix) = match st.wHour {
        0 => (12, "AM"),
        1..=11 => (st.wHour, "AM"),
        12 => (12, "PM"),
        _ => (st.wHour - 12, "PM"),
    };
    format!("{}:{:02} {}", hour_12, st.wMinute, suffix)
}

/// Returns seconds remaining until local midnight for pausing for the rest of the day.
pub fn seconds_until_midnight() -> u64 {
    let mut st: SYSTEMTIME = unsafe { zeroed() };
    unsafe { GetLocalTime(&mut st) };
    let elapsed_today =
        u64::from(st.wHour) * 3600 + u64::from(st.wMinute) * 60 + u64::from(st.wSecond);
    86_400_u64.saturating_sub(elapsed_today).max(60)
}

/// Returns the bottom-right work-area coordinates `(right, bottom)` in physical pixels.
pub fn primary_work_area_bottom_right() -> Option<(i32, i32)> {
    let mut rect: RECT = unsafe { zeroed() };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            (&mut rect as *mut RECT).cast::<c_void>(),
            0,
        )
    };
    if ok == 0 {
        None
    } else {
        Some((rect.right, rect.bottom))
    }
}

/// Returns true when a foreground window from another process covers the primary screen size.
pub fn is_fullscreen_app_active() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() || hwnd == GetDesktopWindow() || hwnd == GetShellWindow() {
            return false;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == std::process::id() {
            return false;
        }
        let mut rect: RECT = zeroed();
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return false;
        }
        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        if screen_w <= 0 || screen_h <= 0 {
            return false;
        }
        (rect.right - rect.left) >= screen_w && (rect.bottom - rect.top) >= screen_h
    }
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const STARTUP_VALUE_NAME: &str = "Restline";

/// Returns whether Restline is registered under HKCU Run for Windows sign-in launch.
pub fn is_windows_startup_enabled() -> bool {
    let subkey = to_wide(RUN_SUBKEY);
    let value_name = to_wide(STARTUP_VALUE_NAME);
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    status == ERROR_SUCCESS
}

/// Registers or removes the per-user Windows sign-in Run entry launching `--minimized`.
pub fn set_windows_startup_enabled(enabled: bool) -> bool {
    let subkey = to_wide(RUN_SUBKEY);
    let value_name = to_wide(STARTUP_VALUE_NAME);
    let mut hkey: HKEY = std::ptr::null_mut();
    let open_status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if open_status != ERROR_SUCCESS {
        return false;
    }

    let ok = if enabled {
        let exe_path = match std::env::current_exe() {
            Ok(path) => path,
            Err(_) => {
                unsafe { RegCloseKey(hkey) };
                return false;
            }
        };
        let command = format!("\"{}\" --minimized", exe_path.display());
        let wide_cmd = to_wide(&command);
        let byte_len = (wide_cmd.len() * size_of::<u16>()) as u32;
        let status = unsafe {
            RegSetValueExW(
                hkey,
                value_name.as_ptr(),
                0,
                REG_SZ,
                wide_cmd.as_ptr().cast::<u8>(),
                byte_len,
            )
        };
        status == ERROR_SUCCESS
    } else {
        let status = unsafe { RegDeleteValueW(hkey, value_name.as_ptr()) };
        status == ERROR_SUCCESS || status == 2
    };

    unsafe { RegCloseKey(hkey) };
    ok
}

/// Best-effort focus request used by the single-instance startup path.
pub fn focus_existing_window() {
    let title: Vec<u16> = "Restline"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
    if !hwnd.is_null() {
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
}
