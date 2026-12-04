//! Runtime `[general]` sensor settings for the sensor thread.
//!
//! The UI owns `config.toml` hot reload and is the only writer of the file, so
//! the sensor thread never writes anything: it only mirrors the `[general]`
//! section into the shared [`SensorSettings`] handle that
//! `spawn_sensor_thread` was given. A Settings Apply / preset / external edit
//! therefore reaches the samplers (poll cadence, GPU interval, disk index,
//! ACPI source, network adapter, preferred GPU) within one tick instead of
//! needing a restart.
//!
//! ## Optional UI hook
//!
//! The ideal path is for the UI to publish the settings it already applied:
//! `Ui::set_sensor_settings_handle(Arc<Mutex<SensorSettings>>)` plus one
//! `publish_settings(&handle, SensorSettings::from_config(&config))` call in
//! `window.rs::apply_config`, right next to `publish_provider_config()`. Until
//! oxide-ui owns such a handle, [`GeneralPublisher`] provides the same effect
//! by watching the file the UI writes, and stays a harmless safety net after.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use oxide_core::Config;
use oxide_sensors::SensorSettings;

/// Shared handle between the composition root, the sensor thread and (once the
/// UI is wired up) the UI's config-apply path.
pub type SensorSettingsHandle = Arc<Mutex<SensorSettings>>;

/// Clone the settings under a short lock; a poisoned lock still yields values.
pub fn clone_settings(handle: &Mutex<SensorSettings>) -> SensorSettings {
    match handle.lock() {
        Ok(guard) => guard.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

/// Publish a new snapshot into the shared handle.
pub fn publish_settings(handle: &Mutex<SensorSettings>, settings: SensorSettings) {
    match handle.lock() {
        Ok(mut guard) => *guard = settings,
        Err(poisoned) => *poisoned.into_inner() = settings,
    }
}

/// Cheap content stamp: length plus a 64-bit FNV-1a hash of the bytes.
///
/// `len + mtime` is not enough on its own: NTFS timestamps come from a ~15 ms
/// resolution clock, so two consecutive saves can look identical. The metadata
/// check below avoids the read entirely in the common case; the hash still
/// guards the rarer "same size and mtime" rewrite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfigStamp {
    len: u64,
    hash: u64,
}

impl ConfigStamp {
    fn of(bytes: &[u8]) -> Self {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        Self {
            len: bytes.len() as u64,
            hash,
        }
    }
}

/// Metadata fingerprint used as a zero-read fast path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileMeta {
    len: u64,
    mtime_nanos: u128,
}

fn read_meta(path: &std::path::Path) -> Option<FileMeta> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    Some(FileMeta {
        len: meta.len(),
        mtime_nanos,
    })
}

/// Watches `config.toml` and publishes `[general]` changes.
pub struct GeneralPublisher {
    path: PathBuf,
    /// Metadata of the last file that was actually read.
    meta: Option<FileMeta>,
    stamp: Option<ConfigStamp>,
    /// Stamp of the bytes that failed to parse, so the failure is logged once.
    failed: Option<ConfigStamp>,
}

impl GeneralPublisher {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            meta: None,
            stamp: None,
            failed: None,
        }
    }

    /// Re-read the file when it changed and publish the new settings.
    ///
    /// Returns the published snapshot, or `None` when nothing changed or the
    /// file is currently missing/unreadable/being written.
    pub fn poll(&mut self, handle: &Mutex<SensorSettings>) -> Option<SensorSettings> {
        let Some(meta) = read_meta(&self.path) else {
            if self.meta.take().is_some() {
                // The UI rewrites the file with an atomic replace; a short window
                // with no file is normal, so keep the last accepted content.
                tracing::debug!(path = %self.path.display(), "config.toml is unreadable");
            }
            return None;
        };

        // Fast path: length + mtime unchanged -> zero file reads. This is the
        // normal 1 Hz case; the UI writes only on Settings Apply.
        if self.meta == Some(meta) {
            return None;
        }

        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(err) => {
                if self.stamp.is_some() {
                    tracing::debug!(path = %self.path.display(), %err, "config.toml is unreadable");
                }
                return None;
            }
        };

        // Remember the metadata even if parsing fails: an unchanged invalid file
        // must not be re-read on every tick.
        self.meta = Some(meta);
        let stamp = ConfigStamp::of(&bytes);
        if self.stamp == Some(stamp) {
            return None;
        }

        let config = match std::str::from_utf8(&bytes)
            .map_err(|err| format!("invalid UTF-8: {err}"))
            .and_then(|text| Config::from_toml_str(text).map_err(|err| err.to_string()))
        {
            Ok(config) => config,
            Err(err) => {
                if self.failed != Some(stamp) {
                    self.failed = Some(stamp);
                    tracing::debug!(
                        path = %self.path.display(),
                        %err,
                        "config.toml is not valid yet; keeping the active sensor settings"
                    );
                }
                return None;
            }
        };

        self.stamp = Some(stamp);
        self.failed = None;
        let settings = SensorSettings::from_config(&config);
        publish_settings(handle, settings.clone());
        Some(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0);
            let path = std::env::temp_dir().join(format!(
                "oxide-runtime-settings-{}-{unique}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).expect("temp dir");
            Self(path)
        }

        fn file(&self) -> PathBuf {
            self.0.join("config.toml")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn save(path: &Path, disk_index: Option<u32>) {
        let mut config = Config::default();
        config.general.disk_index = disk_index;
        config.save_to_path(path).expect("save config");
    }

    #[test]
    fn publishes_general_changes_once_per_file_change() {
        let dir = TempDir::new();
        let path = dir.file();
        save(&path, None);

        let handle = Arc::new(Mutex::new(SensorSettings::default()));
        let mut publisher = GeneralPublisher::new(path.clone());

        let published = publisher.poll(&handle).expect("initial read");
        assert_eq!(published.disk_index(), None);
        assert_eq!(clone_settings(&handle).disk_index(), None);

        // Unchanged file: no work, no publish.
        assert!(publisher.poll(&handle).is_none());

        // Settings Apply rewrites the file; the change is picked up.
        save(&path, Some(2));
        let published = publisher.poll(&handle).expect("change detected");
        assert_eq!(published.disk_index(), Some(2));
        assert_eq!(clone_settings(&handle).disk_index(), Some(2));
        assert!(publisher.poll(&handle).is_none());
    }

    #[test]
    fn rewriting_identical_content_does_not_republish() {
        let dir = TempDir::new();
        let path = dir.file();
        save(&path, Some(1));

        let handle = Arc::new(Mutex::new(SensorSettings::default()));
        let mut publisher = GeneralPublisher::new(path.clone());
        publisher.poll(&handle).expect("initial read");

        // Same bytes (e.g. a touch or a redundant Settings save): metadata may
        // change, but the content hash must suppress a second publish.
        let bytes = std::fs::read(&path).expect("read config");
        std::fs::write(&path, bytes).expect("rewrite config");
        assert!(publisher.poll(&handle).is_none());
    }

    #[test]
    fn an_invalid_file_keeps_the_active_settings_and_is_not_stamped() {
        let dir = TempDir::new();
        let path = dir.file();
        save(&path, Some(1));

        let handle = Arc::new(Mutex::new(SensorSettings::default()));
        let mut publisher = GeneralPublisher::new(path.clone());
        publisher.poll(&handle).expect("valid read");

        std::fs::write(&path, "this is not = toml [[[").expect("write garbage");
        assert!(publisher.poll(&handle).is_none());
        assert_eq!(clone_settings(&handle).disk_index(), Some(1));

        // A later valid write is still detected.
        save(&path, Some(3));
        let published = publisher.poll(&handle).expect("recovered");
        assert_eq!(published.disk_index(), Some(3));
    }

    #[test]
    fn a_missing_file_is_ignored() {
        let dir = TempDir::new();
        let handle = Arc::new(Mutex::new(SensorSettings::default()));
        let mut publisher = GeneralPublisher::new(dir.file());
        assert!(publisher.poll(&handle).is_none());
        assert_eq!(clone_settings(&handle), SensorSettings::default());
    }

    #[test]
    fn the_stamp_sees_same_length_rewrites() {
        let first = ConfigStamp::of(b"aaaa");
        let second = ConfigStamp::of(b"aaab");
        assert_eq!(first.len, second.len);
        assert_ne!(first, second);
        assert_eq!(first, ConfigStamp::of(b"aaaa"));
    }
}
