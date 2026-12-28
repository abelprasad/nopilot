//! Window map shell: raw Win32 enumeration, icons, and focus
//! switching. Zero dependencies, same FFI style as windows.rs.
//! Titles and app names live in memory only while the map is
//! open; self-test and trace get counts and lengths, never text.

#![allow(
    non_snake_case,
    dead_code,
    clippy::upper_case_acronyms,
    clippy::missing_safety_doc
)]

use nopilot::window_map::{app_name_from_path, cap_title, eligible, WindowRecord};
use std::ffi::c_void;
use std::ptr::null_mut;

type HWND = *mut c_void;
type HANDLE = *mut c_void;
type BOOL = i32;

const GWL_EXSTYLE: i32 = -20;
const GW_OWNER: u32 = 4;
const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
const WS_EX_APPWINDOW: isize = 0x0004_0000;
const DWMWA_CLOAKED: u32 = 14;
const WM_GETICON: u32 = 0x007F;
const ICON_SMALL: usize = 0;
const ICON_BIG: usize = 1;
const ICON_SMALL2: usize = 2;
const GCLP_HICON: i32 = -14;
const GCLP_HICONSM: i32 = -34;
const SMTO_ABORTIFHUNG: u32 = 0x0002;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const SW_RESTORE: i32 = 9;
const GA_ROOTOWNER: u32 = 3;
// SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS
const SWP_RAISE_ASYNC: u32 = 0x0001 | 0x0002 | 0x0010 | 0x4000;

#[link(name = "user32")]
extern "system" {
    fn EnumWindows(
        proc: Option<unsafe extern "system" fn(HWND, isize) -> BOOL>,
        lparam: isize,
    ) -> BOOL;
    fn IsWindow(h: HWND) -> BOOL;
    fn IsWindowVisible(h: HWND) -> BOOL;
    fn IsIconic(h: HWND) -> BOOL;
    fn GetWindowTextLengthW(h: HWND) -> i32;
    fn GetWindowTextW(h: HWND, buf: *mut u16, max: i32) -> i32;
    fn GetClassNameW(h: HWND, buf: *mut u16, max: i32) -> i32;
    fn GetWindowLongPtrW(h: HWND, index: i32) -> isize;
    fn GetClassLongPtrW(h: HWND, index: i32) -> usize;
    fn GetWindow(h: HWND, cmd: u32) -> HWND;
    fn GetWindowThreadProcessId(h: HWND, pid: *mut u32) -> u32;
    fn GetForegroundWindow() -> HWND;
    fn SetForegroundWindow(h: HWND) -> BOOL;
    fn ShowWindowAsync(h: HWND, cmd: i32) -> BOOL;
    fn IsHungAppWindow(h: HWND) -> BOOL;
    fn GetAncestor(h: HWND, flags: u32) -> HWND;
    fn GetLastActivePopup(h: HWND) -> HWND;
    fn SetWindowPos(h: HWND, after: HWND, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> BOOL;
    fn AttachThreadInput(attach: u32, attach_to: u32, attach_it: BOOL) -> BOOL;
    fn SendMessageTimeoutW(
        h: HWND,
        msg: u32,
        w: usize,
        l: isize,
        flags: u32,
        timeout: u32,
        result: *mut usize,
    ) -> isize;
    fn DestroyIcon(icon: *mut c_void) -> BOOL;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
    fn OpenProcess(access: u32, inherit: BOOL, pid: u32) -> HANDLE;
    fn QueryFullProcessImageNameW(
        process: HANDLE,
        flags: u32,
        buf: *mut u16,
        size: *mut u32,
    ) -> BOOL;
    fn CloseHandle(h: HANDLE) -> BOOL;
    fn Sleep(ms: u32);
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmGetWindowAttribute(h: HWND, attr: u32, val: *mut c_void, size: u32) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn ExtractIconExW(
        file: *const u16,
        index: i32,
        large: *mut *mut c_void,
        small: *mut *mut c_void,
        count: u32,
    ) -> u32;
}

/// One frozen tile. `hwnd` is the switch target; the list is
/// built once at dwell-open and never refreshed mid-gesture,
/// so tiles cannot move under the finger.
pub struct Tile {
    pub hwnd: usize,
    pub title: String,
    pub app: String,
    pub minimized: bool,
    pub icon: *mut c_void,
    /// Only ExtractIconEx icons are ours to destroy; window
    /// and class icons are borrowed from their owner.
    icon_owned: bool,
}

struct EnumCtx {
    tiles: Vec<Tile>,
    max: usize,
    own_pid: u32,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Exe path for a pid, for the app name and icon fallback.
/// Empty on any failure (protected process, exited, denied):
/// the tile degrades to title-only, never blocks.
fn exe_path(pid: u32) -> String {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 512];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(process);
        if ok == 0 {
            return String::new();
        }
        from_wide(&buf[..size as usize])
    }
}

/// Icon ladder: window icon (small, then big), class icon,
/// exe icon. WM_GETICON goes through SendMessageTimeout so a
/// hung app cannot stall the dwell. Failure is a null icon;
/// the paint pass draws a letter glyph instead.
fn window_icon(hwnd: HWND, exe: &str) -> (*mut c_void, bool) {
    unsafe {
        for which in [ICON_SMALL2, ICON_BIG, ICON_SMALL] {
            let mut result: usize = 0;
            let sent = SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                which,
                0,
                SMTO_ABORTIFHUNG,
                30,
                &mut result,
            );
            if sent != 0 && result != 0 {
                return (result as *mut c_void, false);
            }
        }
        for index in [GCLP_HICONSM, GCLP_HICON] {
            let icon = GetClassLongPtrW(hwnd, index);
            if icon != 0 {
                return (icon as *mut c_void, false);
            }
        }
        if !exe.is_empty() {
            let path = wide(exe);
            let mut small: *mut c_void = null_mut();
            let got = ExtractIconExW(path.as_ptr(), 0, null_mut(), &mut small, 1);
            if got > 0 && !small.is_null() {
                return (small, true);
            }
        }
        (null_mut(), false)
    }
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: isize) -> BOOL {
    let ctx = &mut *(lparam as *mut EnumCtx);
    if ctx.tiles.len() >= ctx.max {
        return 0;
    }
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    let mut class_buf = [0u16; 64];
    let class_len = GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32);
    let class = if class_len > 0 {
        from_wide(&class_buf)
    } else {
        String::new()
    };
    let mut cloaked: u32 = 0;
    let hr = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut c_void,
        4,
    );
    let exstyle = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    let record = WindowRecord {
        visible: IsWindowVisible(hwnd) != 0,
        title_len: GetWindowTextLengthW(hwnd).max(0) as usize,
        cloaked: hr >= 0 && cloaked != 0,
        toolwindow: exstyle & WS_EX_TOOLWINDOW != 0,
        appwindow: exstyle & WS_EX_APPWINDOW != 0,
        has_owner: !GetWindow(hwnd, GW_OWNER).is_null(),
        own_process: pid == ctx.own_pid,
        shell: matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd"),
        minimized: IsIconic(hwnd) != 0,
    };
    if !eligible(&record) {
        return 1;
    }
    // Title capped at storage; the tile ellipsizes further.
    let mut title_buf = [0u16; 256];
    let title_len = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
    if title_len <= 0 {
        return 1;
    }
    let title = cap_title(&from_wide(&title_buf));
    if title.trim().is_empty() {
        return 1;
    }
    let exe = exe_path(pid);
    let app = app_name_from_path(&exe);
    let (icon, icon_owned) = window_icon(hwnd, &exe);
    ctx.tiles.push(Tile {
        hwnd: hwnd as usize,
        title,
        app,
        minimized: record.minimized,
        icon,
        icon_owned,
    });
    if ctx.tiles.len() >= ctx.max {
        0
    } else {
        1
    }
}

/// Enumerate alt-tab-eligible windows in Z-order (topmost
/// first, the standard MRU proxy), at most `max` tiles.
/// Returns the tiles and the foreground index, which is
/// `tiles.len()` when the foreground window is not listed.
/// Any failure is an empty list: fail closed, normal card.
pub fn enumerate(max: usize) -> (Vec<Tile>, usize) {
    let mut ctx = EnumCtx {
        tiles: Vec::new(),
        max: max.clamp(2, 8),
        own_pid: unsafe { GetCurrentProcessId() },
    };
    unsafe {
        EnumWindows(Some(enum_proc), &mut ctx as *mut EnumCtx as isize);
    }
    let foreground = unsafe { GetForegroundWindow() };
    // An owned dialog in front belongs to its root owner
    // tile; the dialog itself is filtered out of the list.
    let root = if foreground.is_null() {
        foreground
    } else {
        unsafe { GetAncestor(foreground, GA_ROOTOWNER) }
    };
    let current = ctx
        .tiles
        .iter()
        .position(|tile| tile.hwnd == foreground as usize || tile.hwnd == root as usize)
        .unwrap_or_else(|| {
            // Desktop/shell focused: no current window, any
            // lift switches. Any other unlisted foreground
            // (dialog with no listed owner, tile cap): the
            // core makes an unmoved lift a no-op instead.
            let mut class_buf = [0u16; 64];
            let class_len = if foreground.is_null() {
                0
            } else {
                unsafe { GetClassNameW(foreground, class_buf.as_mut_ptr(), class_buf.len() as i32) }
            };
            let class = if class_len > 0 {
                from_wide(&class_buf)
            } else {
                String::new()
            };
            if foreground.is_null()
                || matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd")
            {
                ctx.tiles.len()
            } else {
                ctx.tiles.len() + 1
            }
        });
    (ctx.tiles, current)
}

/// Destroy owned icons and drop the tile list. Called on
/// close, cancel, disarm, and switch: nothing is retained
/// between arms.
pub fn free_tiles(tiles: &mut Vec<Tile>) {
    for tile in tiles.iter() {
        if tile.icon_owned && !tile.icon.is_null() {
            unsafe { DestroyIcon(tile.icon) };
        }
    }
    tiles.clear();
}

/// Focus ladder, one pass, no retry storm: restore if
/// minimized, SetForegroundWindow, then AttachThreadInput
/// to the foreground thread and try again. Verified against
/// GetForegroundWindow; the caller flashes dim on false.
/// No Alt-tap trick: Win+Shift is already held.
pub fn switch_to(hwnd: usize) -> bool {
    unsafe {
        let target = hwnd as HWND;
        if target.is_null() || IsWindow(target) == 0 {
            return false;
        }
        // A modal dialog is the real focus target; its owner
        // is disabled while the dialog is up.
        let popup = GetLastActivePopup(target);
        let focus = if !popup.is_null() && popup != target && IsWindowVisible(popup) != 0 {
            popup
        } else {
            target
        };
        if GetForegroundWindow() == focus {
            return true;
        }
        if IsIconic(target) != 0 {
            // Async: a hung minimized app must not freeze
            // the tray, hooks, and overlay with it.
            ShowWindowAsync(target, SW_RESTORE);
        }
        SetForegroundWindow(focus);
        if GetForegroundWindow() == focus {
            return true;
        }
        let foreground = GetForegroundWindow();
        // Never attach our input queue to a hung thread:
        // escaping a frozen app is the whole point, and the
        // hooks live on this thread.
        let hung = IsHungAppWindow(target) != 0
            || (!foreground.is_null() && IsHungAppWindow(foreground) != 0);
        if !hung {
            let mut pid: u32 = 0;
            let foreground_thread = if foreground.is_null() {
                0
            } else {
                GetWindowThreadProcessId(foreground, &mut pid)
            };
            let our_thread = GetCurrentThreadId();
            let attached = foreground_thread != 0
                && foreground_thread != our_thread
                && AttachThreadInput(our_thread, foreground_thread, 1) != 0;
            SetWindowPos(target, null_mut(), 0, 0, 0, 0, SWP_RAISE_ASYNC);
            SetForegroundWindow(focus);
            if attached {
                AttachThreadInput(our_thread, foreground_thread, 0);
            }
            if GetForegroundWindow() == focus {
                return true;
            }
        }
        // One short verify wait: foreground changes can land
        // a beat after the call returns.
        Sleep(30);
        GetForegroundWindow() == focus
    }
}

/// Self-test lines: counts and lengths only, never titles.
/// Enumerates for real so the filter is exercised on device.
pub fn selftest_lines() -> String {
    let (mut tiles, current) = enumerate(8);
    let title_lens: Vec<usize> = tiles.iter().map(|t| t.title.chars().count()).collect();
    let app_lens: Vec<usize> = tiles.iter().map(|t| t.app.chars().count()).collect();
    let minimized = tiles.iter().filter(|t| t.minimized).count();
    let icons = tiles.iter().filter(|t| !t.icon.is_null()).count();
    let out = format!(
        "window map: tiles={} current={} minimized={} icons={} title_lens={title_lens:?} app_lens={app_lens:?}\n",
        tiles.len(),
        current,
        minimized,
        icons,
    );
    free_tiles(&mut tiles);
    out
}
