#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#[cfg(windows)]
mod backend;
#[cfg(windows)]
mod bridge;
#[cfg(windows)]
mod locale;
#[cfg(windows)]
mod runtime;
#[cfg(windows)]
mod security;
#[cfg(windows)]
mod terminal;
#[cfg(windows)]
mod terminal_protocol;
#[cfg(windows)]
mod terminal_recipe;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod win;
#[cfg(windows)]
fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let cli = matches!(
        arg.as_str(),
        "--list" | "--run" | "--version" | "--self-test"
    );
    let host = arg.starts_with("chrome-extension://");
    if cli {
        win::attach_console();
    }
    if let Err(e) = runtime::main() {
        if cli || host {
            eprintln!("{e}");
            std::process::exit(1)
        } else {
            win::alert("DeskImpulse", &e.to_string());
            std::process::exit(1);
        }
    }
}
#[cfg(not(windows))]
fn main() {
    eprintln!("DeskImpulse native capabilities are not supported on this platform.");
    std::process::exit(1);
}
