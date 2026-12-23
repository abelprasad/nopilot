// Embed the exe icon on Windows when a resource compiler is present
// (rc.exe on MSVC, windres on GNU). Best effort: a missing compiler
// warns and the build continues with the default icon; the tray
// falls back at runtime too. No dependencies, std only.
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/nopilot.ico");
    println!("cargo:rerun-if-changed=assets/nopilot.rc");
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.contains("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc = PathBuf::from("assets/nopilot.rc");
    // MSVC: rc.exe produces a .res the linker picks up via /RESOURCE
    // through rustc-link-arg. GNU: windres produces a .o to link.
    if target.contains("msvc") {
        let res = out.join("nopilot.res");
        let ok = Command::new("rc.exe")
            .arg(format!("/fo{}", res.display()))
            .arg(&rc)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            println!("cargo:rustc-link-arg={}", res.display());
            return;
        }
    } else {
        let obj = out.join("nopilot-icon.o");
        let ok = Command::new("x86_64-w64-mingw32-windres")
            .arg(&rc)
            .arg("-O")
            .arg("coff")
            .arg("-o")
            .arg(&obj)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            println!("cargo:rustc-link-arg={}", obj.display());
            return;
        }
    }
    println!("cargo:warning=no resource compiler found, exe icon not embedded");
}
