//! Now-playing media worker (Windows only).
//!
//! One MTA thread owns every GSMTC call. The UI/hook threads
//! never block on WinRT: they send commands in and receive
//! plain snapshots out, so this module can move behind a pipe
//! into a helper process later without changing callers.
//!
//! Lifecycle: spawned lazily on first arm, sampled on arm,
//! session objects released on disarm, worker parks. No
//! polling while disarmed, no timer, no artwork, no cache.
//! Every failure becomes a dim nothing-playing snapshot; the
//! sliders never depend on this module. Track titles and
//! artist names never reach logs or self-test output.

mod bindings;
use bindings::{
    AsyncStatus, IAsyncInfo_Vtbl, IAsyncOperation_Vtbl,
    IGlobalSystemMediaTransportControlsSessionManagerStatics_Vtbl,
    IGlobalSystemMediaTransportControlsSessionManager_Vtbl,
    IGlobalSystemMediaTransportControlsSessionMediaProperties_Vtbl,
    IGlobalSystemMediaTransportControlsSessionPlaybackControls_Vtbl,
    IGlobalSystemMediaTransportControlsSessionPlaybackInfo_Vtbl,
    IGlobalSystemMediaTransportControlsSession_Vtbl, IID_IAsyncInfo,
    IID_IGlobalSystemMediaTransportControlsSessionManagerStatics, IUnknown_Vtbl, IVectorView_Vtbl,
    PlaybackStatus as PlaybackStatusRaw, GUID, HRESULT, HSTRING,
};
use nopilot::now_playing::{PlaybackStatus, SessionInfo, Snapshot};
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

#[link(name = "runtimeobject")]
extern "system" {
    fn RoInitialize(init_type: i32) -> HRESULT;
    fn RoUninitialize();
    fn RoGetActivationFactory(
        class_id: HSTRING,
        iid: *const GUID,
        factory: *mut *mut c_void,
    ) -> HRESULT;
    fn WindowsCreateString(src: *const u16, len: u32, out: *mut HSTRING) -> HRESULT;
    fn WindowsGetStringRawBuffer(s: HSTRING, len: *mut u32) -> *const u16;
    fn WindowsDeleteString(s: HSTRING) -> HRESULT;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn K32GetProcessMemoryInfo(process: *mut c_void, counters: *mut MemCounters, cb: u32) -> i32;
    fn K32QueryWorkingSetEx(process: *mut c_void, info: *mut WsExInfo, cb: u32) -> i32;
    fn VirtualQuery(addr: *const c_void, info: *mut MemBasicInfo, len: usize) -> usize;
    fn Sleep(ms: u32);
    fn PostMessageW(hwnd: *mut c_void, msg: u32, w: usize, l: isize) -> i32;
}

/// Posted to the main window when a fresh snapshot is ready.
/// Keep in sync with windows.rs WM_MEDIA_SNAPSHOT.
pub const WM_MEDIA_SNAPSHOT: u32 = 0x8000 + 5;

pub enum Command {
    /// Sample now; generation tags the reply so stale snapshots
    /// from a previous arm are dropped by the caller.
    Sample {
        generation: u64,
    },
    /// Release session objects; worker stays parked.
    Release,
    Shutdown,
}

pub struct Reply {
    pub generation: u64,
    pub snapshot: Snapshot,
    /// Error text for the log only; never contains titles.
    pub error: Option<String>,
}

pub struct MediaWorker {
    commands: Sender<Command>,
    pub replies: Receiver<Reply>,
}

impl MediaWorker {
    /// Spawn the worker. `notify_hwnd` gets WM_MEDIA_SNAPSHOT
    /// after each sample; pass null to poll `replies` instead
    /// (self-test).
    pub fn spawn(notify_hwnd: usize) -> Self {
        let (cmd_tx, cmd_rx) = channel::<Command>();
        let (reply_tx, reply_rx) = channel::<Reply>();
        std::thread::Builder::new()
            .name("nopilot-media".into())
            .spawn(move || worker_loop(cmd_rx, reply_tx, notify_hwnd))
            .ok();
        Self {
            commands: cmd_tx,
            replies: reply_rx,
        }
    }

    pub fn sample(&self, generation: u64) {
        let _ = self.commands.send(Command::Sample { generation });
    }

    pub fn release(&self) {
        let _ = self.commands.send(Command::Release);
    }

    pub fn shutdown(&self) {
        let _ = self.commands.send(Command::Shutdown);
    }
}

fn worker_loop(commands: Receiver<Command>, replies: Sender<Reply>, notify_hwnd: usize) {
    // RO_INIT_MULTITHREADED. Failure is not fatal: samples just
    // return the dim snapshot with an error for the log.
    let init_hr = unsafe { RoInitialize(1) };
    let mut manager: Option<Com> = None;
    while let Ok(cmd) = commands.recv() {
        match cmd {
            Command::Sample { generation } => {
                let (snapshot, error) = if init_hr < 0 {
                    (
                        Snapshot::default(),
                        Some(format!("RoInitialize hr=0x{init_hr:08x}")),
                    )
                } else {
                    sample(&mut manager)
                };
                let _ = replies.send(Reply {
                    generation,
                    snapshot,
                    error,
                });
                if notify_hwnd != 0 {
                    unsafe {
                        PostMessageW(notify_hwnd as *mut c_void, WM_MEDIA_SNAPSHOT, 0, 0);
                    }
                }
            }
            Command::Release => {
                manager = None;
            }
            Command::Shutdown => break,
        }
    }
    drop(manager);
    if init_hr >= 0 {
        unsafe { RoUninitialize() };
    }
}

/// Read every session, pick per core rules. On any error the
/// manager is dropped so the next arm rebuilds it.
fn sample(manager: &mut Option<Com>) -> (Snapshot, Option<String>) {
    if manager.is_none() {
        match request_manager() {
            Ok(m) => *manager = Some(m),
            Err(e) => return (Snapshot::default(), Some(e)),
        }
    }
    let mgr = manager.as_ref().expect("manager just set");
    match read_sessions(mgr) {
        Ok(sessions) => (Snapshot::from_sessions(&sessions), None),
        Err(e) => {
            *manager = None;
            (Snapshot::default(), Some(e))
        }
    }
}

fn read_sessions(mgr: &Com) -> Result<Vec<SessionInfo>, String> {
    let sessions = all_sessions(mgr);
    let current_ptr = current_session(mgr).map(|c| c.0);
    let mut out = Vec::with_capacity(sessions.len());
    for session in &sessions {
        // One broken session must not blank the row: skip it.
        if let Ok(info) = session_info(session, current_ptr == Some(session.0)) {
            out.push(info);
        }
    }
    Ok(out)
}

struct Com(*mut c_void);
impl Com {
    fn vtbl<T>(&self) -> &T {
        unsafe { &**(self.0 as *const *const T) }
    }
    fn qi(&self, iid: &GUID) -> Option<Com> {
        unsafe {
            let vt = self.vtbl::<IUnknown_Vtbl>();
            let mut out = null_mut();
            if (vt.QueryInterface)(self.0, iid, &mut out) >= 0 && !out.is_null() {
                Some(Com(out))
            } else {
                None
            }
        }
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                (self.vtbl::<IUnknown_Vtbl>().Release)(self.0);
            }
        }
    }
}

fn hstring(s: &str) -> HSTRING {
    let wide: Vec<u16> = s.encode_utf16().collect();
    let mut out: HSTRING = null_mut();
    unsafe {
        WindowsCreateString(wide.as_ptr(), wide.len() as u32, &mut out);
    }
    out
}

fn take_hstring(s: HSTRING) -> String {
    if s.is_null() {
        return String::new();
    }
    unsafe {
        let mut len = 0u32;
        let buf = WindowsGetStringRawBuffer(s, &mut len);
        let text = if buf.is_null() {
            String::new()
        } else {
            String::from_utf16_lossy(std::slice::from_raw_parts(buf, len as usize))
        };
        WindowsDeleteString(s);
        text
    }
}

/// Wait for an IAsyncOperation with a hard cap; cancel on
/// timeout so a hung player cannot wedge the worker.
fn await_op(op: &Com, cap_ms: u64) -> Result<Com, String> {
    let info = op.qi(&IID_IAsyncInfo).ok_or("no IAsyncInfo")?;
    let start = Instant::now();
    loop {
        let mut status = AsyncStatus::Started;
        let hr = unsafe { (info.vtbl::<IAsyncInfo_Vtbl>().Status)(info.0, &mut status) };
        if hr < 0 {
            return Err(format!("IAsyncInfo.Status hr=0x{hr:08x}"));
        }
        match status {
            AsyncStatus::Completed => break,
            AsyncStatus::Error => {
                let mut code = 0;
                unsafe {
                    (info.vtbl::<IAsyncInfo_Vtbl>().ErrorCode)(info.0, &mut code);
                }
                return Err(format!("async error hr=0x{code:08x}"));
            }
            AsyncStatus::Canceled => return Err("async canceled".into()),
            _ => {
                if start.elapsed() > Duration::from_millis(cap_ms) {
                    unsafe {
                        (info.vtbl::<IAsyncInfo_Vtbl>().Cancel)(info.0);
                    }
                    return Err(format!("async timeout after {cap_ms}ms"));
                }
                unsafe { Sleep(1) };
            }
        }
    }
    let mut out = null_mut();
    let hr = unsafe { (op.vtbl::<IAsyncOperation_Vtbl>().GetResults)(op.0, &mut out) };
    if hr < 0 {
        return Err(format!("GetResults hr=0x{hr:08x}"));
    }
    Ok(Com(out))
}

fn request_manager() -> Result<Com, String> {
    unsafe {
        let name =
            hstring("Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager");
        let mut factory = null_mut();
        let hr = RoGetActivationFactory(
            name,
            &IID_IGlobalSystemMediaTransportControlsSessionManagerStatics,
            &mut factory,
        );
        WindowsDeleteString(name);
        if hr < 0 || factory.is_null() {
            return Err(format!("RoGetActivationFactory hr=0x{hr:08x}"));
        }
        let factory = Com(factory);
        let mut op = null_mut();
        let hr = (factory
            .vtbl::<IGlobalSystemMediaTransportControlsSessionManagerStatics_Vtbl>()
            .RequestAsync)(factory.0, &mut op);
        if hr < 0 || op.is_null() {
            return Err(format!("RequestAsync hr=0x{hr:08x}"));
        }
        await_op(&Com(op), 400)
    }
}

fn all_sessions(mgr: &Com) -> Vec<Com> {
    unsafe {
        let vt = mgr.vtbl::<IGlobalSystemMediaTransportControlsSessionManager_Vtbl>();
        let mut view_ptr = null_mut();
        if (vt.GetSessions)(mgr.0, &mut view_ptr) < 0 || view_ptr.is_null() {
            return Vec::new();
        }
        let view = Com(view_ptr);
        let vvt = view.vtbl::<IVectorView_Vtbl>();
        let mut size = 0u32;
        (vvt.Size)(view.0, &mut size);
        let mut out = Vec::new();
        for i in 0..size.min(32) {
            let mut s = null_mut();
            if (vvt.GetAt)(view.0, i, &mut s) >= 0 && !s.is_null() {
                out.push(Com(s));
            }
        }
        out
    }
}

fn current_session(mgr: &Com) -> Option<Com> {
    unsafe {
        let vt = mgr.vtbl::<IGlobalSystemMediaTransportControlsSessionManager_Vtbl>();
        let mut s = null_mut();
        if (vt.GetCurrentSession)(mgr.0, &mut s) >= 0 && !s.is_null() {
            Some(Com(s))
        } else {
            None
        }
    }
}

fn session_info(session: &Com, is_current: bool) -> Result<SessionInfo, String> {
    unsafe {
        let vt = session.vtbl::<IGlobalSystemMediaTransportControlsSession_Vtbl>();
        let mut src: HSTRING = null_mut();
        (vt.SourceAppUserModelId)(session.0, &mut src);
        let source = take_hstring(src);

        let mut op = null_mut();
        let hr = (vt.TryGetMediaPropertiesAsync)(session.0, &mut op);
        if hr < 0 || op.is_null() {
            return Err(format!("TryGetMediaPropertiesAsync hr=0x{hr:08x}"));
        }
        let props = await_op(&Com(op), 400)?;
        let pvt = props.vtbl::<IGlobalSystemMediaTransportControlsSessionMediaProperties_Vtbl>();
        let mut title_h: HSTRING = null_mut();
        (pvt.Title)(props.0, &mut title_h);
        let title = take_hstring(title_h);
        let mut artist_h: HSTRING = null_mut();
        (pvt.Artist)(props.0, &mut artist_h);
        let artist = take_hstring(artist_h);

        let mut info_ptr = null_mut();
        let hr = (vt.GetPlaybackInfo)(session.0, &mut info_ptr);
        if hr < 0 || info_ptr.is_null() {
            return Err(format!("GetPlaybackInfo hr=0x{hr:08x}"));
        }
        let info = Com(info_ptr);
        let ivt = info.vtbl::<IGlobalSystemMediaTransportControlsSessionPlaybackInfo_Vtbl>();
        let mut status = PlaybackStatusRaw::Closed;
        (ivt.PlaybackStatus)(info.0, &mut status);
        let mut info_out = SessionInfo::new(
            &source,
            &title,
            &artist,
            PlaybackStatus::from_raw(status.0),
            is_current,
        );
        let mut controls_ptr = null_mut();
        (ivt.Controls)(info.0, &mut controls_ptr);
        if !controls_ptr.is_null() {
            let controls = Com(controls_ptr);
            let cvt =
                controls.vtbl::<IGlobalSystemMediaTransportControlsSessionPlaybackControls_Vtbl>();
            (cvt.IsNextEnabled)(controls.0, &mut info_out.next_enabled);
            (cvt.IsPreviousEnabled)(controls.0, &mut info_out.prev_enabled);
            (cvt.IsPlayPauseToggleEnabled)(controls.0, &mut info_out.toggle_enabled);
        }
        Ok(info_out)
    }
}

// ---------- memory counters for self-test ----------

#[repr(C)]
#[derive(Default)]
struct MemCounters {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_usage: usize,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WsExInfo {
    virtual_address: *mut c_void,
    attributes: usize,
}
#[repr(C)]
#[derive(Default)]
struct MemBasicInfo {
    base_address: *mut c_void,
    allocation_base: *mut c_void,
    allocation_protect: u32,
    partition_id: u16,
    region_size: usize,
    state: u32,
    protect: u32,
    typ: u32,
}

/// (private_usage, private_working_set, working_set) bytes.
/// Private working set is the Task Manager number; private
/// usage is the growth/leak signal. Method proven in bake-off.
pub fn memory_counters() -> (usize, usize, usize) {
    unsafe {
        let mut c = MemCounters::default();
        c.cb = std::mem::size_of::<MemCounters>() as u32;
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb);
        let mut private_pages: usize = 0;
        let mut addr: usize = 0x10000;
        loop {
            let mut mbi = MemBasicInfo::default();
            let got = VirtualQuery(
                addr as *const c_void,
                &mut mbi,
                std::mem::size_of::<MemBasicInfo>(),
            );
            if got == 0 {
                break;
            }
            let base = mbi.base_address as usize;
            let size = mbi.region_size;
            if mbi.state == 0x1000 && size > 0 {
                let pages = size / 4096;
                let mut done = 0usize;
                while done < pages {
                    let chunk = (pages - done).min(1024);
                    let mut infos = vec![WsExInfo::default(); chunk];
                    for (i, info) in infos.iter_mut().enumerate() {
                        info.virtual_address = (base + (done + i) * 4096) as *mut c_void;
                    }
                    let cb = (chunk * std::mem::size_of::<WsExInfo>()) as u32;
                    if K32QueryWorkingSetEx(GetCurrentProcess(), infos.as_mut_ptr(), cb) != 0 {
                        for info in &infos {
                            let valid = info.attributes & 1 != 0;
                            let shared = (info.attributes >> 15) & 1 != 0;
                            if valid && !shared {
                                private_pages += 1;
                            }
                        }
                    }
                    done += chunk;
                }
            }
            addr = base + size;
            if addr <= base || addr > 0x7FFF_FFFF_FFFF {
                break;
            }
        }
        (c.private_usage, private_pages * 4096, c.working_set_size)
    }
}

/// Self-test lines: session facts as lengths/enums only, plus
/// memory idle -> armed (sampled) -> after release. Never
/// prints title or artist text.
pub fn selftest_lines() -> String {
    let mut out = String::new();
    let (pu0, ws0, _) = memory_counters();
    out += &format!("now playing memory idle: private_usage={pu0} private_ws={ws0}\n");
    let worker = MediaWorker::spawn(0);
    let t = Instant::now();
    worker.sample(1);
    match worker.replies.recv_timeout(Duration::from_secs(5)) {
        Ok(reply) => {
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            let snap = &reply.snapshot;
            out += &format!(
                "now playing: sessions={} status={:?} source={:?} title_len={} artist_len={} sample_ms={ms:.1} error={:?}\n",
                snap.session_count,
                snap.status.map(|s| s.name()),
                snap.source_label,
                snap.title.chars().count(),
                snap.artist.chars().count(),
                reply.error,
            );
        }
        Err(_) => out += "now playing: sample timed out after 5s\n",
    }
    let (pu1, ws1, _) = memory_counters();
    out += &format!("now playing memory armed: private_usage={pu1} private_ws={ws1}\n");
    worker.release();
    std::thread::sleep(Duration::from_millis(500));
    let (pu2, ws2, _) = memory_counters();
    out += &format!(
        "now playing memory after disarm: private_usage={pu2} private_ws={ws2} retained_delta private_usage={} private_ws={}\n",
        pu2 as i64 - pu0 as i64,
        ws2 as i64 - ws0 as i64,
    );
    worker.shutdown();
    out
}
