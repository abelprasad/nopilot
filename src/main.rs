#[cfg(windows)]
mod windows;

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    match arg.as_str() {
        "--help" | "-h" | "help" => {
            println!("NoPilot: put the Copilot key to work.");
            println!();
            println!("  nopilot          run in the tray (hold Copilot, slide pad edges)");
            println!("  nopilot probe    print touchpad contacts and key codes for calibration");
            println!("  nopilot --help   this text");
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
