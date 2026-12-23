// Embed the exe icon on Windows. This must not fail silently:
// v0.2.1/v0.2.2 shipped with an empty PE resource directory (generic
// tray/Explorer icon after update) because rc.exe is not on PATH on
// GitHub windows-latest runners and the old script only warned.
// Now: locate rc.exe in the Windows Kits, and panic the Windows
// build if no resource compiler is found. The tray also has an
// embedded-ICO runtime fallback, but the exe resource is the
// Explorer/taskbar icon and is required. No dependencies, std only.
use std::path::PathBuf;
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    if let Ok(rc) = std::env::var("RC") {
        let p = PathBuf::from(rc);
        if p.exists() {
            return Some(p);
        }
    }
    if Command::new("rc.exe").arg("/?").output().is_ok() {
        return Some(PathBuf::from("rc.exe"));
    }
    // Windows Kits: C:\Program Files (x86)\Windows Kits\10\bin\<ver>\x64\rc.exe
    for base in [
        std::env::var("ProgramFiles(x86)").unwrap_or_default(),
        std::env::var("ProgramFiles").unwrap_or_default(),
        r"C:\Program Files (x86)".to_string(),
        r"C:\Program Files".to_string(),
    ] {
        if base.is_empty() {
            continue;
        }
        let bin = PathBuf::from(&base).join(r"Windows Kits\10\bin");
        let mut versions: Vec<PathBuf> = match std::fs::read_dir(&bin) {
            Ok(entries) => entries.flatten().map(|e| e.path()).collect(),
            Err(_) => continue,
        };
        versions.sort();
        for dir in versions.iter().rev() {
            for arch in ["x64", "x86"] {
                let candidate = dir.join(arch).join("rc.exe");
                if candidate.exists() {
                    return Some(candidate);
                }
            }
        }
        let direct = bin.join(r"x64\rc.exe");
        if direct.exists() {
            return Some(direct);
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=assets/nopilot.ico");
    println!("cargo:rerun-if-changed=assets/nopilot.rc");
    println!("cargo:rerun-if-env-changed=RC");
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.contains("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc_file = PathBuf::from("assets/nopilot.rc");
    if target.contains("msvc") {
        let rc = find_rc().expect(
            "rc.exe not found (PATH or Windows Kits): refusing to build a Windows exe \
             with no embedded icon. Install the Windows SDK or set RC=<path to rc.exe>.",
        );
        let res = out.join("nopilot.res");
        let status = Command::new(&rc)
            .arg(format!("/fo{}", res.display()))
            .arg("/I")
            .arg("assets")
            .arg(&rc_file)
            .status()
            .unwrap_or_else(|e| panic!("failed to run {}: {e}", rc.display()));
        assert!(
            status.success() && res.exists(),
            "rc.exe failed to compile assets/nopilot.rc; refusing to ship generic icon"
        );
        println!("cargo:rustc-link-arg={}", res.display());
    } else {
        let obj = out.join("nopilot-icon.o");
        // windres normally preprocesses with mingw gcc; when that is
        // absent (binutils-only install) fall back to cat, since the
        // .rc has no preprocessor directives. Run inside assets/ so
        // the icon path resolves without -I (which cat would choke on).
        let run = |preprocessor: Option<&str>| {
            let mut cmd = Command::new("x86_64-w64-mingw32-windres");
            if let Some(pp) = preprocessor {
                cmd.arg(format!("--preprocessor={pp}"));
            }
            cmd.current_dir("assets")
                .arg("nopilot.rc")
                .arg("-O")
                .arg("coff")
                .arg("-o")
                .arg(&obj)
                .status()
        };
        let status = match run(None) {
            Ok(s) if s.success() => s,
            _ => run(Some("cat")).expect(
                "x86_64-w64-mingw32-windres not found: refusing to build a Windows exe                  with no embedded icon",
            ),
        };
        assert!(
            status.success() && obj.exists(),
            "windres failed to compile assets/nopilot.rc; refusing to ship generic icon"
        );
        println!("cargo:rustc-link-arg={}", obj.display());
    }
}
