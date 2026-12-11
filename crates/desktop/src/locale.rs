pub fn t(key: &str) -> String {
    use std::sync::OnceLock;
    static LOCALE: OnceLock<std::collections::BTreeMap<String, String>> = OnceLock::new();
    LOCALE
        .get_or_init(|| {
            serde_json::from_str(include_str!("../locales/en.json")).unwrap_or_default()
        })
        .get(key)
        .cloned()
        .unwrap_or_else(|| key.to_owned())
}
