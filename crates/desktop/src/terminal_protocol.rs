use serde::{Deserialize, Serialize};

pub const PROBE_NAME: &str = "DeskImpulseTerminalProbe.exe";
pub const MAX_RECEIPT: usize = 512;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub token: String,
    pub version: String,
    pub handle: u64,
    pub pid: u32,
    pub started: u64,
}
