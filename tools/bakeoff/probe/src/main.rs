//! Now-playing bake-off probe. Zero dependencies, raw FFI over generated
//! vtables (see bindings.rs). Never ships; proves GSMTC read/control,
//! latency, and retained RAM on the real device.
//!
//! Usage:
//!   probe read [--repeat N]     list sessions, picked session, timings, RAM
//!   probe cmd play|pause|next|prev
//!   probe bench                 warm read timings + tap-to-status timings
//!   probe helper                same as read, in a child process

mod bindings;
use bindings::*;
use std::ffi::c_void;
use std::ptr::null_mut;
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
}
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
    // PSAPI_WORKING_SET_EX_BLOCK bitfield in one usize:
    // bit0 Valid, bits1-3 ShareCount, bits4-14 Win32Protection,
    // bit15 Shared, bits16-21 Node, bit22 Locked, bit23 LargePage, bit24 Bad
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

fn mem(label: &str) -> (usize, usize) {
    unsafe {
        let mut c = MemCounters::default();
        c.cb = std::mem::size_of::<MemCounters>() as u32;
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb);
        // Private working set: walk committed regions, query pages in
        // chunks, count Valid && !Shared pages.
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
            if mbi.state == 0x1000 /* MEM_COMMIT */ && size > 0 {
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
        let private_ws = private_pages * 4096;
        println!(
            "mem {label}: private_usage={} private_ws={} working_set={}",
            c.private_usage, private_ws, c.working_set_size
        );
        (c.private_usage, private_ws)
    }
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
fn hstring_to_string(s: HSTRING) -> String {
    if s.is_null() {
        return String::new();
    }
    unsafe {
        let mut len = 0u32;
        let buf = WindowsGetStringRawBuffer(s, &mut len);
        if buf.is_null() {
            return String::new();
        }
        let slice = std::slice::from_raw_parts(buf, len as usize);
        String::from_utf16_lossy(slice)
    }
}

/// Wait for an IAsyncOperation, return GetResults object pointer.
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
                unsafe {
                    Sleep(1);
                }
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
/// Wait for IAsyncOperation<bool>, return the bool.
fn await_bool(op: &Com, cap_ms: u64) -> Result<bool, String> {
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
            AsyncStatus::Error => return Err("async error".into()),
            AsyncStatus::Canceled => return Err("async canceled".into()),
            _ => {
                if start.elapsed() > Duration::from_millis(cap_ms) {
                    unsafe {
                        (info.vtbl::<IAsyncInfo_Vtbl>().Cancel)(info.0);
                    }
                    return Err(format!("async timeout after {cap_ms}ms"));
                }
                unsafe {
                    Sleep(1);
                }
            }
        }
    }
    let mut out = false;
    let hr = unsafe {
        (op.vtbl::<IAsyncOperation_Vtbl>().GetResults)(
            op.0,
            &mut out as *mut bool as *mut *mut c_void,
        )
    };
    if hr < 0 {
        return Err(format!("GetResults hr=0x{hr:08x}"));
    }
    Ok(out)
}

fn manager() -> Result<Com, String> {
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

#[derive(Debug, Clone)]
struct Snapshot {
    source: String,
    title: String,
    artist: String,
    status: i32,
    next_enabled: bool,
    prev_enabled: bool,
    toggle_enabled: bool,
}

fn session_snapshot(session: &Com) -> Result<Snapshot, String> {
    unsafe {
        let vt = session.vtbl::<IGlobalSystemMediaTransportControlsSession_Vtbl>();
        let mut src: HSTRING = null_mut();
        (vt.SourceAppUserModelId)(session.0, &mut src);
        let source = hstring_to_string(src);
        if !src.is_null() {
            WindowsDeleteString(src);
        }

        let mut op = null_mut();
        let hr = (vt.TryGetMediaPropertiesAsync)(session.0, &mut op);
        if hr < 0 || op.is_null() {
            return Err(format!("TryGetMediaPropertiesAsync hr=0x{hr:08x}"));
        }
        let props = await_op(&Com(op), 400)?;
        let pvt = props.vtbl::<IGlobalSystemMediaTransportControlsSessionMediaProperties_Vtbl>();
        let mut title_h: HSTRING = null_mut();
        (pvt.Title)(props.0, &mut title_h);
        let title = hstring_to_string(title_h);
        if !title_h.is_null() {
            WindowsDeleteString(title_h);
        }
        let mut artist_h: HSTRING = null_mut();
        (pvt.Artist)(props.0, &mut artist_h);
        let artist = hstring_to_string(artist_h);
        if !artist_h.is_null() {
            WindowsDeleteString(artist_h);
        }

        let mut info_ptr = null_mut();
        let hr = (vt.GetPlaybackInfo)(session.0, &mut info_ptr);
        if hr < 0 || info_ptr.is_null() {
            return Err(format!("GetPlaybackInfo hr=0x{hr:08x}"));
        }
        let info = Com(info_ptr);
        let ivt = info.vtbl::<IGlobalSystemMediaTransportControlsSessionPlaybackInfo_Vtbl>();
        let mut status = PlaybackStatus::Closed;
        (ivt.PlaybackStatus)(info.0, &mut status);
        let mut controls_ptr = null_mut();
        (ivt.Controls)(info.0, &mut controls_ptr);
        let (mut next, mut prev, mut toggle) = (false, false, false);
        if !controls_ptr.is_null() {
            let controls = Com(controls_ptr);
            let cvt =
                controls.vtbl::<IGlobalSystemMediaTransportControlsSessionPlaybackControls_Vtbl>();
            (cvt.IsNextEnabled)(controls.0, &mut next);
            (cvt.IsPreviousEnabled)(controls.0, &mut prev);
            (cvt.IsPlayPauseToggleEnabled)(controls.0, &mut toggle);
        }
        Ok(Snapshot {
            source,
            title,
            artist,
            status: status.0,
            next_enabled: next,
            prev_enabled: prev,
            toggle_enabled: toggle,
        })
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
        for i in 0..size {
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

/// Pick rule: playing first, then current, then first titled.
/// Returns index into sessions plus snapshots.
fn pick(mgr: &Com) -> Result<(Vec<Snapshot>, Option<usize>, Vec<Com>), String> {
    let sessions = all_sessions(mgr);
    let mut snaps = Vec::new();
    for s in &sessions {
        snaps.push(session_snapshot(s).unwrap_or(Snapshot {
            source: "?".into(),
            title: String::new(),
            artist: String::new(),
            status: 0,
            next_enabled: false,
            prev_enabled: false,
            toggle_enabled: false,
        }));
    }
    let current_ptr = current_session(mgr).map(|c| c.0);
    let mut chosen = snaps
        .iter()
        .position(|s| s.status == PlaybackStatus::Playing.0);
    if chosen.is_none() {
        if let Some(cp) = current_ptr {
            chosen = sessions.iter().position(|s| s.0 == cp);
        }
    }
    if chosen.is_none() {
        chosen = snaps.iter().position(|s| !s.title.is_empty());
    }
    Ok((snaps, chosen, sessions))
}

fn status_name(s: i32) -> &'static str {
    match s {
        0 => "Closed",
        1 => "Opened",
        2 => "Changing",
        3 => "Stopped",
        4 => "Playing",
        5 => "Paused",
        _ => "?",
    }
}

fn cmd_on(session: &Com, cmd: &str) -> Result<bool, String> {
    unsafe {
        let vt = session.vtbl::<IGlobalSystemMediaTransportControlsSession_Vtbl>();
        let mut op = null_mut();
        let hr = match cmd {
            "play" => (vt.TryPlayAsync)(session.0, &mut op),
            "pause" => (vt.TryPauseAsync)(session.0, &mut op),
            "next" => (vt.TrySkipNextAsync)(session.0, &mut op),
            "prev" => (vt.TrySkipPreviousAsync)(session.0, &mut op),
            _ => return Err(format!("unknown cmd {cmd}")),
        };
        if hr < 0 || op.is_null() {
            return Err(format!("{cmd} hr=0x{hr:08x}"));
        }
        await_bool(&Com(op), 1000)
    }
}

fn run_read(repeat: usize) -> i32 {
    let (base_pu, base_ws) = mem("baseline");
    let t0 = Instant::now();
    let hr = unsafe { RoInitialize(1) }; // RO_INIT_MULTITHREADED
    if hr < 0 {
        println!("RoInitialize hr=0x{hr:08x}");
        return 1;
    }
    let mgr = match manager() {
        Ok(m) => m,
        Err(e) => {
            println!("manager failed: {e}");
            return 1;
        }
    };
    let mut times = Vec::new();
    for i in 0..repeat.max(1) {
        let t = Instant::now();
        match pick(&mgr) {
            Ok((snaps, chosen, _sessions)) => {
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                times.push(ms);
                if i == 0 {
                    println!("sessions={}", snaps.len());
                    for (j, s) in snaps.iter().enumerate() {
                        println!("  [{j}] source={} status={} title_len={} artist_len={} next={} prev={} toggle={}",
                            s.source, status_name(s.status), s.title.chars().count(),
                            s.artist.chars().count(), s.next_enabled, s.prev_enabled, s.toggle_enabled);
                        // Bake-off only: fake track titles are safe to print.
                        if s.title.starts_with("Fake Track") {
                            println!("      fake_title={:?} fake_artist={:?}", s.title, s.artist);
                        }
                    }
                    match chosen {
                        Some(c) => println!("picked=[{c}] status={}", status_name(snaps[c].status)),
                        None => println!("picked=none"),
                    }
                }
            }
            Err(e) => {
                println!("read failed: {e}");
                return 1;
            }
        }
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = times[times.len() / 2];
    let p95 = times[((times.len() as f64 * 0.95) as usize).min(times.len() - 1)];
    println!(
        "read_ms cold_first={:.1} median={:.1} p95={:.1} total_since_start={:.1}",
        times[0],
        median,
        p95,
        t0.elapsed().as_secs_f64() * 1000.0
    );
    mem("armed");
    drop(mgr);
    unsafe {
        RoUninitialize();
        Sleep(500);
    }
    let (ret_pu, ret_ws) = mem("retained_after_release");
    println!(
        "retained_delta private_usage={} private_ws={}",
        ret_pu as i64 - base_pu as i64,
        ret_ws as i64 - base_ws as i64
    );
    0
}

fn run_cmd(cmd: &str) -> i32 {
    let hr = unsafe { RoInitialize(1) };
    if hr < 0 {
        println!("RoInitialize hr=0x{hr:08x}");
        return 1;
    }
    let mgr = match manager() {
        Ok(m) => m,
        Err(e) => {
            println!("manager failed: {e}");
            return 1;
        }
    };
    let (snaps, chosen, sessions) = match pick(&mgr) {
        Ok(v) => v,
        Err(e) => {
            println!("pick failed: {e}");
            return 1;
        }
    };
    let Some(c) = chosen else {
        println!("no session to command");
        return 2;
    };
    println!(
        "before status={} title_len={}",
        status_name(snaps[c].status),
        snaps[c].title.chars().count()
    );
    let t = Instant::now();
    match cmd_on(&sessions[c], cmd) {
        Ok(ok) => println!(
            "cmd {cmd} result={ok} ms={:.1}",
            t.elapsed().as_secs_f64() * 1000.0
        ),
        Err(e) => {
            println!("cmd {cmd} failed: {e}");
            return 1;
        }
    }
    for wait in [150u64, 400, 900] {
        unsafe {
            Sleep(wait as u32);
        }
        if let Ok((snaps2, chosen2, _)) = pick(&mgr) {
            if let Some(c2) = chosen2 {
                println!(
                    "after+{}ms status={} title_len={}",
                    wait,
                    status_name(snaps2[c2].status),
                    snaps2[c2].title.chars().count()
                );
                if snaps2[c2].title.starts_with("Fake Track") {
                    println!("  fake_title={:?}", snaps2[c2].title);
                }
            }
        }
    }
    0
}

fn run_bench() -> i32 {
    // Warm reads x20, then pause/play tap-to-status x6 (explicit, no toggle).
    let code = run_read(20);
    if code != 0 {
        return code;
    }
    for i in 0..6 {
        let cmd = if i % 2 == 0 { "pause" } else { "play" };
        println!("bench tap {i} {cmd}");
        let c = run_cmd(cmd);
        if c != 0 {
            return c;
        }
    }
    0
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(|s| s.as_str()).unwrap_or("read");
    // Worker-thread mode is the design under test: all WinRT on one MTA thread.
    let mode_owned = mode.to_string();
    let arg2 = args.get(2).cloned();
    let arg3 = args.get(3).cloned();
    let handle = std::thread::spawn(move || -> i32 {
        match mode_owned.as_str() {
            "read" => {
                let repeat = if arg2.as_deref() == Some("--repeat") {
                    arg3.as_deref().and_then(|s| s.parse().ok()).unwrap_or(1)
                } else {
                    1
                };
                run_read(repeat)
            }
            "cmd" => run_cmd(arg2.as_deref().unwrap_or("")),
            "bench" => run_bench(),
            "helper" => {
                // Helper-process mode: spawn self as child doing read.
                let exe = std::env::current_exe().unwrap();
                match std::process::Command::new(exe).arg("read").status() {
                    Ok(s) => s.code().unwrap_or(1),
                    Err(e) => {
                        println!("helper spawn failed: {e}");
                        1
                    }
                }
            }
            other => {
                println!("unknown mode {other}");
                2
            }
        }
    });
    std::process::exit(handle.join().unwrap_or(1));
}
