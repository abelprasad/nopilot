//! Auto-updater: manual check only, zero idle cost.
//!
//! No timer, no polling thread, no background network. A check happens
//! when Abel clicks "Check for updates" in the tray or runs
//! `nopilot update`, on a short-lived thread, then everything exits.
//! Source is GitHub Releases. While the repo is private the API needs
//! a token: NOPILOT_GITHUB_TOKEN env var or %APPDATA%\nopilot\token.txt
//! (fine-grained PAT, contents read-only). Once the repo is public no
//! token is needed and the file can be deleted. The downloaded exe is
//! SHA-256 verified against the release's .sha256 asset before swap;
//! no checksum asset means no update. The previous exe is kept as
//! nopilot.exe.bak for one-click rollback. Design: docs/UPDATER.md.

#![allow(non_snake_case, dead_code)]

use nopilot::{json_string_field, parse_sha256, release_asset_url, version_newer};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{null, null_mut};

const RELEASES_URL: &str = "https://api.github.com/repos/abelprasad/nopilot/releases/latest";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX_JSON: usize = 4 * 1024 * 1024;
const MAX_EXE: usize = 64 * 1024 * 1024;

#[link(name = "wininet")]
extern "system" {
    fn InternetOpenW(
        agent: *const u16,
        access_type: u32,
        proxy: *const u16,
        proxy_bypass: *const u16,
        flags: u32,
    ) -> *mut c_void;
    fn InternetOpenUrlW(
        session: *mut c_void,
        url: *const u16,
        headers: *const u16,
        headers_len: u32,
        flags: u32,
        context: usize,
    ) -> *mut c_void;
    fn InternetReadFile(
        handle: *mut c_void,
        buffer: *mut u8,
        bytes_to_read: u32,
        bytes_read: *mut u32,
    ) -> i32;
    fn InternetCloseHandle(handle: *mut c_void) -> i32;
    fn HttpQueryInfoW(
        request: *mut c_void,
        info_level: u32,
        buffer: *mut c_void,
        buffer_len: *mut u32,
        index: *mut u32,
    ) -> i32;
}

#[link(name = "bcrypt")]
extern "system" {
    fn BCryptOpenAlgorithmProvider(
        alg: *mut *mut c_void,
        id: *const u16,
        implementation: *const u16,
        flags: u32,
    ) -> i32;
    fn BCryptCreateHash(
        alg: *mut c_void,
        hash: *mut *mut c_void,
        hash_object: *mut u8,
        hash_object_len: u32,
        secret: *mut u8,
        secret_len: u32,
        flags: u32,
    ) -> i32;
    fn BCryptHashData(hash: *mut c_void, data: *const u8, len: u32, flags: u32) -> i32;
    fn BCryptFinishHash(hash: *mut c_void, output: *mut u8, len: u32, flags: u32) -> i32;
    fn BCryptDestroyHash(hash: *mut c_void) -> i32;
    fn BCryptCloseAlgorithmProvider(alg: *mut c_void, flags: u32) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(h: *mut c_void, text: *const u16, caption: *const u16, ty: u32) -> i32;
    fn PostMessageW(h: *mut c_void, m: u32, w: usize, l: isize) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn token() -> Option<String> {
    if let Ok(t) = std::env::var("NOPILOT_GITHUB_TOKEN") {
        let t = t.trim().to_string();
        if !t.is_empty() {
            return Some(t);
        }
    }
    let base = std::env::var("APPDATA").ok()?;
    let text =
        std::fs::read_to_string(PathBuf::from(base).join("nopilot").join("token.txt")).ok()?;
    let t = text.trim().to_string();
    (!t.is_empty()).then_some(t)
}

/// HTTPS GET via WinINet: in-process, system TLS, no dependency and
/// nothing resident after the handle closes.
fn http_get(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    unsafe {
        // INTERNET_OPEN_TYPE_PRECONFIG = 0
        let session = InternetOpenW(wide("NoPilot updater").as_ptr(), 0, null(), null(), 0);
        if session.is_null() {
            return Err("InternetOpen failed".into());
        }
        let mut headers = String::from(
            "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n",
        );
        if let Some(t) = token() {
            headers += &format!("Authorization: Bearer {t}\r\n");
        }
        // INTERNET_FLAG_RELOAD | NO_CACHE_WRITE | SECURE
        let flags = 0x8000_0000 | 0x0400_0000 | 0x0080_0000;
        let request = InternetOpenUrlW(
            session,
            wide(url).as_ptr(),
            wide(&headers).as_ptr(),
            headers.len() as u32,
            flags,
            0,
        );
        if request.is_null() {
            InternetCloseHandle(session);
            return Err(format!("request failed for {url}"));
        }
        // HTTP status: HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER
        let mut status = 0u32;
        let mut len = 4u32;
        HttpQueryInfoW(
            request,
            19 | 0x2000_0000,
            &mut status as *mut u32 as *mut c_void,
            &mut len,
            null_mut(),
        );
        if status != 200 {
            InternetCloseHandle(request);
            InternetCloseHandle(session);
            return Err(if status == 404 {
                "release not found (404): repo is private and no token is set, \
                 or no release exists yet. Set NOPILOT_GITHUB_TOKEN or \
                 %APPDATA%\\nopilot\\token.txt"
                    .into()
            } else {
                format!("HTTP {status} for {url}")
            });
        }
        let mut body = Vec::new();
        let mut chunk = [0u8; 16384];
        loop {
            let mut read = 0u32;
            if InternetReadFile(request, chunk.as_mut_ptr(), chunk.len() as u32, &mut read) == 0 {
                InternetCloseHandle(request);
                InternetCloseHandle(session);
                return Err("download interrupted".into());
            }
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > max_bytes {
                InternetCloseHandle(request);
                InternetCloseHandle(session);
                return Err("download larger than expected, refusing".into());
            }
        }
        InternetCloseHandle(request);
        InternetCloseHandle(session);
        Ok(body)
    }
}

fn sha256_hex(data: &[u8]) -> Option<String> {
    unsafe {
        let mut alg: *mut c_void = null_mut();
        if BCryptOpenAlgorithmProvider(&mut alg, wide("SHA256").as_ptr(), null(), 0) < 0 {
            return None;
        }
        let mut hash: *mut c_void = null_mut();
        let ok = BCryptCreateHash(alg, &mut hash, null_mut(), 0, null_mut(), 0, 0) >= 0
            && BCryptHashData(hash, data.as_ptr(), data.len() as u32, 0) >= 0;
        let mut digest = [0u8; 32];
        let ok = ok && BCryptFinishHash(hash, digest.as_mut_ptr(), 32, 0) >= 0;
        if !hash.is_null() {
            BCryptDestroyHash(hash);
        }
        BCryptCloseAlgorithmProvider(alg, 0);
        ok.then(|| digest.iter().map(|b| format!("{b:02x}")).collect())
    }
}

fn sibling(suffix: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let name = exe.file_name()?.to_string_lossy().to_string();
    Some(exe.with_file_name(format!("{name}{suffix}")))
}

pub fn has_backup() -> bool {
    sibling(".bak").map(|p| p.exists()).unwrap_or(false)
}

pub enum Outcome {
    UpToDate,
    Updated(String),
    Failed(String),
}

/// Check, download, verify, swap. The running exe is renamed to .bak
/// (Windows allows renaming a running exe), the verified download
/// takes its place. Caller restarts into the new version.
pub fn check_and_update() -> Outcome {
    let json = match http_get(RELEASES_URL, MAX_JSON) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).to_string(),
        Err(e) => return Outcome::Failed(e),
    };
    let tag = match json_string_field(&json, "tag_name") {
        Some(t) => t,
        None => return Outcome::Failed("release payload has no tag_name".into()),
    };
    if !version_newer(&tag, CURRENT) {
        return Outcome::UpToDate;
    }
    let exe_url = match release_asset_url(&json, "nopilot.exe") {
        Some(u) => u,
        None => return Outcome::Failed(format!("release {tag} has no nopilot.exe asset")),
    };
    let sha_url = match release_asset_url(&json, "nopilot.exe.sha256") {
        Some(u) => u,
        None => {
            return Outcome::Failed(format!(
                "release {tag} has no nopilot.exe.sha256 asset; refusing unverified update"
            ))
        }
    };
    let exe_bytes = match http_get(&exe_url, MAX_EXE) {
        Ok(b) => b,
        Err(e) => return Outcome::Failed(e),
    };
    let sha_text = match http_get(&sha_url, MAX_JSON) {
        Ok(b) => String::from_utf8_lossy(&b).to_string(),
        Err(e) => return Outcome::Failed(e),
    };
    let expected = match parse_sha256(&sha_text) {
        Some(h) => h,
        None => return Outcome::Failed("checksum asset has no SHA-256 digest".into()),
    };
    match sha256_hex(&exe_bytes) {
        Some(actual) if actual == expected => {}
        Some(actual) => {
            return Outcome::Failed(format!(
                "SHA-256 mismatch: expected {expected}, got {actual}; not installing"
            ))
        }
        None => return Outcome::Failed("SHA-256 computation failed".into()),
    }
    // Verified. Swap with rollback kept.
    let (current, bak, new) = match (sibling(""), sibling(".bak"), sibling(".new")) {
        (Some(c), Some(b), Some(n)) => (c, b, n),
        _ => return Outcome::Failed("cannot resolve own exe path".into()),
    };
    if let Err(e) = std::fs::write(&new, &exe_bytes) {
        return Outcome::Failed(format!("write {} failed: {e}", new.display()));
    }
    let _ = std::fs::remove_file(&bak);
    if let Err(e) = std::fs::rename(&current, &bak) {
        let _ = std::fs::remove_file(&new);
        return Outcome::Failed(format!("backup rename failed: {e}"));
    }
    if let Err(e) = std::fs::rename(&new, &current) {
        let _ = std::fs::rename(&bak, &current); // roll back the swap
        return Outcome::Failed(format!("install rename failed: {e}"));
    }
    Outcome::Updated(tag)
}

/// Swap current exe with the .bak kept by the last update.
pub fn rollback() -> Result<PathBuf, String> {
    let (current, bak, failed) = match (sibling(""), sibling(".bak"), sibling(".failed")) {
        (Some(c), Some(b), Some(f)) => (c, b, f),
        _ => return Err("cannot resolve own exe path".into()),
    };
    if !bak.exists() {
        return Err("no previous version kept (nopilot.exe.bak missing)".into());
    }
    let _ = std::fs::remove_file(&failed);
    std::fs::rename(&current, &failed).map_err(|e| format!("rename current failed: {e}"))?;
    if let Err(e) = std::fs::rename(&bak, &current) {
        let _ = std::fs::rename(&failed, &current);
        return Err(format!("restore rename failed: {e}"));
    }
    Ok(current)
}

pub fn cli_update() -> i32 {
    println!("NoPilot {CURRENT}, checking GitHub Releases...");
    match check_and_update() {
        Outcome::UpToDate => {
            println!("already up to date");
            0
        }
        Outcome::Updated(tag) => {
            println!("updated to {tag}; previous version kept as nopilot.exe.bak");
            println!("exit NoPilot from the tray and relaunch, or run nopilot rollback to undo");
            0
        }
        Outcome::Failed(e) => {
            eprintln!("update failed: {e}");
            1
        }
    }
}

pub fn cli_rollback() -> i32 {
    match rollback() {
        Ok(path) => {
            println!("rolled back: {}", path.display());
            println!("exit NoPilot from the tray and relaunch");
            0
        }
        Err(e) => {
            eprintln!("rollback failed: {e}");
            1
        }
    }
}

fn message_box(text: &str, yes_no: bool) -> bool {
    unsafe {
        // MB_YESNO | MB_ICONINFORMATION, or MB_OK
        let ty = if yes_no { 0x4 | 0x40 } else { 0x40 };
        MessageBoxW(
            null_mut(),
            wide(text).as_ptr(),
            wide("NoPilot update").as_ptr(),
            ty,
        ) == 6 // IDYES
    }
}

/// Tray "Check for updates": short-lived thread so the UI never freezes,
/// nothing resident when idle. On update, offer restart: launch the new
/// exe detached and tell the old process to leave the tray.
pub fn tray_check(main_hwnd: usize) {
    std::thread::spawn(move || match check_and_update() {
        Outcome::UpToDate => {
            message_box(&format!("NoPilot {CURRENT} is up to date."), false);
        }
        Outcome::Updated(tag) => {
            if message_box(&format!("Updated to {tag}. Restart NoPilot now?"), true) {
                if let Some(exe) = sibling("") {
                    crate::windows::launch_detached(&exe);
                }
                unsafe {
                    PostMessageW(
                        main_hwnd as *mut c_void,
                        crate::windows::WM_RESTART_QUIT,
                        0,
                        0,
                    );
                }
            }
        }
        Outcome::Failed(e) => {
            message_box(&format!("Update failed: {e}"), false);
        }
    });
}

pub fn tray_rollback(main_hwnd: usize) {
    match rollback() {
        Ok(path) => {
            if message_box("Previous version restored. Restart NoPilot now?", true) {
                crate::windows::launch_detached(&path);
                unsafe {
                    PostMessageW(
                        main_hwnd as *mut c_void,
                        crate::windows::WM_RESTART_QUIT,
                        0,
                        0,
                    );
                }
            }
        }
        Err(e) => {
            message_box(&format!("Rollback failed: {e}"), false);
        }
    }
}
