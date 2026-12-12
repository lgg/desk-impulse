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
fn fatal_exit(
    result: anyhow::Result<()>,
    report: impl FnOnce(&anyhow::Error),
) -> std::process::ExitCode {
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            report(&error);
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let cli = matches!(
        arg.as_str(),
        "--list" | "--run" | "--version" | "--self-test"
    );
    let host = arg.starts_with("chrome-extension://");
    if cli {
        win::attach_console();
    }
    fatal_exit(runtime::main(), |e| {
        if cli || host {
            eprintln!("{e}");
        } else {
            win::alert("DeskImpulse", &e.to_string());
        }
    })
}
#[cfg(not(windows))]
fn main() {
    eprintln!("DeskImpulse native capabilities are not supported on this platform.");
    std::process::exit(1);
}

#[cfg(all(test, windows))]
mod exit_tests {
    use super::*;
    use std::process::ExitCode;

    #[test]
    fn fatal_error_is_reported_and_cannot_exit_successfully() {
        assert_eq!(fatal_exit(Ok(()), |_| panic!("success")), ExitCode::SUCCESS);
        let mut reported = false;
        assert_eq!(
            fatal_exit(
                Err(anyhow::anyhow!("injected initialization failure")),
                |_| {
                    reported = true;
                }
            ),
            ExitCode::FAILURE
        );
        assert!(reported);
    }
}
