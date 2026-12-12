use serde::{Deserialize, Serialize};

pub const PROBE_NAME: &str = "DeskImpulseTerminalProbe.exe";
pub const MAX_RECEIPT: usize = 4096;
pub const HOST_CLASS: &str = "CASCADIA_HOSTING_WINDOW_CLASS";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TabObservation {
    pub title: String,
    pub selected: bool,
}

// The unique helper is the second tab of the newly created window. There must
// be exactly one other tab, the selected first tab from the startup recipe.
pub fn selected_user_tab(tabs: &[TabObservation], probe_title: &str) -> bool {
    matches!(tabs, [user, probe]
        if user.selected && !probe.selected
        && user.title != probe_title && !user.title.is_empty()
        && probe.title == probe_title)
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub token: String,
    pub version: String,
    pub console: u64,
    pub handle: u64,
    pub pid: u32,
    pub started: u64,
    pub tabs: Vec<TabObservation>,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tab(title: &str, selected: bool) -> TabObservation {
        TabObservation {
            title: title.into(),
            selected,
        }
    }
    #[test]
    fn only_a_selected_first_tab_and_unique_second_probe_are_accepted() {
        let marker = "probe-nonce";
        assert!(selected_user_tab(
            &[tab("PowerShell", true), tab(marker, false)],
            marker
        ));
        assert!(!selected_user_tab(&[tab(marker, true)], marker));
        assert!(!selected_user_tab(
            &[tab("PowerShell", false), tab(marker, true)],
            marker
        ));
        assert!(!selected_user_tab(
            &[tab(marker, true), tab(marker, false)],
            marker
        ));
        assert!(!selected_user_tab(
            &[tab("PowerShell", true), tab("unrelated", false)],
            marker
        ));
        assert!(!selected_user_tab(
            &[
                tab("PowerShell", true),
                tab(marker, false),
                tab("other", false)
            ],
            marker
        ));
    }
}
