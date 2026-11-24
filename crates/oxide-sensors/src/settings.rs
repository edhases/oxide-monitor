//! Live sensor settings shared between the composition root and the sensor thread.
//!
//! [`NativeSensors::new`](crate::NativeSensors::new) reads the `[general]` section
//! of the config once, so before this type every sampler-level option (poll
//! cadence, GPU poll interval, disk index, ACPI preference, network adapter,
//! preferred GPU) needed a process restart. [`SensorSettings`] is a cheap,
//! value-comparable snapshot of exactly the fields the samplers consume, so the
//! sensor loop can detect a change and rebuild only what actually changed.

use std::time::{Duration, Instant};

use oxide_core::{Config, CpuTempSource};

/// Protect the samplers and the UI from a pathological config value.
pub const MIN_POLL_INTERVAL_MS: u64 = 250;
pub const MAX_POLL_INTERVAL_MS: u64 = 10_000;

/// Mirrors the clamp applied by `GpuSampler::new_with_interval`.
pub const MIN_GPU_POLL_MS: u64 = 250;
pub const MAX_GPU_POLL_MS: u64 = 60_000;

/// The subset of `general.*` that affects sampling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SensorSettings {
    poll_interval_ms: u64,
    gpu_poll_ms: u64,
    cpu_temp_source: CpuTempSource,
    disk_index: Option<u32>,
    adapter: Option<String>,
    adapter_luid: Option<u64>,
    default_gpu_luid: Option<u64>,
}

impl Default for SensorSettings {
    fn default() -> Self {
        Self::from_config(&Config::default())
    }
}

impl SensorSettings {
    /// Take the sampler-relevant fields from a (possibly user-edited) config.
    ///
    /// Everything is clamped/normalised here so a comparison between two
    /// instances never reports a change that the samplers would ignore.
    pub fn from_config(config: &Config) -> Self {
        let general = &config.general;
        Self {
            poll_interval_ms: general
                .poll_interval_ms
                .clamp(MIN_POLL_INTERVAL_MS, MAX_POLL_INTERVAL_MS),
            gpu_poll_ms: general.gpu_poll_ms.clamp(MIN_GPU_POLL_MS, MAX_GPU_POLL_MS),
            cpu_temp_source: general.cpu_temp_source,
            disk_index: general.disk_index,
            adapter: general
                .adapter
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(ToOwned::to_owned),
            // 0 is documented as "auto-select" for both LUID fields.
            adapter_luid: general.adapter_luid.filter(|luid| *luid != 0),
            default_gpu_luid: general.default_gpu_luid.filter(|luid| *luid != 0),
        }
    }

    /// Sensor thread tick period.
    pub fn poll_interval(&self) -> Duration {
        Duration::from_millis(self.poll_interval_ms)
    }

    pub fn poll_interval_ms(&self) -> u64 {
        self.poll_interval_ms
    }

    /// Minimum time between idle NVML probes.
    pub fn gpu_poll_ms(&self) -> u64 {
        self.gpu_poll_ms
    }

    pub fn cpu_temp_source(&self) -> CpuTempSource {
        self.cpu_temp_source
    }

    /// Explicit primary disk (`PhysicalDriveN`), `None` means auto.
    pub fn disk_index(&self) -> Option<u32> {
        self.disk_index
    }

    /// Explicit network adapter alias/description, `None` means auto.
    pub fn adapter(&self) -> Option<&str> {
        self.adapter.as_deref()
    }

    /// Explicit primary GPU LUID. `default_gpu_luid` wins over `adapter_luid`
    /// (the latter is kept for configs written by older Settings builds).
    pub fn preferred_gpu_luid(&self) -> Option<u64> {
        self.default_gpu_luid.or(self.adapter_luid)
    }
}

/// Absolute deadline for the next tick.
///
/// The loop sleeps to `last + interval` rather than for a fixed duration after
/// the work finished, so a slow provider call cannot stretch the period. When
/// the work already overran the deadline (or the configured interval shrank),
/// the returned deadline is `now`: the next tick starts immediately instead of
/// firing a burst of catch-up ticks.
pub fn next_deadline(last: Instant, interval: Duration, now: Instant) -> Instant {
    let scheduled = last + interval;
    if scheduled > now { scheduled } else { now }
}

/// Time to sleep until `deadline`; zero when it already passed.
pub fn time_until(deadline: Instant, now: Instant) -> Duration {
    deadline.saturating_duration_since(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config_with(poll: u64, gpu_poll: u64) -> Config {
        let mut config = Config::default();
        config.general.poll_interval_ms = poll;
        config.general.gpu_poll_ms = gpu_poll;
        config
    }

    #[test]
    fn clamps_the_poll_interval_and_gpu_interval() {
        let fast = SensorSettings::from_config(&config_with(1, 1));
        assert_eq!(fast.poll_interval_ms(), MIN_POLL_INTERVAL_MS);
        assert_eq!(fast.gpu_poll_ms(), MIN_GPU_POLL_MS);

        let slow = SensorSettings::from_config(&config_with(60_000, 600_000));
        assert_eq!(slow.poll_interval_ms(), MAX_POLL_INTERVAL_MS);
        assert_eq!(slow.gpu_poll_ms(), MAX_GPU_POLL_MS);

        let sane = SensorSettings::from_config(&config_with(1_500, 4_000));
        assert_eq!(sane.poll_interval(), Duration::from_millis(1_500));
        assert_eq!(sane.gpu_poll_ms(), 4_000);
    }

    #[test]
    fn normalises_empty_adapter_and_zero_luids_to_auto() {
        let mut config = Config::default();
        config.general.adapter = Some("   ".to_string());
        config.general.adapter_luid = Some(0);
        config.general.default_gpu_luid = Some(0);
        let settings = SensorSettings::from_config(&config);
        assert_eq!(settings.adapter(), None);
        assert_eq!(settings.preferred_gpu_luid(), None);
        // A normalised empty adapter equals the default (no spurious change).
        assert_eq!(settings, SensorSettings::default());

        config.general.adapter = Some("  Ethernet ".to_string());
        config.general.adapter_luid = Some(0xA);
        let settings = SensorSettings::from_config(&config);
        assert_eq!(settings.adapter(), Some("Ethernet"));
        assert_eq!(settings.preferred_gpu_luid(), Some(0xA));
    }

    #[test]
    fn default_gpu_luid_wins_over_the_legacy_adapter_luid() {
        let mut config = Config::default();
        config.general.adapter_luid = Some(0x1111);
        config.general.default_gpu_luid = Some(0x2222);
        assert_eq!(
            SensorSettings::from_config(&config).preferred_gpu_luid(),
            Some(0x2222)
        );

        config.general.default_gpu_luid = None;
        assert_eq!(
            SensorSettings::from_config(&config).preferred_gpu_luid(),
            Some(0x1111)
        );
    }

    #[test]
    fn change_detection_ignores_unrelated_fields() {
        let mut config = Config::default();
        let before = SensorSettings::from_config(&config);
        config.general.language = "en".to_string();
        config.general.active_preset = "gamer-sparklines".to_string();
        assert_eq!(SensorSettings::from_config(&config), before);

        config.general.disk_index = Some(2);
        assert_ne!(SensorSettings::from_config(&config), before);
    }

    #[test]
    fn next_deadline_counts_from_the_tick_start() {
        let base = Instant::now();
        let interval = Duration::from_millis(1_000);

        // Typical case: the work finished early, sleep to last + interval.
        let now = base + Duration::from_millis(100);
        assert_eq!(
            next_deadline(base, interval, now),
            base + Duration::from_millis(1_000)
        );

        // Slow work: do not schedule in the past and do not burst.
        let late = base + Duration::from_millis(3_500);
        assert_eq!(next_deadline(base, interval, late), late);
    }

    #[test]
    fn time_until_saturates_when_the_deadline_passed() {
        let base = Instant::now();
        assert_eq!(
            time_until(base + Duration::from_millis(250), base),
            Duration::from_millis(250)
        );
        assert_eq!(
            time_until(base, base + Duration::from_millis(5)),
            Duration::ZERO
        );
    }
}
