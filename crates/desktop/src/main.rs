#![cfg_attr(all(windows,not(debug_assertions)),windows_subsystem = "windows")]
#[cfg(windows)] mod win;
#[cfg(windows)] mod backend;
#[cfg(windows)] mod runtime;
#[cfg(windows)] mod ui;
#[cfg(windows)] mod bridge;
#[cfg(windows)]
fn main(){ if let Err(e)=runtime::main(){win::alert("DeskImpulse",&e.to_string());} }
#[cfg(not(windows))]
fn main(){eprintln!("DeskImpulse native capabilities are not supported on this platform.");std::process::exit(1);}
