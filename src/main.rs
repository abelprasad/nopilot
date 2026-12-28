// GUI subsystem on Windows: double-clicking the exe opens no console
// window, so there is no console to close and kill the tray app.
// CLI subcommands reattach to the parent terminal for their output.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod media;
#[cfg(windows)]
mod update;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod winmap;

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    // Any explicit subcommand is a CLI invocation: borrow the terminal
    // that launched us so println! has somewhere to go.
    #[cfg(windows)]
    if !arg.is_empty() {
        windows::attach_console();
    }
    match arg.as_str() {
        "--help" | "-h" | "help" => {
            println!("NoPilot: put the Copilot key to work.");
            println!();
            println!("  nopilot            run in the tray (hold Copilot, slide pad edges)");
            println!(
                "  nopilot install    install to %LOCALAPPDATA%\\NoPilot, shortcuts, autostart"
            );
            println!("  nopilot uninstall  remove shortcuts and autostart");
            println!("  nopilot probe      diagnostics, touchpad contacts, key codes");
            println!("  nopilot selftest   volume/brightness set test, report copied to clipboard");
            println!("  nopilot update     check GitHub Releases and update if newer");
            println!("  nopilot rollback   restore the previous version kept by update");
            println!("  nopilot --help     this text");
            println!();
            println!("Left edge = brightness, right edge = volume, release = normal pad.");
            println!("Config: %APPDATA%\\nopilot\\config.txt");
        }
        "--version" | "-V" => println!("nopilot {}", env!("CARGO_PKG_VERSION")),
        "probe" => {
            #[cfg(windows)]
            std::process::exit(windows::run(true));
            #[cfg(not(windows))]
            {
                eprintln!("probe needs Windows: it reads Precision TouchPad HID reports.");
                std::process::exit(1);
            }
        }
        "selftest" => {
            #[cfg(windows)]
            std::process::exit(windows::selftest());
            #[cfg(not(windows))]
            {
                eprintln!("selftest needs Windows.");
                std::process::exit(1);
            }
        }
        "install" => {
            #[cfg(windows)]
            std::process::exit(windows::install());
            #[cfg(not(windows))]
            {
                eprintln!("install needs Windows.");
                std::process::exit(1);
            }
        }
        "uninstall" => {
            #[cfg(windows)]
            std::process::exit(windows::uninstall());
            #[cfg(not(windows))]
            {
                eprintln!("uninstall needs Windows.");
                std::process::exit(1);
            }
        }
        "update" => {
            #[cfg(windows)]
            std::process::exit(update::cli_update());
            #[cfg(not(windows))]
            {
                eprintln!("update needs Windows.");
                std::process::exit(1);
            }
        }
        "rollback" => {
            #[cfg(windows)]
            std::process::exit(update::cli_rollback());
            #[cfg(not(windows))]
            {
                eprintln!("rollback needs Windows.");
                std::process::exit(1);
            }
        }
        "" => {
            #[cfg(windows)]
            std::process::exit(windows::run(false));
            #[cfg(not(windows))]
            {
                eprintln!("NoPilot is a Windows tool. Core logic tests run anywhere: cargo test");
                std::process::exit(1);
            }
        }
        other => {
            eprintln!("unknown argument: {other} (try --help)");
            std::process::exit(2);
        }
    }
}
