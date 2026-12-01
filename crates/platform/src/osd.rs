use crate::wins::{enumerate, tracker};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Mutex;
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsWindow, IsWindowVisible, SetWindowPos, ShowWindow,
    GWL_EXSTYLE, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

const SUPPRESS_WINDOW_MS: i64 = 750;

static SUPPRESS_UNTIL_MS: AtomicI64 = AtomicI64::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);
static CLOAKED: Mutex<Vec<isize>> = Mutex::new(Vec::new());

fn noop() {}

fn is_suppressing() -> bool {
    tracker::now_ms() <= SUPPRESS_UNTIL_MS.load(Ordering::Relaxed)
}

fn is_osd_process(exe_name: &str) -> bool {
    matches!(
        exe_name.to_ascii_lowercase().as_str(),
        "explorer.exe" | "shellhost.exe" | "shellexperiencehost.exe"
    )
}

#[allow(clippy::too_many_arguments)]
fn is_modern_osd_window(
    exe_name: &str,
    class: &str,
    title: &str,
    ex_style: u32,
    is_foreground: bool,
    rect: RECT,
    monitor: RECT,
    dpi: f32,
) -> bool {
    if !is_osd_process(exe_name) || is_foreground {
        return false;
    }
    let exe_lower = exe_name.to_ascii_lowercase();
    let class_ok = class == "XamlExplorerHostIslandWindow"
        || (class == "Windows.UI.Core.CoreWindow"
            && matches!(
                exe_lower.as_str(),
                "shellhost.exe" | "shellexperiencehost.exe"
            ));
    if !class_ok {
        return false;
    }
    if (ex_style & (WS_EX_TOPMOST.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0)) == 0 {
        return false;
    }
    let trimmed = title.trim();
    let title_lower = trimmed.to_ascii_lowercase();
    let title_ok = trimmed.is_empty()
        || title_lower.contains("hardware")
        || title_lower.contains("volume")
        || title_lower.contains("brightness");
    if !title_ok {
        return false;
    }

    let scale = dpi.max(0.5);
    let w_dp = (rect.right - rect.left) as f32 / scale;
    let h_dp = (rect.bottom - rect.top) as f32 / scale;
    if !(120.0..=420.0).contains(&w_dp) || !(36.0..=170.0).contains(&h_dp) || w_dp < h_dp {
        return false;
    }

    let mon_w = (monitor.right - monitor.left).max(1) as f32;
    let win_cx = (rect.left + rect.right) as f32 * 0.5;
    let mon_cx = (monitor.left + monitor.right) as f32 * 0.5;
    let centered_x = (win_cx - mon_cx).abs() <= mon_w * 0.20;
    let near_bottom = (monitor.bottom - rect.bottom) as f32 / scale <= 180.0
        && rect.bottom <= monitor.bottom + (24.0 * scale) as i32;
    let near_top = (rect.top - monitor.top) as f32 / scale <= 160.0
        && rect.top >= monitor.top - (24.0 * scale) as i32;
    let near_top_left = (rect.left - monitor.left) as f32 / scale <= 120.0 && near_top;

    (centered_x && (near_bottom || near_top)) || near_top_left
}

fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn text_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn record_cloaked(hwnd: isize) {
    let mut guard = CLOAKED.lock().unwrap_or_else(|e| e.into_inner());
    if !guard.contains(&hwnd) {
        guard.push(hwnd);
    }
}

fn try_hide_hwnd(hwnd: HWND) {
    unsafe {
        if hwnd.0.is_null() || !IsWindow(Some(hwnd)).as_bool() || !IsWindowVisible(hwnd).as_bool() {
            return;
        }
        let class = class_of(hwnd);
        let title = text_of(hwnd);
        if class == "NativeHWNDHost" && title.trim().is_empty() {
            if FindWindowExW(Some(hwnd), None, w!("DirectUIHWND"), PCWSTR::null()).is_ok() {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            return;
        }
        if enumerate::cloaked(hwnd.0 as isize) {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return;
        }
        let Some(path) = enumerate::exe_path_of_pid(pid) else {
            return;
        };
        let exe = path.rsplit(['\\', '/']).next().unwrap_or("");
        if !is_osd_process(exe) {
            return;
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let is_foreground = GetForegroundWindow() == hwnd;
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return;
        }
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return;
        }
        let dpi = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        if !is_modern_osd_window(
            exe,
            &class,
            &title,
            ex_style,
            is_foreground,
            rect,
            mi.rcMonitor,
            dpi,
        ) {
            return;
        }
        let _ = ShowWindow(hwnd, SW_HIDE);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_HIDEWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
        );
        let cloak: u32 = 1;
        if DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &cloak as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
        {
            record_cloaked(hwnd.0 as isize);
        }
    }
}

fn on_win_event(ev: u32, hwnd: isize) {
    if !is_suppressing() {
        return;
    }
    if ev == tracker::EV_SHOW || ev == tracker::EV_UNCLOAKED {
        try_hide_hwnd(HWND(hwnd as *mut _));
    }
}

pub fn install_hook() {
    if HOOKED.swap(true, Ordering::Relaxed) {
        return;
    }
    tracker::install(noop);
    tracker::install_fx(on_win_event);
}

pub fn suppress_now() {
    SUPPRESS_UNTIL_MS.store(tracker::now_ms() + SUPPRESS_WINDOW_MS, Ordering::Relaxed);
    hide_native();
}

unsafe extern "system" fn enum_cb(hwnd: HWND, _lp: LPARAM) -> BOOL {
    try_hide_hwnd(hwnd);
    BOOL(1)
}

pub fn hide_native() {
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(0));
    }
}

pub fn uncloak_hidden() {
    let mut guard = CLOAKED.lock().unwrap_or_else(|e| e.into_inner());
    guard.retain(|&raw| {
        let hwnd = HWND(raw as *mut _);
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool() {
                return false;
            }
            if !IsWindowVisible(hwnd).as_bool() {
                let uncloak: u32 = 0;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_CLOAK,
                    &uncloak as *const u32 as *const c_void,
                    std::mem::size_of::<u32>() as u32,
                );
                return false;
            }
        }
        true
    });
}

pub fn restore_all() {
    let mut guard = CLOAKED.lock().unwrap_or_else(|e| e.into_inner());
    for raw in guard.drain(..) {
        let hwnd = HWND(raw as *mut _);
        unsafe {
            if IsWindow(Some(hwnd)).as_bool() {
                let uncloak: u32 = 0;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_CLOAK,
                    &uncloak as *const u32 as *const c_void,
                    std::mem::size_of::<u32>() as u32,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    const MONITOR_1080P: RECT = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    #[test]
    fn recognizes_shell_osd_processes() {
        assert!(is_osd_process("explorer.exe"));
        assert!(is_osd_process("ShellHost.exe"));
        assert!(is_osd_process("ShellExperienceHost.exe"));
        assert!(!is_osd_process("chrome.exe"));
        assert!(!is_osd_process("azr.exe"));
    }

    #[test]
    fn detects_win11_modern_osd_positions_and_rejects_shell_flyouts() {
        let style = WS_EX_TOPMOST.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0;

        // Default Windows 11 bottom-center OSD (e.g. 224x56 centered near bottom)
        assert!(is_modern_osd_window(
            "explorer.exe",
            "XamlExplorerHostIslandWindow",
            "",
            style,
            false,
            rect(848, 956, 1072, 1012),
            MONITOR_1080P,
            1.0,
        ));

        // Windows 11 24H2 top-center OSD
        assert!(is_modern_osd_window(
            "ShellHost.exe",
            "Windows.UI.Core.CoreWindow",
            "Hardware Confirmator",
            style,
            false,
            rect(850, 24, 1070, 82),
            MONITOR_1080P,
            1.0,
        ));

        // Windows 11 24H2 top-left OSD at 150% DPI
        assert!(is_modern_osd_window(
            "ShellExperienceHost.exe",
            "XamlExplorerHostIslandWindow",
            "",
            style,
            false,
            rect(36, 36, 366, 120),
            MONITOR_1080P,
            1.5,
        ));

        // Reject Quick Settings / Notification Center (bottom-right, titled or large)
        assert!(!is_modern_osd_window(
            "ShellExperienceHost.exe",
            "Windows.UI.Core.CoreWindow",
            "Quick settings",
            style,
            false,
            rect(1500, 620, 1900, 1020),
            MONITOR_1080P,
            1.0,
        ));
        assert!(!is_modern_osd_window(
            "ShellHost.exe",
            "XamlExplorerHostIslandWindow",
            "",
            style,
            false,
            rect(1560, 960, 1800, 1020),
            MONITOR_1080P,
            1.0,
        ));

        // Reject Start Menu / focused flyout
        assert!(!is_modern_osd_window(
            "explorer.exe",
            "XamlExplorerHostIslandWindow",
            "Start",
            style,
            true,
            rect(848, 956, 1072, 1012),
            MONITOR_1080P,
            1.0,
        ));
        assert!(!is_modern_osd_window(
            "explorer.exe",
            "XamlExplorerHostIslandWindow",
            "",
            style,
            true,
            rect(848, 956, 1072, 1012),
            MONITOR_1080P,
            1.0,
        ));

        // Reject taskbar or regular apps
        assert!(!is_modern_osd_window(
            "explorer.exe",
            "Shell_TrayWnd",
            "",
            style,
            false,
            rect(848, 956, 1072, 1012),
            MONITOR_1080P,
            1.0,
        ));
        assert!(!is_modern_osd_window(
            "notepad.exe",
            "XamlExplorerHostIslandWindow",
            "",
            style,
            false,
            rect(848, 956, 1072, 1012),
            MONITOR_1080P,
            1.0,
        ));
    }
}
