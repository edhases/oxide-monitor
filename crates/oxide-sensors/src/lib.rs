//! Native, non-admin sensor providers.
//!
//! [`NativeSensors`] owns the network, CPU, memory, disk, ACPI and GPU samplers.
//! It deliberately contains no kernel driver and requires no elevation:
//! everything here is IP Helper, PDH, `GlobalMemoryStatusEx` or a storage
//! property IOCTL. Every source degrades to an empty/`None` value instead of
//! failing the snapshot.
//!
//! Sampler-level options live in [`SensorSettings`]; [`NativeSensors::reconfigure`]
//! rebuilds only the samplers whose inputs changed, so Settings Apply / config
//! hot reload reach disk, adapter, thermal-source and GPU selection without a
//! process restart.

mod acpi;
mod cpu;
mod disk;
mod memory;
mod network;
mod pdh;
mod settings;

use std::time::Instant;

use oxide_core::{Config, GpuSample, GpuVendor, Snapshot, TempSource};
use oxide_gpu::GpuSampler;

use crate::acpi::AcpiSampler;
use crate::cpu::CpuSampler;
use crate::disk::DiskSampler;
use crate::memory::MemorySampler;
use crate::network::NetworkSampler;

pub use settings::{
    MAX_GPU_POLL_MS, MAX_POLL_INTERVAL_MS, MIN_GPU_POLL_MS, MIN_POLL_INTERVAL_MS, SensorSettings,
    next_deadline, time_until,
};

/// Owns the native samplers and produces one immutable [`Snapshot`] per poll.
pub struct NativeSensors {
    network: NetworkSampler,
    cpu: CpuSampler,
    memory: MemorySampler,
    disk: DiskSampler,
    acpi: AcpiSampler,
    gpu: GpuSampler,
    settings: SensorSettings,
    seq: u64,
}

impl NativeSensors {
    pub fn new(config: Config) -> Self {
        Self::with_settings(&SensorSettings::from_config(&config))
    }

    /// Build the samplers for an explicit settings snapshot.
    pub fn with_settings(settings: &SensorSettings) -> Self {
        Self {
            network: NetworkSampler::new(settings.adapter()),
            cpu: CpuSampler::new(),
            memory: MemorySampler::new(),
            disk: DiskSampler::new(settings.disk_index()),
            acpi: AcpiSampler::new(settings.cpu_temp_source()),
            gpu: GpuSampler::new_with_interval(settings.gpu_poll_ms()),
            settings: settings.clone(),
            seq: 0,
        }
    }

    pub fn settings(&self) -> &SensorSettings {
        &self.settings
    }

    /// Apply a new settings snapshot.
    ///
    /// Only the samplers whose inputs actually changed are rebuilt so the CPU
    /// load and network rate histories survive an unrelated edit. Returns
    /// `true` when something was rebuilt.
    pub fn reconfigure(&mut self, settings: &SensorSettings) -> bool {
        if &self.settings == settings {
            return false;
        }

        if self.settings.adapter() != settings.adapter() {
            self.network = NetworkSampler::new(settings.adapter());
        }
        if self.settings.disk_index() != settings.disk_index() {
            self.disk = DiskSampler::new(settings.disk_index());
        }
        if self.settings.cpu_temp_source() != settings.cpu_temp_source() {
            self.acpi = AcpiSampler::new(settings.cpu_temp_source());
        }
        if self.settings.gpu_poll_ms() != settings.gpu_poll_ms() {
            self.gpu = GpuSampler::new_with_interval(settings.gpu_poll_ms());
        }

        self.settings = settings.clone();
        true
    }

    /// Sample every source once. Never panics: unavailable sources yield
    /// defaults or `None`. The snapshot owns sequencing and its capture time.
    pub fn poll(&mut self) -> Snapshot {
        let network = self.network.poll();
        let mut cpu = self.cpu.poll();
        let memory = self.memory.poll();
        let disks = self.disk.poll_all();
        let disk = self.disk.primary_from(&disks);
        let gpus = self.gpu.poll_all();
        let gpu = select_primary_gpu(&gpus, self.settings.preferred_gpu_luid());

        if let Some(temp_c) = self.acpi.poll(cpu.usage_pct) {
            cpu.temp_c = Some(temp_c);
            cpu.temp_source = TempSource::Acpi;
        }

        self.seq = self.seq.wrapping_add(1);
        Snapshot {
            seq: self.seq,
            captured_at: Instant::now(),
            network,
            cpu,
            memory,
            gpu,
            gpus,
            disk,
            disks,
            providers: Vec::new(),
            provider_updates: Vec::new(),
            pawnio: oxide_core::PawnioStatus::default(),
        }
    }
}

/// Primary GPU for the single-GPU widget.
///
/// An explicitly configured LUID (`general.default_gpu_luid` /
/// `general.adapter_luid`) wins when that adapter is present. Otherwise a
/// discrete NVIDIA/AMD adapter with data (largest dedicated VRAM) is preferred,
/// then the first non-Microsoft adapter, then the first adapter, then an empty
/// default.
fn select_primary_gpu(gpus: &[GpuSample], preferred_luid: Option<u64>) -> GpuSample {
    if let Some(luid) = preferred_luid
        && let Some(sample) = gpus.iter().find(|gpu| gpu.luid == Some(luid))
    {
        return sample.clone();
    }

    gpus.iter()
        .filter(|gpu| matches!(gpu.vendor, GpuVendor::Nvidia | GpuVendor::Amd))
        .max_by_key(|gpu| gpu.dedicated_vram_bytes.unwrap_or(0))
        .or_else(|| gpus.iter().find(|gpu| gpu.vendor != GpuVendor::Microsoft))
        .or_else(|| gpus.first())
        .cloned()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use oxide_core::{Config, GpuSample, GpuVendor};

    use super::{NativeSensors, SensorSettings, select_primary_gpu};

    fn gpu(name: &str, vendor: GpuVendor, luid: u64, vram: Option<u64>) -> GpuSample {
        GpuSample {
            name: name.to_string(),
            vendor,
            luid: Some(luid),
            usage_pct: Some(1.0),
            dedicated_vram_bytes: vram,
            ..GpuSample::default()
        }
    }

    #[test]
    fn configured_luid_selects_that_adapter() {
        let gpus = vec![
            gpu("NVIDIA RTX 4070", GpuVendor::Nvidia, 0x1111, Some(8 << 30)),
            gpu("Intel UHD", GpuVendor::Intel, 0x2222, Some(0)),
        ];
        assert_eq!(
            select_primary_gpu(&gpus, Some(0x2222)).name,
            "Intel UHD",
            "the explicit choice must beat the larger-VRAM heuristic"
        );
        // An LUID that is not present falls back to the automatic choice.
        assert_eq!(
            select_primary_gpu(&gpus, Some(0x9999)).name,
            "NVIDIA RTX 4070"
        );
        assert_eq!(select_primary_gpu(&gpus, None).name, "NVIDIA RTX 4070");
    }

    #[test]
    fn auto_selection_still_falls_back_to_the_first_adapter() {
        let gpus = vec![gpu("Basic Render", GpuVendor::Microsoft, 0x1, Some(0))];
        assert_eq!(select_primary_gpu(&gpus, Some(0x2)).name, "Basic Render");
        assert!(select_primary_gpu(&[], Some(0x1)).name.is_empty());
    }

    #[test]
    fn reconfigure_reports_only_real_changes() {
        let config = Config::default();
        let base = SensorSettings::from_config(&config);
        let mut sensors = NativeSensors::with_settings(&base);
        assert!(!sensors.reconfigure(&base));

        let mut changed = config;
        changed.general.disk_index = Some(1);
        let next = SensorSettings::from_config(&changed);
        assert!(sensors.reconfigure(&next));
        assert_eq!(sensors.settings().disk_index(), Some(1));
        assert!(!sensors.reconfigure(&next));
    }
}
