use crate::log;
use crate::wins::{enumerate, tracker};
use azr_core::notch::notif::{filetime_to_unix_ms, friendly_app_name, parse_toast_xml, Notif};
use std::ffi::{c_char, c_int, c_void, CString};
use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use windows::core::{s, w, BOOL};
use windows::Win32::Foundation::{FreeLibrary, FILETIME, HMODULE, HWND, LPARAM, RECT, SYSTEMTIME};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsWindow, IsWindowVisible, SetWindowPos, ShowWindow, GWL_EXSTYLE,
    SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

const FILE_SHARE_ALL: u32 = 0x7;
const POLL_MS: u64 = 750;
const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_OPEN_READONLY: c_int = 0x0000_0001;
const SQLITE_OPEN_READWRITE: c_int = 0x0000_0002;

#[derive(Clone, Debug)]
pub enum Batch {
    Snapshot(Vec<Notif>),
    Synthetic(Notif),
}

pub struct Watch {
    pub snapshots: Receiver<Batch>,
    stop: Arc<AtomicBool>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

type SqliteOpenV2 =
    unsafe extern "C" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int;
type SqliteClose = unsafe extern "C" fn(*mut c_void) -> c_int;
type SqlitePrepareV2 = unsafe extern "C" fn(
    *mut c_void,
    *const c_char,
    c_int,
    *mut *mut c_void,
    *mut *const c_char,
) -> c_int;
type SqliteStep = unsafe extern "C" fn(*mut c_void) -> c_int;
type SqliteFinalize = unsafe extern "C" fn(*mut c_void) -> c_int;
type SqliteColumnInt64 = unsafe extern "C" fn(*mut c_void, c_int) -> i64;
type SqliteColumnBlob = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_void;
type SqliteColumnBytes = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;

struct WinSqlite {
    module: HMODULE,
    open_v2: SqliteOpenV2,
    close: SqliteClose,
    prepare_v2: SqlitePrepareV2,
    step: SqliteStep,
    finalize: SqliteFinalize,
    col_int64: SqliteColumnInt64,
    col_blob: SqliteColumnBlob,
    col_bytes: SqliteColumnBytes,
}

unsafe impl Send for WinSqlite {}

impl Drop for WinSqlite {
    fn drop(&mut self) {
        unsafe {
            let _ = FreeLibrary(self.module);
        }
    }
}

impl WinSqlite {
    fn load() -> Option<Self> {
        unsafe {
            let module = LoadLibraryW(w!("winsqlite3.dll")).ok()?;
            macro_rules! sym {
                ($name:expr, $ty:ty) => {{
                    let Some(addr) = GetProcAddress(module, $name) else {
                        let _ = FreeLibrary(module);
                        return None;
                    };
                    std::mem::transmute::<_, $ty>(addr)
                }};
            }
            let open_v2 = sym!(s!("sqlite3_open_v2"), SqliteOpenV2);
            let close = if let Some(addr) = GetProcAddress(module, s!("sqlite3_close_v2")) {
                std::mem::transmute::<_, SqliteClose>(addr)
            } else {
                sym!(s!("sqlite3_close"), SqliteClose)
            };
            let prepare_v2 = sym!(s!("sqlite3_prepare_v2"), SqlitePrepareV2);
            let step = sym!(s!("sqlite3_step"), SqliteStep);
            let finalize = sym!(s!("sqlite3_finalize"), SqliteFinalize);
            let col_int64 = sym!(s!("sqlite3_column_int64"), SqliteColumnInt64);
            let col_blob = sym!(s!("sqlite3_column_blob"), SqliteColumnBlob);
            let col_bytes = sym!(s!("sqlite3_column_bytes"), SqliteColumnBytes);
            Some(Self {
                module,
                open_v2,
                close,
                prepare_v2,
                step,
                finalize,
                col_int64,
                col_blob,
                col_bytes,
            })
        }
    }

    unsafe fn col_string(&self, stmt: *mut c_void, idx: c_int) -> String {
        let ptr = (self.col_blob)(stmt, idx);
        let len = (self.col_bytes)(stmt, idx);
        if ptr.is_null() || len <= 0 {
            return String::new();
        }
        let bytes = std::slice::from_raw_parts(ptr as *const u8, len as usize);
        String::from_utf8_lossy(bytes).into_owned()
    }

    fn query_toasts(&self, db_path: &Path) -> Option<Vec<Notif>> {
        let c_path = CString::new(db_path.to_str()?).ok()?;
        unsafe {
            let mut db: *mut c_void = std::ptr::null_mut();
            let mut rc = (self.open_v2)(
                c_path.as_ptr(),
                &mut db,
                SQLITE_OPEN_READWRITE,
                std::ptr::null(),
            );
            if rc != SQLITE_OK || db.is_null() {
                if !db.is_null() {
                    (self.close)(db);
                    db = std::ptr::null_mut();
                }
                rc = (self.open_v2)(
                    c_path.as_ptr(),
                    &mut db,
                    SQLITE_OPEN_READONLY,
                    std::ptr::null(),
                );
                if rc != SQLITE_OK || db.is_null() {
                    if !db.is_null() {
                        (self.close)(db);
                    }
                    return None;
                }
            }

            let sql =
                c"SELECT n.Id, COALESCE(h.PrimaryId, ''), COALESCE(n.ArrivalTime, 0), n.Payload \
                        FROM Notification n \
                        LEFT JOIN NotificationHandler h ON n.HandlerId = h.RecordId \
                        WHERE n.Type = 'toast' AND n.Payload IS NOT NULL \
                        ORDER BY n.ArrivalTime DESC, n.Id DESC \
                        LIMIT 32";
            let mut stmt: *mut c_void = std::ptr::null_mut();
            let prep = (self.prepare_v2)(db, sql.as_ptr(), -1, &mut stmt, std::ptr::null_mut());
            if prep != SQLITE_OK || stmt.is_null() {
                (self.close)(db);
                return None;
            }

            let mut out = Vec::new();
            while (self.step)(stmt) == SQLITE_ROW {
                let id = (self.col_int64)(stmt, 0);
                let primary_id = self.col_string(stmt, 1);
                let ft = (self.col_int64)(stmt, 2);
                let payload = self.col_string(stmt, 3);
                let (title, body) = parse_toast_xml(&payload);
                if title.is_empty() && body.is_empty() {
                    continue;
                }
                let (title, body) = if title.is_empty() {
                    (body, String::new())
                } else {
                    (title, body)
                };
                let app_name = friendly_app_name(&primary_id);
                out.push(Notif {
                    id,
                    app_id: primary_id,
                    app_name,
                    title,
                    body,
                    time_label: format_filetime_local_hhmm(ft),
                    arrival_ms: filetime_to_unix_ms(ft),
                    unread: false,
                });
            }

            (self.finalize)(stmt);
            (self.close)(db);
            Some(out)
        }
    }
}

fn format_filetime_local_hhmm(ft: i64) -> String {
    if ft <= 0 {
        return String::new();
    }
    let v = ft as u64;
    let filetime = FILETIME {
        dwLowDateTime: v as u32,
        dwHighDateTime: (v >> 32) as u32,
    };
    unsafe {
        let mut utc = SYSTEMTIME::default();
        if FileTimeToSystemTime(&filetime, &mut utc).is_err() {
            return String::new();
        }
        let mut local = SYSTEMTIME::default();
        if SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_ok() {
            format!("{:02}:{:02}", local.wHour, local.wMinute)
        } else {
            format!("{:02}:{:02}", utc.wHour, utc.wMinute)
        }
    }
}

fn wpn_db_path() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    Some(
        PathBuf::from(local)
            .join("Microsoft")
            .join("Windows")
            .join("Notifications")
            .join("wpndatabase.db"),
    )
}

fn temp_snap_dir() -> PathBuf {
    std::env::temp_dir().join(format!("azr-wpn-{}", std::process::id()))
}

fn file_sig(path: &Path) -> Option<(u64, SystemTime)> {
    let m = std::fs::metadata(path).ok()?;
    let t = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    Some((m.len(), t))
}

type DbFingerprint = (Option<(u64, SystemTime)>, Option<(u64, SystemTime)>);

fn db_fingerprint(db: &Path, wal: &Path) -> DbFingerprint {
    (file_sig(db), file_sig(wal))
}

fn copy_shared(src: &Path, dst: &Path) -> std::io::Result<()> {
    let mut reader = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_ALL)
        .open(src)?;
    let mut writer = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(dst)?;
    std::io::copy(&mut reader, &mut writer)?;
    Ok(())
}

fn snapshot_and_query(
    sql: &WinSqlite,
    db: &Path,
    wal: &Path,
    tmp_dir: &Path,
) -> Option<Vec<Notif>> {
    if std::fs::create_dir_all(tmp_dir).is_err() {
        return None;
    }
    let snap_db = tmp_dir.join("wpn.db");
    let snap_wal = tmp_dir.join("wpn.db-wal");
    let snap_shm = tmp_dir.join("wpn.db-shm");

    for attempt in 0..3 {
        let _ = std::fs::remove_file(&snap_shm);
        if copy_shared(db, &snap_db).is_ok() {
            if wal.exists() && file_sig(wal).is_some_and(|(len, _)| len > 0) {
                let _ = copy_shared(wal, &snap_wal);
            } else {
                let _ = std::fs::remove_file(&snap_wal);
            }
            if let Some(rows) = sql.query_toasts(&snap_db) {
                return Some(rows);
            }
        }
        if attempt < 2 {
            std::thread::sleep(Duration::from_millis(40));
        }
    }
    None
}

fn sleep_stop(stop: &AtomicBool, ms: u64) -> bool {
    let mut elapsed = 0u64;
    while elapsed < ms {
        if stop.load(Ordering::Relaxed) {
            return true;
        }
        let step = (ms - elapsed).min(50);
        std::thread::sleep(Duration::from_millis(step));
        elapsed += step;
    }
    stop.load(Ordering::Relaxed)
}

fn synthetic_from_env(val: &str) -> Vec<Notif> {
    let now = crate::time::local_now();
    let now_unix = tracker::now_ms();
    let entries: Vec<&str> = val
        .split(";;")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if entries.is_empty() {
        return Vec::new();
    }
    entries
        .into_iter()
        .enumerate()
        .map(|(idx, item)| {
            let parts: Vec<&str> = item.splitn(3, '|').map(str::trim).collect();
            let (app, title, body) = match parts.as_slice() {
                [a, t, b] if !a.is_empty() && !t.is_empty() => (*a, *t, *b),
                [a, t] if !a.is_empty() && !t.is_empty() => (*a, *t, ""),
                _ => (
                    "WhatsApp",
                    "Test Notification",
                    "Hello from Azr Notch notifications!",
                ),
            };
            let mins = (now.hour * 60 + now.minute + 1440 - (idx as u32 % 1440)) % 1440;
            Notif {
                id: -1 - idx as i64,
                app_id: app.to_string(),
                app_name: friendly_app_name(app),
                title: title.to_string(),
                body: body.to_string(),
                time_label: format!("{:02}:{:02}", mins / 60, mins % 60),
                arrival_ms: now_unix - idx as i64 * 60_000,
                unread: true,
            }
        })
        .collect()
}

pub fn spawn(on_change: impl Fn() + Send + 'static) -> Watch {
    let (tx, rx) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = stop.clone();

    std::thread::spawn(move || {
        let tmp_dir = temp_snap_dir();
        let sql = WinSqlite::load();
        if sql.is_none() {
            log::line("notif", "winsqlite3.dll tidak tersedia");
        }
        let db = wpn_db_path();
        let wal = db
            .as_ref()
            .map(|p| PathBuf::from(format!("{}-wal", p.display())));
        let mut last_fp: Option<DbFingerprint> = None;
        let test_val = std::env::var("AZR_TEST_NOTIF").ok();
        let mut test_sent = false;
        let mut elapsed_ms = 0u64;

        loop {
            if stop_bg.load(Ordering::Relaxed) {
                break;
            }
            if let (Some(sql), Some(db), Some(wal)) = (&sql, &db, &wal) {
                if db.exists() {
                    let fp = db_fingerprint(db, wal);
                    if last_fp.as_ref() != Some(&fp) {
                        if let Some(items) = snapshot_and_query(sql, db, wal, &tmp_dir) {
                            last_fp = Some(fp);
                            if tx.send(Batch::Snapshot(items)).is_err() {
                                break;
                            }
                            on_change();
                        }
                    }
                }
            }
            if !test_sent {
                if let Some(val) = &test_val {
                    if elapsed_ms >= 750 {
                        test_sent = true;
                        let list = synthetic_from_env(val);
                        for n in list.into_iter().rev() {
                            if tx.send(Batch::Synthetic(n)).is_err() {
                                return;
                            }
                        }
                        on_change();
                    }
                }
            }
            if sleep_stop(&stop_bg, POLL_MS) {
                break;
            }
            elapsed_ms = elapsed_ms.saturating_add(POLL_MS);
        }

        let _ = std::fs::remove_dir_all(&tmp_dir);
    });

    Watch {
        snapshots: rx,
        stop,
    }
}

static SUPPRESS: AtomicBool = AtomicBool::new(false);
static HOOKED: AtomicBool = AtomicBool::new(false);
static CLOAKED: Mutex<Vec<isize>> = Mutex::new(Vec::new());

fn noop() {}

fn is_toast_process(exe_name: &str) -> bool {
    matches!(
        exe_name.to_ascii_lowercase().as_str(),
        "shellexperiencehost.exe" | "shellhost.exe"
    )
}

#[allow(clippy::too_many_arguments)]
fn is_native_toast_banner(
    exe_name: &str,
    class: &str,
    title: &str,
    ex_style: u32,
    is_foreground: bool,
    rect: RECT,
    monitor: RECT,
    dpi: f32,
) -> bool {
    if !is_toast_process(exe_name) || is_foreground {
        return false;
    }
    if !matches!(
        class,
        "Windows.UI.Core.CoreWindow" | "XamlExplorerHostIslandWindow"
    ) {
        return false;
    }
    if (ex_style & (WS_EX_TOPMOST.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0)) == 0 {
        return false;
    }
    let title_lower = title.trim().to_ascii_lowercase();
    for blocked in [
        "quick settings",
        "notification center",
        "action center",
        "control center",
        "start",
        "search",
        "calendar",
        "hardware",
        "volume",
        "brightness",
    ] {
        if title_lower.contains(blocked) {
            return false;
        }
    }

    let scale = dpi.max(0.5);
    let w_dp = (rect.right - rect.left) as f32 / scale;
    let h_dp = (rect.bottom - rect.top) as f32 / scale;
    if !(260.0..=460.0).contains(&w_dp) || !(64.0..=280.0).contains(&h_dp) || w_dp <= h_dp {
        return false;
    }

    let near_right = (monitor.right - rect.right) as f32 / scale <= 80.0
        && rect.right <= monitor.right + (24.0 * scale) as i32;
    let near_bottom = (monitor.bottom - rect.bottom) as f32 / scale <= 160.0
        && rect.bottom <= monitor.bottom + (24.0 * scale) as i32;
    let near_top = (rect.top - monitor.top) as f32 / scale <= 160.0
        && rect.top >= monitor.top - (24.0 * scale) as i32;

    near_right && (near_bottom || near_top)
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

fn try_hide_toast_hwnd(hwnd: HWND) {
    if !SUPPRESS.load(Ordering::Relaxed) {
        return;
    }
    unsafe {
        if hwnd.0.is_null()
            || !IsWindow(Some(hwnd)).as_bool()
            || !IsWindowVisible(hwnd).as_bool()
            || enumerate::cloaked(hwnd.0 as isize)
        {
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
        if !is_toast_process(exe) {
            return;
        }
        let class = class_of(hwnd);
        let title = text_of(hwnd);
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
        if !is_native_toast_banner(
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
    if !SUPPRESS.load(Ordering::Relaxed) {
        return;
    }
    if ev == tracker::EV_SHOW || ev == tracker::EV_UNCLOAKED {
        try_hide_toast_hwnd(HWND(hwnd as *mut _));
    }
}

pub fn install_hook() {
    if HOOKED.swap(true, Ordering::Relaxed) {
        return;
    }
    tracker::install(noop);
    tracker::install_fx(on_win_event);
}

pub fn set_suppress(on: bool) {
    let prev = SUPPRESS.swap(on, Ordering::Relaxed);
    if prev && !on {
        restore_cloaked();
    }
}

unsafe extern "system" fn enum_cb(hwnd: HWND, _lp: LPARAM) -> BOOL {
    try_hide_toast_hwnd(hwnd);
    BOOL(1)
}

pub fn hide_native_toasts() {
    if !SUPPRESS.load(Ordering::Relaxed) {
        return;
    }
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

fn restore_cloaked() {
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

pub fn restore_all() {
    SUPPRESS.store(false, Ordering::Relaxed);
    restore_cloaked();
    let _ = std::fs::remove_dir_all(temp_snap_dir());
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
    fn recognizes_win11_native_toast_banners_and_rejects_shell_panels() {
        let style = WS_EX_TOPMOST.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0;

        // Standard Windows 11 bottom-right toast (~364x108 at 100% DPI)
        assert!(is_native_toast_banner(
            "ShellExperienceHost.exe",
            "Windows.UI.Core.CoreWindow",
            "New notification",
            style,
            false,
            rect(1540, 916, 1904, 1024),
            MONITOR_1080P,
            1.0,
        ));

        // Top-right toast at 150% DPI (~540x180 px = 360x120 dp)
        assert!(is_native_toast_banner(
            "ShellHost.exe",
            "XamlExplorerHostIslandWindow",
            "",
            style,
            false,
            rect(1356, 24, 1896, 204),
            MONITOR_1080P,
            1.5,
        ));

        // Reject Notification Center full-height sidebar (too tall)
        assert!(!is_native_toast_banner(
            "ShellExperienceHost.exe",
            "Windows.UI.Core.CoreWindow",
            "Notification Center",
            style,
            false,
            rect(1524, 120, 1904, 1020),
            MONITOR_1080P,
            1.0,
        ));

        // Reject Quick Settings flyout
        assert!(!is_native_toast_banner(
            "ShellExperienceHost.exe",
            "Windows.UI.Core.CoreWindow",
            "Quick settings",
            style,
            false,
            rect(1510, 620, 1904, 1020),
            MONITOR_1080P,
            1.0,
        ));

        // Reject focused window / Start / OSD / regular app
        assert!(!is_native_toast_banner(
            "ShellExperienceHost.exe",
            "Windows.UI.Core.CoreWindow",
            "New notification",
            style,
            true,
            rect(1540, 916, 1904, 1024),
            MONITOR_1080P,
            1.0,
        ));
        assert!(!is_native_toast_banner(
            "explorer.exe",
            "XamlExplorerHostIslandWindow",
            "",
            style,
            false,
            rect(1540, 916, 1904, 1024),
            MONITOR_1080P,
            1.0,
        ));
        assert!(!is_native_toast_banner(
            "ShellHost.exe",
            "Windows.UI.Core.CoreWindow",
            "",
            style,
            false,
            rect(848, 956, 1072, 1012),
            MONITOR_1080P,
            1.0,
        ));
        assert!(!is_native_toast_banner(
            "chrome.exe",
            "Chrome_WidgetWin_1",
            "",
            style,
            false,
            rect(1540, 916, 1904, 1024),
            MONITOR_1080P,
            1.0,
        ));
    }
}
