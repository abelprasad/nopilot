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
const WS_EX_TOPMOST: isize = 0x0000_0008;
// SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE
const SWP_RAISE: u32 = 0x0001 | 0x0002 | 0x0010;
const INPUT_MOUSE: u32 = 0;
const INPUT_KEYBOARD: u32 = 1;
const MOUSEEVENTF_MOVE: u32 = 0x0001;
const KEYEVENTF_KEYUP: u32 = 0x0002;
const VK_MENU: u16 = 0x12;
const SPI_GETFOREGROUNDLOCKTIMEOUT: u32 = 0x2000;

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
    fn BringWindowToTop(h: HWND) -> BOOL;
    // The alt-tab/taskbar switch path. Documented as not for
    // general use, which is exactly why it sits near the end
    // of the ladder instead of replacing it.
    fn SwitchToThisWindow(h: HWND, alt_tab: BOOL);
    fn SendInput(count: u32, inputs: *const Input, size: i32) -> u32;
    fn SystemParametersInfoW(action: u32, param: u32, pv: *mut c_void, winini: u32) -> BOOL;
    fn GetLastInputInfo(info: *mut LastInputInfo) -> BOOL;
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
    fn GetLastError() -> u32;
    fn GetTickCount64() -> u64;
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

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MouseInput {
    dx: i32,
    dy: i32,
    mouse_data: u32,
    flags: u32,
    time: u32,
    extra: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct KeybdInput {
    vk: u16,
    scan: u16,
    flags: u32,
    time: u32,
    extra: usize,
}

#[repr(C)]
union InputUnion {
    mouse: std::mem::ManuallyDrop<MouseInput>,
    key: std::mem::ManuallyDrop<KeybdInput>,
}

#[repr(C)]
struct Input {
    kind: u32,
    u: InputUnion,
}

#[repr(C)]
struct LastInputInfo {
    size: u32,
    time: u32,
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

/// Result of one switch attempt: did the target end up
/// foreground, plus one trace line of result/error codes.
/// Codes and lengths only, never titles: this line is what
/// makes a device failure diagnosable from a pasted trace
/// instead of another round of guessing.
pub struct SwitchReport {
    pub ok: bool,
    pub line: String,
}

/// One rung's result codes: (return value, GetLastError
/// right after the call). None means the rung never ran.
type Code = Option<(i32, u32)>;

#[derive(Default)]
struct Codes {
    restore: Code,
    plain: Code,
    noop: Code,
    noop_fg: Code,
    probe_t: Code,
    probe_f: Code,
    att_fg: Code,
    attfg_fg: Code,
    att_tg: Code,
    atttg_fg: Code,
    topmost: Code,
    top_fg: Code,
    switchto: Code,
    alt: Code,
    alt_fg: Code,
    retry: Code,
}

fn code_text(code: Code) -> String {
    match code {
        Some((ret, err)) => format!("{ret}/{err}"),
        None => "-".to_string(),
    }
}

/// How the current foreground relates to the switch target:
/// the focus window itself, the tile window, its root owner,
/// something else, or nothing. The old verify only accepted
/// the focus window, so a switch that landed on the owner
/// read as failure and kept climbing the ladder.
unsafe fn fg_match(target: HWND, focus: HWND) -> &'static str {
    let foreground = GetForegroundWindow();
    if foreground.is_null() {
        "none"
    } else if foreground == focus {
        "focus"
    } else if foreground == target {
        "target"
    } else if GetAncestor(foreground, GA_ROOTOWNER) == target {
        "root"
    } else {
        "other"
    }
}

unsafe fn fg_ok(target: HWND, focus: HWND) -> bool {
    matches!(fg_match(target, focus), "focus" | "target" | "root")
}

/// Verify, polling briefly: activation and restore can land
/// a beat after the call returns. Bounded tries of 10 ms;
/// the hooks live on this thread, so the whole ladder has a
/// sleep budget and success exits at the first match.
unsafe fn poll_fg(target: HWND, focus: HWND, tries: u32) -> bool {
    for i in 0..=tries {
        if fg_ok(target, focus) {
            return true;
        }
        if i < tries {
            Sleep(10);
        }
    }
    false
}

/// One SetForegroundWindow attempt with its codes captured
/// before anything else can overwrite GetLastError.
unsafe fn try_foreground(focus: HWND) -> (i32, u32) {
    let ret = SetForegroundWindow(focus);
    (ret, GetLastError())
}

/// Zero-effect injected mouse move. NoPilot is never the
/// foreground process (message-only main window, no-activate
/// overlay) and the Win+Shift half of the Copilot chord is
/// delivered to the foreground app, so a plain
/// SetForegroundWindow starts with no foreground rights and
/// the lock timeout has not expired: that is the v0.2.24
/// failure. Sending one input event of our own is the
/// classic way to become the last input sender. The move is
/// 0,0, the cursor is clipped, and our own mouse hook
/// swallows it while armed, so nothing visible happens.
unsafe fn send_noop_input() -> (i32, u32) {
    let input = Input {
        kind: INPUT_MOUSE,
        u: InputUnion {
            mouse: std::mem::ManuallyDrop::new(MouseInput {
                flags: MOUSEEVENTF_MOVE,
                ..MouseInput::default()
            }),
        },
    };
    let sent = SendInput(1, &input, std::mem::size_of::<Input>() as i32);
    (sent as i32, GetLastError())
}

/// Alt down/up, the oldest foreground-lock trick there is.
/// Opt-in only (`window_map_alt_trick = on`): Win+Shift is
/// already held, so this is a synthetic chord, and Alt can
/// wake menu bars. It runs only when every cleaner rung was
/// refused and the user asked for it in config.
unsafe fn send_alt_tap() -> (i32, u32) {
    let inputs = [
        Input {
            kind: INPUT_KEYBOARD,
            u: InputUnion {
                key: std::mem::ManuallyDrop::new(KeybdInput {
                    vk: VK_MENU,
                    ..KeybdInput::default()
                }),
            },
        },
        Input {
            kind: INPUT_KEYBOARD,
            u: InputUnion {
                key: std::mem::ManuallyDrop::new(KeybdInput {
                    vk: VK_MENU,
                    flags: KEYEVENTF_KEYUP,
                    ..KeybdInput::default()
                }),
            },
        },
    ];
    let sent = SendInput(2, inputs.as_ptr(), std::mem::size_of::<Input>() as i32);
    (sent as i32, GetLastError())
}

/// Is this window's thread processing messages right now?
/// IsHungAppWindow only trips after about 5 s, but a
/// synchronous raise waits on the target thread, and an app
/// busy for 1-5 s would stall the hooks with it. A bounded
/// WM_NULL probe separates busy from responsive; busy
/// windows skip the synchronous rungs and go straight to
/// the posted alt-tab path.
unsafe fn responsive(hwnd: HWND) -> (bool, Code) {
    let mut result: usize = 0;
    let sent = SendMessageTimeoutW(hwnd, 0, 0, 0, SMTO_ABORTIFHUNG, 50, &mut result);
    (sent != 0, Some((sent as i32, GetLastError())))
}

/// Attach our input queue to another thread, raise and
/// foreground the target while attached, detach. Attaching
/// to the foreground thread shares its foreground rights;
/// attaching to the target thread shares its input state.
/// The old ladder only tried the first, raised with an
/// async no-activate SetWindowPos that cannot activate
/// anything, and skipped the whole rung when either window
/// looked hung. Never attach to a hung thread: escaping a
/// frozen app must not freeze the hooks with it.
unsafe fn attach_attempt(other_thread: u32, target: HWND, focus: HWND) -> (Code, Code) {
    let our_thread = GetCurrentThreadId();
    if other_thread == 0 || other_thread == our_thread {
        return (None, None);
    }
    let attached = AttachThreadInput(our_thread, other_thread, 1);
    let att_code = (attached, GetLastError());
    if attached == 0 {
        return (Some(att_code), None);
    }
    BringWindowToTop(target);
    let fg_code = try_foreground(focus);
    AttachThreadInput(our_thread, other_thread, 0);
    (Some(att_code), Some(fg_code))
}

/// Focus ladder. Every rung verifies against
/// GetForegroundWindow and stops at the first success;
/// failure is a dim flash in the caller, never a retry
/// storm. AllowSetForegroundWindow is not a rung: it grants
/// rights to another process, and the target will not call
/// SetForegroundWindow for us. Cancel stays absolute in the
/// core: this only runs on lift, never on key release.
pub fn switch_to(hwnd: usize, alt_trick: bool) -> SwitchReport {
    unsafe {
        let started = GetTickCount64();
        let target = hwnd as HWND;
        let mut codes = Codes::default();
        let mut minimized = false;
        let mut hung_t = false;
        let mut hung_f = false;
        let mut popup = false;
        let mut fg0 = "none";
        let mut focus = target;
        // One exit shape for every rung: codes, rung reached,
        // final foreground relation, elapsed time.
        macro_rules! finish {
            ($ok:expr, $rung:expr) => {{
                let ok = $ok;
                let line = format!(
                    "ok={} rung={} minimized={} hung_t={} hung_f={} popup={} fg0={} restore={} plain={} noop={} noop_fg={} probe_t={} probe_f={} att_fg={} attfg_fg={} att_tg={} atttg_fg={} topmost={} top_fg={} switchto={} alt={} alt_fg={} retry={} fg_match={} ms={}",
                    ok as u8,
                    $rung,
                    minimized as u8,
                    hung_t as u8,
                    hung_f as u8,
                    popup as u8,
                    fg0,
                    code_text(codes.restore),
                    code_text(codes.plain),
                    code_text(codes.noop),
                    code_text(codes.noop_fg),
                    code_text(codes.probe_t),
                    code_text(codes.probe_f),
                    code_text(codes.att_fg),
                    code_text(codes.attfg_fg),
                    code_text(codes.att_tg),
                    code_text(codes.atttg_fg),
                    code_text(codes.topmost),
                    code_text(codes.top_fg),
                    code_text(codes.switchto),
                    code_text(codes.alt),
                    code_text(codes.alt_fg),
                    code_text(codes.retry),
                    fg_match(target, focus),
                    GetTickCount64().saturating_sub(started),
                );
                return SwitchReport { ok, line };
            }};
        }
        if target.is_null() || IsWindow(target) == 0 {
            finish!(false, "invalid");
        }
        // A modal dialog is the real focus target; its owner
        // is disabled while the dialog is up.
        let last_popup = GetLastActivePopup(target);
        focus = if !last_popup.is_null() && last_popup != target && IsWindowVisible(last_popup) != 0
        {
            popup = true;
            last_popup
        } else {
            target
        };
        minimized = IsIconic(target) != 0;
        hung_t = IsHungAppWindow(target) != 0;
        let foreground = GetForegroundWindow();
        hung_f = !foreground.is_null() && IsHungAppWindow(foreground) != 0;
        fg0 = match fg_match(target, focus) {
            "other" => "other",
            "none" => "none",
            _ => "same",
        };
        if minimized {
            // Async restore: a hung minimized app must not
            // freeze the tray, hooks, and overlay with it.
            // Then wait for the restore to actually land
            // before asking for foreground: the old ladder
            // foregrounded a still-minimized window in the
            // same instant and verified 30 ms later, so the
            // restore raced the verify and lost. Waits are
            // budgeted: the hooks live on this thread, and a
            // failed switch must stay well under the
            // low-level hook timeout.
            let ret = ShowWindowAsync(target, SW_RESTORE);
            codes.restore = Some((ret, GetLastError()));
            if !hung_t {
                for _ in 0..6 {
                    if IsIconic(target) == 0 {
                        break;
                    }
                    Sleep(10);
                }
            }
        }
        if fg0 == "same" && !minimized {
            finish!(true, "already");
        }
        // Rung 1: plain call. Works when we happen to hold
        // foreground rights already.
        codes.plain = Some(try_foreground(focus));
        if poll_fg(target, focus, 1) {
            finish!(true, "plain");
        }
        // Rung 2: become the last input sender, ask again.
        codes.noop = Some(send_noop_input());
        codes.noop_fg = Some(try_foreground(focus));
        if poll_fg(target, focus, 1) {
            finish!(true, "noop");
        }
        // Synchronous rungs below wait on other threads, so
        // probe first. A busy target skips straight to the
        // posted alt-tab path; a busy foreground skips only
        // its own attach.
        let (target_responsive, probe_t) = if hung_t {
            (false, None)
        } else {
            responsive(target)
        };
        codes.probe_t = probe_t;
        let foreground = GetForegroundWindow();
        let (foreground_responsive, probe_f) =
            if foreground.is_null() || IsHungAppWindow(foreground) != 0 {
                (false, None)
            } else {
                responsive(foreground)
            };
        codes.probe_f = probe_f;
        // Rung 3: share the foreground thread's input queue.
        if target_responsive && foreground_responsive {
            let mut pid: u32 = 0;
            let thread = GetWindowThreadProcessId(foreground, &mut pid);
            let (att, fg) = attach_attempt(thread, target, focus);
            codes.att_fg = att;
            codes.attfg_fg = fg;
            if fg.is_some() && poll_fg(target, focus, 1) {
                finish!(true, "attach_fg");
            }
        }
        // Rung 4: share the target thread's input queue.
        if target_responsive {
            let mut pid: u32 = 0;
            let thread = GetWindowThreadProcessId(target, &mut pid);
            let (att, fg) = attach_attempt(thread, target, focus);
            codes.att_tg = att;
            codes.atttg_fg = fg;
            if fg.is_some() && poll_fg(target, focus, 1) {
                finish!(true, "attach_tg");
            }
        }
        // Rung 5: topmost toggle raise. Even if keyboard
        // focus is refused, the window comes up where the
        // user can see it; then ask for foreground once
        // more from the top of the Z-order. Skipped when the
        // target is already topmost (toggling would demote
        // it) or hung (synchronous raise can block).
        if target_responsive && GetWindowLongPtrW(target, GWL_EXSTYLE) & WS_EX_TOPMOST == 0 {
            let topmost = -1isize as HWND;
            let notopmost = -2isize as HWND;
            let ret = SetWindowPos(target, topmost, 0, 0, 0, 0, SWP_RAISE);
            codes.topmost = Some((ret, GetLastError()));
            SetWindowPos(target, notopmost, 0, 0, 0, 0, SWP_RAISE);
            BringWindowToTop(target);
            codes.top_fg = Some(try_foreground(focus));
            if poll_fg(target, focus, 1) {
                finish!(true, "topmost");
            }
        }
        // Rung 6: the alt-tab path itself. Restores a
        // minimized window and activates it in one step,
        // which is the exact job here. Called on the tile
        // window, not the popup: alt-tab switches top-level
        // windows and a modal dialog comes with its owner.
        SwitchToThisWindow(target, 1);
        // Returns nothing; 1/0 in the trace means called.
        codes.switchto = Some((1, 0));
        if poll_fg(target, focus, 4) {
            finish!(true, "switchto");
        }
        // Rung 7: Alt tap, only when config opted in.
        if alt_trick {
            codes.alt = Some(send_alt_tap());
            codes.alt_fg = Some(try_foreground(focus));
            if poll_fg(target, focus, 1) {
                finish!(true, "alt");
            }
        }
        // Rung 8: one retry after a beat. Covers a restore
        // or activation that was still in flight through
        // every rung above. One retry, never a storm.
        Sleep(40);
        if IsIconic(target) != 0 {
            ShowWindowAsync(target, SW_RESTORE);
        }
        codes.retry = Some(try_foreground(focus));
        if poll_fg(target, focus, 2) {
            finish!(true, "retry");
        }
        finish!(false, "none")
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
    let mut out = format!(
        "window map: tiles={} current={} minimized={} icons={} title_lens={title_lens:?} app_lens={app_lens:?}\n",
        tiles.len(),
        current,
        minimized,
        icons,
    );
    free_tiles(&mut tiles);
    // Foreground-switch diagnostics: the facts the ladder's
    // first rungs depend on. Relations and timings only, no
    // window identity beyond our own process.
    unsafe {
        let foreground = GetForegroundWindow();
        let mut fg_pid: u32 = 0;
        let fg_thread = if foreground.is_null() {
            0
        } else {
            GetWindowThreadProcessId(foreground, &mut fg_pid)
        };
        let mut lock_timeout: u32 = 0;
        let lock_ok = SystemParametersInfoW(
            SPI_GETFOREGROUNDLOCKTIMEOUT,
            0,
            &mut lock_timeout as *mut u32 as *mut c_void,
            0,
        );
        let mut last_input = LastInputInfo {
            size: std::mem::size_of::<LastInputInfo>() as u32,
            time: 0,
        };
        let input_ok = GetLastInputInfo(&mut last_input);
        let input_age = if input_ok != 0 {
            (GetTickCount64() as u32).wrapping_sub(last_input.time) as i64
        } else {
            -1
        };
        out += &format!(
            "window map fg: present={} own={} thread_eq_ours={} hung={} lock_timeout_ms={} last_input_age_ms={}\n",
            (!foreground.is_null()) as u8,
            (fg_pid != 0 && fg_pid == GetCurrentProcessId()) as u8,
            (fg_thread != 0 && fg_thread == GetCurrentThreadId()) as u8,
            (!foreground.is_null() && IsHungAppWindow(foreground) != 0) as u8,
            if lock_ok != 0 {
                lock_timeout as i64
            } else {
                -1
            },
            input_age,
        );
    }
    out
}
