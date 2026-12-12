//! Resolve only the standard Windows Terminal alias and registered package images
//! for the cooperative launch recipe. Other executable paths stay untouched.
use crate::win;
use anyhow::{anyhow, bail, ensure, Result};
use serde_json::Value;
use std::{
    fs,
    io::{ErrorKind, Read},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::Packaging::Appx::{
    GetPackagePathByFullName, PackageFamilyNameFromFullName,
};

const FAMILIES: [&str; 3] = [
    "Microsoft.WindowsTerminal_8wekyb3d8bbwe",
    "Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe",
    "Microsoft.WindowsTerminalCanary_8wekyb3d8bbwe",
];
const MAX_SETTINGS: u64 = 2 * 1024 * 1024;
const APPEXECLINK: u32 = 0x8000_001b;
const INSUFFICIENT_BUFFER: u32 = 122;

#[link(name = "kernel32")]
extern "system" {
    fn DeviceIoControl(
        handle: *mut std::ffi::c_void,
        code: u32,
        input: *const std::ffi::c_void,
        input_size: u32,
        output: *mut std::ffi::c_void,
        output_size: u32,
        returned: *mut u32,
        overlapped: *mut std::ffi::c_void,
    ) -> i32;
}
fn same_path(a: &Path, b: &Path) -> bool {
    let canonical = (fs::canonicalize(a), fs::canonicalize(b));
    let pair = match canonical {
        (Ok(a), Ok(b)) => (Ok(a), Ok(b)),
        _ => (std::path::absolute(a), std::path::absolute(b)),
    };
    match pair {
        (Ok(a), Ok(b)) => a
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy()),
        _ => false,
    }
}
fn local_appdata() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
}
// AppExecLink version 3 payload: package family, entry point, executable,
// application type. Unknown versions or malformed data are not inferred.
fn alias_identity(bytes: &[u8]) -> Option<(String, PathBuf)> {
    if u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) != APPEXECLINK {
        return None;
    }
    let size = usize::from(u16::from_le_bytes(bytes.get(4..6)?.try_into().ok()?));
    let payload = bytes.get(8..8 + size)?;
    if payload.len() < 4
        || u32::from_le_bytes(payload[..4].try_into().ok()?) != 3
        || (payload.len() - 4) % 2 != 0
    {
        return None;
    }
    let utf: Vec<u16> = payload[4..]
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    if utf.last() != Some(&0) {
        return None;
    }
    let fields: Vec<String> = utf[..utf.len() - 1]
        .split(|c| *c == 0)
        .map(String::from_utf16)
        .collect::<std::result::Result<_, _>>()
        .ok()?;
    let [family, entry, executable, kind] = fields.as_slice() else {
        return None;
    };
    if !FAMILIES
        .iter()
        .any(|known| family.eq_ignore_ascii_case(known))
        || !entry
            .split_once('!')
            .is_some_and(|(owner, app)| owner.eq_ignore_ascii_case(family) && !app.is_empty())
        || kind != "0"
    {
        return None;
    }
    let executable = PathBuf::from(executable);
    if !executable.is_absolute()
        || !executable.file_name()?.to_str().is_some_and(|name| {
            name.eq_ignore_ascii_case("wt.exe") || name.eq_ignore_ascii_case("WindowsTerminal.exe")
        })
    {
        return None;
    }
    Some((
        family.clone(),
        executable.with_file_name("WindowsTerminal.exe"),
    ))
}

fn standard_alias() -> Option<(PathBuf, PathBuf, String)> {
    let path = local_appdata()?.join(r"Microsoft\WindowsApps\wt.exe");
    let file = fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(0x0020_0000)
        .open(&path)
        .ok()?;
    let mut buffer = vec![0u8; 16384];
    let mut returned = 0;
    // SAFETY: the opened reparse handle and bounded output buffer remain valid.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            0x0009_00a8,
            std::ptr::null(),
            0,
            buffer.as_mut_ptr().cast(),
            buffer.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return None;
    }
    let (family, image) = alias_identity(buffer.get(..returned as usize)?)?;
    let actual = package_family_for_image(&image)?;
    actual
        .eq_ignore_ascii_case(&family)
        .then_some((path, image, family))
}

fn package_string(mut query: impl FnMut(*mut u32, *mut u16) -> u32) -> Option<String> {
    let mut length = 0;
    if query(&mut length, std::ptr::null_mut()) != INSUFFICIENT_BUFFER
        || !(2..=32768).contains(&length)
    {
        return None;
    }
    let mut buffer = vec![0u16; length as usize];
    if query(&mut length, buffer.as_mut_ptr()) != 0 || length as usize > buffer.len() {
        return None;
    }
    let actual = buffer.get(..length as usize)?;
    if actual.last() != Some(&0) || actual[..actual.len() - 1].contains(&0) {
        return None;
    }
    String::from_utf16(&actual[..actual.len() - 1]).ok()
}

fn package_family_for_image(path: &Path) -> Option<String> {
    if !path.is_absolute()
        || !path
            .file_name()?
            .to_str()?
            .eq_ignore_ascii_case("WindowsTerminal.exe")
    {
        return None;
    }
    let parent = path.parent()?;
    let full = win::wide(parent.file_name()?);
    // SAFETY: the terminated package name and output buffers remain live for
    // each synchronous app-model query.
    let family = package_string(|len, output| unsafe {
        PackageFamilyNameFromFullName(full.as_ptr(), len, output)
    })?;
    if !FAMILIES
        .iter()
        .any(|known| family.eq_ignore_ascii_case(known))
    {
        return None;
    }
    let registered = package_string(|len, output| unsafe {
        GetPackagePathByFullName(full.as_ptr(), len, output)
    })?;
    same_path(parent, Path::new(&registered)).then_some(family)
}

enum Host {
    Alias { image: PathBuf, family: String },
    Package { image: PathBuf, family: String },
}
pub struct Recipe {
    pub executable: String,
    host: Host,
}
impl Recipe {
    pub fn resolve(executable: &str, args: &[String]) -> Option<Self> {
        if !args.is_empty() {
            return None;
        }
        let path = Path::new(executable);
        let explicit = path.is_absolute();
        let bare_wt =
            !explicit && matches!(executable.to_ascii_lowercase().as_str(), "wt" | "wt.exe");
        // Resolve the actual enabled alias rather than a different App Paths
        // registration when the user explicitly requests the wt alias.
        if bare_wt {
            let (alias, image, family) = standard_alias()?;
            return Some(Self {
                executable: alias.to_str()?.to_owned(),
                host: Host::Alias { image, family },
            });
        }
        let resolved = if explicit {
            path.to_path_buf()
        } else if crate::terminal::default_recipe(executable, args) {
            win::resolve_executable(executable).ok()?
        } else {
            return None;
        };
        let host_image = if resolved
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("wt.exe"))
        {
            resolved.with_file_name("WindowsTerminal.exe")
        } else {
            resolved.clone()
        };
        if let Some(family) = package_family_for_image(&host_image) {
            host_image.to_str()?;
            return Some(Self {
                executable: resolved.to_str()?.to_owned(),
                host: Host::Package {
                    image: host_image,
                    family,
                },
            });
        }
        let (alias, image, family) = standard_alias()?;
        if resolved.is_absolute() && same_path(&resolved, &alias) {
            return Some(Self {
                executable: alias.to_str()?.to_owned(),
                host: Host::Alias { image, family },
            });
        }
        None
    }

    pub fn alias_unchanged(&self) -> bool {
        match &self.host {
            Host::Alias { image, family } => standard_alias().is_some_and(|(_, current, owner)| {
                same_path(image, &current) && family.eq_ignore_ascii_case(&owner)
            }),
            Host::Package { .. } => true,
        }
    }

    pub fn host_image(&self) -> &str {
        match &self.host {
            Host::Alias { image, .. } | Host::Package { image, .. } => {
                image.to_str().unwrap_or_default()
            }
        }
    }

    pub fn matches_host(&self, image: &str) -> bool {
        let path = Path::new(image);
        match &self.host {
            Host::Alias { image, family } | Host::Package { image, family } => {
                same_path(path, image)
                    && package_family_for_image(path)
                        .is_some_and(|actual| actual.eq_ignore_ascii_case(family))
            }
        }
    }

    pub fn privilege_compatible(&self, elevated: bool) -> Result<bool> {
        if elevated {
            return Ok(true);
        }
        let root =
            local_appdata().ok_or_else(|| anyhow!("Terminal profile location unavailable"))?;
        let family = match &self.host {
            Host::Alias { family, .. } | Host::Package { family, .. } => family,
        };
        let path = root
            .join("Packages")
            .join(family)
            .join(r"LocalState\settings.json");
        if let Some(settings) = read_settings(&path)? {
            return Ok(!default_profile_elevates(&settings)?);
        }
        Ok(true)
    }
}

fn read_settings(path: &Path) -> Result<Option<Value>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_SETTINGS + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_SETTINGS,
        "Terminal settings exceed inspection limit"
    );
    Ok(Some(parse_jsonc(&bytes)?))
}

// Terminal settings are JSON with comments and trailing commas. Preserve all
// string bytes and remove only syntax outside strings.
fn parse_jsonc(bytes: &[u8]) -> Result<Value> {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let mut clean = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let mut quoted = false;
    while i < bytes.len() {
        let ch = bytes[i];
        if quoted {
            clean.push(ch);
            i += 1;
            if ch == b'\\' {
                ensure!(i < bytes.len(), "Unterminated JSON string escape");
                clean.push(bytes[i]);
                i += 1;
            } else if ch == b'"' {
                quoted = false;
            }
        } else if ch == b'"' {
            quoted = true;
            clean.push(ch);
            i += 1;
        } else if bytes.get(i..i + 2) == Some(b"//") {
            clean.push(b' ');
            i += 2;
            while i < bytes.len() && !matches!(bytes[i], b'\n' | b'\r') {
                i += 1;
            }
        } else if bytes.get(i..i + 2) == Some(b"/*") {
            clean.push(b' ');
            i += 2;
            while i + 1 < bytes.len() && bytes.get(i..i + 2) != Some(b"*/") {
                i += 1;
            }
            ensure!(i + 1 < bytes.len(), "Unterminated JSON block comment");
            i += 2;
        } else {
            clean.push(ch);
            i += 1;
        }
    }
    ensure!(!quoted, "Unterminated JSON string");
    let mut result = Vec::with_capacity(clean.len());
    i = 0;
    quoted = false;
    while i < clean.len() {
        let ch = clean[i];
        if quoted {
            result.push(ch);
            i += 1;
            if ch == b'\\' {
                ensure!(i < clean.len(), "Unterminated JSON string escape");
                result.push(clean[i]);
                i += 1;
            } else if ch == b'"' {
                quoted = false;
            }
        } else if ch == b'"' {
            quoted = true;
            result.push(ch);
            i += 1;
        } else if ch == b',' {
            let next = clean[i + 1..]
                .iter()
                .copied()
                .find(|b| !b.is_ascii_whitespace());
            if !matches!(next, Some(b'}' | b']')) {
                result.push(ch);
            }
            i += 1;
        } else {
            result.push(ch);
            i += 1;
        }
    }
    Ok(serde_json::from_slice(&result)?)
}
fn elevation(value: Option<&Value>) -> Result<Option<bool>> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        _ => bail!("Terminal profile elevation setting is not a boolean"),
    }
}
fn default_profile_elevates(settings: &Value) -> Result<bool> {
    ensure!(settings.is_object(), "Invalid Terminal settings root");
    let profiles = settings.get("profiles");
    let defaults = elevation(
        profiles
            .and_then(|p| p.get("defaults"))
            .and_then(|d| d.get("elevate")),
    )?
    .unwrap_or(false);
    let default = settings.get("defaultProfile").and_then(Value::as_str);
    let list = profiles
        .and_then(|p| p.get("list").or_else(|| p.as_array().map(|_| p)))
        .and_then(Value::as_array);
    let Some(default) = default else {
        return Ok(defaults);
    };
    let Some(list) = list else {
        return Ok(defaults);
    };
    let matches: Vec<_> = list
        .iter()
        .filter(|profile| {
            ["guid", "name"].iter().any(|key| {
                profile
                    .get(key)
                    .and_then(Value::as_str)
                    .is_some_and(|value| value.eq_ignore_ascii_case(default))
            })
        })
        .collect();
    ensure!(matches.len() <= 1, "Ambiguous Terminal default profile");
    Ok(match matches.first() {
        Some(profile) => elevation(profile.get("elevate"))?.unwrap_or(defaults),
        None => defaults,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn jsonc_preserves_shell_paths_and_literal_comment_markers() {
        let settings = parse_jsonc(
            br#"{
            // settings
            "defaultProfile": "PowerShell",
            "profiles": {"defaults": {"elevate": true,}, "list": [
                {"name":"PowerShell","elevate":false,"commandline":"https://example.com/a/*b*/",},
            ],},
        }"#,
        )
        .unwrap();
        assert_eq!(
            settings["profiles"]["list"][0]["commandline"],
            "https://example.com/a/*b*/"
        );
        assert!(!default_profile_elevates(&settings).unwrap());
        assert!(parse_jsonc(b"{/*").is_err());
    }
    #[test]
    fn default_profile_conflict_respects_defaults_and_explicit_override() {
        assert!(
            default_profile_elevates(&json!({"profiles":{"defaults":{"elevate":true}}})).unwrap()
        );
        assert!(default_profile_elevates(
            &json!({"defaultProfile":"{A}","profiles":{"list":[{"guid":"{a}","elevate":true}]}})
        )
        .unwrap());
        assert!(!default_profile_elevates(
            &json!({"defaultProfile":"{A}","profiles":{"list":[{"guid":"{b}","elevate":true}]}})
        )
        .unwrap());
        assert!(default_profile_elevates(
            &json!({"defaultProfile":"a","profiles":{"list":[{"name":"a"},{"name":"A"}]}})
        )
        .is_err());
        assert!(
            default_profile_elevates(&json!({"profiles":{"defaults":{"elevate":"yes"}}})).is_err()
        );
    }
    #[test]
    fn unknown_explicit_path_does_not_get_terminal_arguments() {
        assert!(Recipe::resolve("C:/custom/wt.exe", &[]).is_none());
        assert!(Recipe::resolve("C:/custom/WindowsTerminal.exe", &[]).is_none());
        assert!(Recipe::resolve("wt.exe", &["--window".into(), "last".into()]).is_none());
    }
}

#[cfg(test)]
mod alias_tests {
    use super::*;
    fn record(family: &str, path: &str) -> Vec<u8> {
        let mut data = 3u32.to_le_bytes().to_vec();
        for field in [family, &format!("{family}!App"), path, "0"] {
            for unit in field.encode_utf16().chain([0]) {
                data.extend(unit.to_le_bytes());
            }
        }
        let mut record = APPEXECLINK.to_le_bytes().to_vec();
        record.extend((data.len() as u16).to_le_bytes());
        record.extend([0, 0]);
        record.extend(data);
        record
    }
    #[test]
    fn alias_payload_selects_one_exact_package_and_rejects_malformed_records() {
        let preview = record(FAMILIES[1], r"C:\Program Files\WindowsApps\Preview\wt.exe");
        let (family, image) = alias_identity(&preview).unwrap();
        assert_eq!(family, FAMILIES[1]);
        assert_eq!(image.file_name().unwrap(), "WindowsTerminal.exe");
        assert!(alias_identity(&preview[..preview.len() - 1]).is_none());
        assert!(alias_identity(&record("unrelated", r"C:\App\wt.exe")).is_none());
        assert!(alias_identity(&record(FAMILIES[0], r"C:\App\other.exe")).is_none());
    }
}
