//! Config persistence: TOML load/save, v1 -> v2 migration, atomic writes and path resolution.

use std::fs;
use std::path::{Path, PathBuf};

use thiserror::Error;

use super::*;
use serde::de::Error as _;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read config {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to parse config {path}: {source}")]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error("failed to serialize config: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("failed to write config {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl Config {
    /// Load config from `path`, migrating v1 -> v2 if needed, or return defaults if missing.
    pub fn load_from_path(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let path = path.as_ref();
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_toml_str(&text).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Parse a TOML config string, automatically migrating v1 schemas to v2.
    pub fn from_toml_str(text: &str) -> Result<Self, toml::de::Error> {
        let raw_table: toml::Value = toml::from_str(text)?;
        let raw_version = raw_table
            .get("version")
            .and_then(toml::Value::as_integer)
            .unwrap_or(1) as u32;
        // Never silently rewrite a config produced by a newer release: saving it
        // through this build would set `version = 2` and drop nested v3 fields.
        if raw_version > CONFIG_VERSION {
            return Err(toml::de::Error::custom(format!(
                "config version {raw_version} is newer than supported {CONFIG_VERSION}; \
                 refusing to downgrade it"
            )));
        }
        let has_v2_layout = raw_table.get("layout").is_some();
        let has_v2_surface = raw_table.get("surface").is_some();
        let has_v2_typography = raw_table.get("typography").is_some();

        let mut config: Self = toml::from_str(text)?;
        if raw_version < 2 {
            config.migrate_v1_to_v2(!has_v2_layout, !has_v2_surface, !has_v2_typography);
        }
        config.normalize();
        Ok(config)
    }

    /// Project legacy v1 `[taskbar]` and `[[items]]` fields into the v2 sections
    /// when those v2 sections were absent in the loaded file.
    pub fn migrate_v1_to_v2(
        &mut self,
        inherit_layout: bool,
        inherit_surface: bool,
        inherit_typography: bool,
    ) {
        if inherit_layout {
            self.layout.rows = self.taskbar.rows;
            self.layout.width_mode = WidthMode::Fixed(self.taskbar.width);
            self.layout.height = self.taskbar.height;
            self.layout.gap_x = self.taskbar.item_space;
            self.layout.column_sizing = ColumnSizing::Equal;
            self.layout.fill_order = FillOrder::ColumnMajor;
            self.layout.exact_physical_size = true;
        }
        if inherit_surface {
            self.surface.opacity = self.taskbar.opacity;
            self.surface.background_mode = BackgroundMode::SolidAuto;
            self.surface.padding = EdgeInsets {
                top: 1,
                right: 3,
                bottom: 1,
                left: 3,
            };
            self.surface.cell_padding = AxisPadding { x: 2, y: 0 };
        }
        if inherit_typography {
            let family = self.taskbar.font_name.clone();
            let size = self.taskbar.font_size as f32;
            self.typography.label.family = family.clone();
            self.typography.label.size_pt = size;
            self.typography.value.family = family.clone();
            self.typography.value.size_pt = size;
            self.typography.unit.family = family;
            self.typography.unit.size_pt = (size - 0.5).max(6.0);
        }

        for (index, item) in self.items.iter_mut().enumerate() {
            if item.source.is_none() {
                item.source = Some(MetricSource::from(item.id));
            }
            if item.uid.is_empty() {
                item.uid = format!("{}_{index}", legacy_uid_prefix(item.id));
            }
            if item.color_rule.is_none()
                && let Some(hex) = item.color.as_deref()
            {
                item.color_rule = ColorRule::static_hex(hex);
            }
        }
        self.version = CONFIG_VERSION;
    }

    /// Clamp invalid values and keep legacy `[taskbar]` mirror fields synchronized
    /// so Phase-0/GDI callers and v2 D2D callers observe consistent dimensions.
    pub fn normalize(&mut self) {
        if self.version < CONFIG_VERSION {
            self.version = CONFIG_VERSION;
        }
        if self.items.is_empty() {
            self.items = default_items();
        }

        self.general.poll_interval_ms = self
            .general
            .poll_interval_ms
            .clamp(MIN_POLL_INTERVAL_MS, MAX_POLL_INTERVAL_MS);
        self.general.gpu_poll_ms = self
            .general
            .gpu_poll_ms
            .clamp(MIN_GPU_POLL_MS, MAX_GPU_POLL_MS);

        self.surface.normalize();
        self.layout.normalize();
        self.typography.normalize();
        self.format.normalize();
        self.flyout.normalize();

        for (index, item) in self.items.iter_mut().enumerate() {
            item.normalize(index);
        }

        // Clamp taskbar positioning fields.
        self.taskbar.x_offset = self.taskbar.x_offset.clamp(-2000, 2000);
        self.taskbar.y_offset = self.taskbar.y_offset.clamp(-2000, 2000);
        self.taskbar.left_space_win11 = self.taskbar.left_space_win11.clamp(0, 800);
        self.taskbar.right_space_fallback = self.taskbar.right_space_fallback.clamp(0, 800);
        self.taskbar.snap_distance = self.taskbar.snap_distance.clamp(0, 32);

        // Keep legacy v1 fields synced from v2 canonical sections.
        self.taskbar.rows = self.layout.rows;
        self.taskbar.item_space = self.layout.gap_x;
        self.taskbar.opacity = self.surface.opacity;
        self.taskbar.font_name = self.typography.value.family.clone();
        self.taskbar.font_size = self.typography.value.size_pt.round().clamp(6.0, 24.0) as i32;
        if let WidthMode::Fixed(w) = self.layout.width_mode {
            self.taskbar.width = w;
        } else {
            self.taskbar.width = self.taskbar.width.clamp(120, 2000);
        }
        if self.layout.height > 0 {
            self.taskbar.height = self.layout.height.clamp(20, 200);
        } else {
            self.taskbar.height = self.taskbar.height.clamp(20, 200);
        }
    }

    pub fn load() -> Result<Self, ConfigError> {
        Self::load_from_path(Self::default_path())
    }

    /// Compute deterministic FNV-1a 64-bit hash of the normalized canonical TOML representation.
    pub fn canonical_hash(&self) -> u64 {
        let mut normalized = self.clone();
        normalized.normalize();
        match toml::to_string_pretty(&normalized) {
            Ok(text) => config_hash_bytes(text.as_bytes()),
            Err(_) => 0,
        }
    }

    /// Save atomically: normalize/clamp, write temp file + `sync_all`, then replace via
    /// Win32 `ReplaceFileW` (creating `.bak` atomically) with a safe rename fallback.
    /// Returns the FNV-1a 64-bit hash of the exact bytes written to disk.
    pub fn save_to_path_returning_hash(&self, path: impl AsRef<Path>) -> Result<u64, ConfigError> {
        use std::io::Write;

        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| ConfigError::Write {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let mut normalized = self.clone();
        normalized.normalize();
        let text = toml::to_string_pretty(&normalized)?;
        let bytes = text.as_bytes();
        let hash = config_hash_bytes(bytes);

        let tmp = path.with_extension("toml.tmp");
        {
            let mut f = fs::File::create(&tmp).map_err(|source| ConfigError::Write {
                path: tmp.clone(),
                source,
            })?;
            f.write_all(bytes).map_err(|source| ConfigError::Write {
                path: tmp.clone(),
                source,
            })?;
            let _ = f.sync_all();
        }

        if path.exists() {
            let bak = path.with_extension("toml.bak");
            if !replace_file_atomic(path, &tmp, &bak) {
                // Best-effort backup; a failed copy must not lose the live file.
                if let Err(err) = fs::copy(path, &bak) {
                    tracing::warn!(
                        path = %bak.display(),
                        %err,
                        "failed to refresh the config backup; continuing with the save"
                    );
                }
                // `fs::rename` maps to MoveFileExW(MOVEFILE_REPLACE_EXISTING), so the live
                // file is replaced atomically. Never remove it first: a crash in between
                // would leave no config at all.
                fs::rename(&tmp, path).map_err(|source| ConfigError::Write {
                    path: path.to_path_buf(),
                    source,
                })?;
            }
        } else {
            fs::rename(&tmp, path).map_err(|source| ConfigError::Write {
                path: path.to_path_buf(),
                source,
            })?;
        }

        Ok(hash)
    }

    /// Save atomically: write temp file, keep `.bak`, and replace via `ReplaceFileW`.
    pub fn save_to_path(&self, path: impl AsRef<Path>) -> Result<(), ConfigError> {
        self.save_to_path_returning_hash(path).map(|_| ())
    }

    pub fn save(&self) -> Result<(), ConfigError> {
        self.save_to_path(Self::default_path())
    }

    /// `%APPDATA%\OxideMonitor\config.toml`
    pub fn default_path() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("OxideMonitor").join("config.toml")
    }

    /// Portable mode: `config.toml` next to the executable.
    pub fn portable_path() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("config.toml")
    }

    /// Use portable config when explicitly requested or when a portable file exists.
    pub fn resolve_path() -> PathBuf {
        if std::env::var_os("OXIDE_PORTABLE").is_some() {
            return Self::portable_path();
        }
        let portable = Self::portable_path();
        if portable.exists() {
            return portable;
        }
        Self::default_path()
    }
}

/// Deterministic FNV-1a 64-bit hash for config file contents and IPC optimistic concurrency.
pub fn config_hash_bytes(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(windows)]
fn replace_file_atomic(target: &Path, replacement: &Path, backup: &Path) -> bool {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    const REPLACEFILE_IGNORE_MERGE_ERRORS: u32 = 0x0000_0002;

    unsafe extern "system" {
        fn ReplaceFileW(
            lp_replaced_file_name: *const u16,
            lp_replacement_file_name: *const u16,
            lp_backup_file_name: *const u16,
            dw_replace_flags: u32,
            lp_exclude: *mut c_void,
            lp_reserved: *mut c_void,
        ) -> i32;
    }

    let to_wide = |p: &Path| -> Vec<u16> {
        p.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };

    let target_w = to_wide(target);
    let replacement_w = to_wide(replacement);
    let backup_w = to_wide(backup);

    unsafe {
        ReplaceFileW(
            target_w.as_ptr(),
            replacement_w.as_ptr(),
            backup_w.as_ptr(),
            REPLACEFILE_IGNORE_MERGE_ERRORS,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ) != 0
    }
}

#[cfg(not(windows))]
fn replace_file_atomic(_target: &Path, _replacement: &Path, _backup: &Path) -> bool {
    false
}

fn legacy_uid_prefix(id: ItemId) -> &'static str {
    match id {
        ItemId::Up => "net_up",
        ItemId::Down => "net_down",
        ItemId::Cpu => "cpu",
        ItemId::Memory => "mem",
        ItemId::Gpu => "gpu",
        ItemId::CpuTemp => "cpu_temp",
        ItemId::GpuTemp => "gpu_temp",
        ItemId::HddTemp => "hdd_temp",
        ItemId::HddUsage => "hdd_usage",
        ItemId::CpuFreq => "cpu_freq",
        ItemId::TotalSpeed => "total_speed",
        ItemId::TodayTraffic => "today_traffic",
    }
}
