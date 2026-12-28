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
//!
//! Center tap: the worker retains the exact session object
//! the row is displaying, so a tap controls what Abel sees,
//! never a re-picked session. Play and pause are explicit
//! (TryPlayAsync / TryPauseAsync from the displayed status),
//! never TryTogglePlayPauseAsync, and there is no media-key
//! fallback: a timed-out command is cancelled and reported,
//! not retried through another path that could double-fire.
//! After a command the worker re-samples at about 150, 400,
//! and 900 ms so the optimistic glyph reconciles with what
//! the player actually did. A new command or a release
//! interrupts that schedule immediately.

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
use nopilot::now_playing::{pick_session, MediaAction, PlaybackStatus, SessionInfo, Snapshot};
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
    fn K32GetProcessMemoryInfo(process: *mut c_void, counters: *mut c_void, cb: u32) -> i32;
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
    /// Explicit play or pause on the displayed session. The
    /// generation must match the latest sample, so a tap from
    /// a previous arm can never act on a new arm's session.
    Transport {
        generation: u64,
        /// Tap sequence, echoed in replies so a late failure
        /// from an earlier tap cannot revert a newer tap's
        /// optimistic glyph.
        seq: u64,
        action: MediaAction,
    },
    /// Release session objects; worker stays parked.
    Release,
    Shutdown,
}

pub struct Reply {
    pub generation: u64,
    /// Tap sequence this reply belongs to; 0 for plain samples.
    pub seq: u64,
    /// Fresh snapshot, or None for a bare command result.
    pub snapshot: Option<Snapshot>,
    /// Error text for the log only; a static string, never
    /// contains titles or artist names.
    pub error: Option<&'static str>,
    /// The transport command failed: caller reverts the
    /// optimistic glyph and flashes dim.
    pub command_failed: bool,
    /// Last refresh after a command (or a plain arm sample):
    /// this snapshot is truth and replaces the glyph.
    pub final_refresh: bool,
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

    /// Queue an explicit play/pause. Returns immediately; the
    /// hook and UI threads never wait on WinRT.
    pub fn transport(&self, generation: u64, seq: u64, action: MediaAction) {
        let _ = self.commands.send(Command::Transport {
            generation,
            seq,
            action,
        });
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
    // The session object behind the row right now. Retained
    // while armed so a tap controls the displayed session;
    // released on disarm with the manager.
    let mut displayed: Option<Com> = None;
    // Source app id of the displayed session, and the sticky
    // session controls stick to: most recently playing or last
    // controlled by us. Memory only, never disk, and it
    // survives Release so pause on one arm and play on the
    // next still round-trip the same app. Without it, pausing
    // YouTube flipped the row to a paused Spotify and the
    // next tap started Spotify.
    let mut displayed_source: Option<String> = None;
    let mut sticky: Option<String> = None;
    let mut generation: u64 = 0;
    let send = |reply: Reply| {
        let _ = replies.send(reply);
        if notify_hwnd != 0 {
            unsafe {
                PostMessageW(notify_hwnd as *mut c_void, WM_MEDIA_SNAPSHOT, 0, 0);
            }
        }
    };
    // A command that interrupts a refresh schedule is handled
    // next, ahead of anything queued behind it.
    let mut next: Option<Command> = None;
    'outer: loop {
        let cmd = match next.take() {
            Some(cmd) => cmd,
            None => match commands.recv() {
                Ok(cmd) => cmd,
                Err(_) => break,
            },
        };
        match cmd {
            Command::Sample {
                generation: sample_generation,
            } => {
                generation = sample_generation;
                let (snapshot, error) = sample(
                    &mut manager,
                    &mut displayed,
                    &mut displayed_source,
                    &mut sticky,
                    init_hr,
                );
                send(Reply {
                    generation,
                    seq: 0,
                    snapshot: Some(snapshot),
                    error,
                    command_failed: false,
                    final_refresh: true,
                });
            }
            Command::Transport {
                generation: tap_generation,
                seq,
                action,
            } => {
                let result = transport(&displayed, generation, tap_generation, action, init_hr);
                if result.is_ok() {
                    if let Some(src) = &displayed_source {
                        if !src.is_empty() {
                            sticky = Some(src.clone());
                        }
                    }
                }
                send(Reply {
                    generation: tap_generation,
                    seq,
                    snapshot: None,
                    error: result.err(),
                    command_failed: result.is_err(),
                    final_refresh: false,
                });
                // Reconcile the optimistic glyph with reality.
                // Players lag, so sample three times; any new
                // command (a fast second tap, release on
                // disarm) interrupts the wait at once.
                let started = Instant::now();
                for (i, at_ms) in [150u64, 400, 900].into_iter().enumerate() {
                    // A sample can overrun the next deadline;
                    // still let a queued command interrupt.
                    match commands.try_recv() {
                        Ok(cmd) => {
                            next = Some(cmd);
                            continue 'outer;
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            break 'outer;
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    }
                    let deadline = started + Duration::from_millis(at_ms);
                    let wait = deadline.saturating_duration_since(Instant::now());
                    if !wait.is_zero() {
                        match commands.recv_timeout(wait) {
                            Ok(cmd) => {
                                next = Some(cmd);
                                continue 'outer;
                            }
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                                break 'outer;
                            }
                        }
                    }
                    let (snapshot, error) = sample(
                        &mut manager,
                        &mut displayed,
                        &mut displayed_source,
                        &mut sticky,
                        init_hr,
                    );
                    send(Reply {
                        generation: tap_generation,
                        seq,
                        snapshot: Some(snapshot),
                        error,
                        command_failed: false,
                        final_refresh: i == 2,
                    });
                }
            }
            Command::Release => {
                manager = None;
                displayed = None;
                displayed_source = None;
                // sticky deliberately survives: it is one app
                // id string in memory, and it is what makes
                // pause/play round-trip across arms.
                generation = 0;
            }
            Command::Shutdown => break,
        }
    }
    drop(displayed);
    drop(manager);
    if init_hr >= 0 {
        unsafe { RoUninitialize() };
    }
}

/// Explicit play/pause on the displayed session. No toggle,
/// no media-key fallback, no retry: on timeout the async op
/// is cancelled and the failure reported, and because the
/// direction is explicit a late-landing op still cannot flip
/// playback back.
fn transport(
    displayed: &Option<Com>,
    current_generation: u64,
    tap_generation: u64,
    action: MediaAction,
    init_hr: HRESULT,
) -> Result<(), &'static str> {
    if init_hr < 0 {
        return Err("RoInitialize failed");
    }
    if tap_generation == 0 || tap_generation != current_generation {
        return Err("stale media generation");
    }
    let session = displayed.as_ref().ok_or("no displayed session")?;
    let vt = session.vtbl::<IGlobalSystemMediaTransportControlsSession_Vtbl>();
    let mut op = null_mut();
    let hr = unsafe {
        match action {
            MediaAction::Play => (vt.TryPlayAsync)(session.0, &mut op),
            MediaAction::Pause => (vt.TryPauseAsync)(session.0, &mut op),
            MediaAction::Next => (vt.TrySkipNextAsync)(session.0, &mut op),
            MediaAction::Previous => (vt.TrySkipPreviousAsync)(session.0, &mut op),
        }
    };
    if hr < 0 || op.is_null() {
        return Err(match action {
            MediaAction::Play => "TryPlayAsync failed",
            MediaAction::Pause => "TryPauseAsync failed",
            MediaAction::Next => "TrySkipNextAsync failed",
            MediaAction::Previous => "TrySkipPreviousAsync failed",
        });
    }
    // Commands get a longer cap than reads; a hung player must
    // not wedge the worker, and the caller never waits at all.
    if await_op_bool(&Com(op), 1000)? {
        Ok(())
    } else {
        Err("transport refused")
    }
}

/// Read every session, pick per core rules, and retain the
/// picked session object as the displayed one a tap will
/// control. On any error the manager is dropped so the next
/// arm rebuilds it.
fn sample(
    manager: &mut Option<Com>,
    displayed: &mut Option<Com>,
    displayed_source: &mut Option<String>,
    sticky: &mut Option<String>,
    init_hr: HRESULT,
) -> (Snapshot, Option<&'static str>) {
    if init_hr < 0 {
        *displayed = None;
        *displayed_source = None;
        return (Snapshot::default(), Some("RoInitialize failed"));
    }
    if manager.is_none() {
        match request_manager() {
            Ok(m) => *manager = Some(m),
            Err(e) => {
                *displayed = None;
                *displayed_source = None;
                return (Snapshot::default(), Some(e));
            }
        }
    }
    let mgr = manager.as_ref().expect("manager just set");
    match read_sessions(mgr) {
        Ok(pairs) => {
            let infos: Vec<SessionInfo> = pairs.iter().map(|(_, info)| info.clone()).collect();
            let picked = pick_session(&infos, sticky.as_deref());
            *displayed = picked.map(|i| pairs[i].0.add_ref());
            *displayed_source = picked.map(|i| infos[i].source.clone());
            // A playing pick becomes the sticky session, so a
            // later pause (ours or theirs) keeps the row and
            // the controls on the app that was just playing.
            if let Some(i) = picked {
                if infos[i].status == PlaybackStatus::Playing && !infos[i].source.is_empty() {
                    *sticky = Some(infos[i].source.clone());
                }
            }
            (Snapshot::from_sessions(&infos, sticky.as_deref()), None)
        }
        Err(e) => {
            *manager = None;
            *displayed = None;
            *displayed_source = None;
            (Snapshot::default(), Some(e))
        }
    }
}

fn read_sessions(mgr: &Com) -> Result<Vec<(Com, SessionInfo)>, &'static str> {
    let sessions = all_sessions(mgr);
    let current_ptr = current_session(mgr).map(|c| c.0);
    let mut out = Vec::with_capacity(sessions.len());
    for session in sessions {
        // One broken session must not blank the row: skip it.
        if let Ok(info) = session_info(&session, current_ptr == Some(session.0)) {
            out.push((session, info));
        }
    }
    Ok(out)
}

struct Com(*mut c_void);
impl Com {
    fn vtbl<T>(&self) -> &T {
        unsafe { &**(self.0 as *const *const T) }
    }
    /// Second owning reference to the same object, so the
    /// displayed session can outlive the sample that found it.
    fn add_ref(&self) -> Com {
        unsafe {
            (self.vtbl::<IUnknown_Vtbl>().AddRef)(self.0);
        }
        Com(self.0)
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
fn await_status(op: &Com, cap_ms: u64) -> Result<(), &'static str> {
    let info = op.qi(&IID_IAsyncInfo).ok_or("no IAsyncInfo")?;
    let start = Instant::now();
    loop {
        let mut status = AsyncStatus::Started;
        let hr = unsafe { (info.vtbl::<IAsyncInfo_Vtbl>().Status)(info.0, &mut status) };
        if hr < 0 {
            return Err("IAsyncInfo.Status failed");
        }
        match status {
            AsyncStatus::Completed => return Ok(()),
            AsyncStatus::Error => {
                let mut code = 0;
                unsafe {
                    (info.vtbl::<IAsyncInfo_Vtbl>().ErrorCode)(info.0, &mut code);
                }
                return Err("async error");
            }
            AsyncStatus::Canceled => return Err("async canceled"),
            _ => {
                if start.elapsed() > Duration::from_millis(cap_ms) {
                    unsafe {
                        (info.vtbl::<IAsyncInfo_Vtbl>().Cancel)(info.0);
                    }
                    return Err("async timeout");
                }
                unsafe { Sleep(1) };
            }
        }
    }
}

/// Await an operation whose result is a WinRT object.
fn await_op(op: &Com, cap_ms: u64) -> Result<Com, &'static str> {
    await_status(op, cap_ms)?;
    let mut out = null_mut();
    let hr = unsafe { (op.vtbl::<IAsyncOperation_Vtbl>().GetResults)(op.0, &mut out) };
    if hr < 0 {
        return Err("GetResults failed");
    }
    Ok(Com(out))
}

/// Await an operation whose result is a WinRT boolean
/// (TryPlayAsync / TryPauseAsync). The generated vtable slot
/// is flattened to a pointer result; the real ABI writes one
/// boolean byte, so the result slot is a u8 compared against
/// zero, never a Com that would Release a 0/1 "pointer" on
/// drop and never a Rust bool a nonconforming provider could
/// fill with an invalid byte.
fn await_op_bool(op: &Com, cap_ms: u64) -> Result<bool, &'static str> {
    await_status(op, cap_ms)?;
    let mut out: u8 = 0;
    let hr = unsafe {
        (op.vtbl::<IAsyncOperation_Vtbl>().GetResults)(
            op.0,
            &mut out as *mut u8 as *mut *mut c_void,
        )
    };
    if hr < 0 {
        return Err("GetResults failed");
    }
    Ok(out != 0)
}

fn request_manager() -> Result<Com, &'static str> {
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
            return Err("RoGetActivationFactory failed");
        }
        let factory = Com(factory);
        let mut op = null_mut();
        let hr = (factory
            .vtbl::<IGlobalSystemMediaTransportControlsSessionManagerStatics_Vtbl>()
            .RequestAsync)(factory.0, &mut op);
        if hr < 0 || op.is_null() {
            return Err("RequestAsync failed");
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

fn session_info(session: &Com, is_current: bool) -> Result<SessionInfo, &'static str> {
    unsafe {
        let vt = session.vtbl::<IGlobalSystemMediaTransportControlsSession_Vtbl>();
        let mut src: HSTRING = null_mut();
        (vt.SourceAppUserModelId)(session.0, &mut src);
        let source = take_hstring(src);

        let mut op = null_mut();
        let hr = (vt.TryGetMediaPropertiesAsync)(session.0, &mut op);
        if hr < 0 || op.is_null() {
            return Err("TryGetMediaPropertiesAsync failed");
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
            return Err("GetPlaybackInfo failed");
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
        // Controls gate the flicks: browser sessions report
        // next/previous disabled, and the row must know before
        // a flick fires. Bool out-params are one byte in the
        // WinRT ABI; read them as u8, never Rust bool.
        let mut controls_ptr = null_mut();
        if (ivt.Controls)(info.0, &mut controls_ptr) >= 0 && !controls_ptr.is_null() {
            let controls = Com(controls_ptr);
            let cvt =
                controls.vtbl::<IGlobalSystemMediaTransportControlsSessionPlaybackControls_Vtbl>();
            let mut next: u8 = 0;
            if (cvt.IsNextEnabled)(controls.0, &mut next as *mut u8 as *mut bool) >= 0 {
                info_out.next_enabled = next != 0;
            }
            let mut prev: u8 = 0;
            if (cvt.IsPreviousEnabled)(controls.0, &mut prev as *mut u8 as *mut bool) >= 0 {
                info_out.prev_enabled = prev != 0;
            }
        }
        Ok(info_out)
    }
}

// ---------- memory counters for self-test ----------

#[repr(C)]
#[derive(Default)]
struct MemCountersEx2 {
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
    private_working_set_size: usize,
    shared_commit_usage: usize,
}

/// (private_usage, private_working_set, working_set) bytes via
/// PROCESS_MEMORY_COUNTERS_EX2. Private working set is the
/// Task Manager number; private usage is the growth signal.
pub fn memory_counters() -> (usize, usize, usize) {
    unsafe {
        let mut c = MemCountersEx2 {
            cb: std::mem::size_of::<MemCountersEx2>() as u32,
            ..Default::default()
        };
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut c as *mut MemCountersEx2 as *mut c_void,
            c.cb,
        );
        (
            c.private_usage,
            c.private_working_set_size,
            c.working_set_size,
        )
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
            let empty = Snapshot::default();
            let snap = reply.snapshot.as_ref().unwrap_or(&empty);
            out += &format!(
                "now playing: sessions={} status={:?} source={:?} title_len={} artist_len={} next={} prev={} sample_ms={ms:.1} error={:?}\n",
                snap.session_count,
                snap.status.map(|s| s.name()),
                snap.source_label,
                snap.title.chars().count(),
                snap.artist.chars().count(),
                snap.next_enabled,
                snap.prev_enabled,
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
