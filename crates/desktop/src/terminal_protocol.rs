use serde::{Deserialize, Serialize};

pub const PROBE_NAME: &str = "DeskImpulseTerminalProbe.exe";
pub const MAX_RECEIPT: usize = 512;
pub const HOST_CLASS: &str = "CASCADIA_HOSTING_WINDOW_CLASS";

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub token: String,
    pub version: String,
    pub console: u64,
    pub handle: u64,
    pub pid: u32,
    pub started: u64,
}
