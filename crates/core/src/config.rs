use crate::Settings;
use anyhow::{ensure, Context, Result};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
pub const MAX_CONFIG: u64 = 32 * 1024 * 1024;
#[derive(Debug)]
struct UnsupportedSchema(u64);
impl std::fmt::Display for UnsupportedSchema {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Unsupported settings schema {}; use a compatible DeskImpulse version",
            self.0
        )
    }
}
impl std::error::Error for UnsupportedSchema {}

#[derive(Debug)]
struct IncompatibleSettings(String);
impl std::fmt::Display for IncompatibleSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Settings are incompatible: {}. Original and backup preserved. Copy both files before repairing invalid fields or workflow references with a compatible version; restart after repair.", self.0)
    }
}
impl std::error::Error for IncompatibleSettings {}
fn incompatible(error: &anyhow::Error) -> bool {
    error.is::<UnsupportedSchema>() || error.is::<IncompatibleSettings>()
}
fn read_bytes(path: &Path) -> Result<Vec<u8>> {
    use std::io::Read;
    let file = fs::File::open(path)?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() <= MAX_CONFIG,
        "Settings must be a regular file no larger than 32 MiB"
    );
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_CONFIG, "Settings file too large");
    Ok(bytes)
}
pub fn read(path: &Path) -> Result<Settings> {
    decode(&read_bytes(path)?)
}
pub fn backup_path(path: &Path) -> PathBuf {
    path.with_extension("json.bak")
}
fn not_found(e: &anyhow::Error) -> bool {
    e.downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}
pub fn load(path: &Path) -> Result<(Settings, bool)> {
    match read(path) {
        Ok(s) => Ok((s, false)),
        Err(primary)
            if incompatible(&primary)
                || (!not_found(&primary) && !primary.is::<serde_json::Error>()) =>
        {
            Err(primary)
        }
        Err(primary) => match read(&backup_path(path)) {
            Ok(s) => Ok((s, true)),
            Err(backup) if not_found(&primary) && not_found(&backup) => {
                Ok((Settings::default(), false))
            }
            Err(backup) => Err(backup.context("Settings and recovery backup are unreadable")),
        },
    }
}
struct Cleanup(PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
fn stage_settings(path: &Path, s: &Settings) -> Result<(Cleanup, u128)> {
    s.validate()?;

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let tmp = path.with_extension(format!("json.{}.{nonce}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let cleanup = Cleanup(tmp);
    let written = write_bounded_json(
        std::io::BufWriter::with_capacity(64 * 1024, &mut file),
        s,
        MAX_CONFIG,
    )
    .and_then(|_| {
        file.sync_all()?;
        Ok(())
    });
    drop(file);
    written?;
    Ok((cleanup, nonce))
}
pub fn export_new(
    path: &Path,
    s: &Settings,
    publish_new: impl FnOnce(&Path, &Path) -> Result<()>,
) -> Result<()> {
    let (staged, _) = stage_settings(path, s)?;
    publish_new(&staged.0, path)
}
pub fn save(path: &Path, s: &Settings, replace: impl Fn(&Path, &Path) -> Result<()>) -> Result<()> {
    let (staged, nonce) = stage_settings(path, s)?;
    let previous = match read_bytes(path) {
        Ok(bytes) => Some(bytes),
        Err(e) if not_found(&e) => None,
        Err(e) => {
            return Err(e.context("Cannot read previous settings safely; refusing replacement"))
        }
    };
    let previous = match previous {
        Some(bytes) => match decode(&bytes) {
            Ok(_) => Some(bytes),
            Err(e) if incompatible(&e) => return Err(e),
            Err(_) => None,
        },
        None => None,
    };
    let b = backup_path(path);
    match read_bytes(&b) {
        Ok(bytes) => match decode(&bytes) {
            Err(e) if incompatible(&e) => return Err(e),
            _ => {}
        },
        Err(e) if not_found(&e) => {}
        Err(e) => return Err(e.context("Cannot read recovery backup safely; refusing replacement")),
    }
    if let Some(previous) = previous {
        let bt = path.with_extension(format!("bak.{}.{nonce}.tmp", std::process::id()));
        let mut backup = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&bt)?;
        let _backup_cleanup = Cleanup(bt.clone());
        let written = backup.write_all(&previous).and_then(|_| backup.sync_all());
        drop(backup);
        written?;
        replace(&bt, &b)?;
    }
    replace(&staged.0, path)
}

fn write_bounded_json(writer: impl Write, s: &Settings, limit: u64) -> Result<()> {
    struct Bounded<W> {
        inner: W,
        remaining: u64,
    }
    impl<W: Write> Write for Bounded<W> {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if buf.len() as u64 > self.remaining {
                return Err(std::io::Error::other("Settings too large"));
            }
            let n = self.inner.write(buf)?;
            self.remaining -= n as u64;
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.inner.flush()
        }
    }
    let mut bounded = Bounded {
        inner: writer,
        remaining: limit,
    };
    serde_json::to_writer_pretty(&mut bounded, s)?;
    bounded.flush()?;
    Ok(())
}
pub fn decode(bytes: &[u8]) -> Result<Settings> {
    ensure!(bytes.len() as u64 <= MAX_CONFIG, "Settings file too large");
    let mut value: serde_json::Value =
        serde_json::from_slice(bytes).context("Invalid settings JSON")?;
    let version = value
        .get("schema")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| IncompatibleSettings("Settings schema required".into()))?;
    if version == 0 {
        let obj = value
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("Expected settings object"))?;
        let defaults = serde_json::to_value(Settings::default())?;
        for (k, v) in defaults
            .as_object()
            .context("Default settings must be an object")?
        {
            if k != "schema" {
                obj.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        obj.insert("schema".into(), serde_json::json!(crate::SCHEMA));
    } else {
        if version != u64::from(crate::SCHEMA) {
            return Err(UnsupportedSchema(version).into());
        }
    }
    // A parseable document with unsupported fields or semantics is not
    // corruption. Never silently recover an older backup over these bytes.
    let s: Settings = serde_json::from_value(value)
        .map_err(|_| IncompatibleSettings("Invalid or unsupported settings fields".into()))?;
    s.validate()
        .map_err(|error| IncompatibleSettings(error.to_string()))?;
    Ok(s)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migrate_and_reject_future() {
        assert_eq!(decode(br#"{"schema":0}"#).unwrap().schema, crate::SCHEMA);
        assert!(decode(br#"{"schema":999}"#).is_err());
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    #[test]
    fn backup_survives_corruption_and_failed_replace() {
        let root = std::env::temp_dir().join(format!(
            "deskimpulse-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("settings.json");
        let a = Settings::default();
        let mut b = a.clone();
        b.theme = crate::Theme::Dark;
        let replace = |from: &Path, to: &Path| {
            if to.exists() {
                fs::remove_file(to)?;
            }
            fs::rename(from, to)?;
            Ok(())
        };
        save(&path, &a, replace).unwrap();
        save(&path, &b, replace).unwrap();
        assert_eq!(load(&path).unwrap().0, b);
        assert!(save(&path, &a, |_, _| anyhow::bail!("injected write failure")).is_err());
        assert_eq!(read(&backup_path(&path)).unwrap(), a);
        assert!(save(&path, &a, |from, to| {
            if to == path {
                anyhow::bail!("injected final replacement failure")
            }
            replace(from, to)
        })
        .is_err());
        assert_eq!(read(&path).unwrap(), b);
        assert_eq!(read(&backup_path(&path)).unwrap(), b);
        save(&path, &a, replace).unwrap();
        save(&path, &b, replace).unwrap();
        assert_eq!(load(&path).unwrap().0, b);
        fs::write(&path, b"broken").unwrap();
        assert_eq!(load(&path).unwrap(), (a, true));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn incompatible_primary_is_neither_recovered_from_old_backup_nor_overwritten() {
        let root = std::env::temp_dir().join(format!(
            "deskimpulse-future-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("settings.json");
        let future = br#"{"schema":999,"future_data":"must survive"}"#;
        fs::write(&path, future).unwrap();
        let backup = serde_json::to_vec(&Settings::default()).unwrap();
        fs::write(backup_path(&path), &backup).unwrap();
        assert!(load(&path).unwrap_err().is::<UnsupportedSchema>());
        let calls = std::cell::Cell::new(0);
        assert!(save(&path, &Settings::default(), |_, _| {
            calls.set(calls.get() + 1);
            Ok(())
        })
        .unwrap_err()
        .is::<UnsupportedSchema>());
        assert_eq!(calls.get(), 0);
        assert_eq!(fs::read(&path).unwrap(), future);
        assert_eq!(fs::read(backup_path(&path)).unwrap(), backup);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn incompatible_backup_is_preserved_when_primary_is_compatible() {
        let root = std::env::temp_dir().join(format!(
            "deskimpulse-future-backup-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("settings.json");
        let primary = serde_json::to_vec(&Settings::default()).unwrap();
        let future = br#"{"schema":999,"future_data":"preserve"}"#;
        fs::write(&path, &primary).unwrap();
        fs::write(backup_path(&path), future).unwrap();
        let calls = std::cell::Cell::new(0);
        assert!(save(&path, &Settings::default(), |_, _| {
            calls.set(calls.get() + 1);
            Ok(())
        })
        .unwrap_err()
        .is::<UnsupportedSchema>());
        assert_eq!(calls.get(), 0);
        assert_eq!(fs::read(&path).unwrap(), primary);
        assert_eq!(fs::read(backup_path(&path)).unwrap(), future);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn unreadable_primary_does_not_attempt_replacement() {
        let root = std::env::temp_dir().join(format!(
            "deskimpulse-invalid-primary-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = root.join("settings.json");
        assert_eq!(load(&path).unwrap(), (Settings::default(), false));
        fs::create_dir_all(&path).unwrap();
        let calls = std::cell::Cell::new(0);
        assert!(save(&path, &Settings::default(), |_, _| {
            calls.set(calls.get() + 1);
            Ok(())
        })
        .is_err());
        assert_eq!(calls.get(), 0);
        assert!(path.is_dir());
        assert!(load(&path).is_err());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;
    #[test]
    fn bounded_serializer_stops_before_exceeding_limit() {
        let mut bytes = Vec::new();
        assert!(write_bounded_json(&mut bytes, &Settings::default(), 32).is_err());
        assert!(bytes.len() <= 32);
        let mut full = Vec::new();
        write_bounded_json(&mut full, &Settings::default(), MAX_CONFIG).unwrap();
        assert_eq!(decode(&full).unwrap(), Settings::default());
    }
}

#[cfg(test)]
mod export_tests {
    use super::*;
    #[test]
    fn failed_export_publication_cleans_staging_and_keeps_destination() {
        let root = std::env::temp_dir().join(format!(
            "deskimpulse-export-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let target = root.join("export.json");
        fs::write(&target, b"unrelated file").unwrap();
        let err = export_new(&target, &Settings::default(), |staged, dest| {
            assert_eq!(read(staged).unwrap(), Settings::default());
            assert_eq!(dest, target);
            anyhow::bail!("injected publication failure")
        });
        assert!(err.is_err());
        assert_eq!(fs::read(&target).unwrap(), b"unrelated file");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn future_backup_protects_missing_primary_from_new_save() {
        let root = std::env::temp_dir().join(format!(
            "deskimpulse-backup-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let target = root.join("settings.json");
        let future = br#"{"schema":999,"keep":true}"#;
        fs::write(backup_path(&target), future).unwrap();
        assert!(save(&target, &Settings::default(), |_, _| panic!(
            "must not publish"
        ))
        .unwrap_err()
        .is::<UnsupportedSchema>());
        assert!(!target.exists());
        assert_eq!(fs::read(backup_path(&target)).unwrap(), future);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;
    use crate::*;
    #[test]
    fn formerly_accepted_workflow_never_falls_back_or_overwrites_either_file() {
        let root = std::env::temp_dir().join(format!(
            "deskimpulse-compat-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("settings.json");
        let focus = |id: &str, window| ActionSpec {
            id: id.into(),
            name: id.into(),
            action: Action::Focus {
                window,
                toggle: false,
                placement: None,
            },
        };
        let step = |id: &str| Step {
            action: id.into(),
            condition: Condition::Always,
            continue_on_error: false,
            timeout_ms: 1000,
        };
        let old = Settings {
            actions: vec![
                focus("producer", WindowTarget::Foreground),
                focus("consumer", WindowTarget::Output("producer".into())),
                ActionSpec {
                    id: "flow".into(),
                    name: "flow".into(),
                    action: Action::Workflow {
                        steps: vec![step("consumer"), step("producer")],
                    },
                },
            ],
            ..Settings::default()
        };
        let primary = serde_json::to_vec(&old).unwrap();
        let backup = serde_json::to_vec(&Settings::default()).unwrap();
        fs::write(&path, &primary).unwrap();
        fs::write(backup_path(&path), &backup).unwrap();
        assert!(load(&path).unwrap_err().is::<IncompatibleSettings>());
        assert!(save(&path, &Settings::default(), |_, _| panic!(
            "must not replace"
        ))
        .unwrap_err()
        .is::<IncompatibleSettings>());
        assert_eq!(fs::read(&path).unwrap(), primary);
        assert_eq!(fs::read(backup_path(&path)).unwrap(), backup);
        fs::write(&path, &backup).unwrap();
        fs::write(backup_path(&path), &primary).unwrap();
        assert!(save(&path, &Settings::default(), |_, _| panic!(
            "must not replace backup"
        ))
        .is_err());
        assert_eq!(fs::read(backup_path(&path)).unwrap(), primary);
        fs::remove_dir_all(root).unwrap();
    }
}
