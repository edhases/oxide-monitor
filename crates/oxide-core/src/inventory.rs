//! Serializable hardware discovery inventory for the Settings UI and Flyout.

use serde::{Deserialize, Serialize};

use crate::color::Rgba;
use crate::config::{
    AdapterTarget, CpuTempSource, DiskTarget, GpuTarget, MemoryDisplayMode, MetricSource,
    ThroughputDir,
};
use crate::metrics::{GpuVendor, Snapshot, TempSource};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuRole {
    #[default]
    Unknown,
    Integrated,
    Discrete,
    Software,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiskBus {
    #[default]
    Unknown,
    Nvme,
    Sata,
    Usb,
    Raid,
    Virtual,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderHealth {
    #[default]
    Disabled,
    Connected,
    NotRunning,
    Stale,
    LimitExpired,
    Error,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AdapterDescriptor {
    pub luid: u64,
    pub alias: String,
    pub description: String,
    pub link_speed_bps: u64,
    pub is_wireless: bool,
    pub is_virtual: bool,
    pub connected: bool,
    pub is_active_route: bool,
    pub up_bps: f64,
    pub down_bps: f64,
    pub ipv4: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GpuDescriptor {
    pub index: usize,
    pub luid: Option<u64>,
    pub name: String,
    pub vendor: String,
    pub role: GpuRole,
    pub is_primary: bool,
    pub usage_pct: Option<f32>,
    pub temp_c: Option<f32>,
    pub temp_source: String,
    pub vram_used_bytes: Option<u64>,
    pub vram_total_bytes: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskDescriptor {
    pub index: u32,
    pub name: String,
    pub bus: DiskBus,
    pub drive_letters: Vec<String>,
    pub is_primary: bool,
    pub activity_pct: Option<f32>,
    pub temp_c: Option<f32>,
    pub temp_source: String,
    pub warning_temp_c: Option<f32>,
    pub critical_temp_c: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CpuDescriptor {
    pub model_name: String,
    pub logical_cores: u32,
    pub usage_pct: f32,
    pub per_core_pct: Vec<f32>,
    pub freq_mhz: Option<f32>,
    pub temp_c: Option<f32>,
    pub temp_source: String,
    pub acpi_temp_c: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderStatus {
    pub id: String,
    pub display_name: String,
    pub enabled: bool,
    pub health: ProviderHealth,
    pub sensor_count: usize,
    pub detail: String,
    pub last_update_age_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExternalSensorDescriptor {
    pub provider: String,
    pub group: String,
    pub name: String,
    pub unit: String,
    pub value: f64,
}

/// Complete live hardware inventory presented in the "Sensors & Hardware" tab
/// and used to populate device pickers and Flyout details.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HardwareInventory {
    pub cpu: CpuDescriptor,
    pub memory_used_bytes: u64,
    pub memory_total_bytes: u64,
    pub memory_usage_pct: f32,
    pub adapters: Vec<AdapterDescriptor>,
    pub gpus: Vec<GpuDescriptor>,
    pub disks: Vec<DiskDescriptor>,
    pub providers: Vec<ProviderStatus>,
    /// Official version / staged-update status.
    pub provider_updates: Vec<crate::provider_update::ProviderUpdateStatus>,
    /// Optional elevated PawnIO helper status.
    pub pawnio: crate::pawnio::PawnioStatus,
    pub external_sensors: Vec<ExternalSensorDescriptor>,
}

impl HardwareInventory {
    /// Build a baseline inventory directly from a `Snapshot` (useful when
    /// extended adapter/per-core telemetry is not yet populated).
    pub fn from_snapshot(snapshot: &Snapshot) -> Self {
        let primary_gpu_luid = snapshot.primary_gpu().luid;
        let gpus = snapshot
            .gpus
            .iter()
            .enumerate()
            .map(|(index, gpu)| {
                let role = infer_gpu_role(gpu.vendor, &gpu.name, gpu.dedicated_vram_bytes);
                let is_primary = match (gpu.luid, primary_gpu_luid) {
                    (Some(a), Some(b)) => a == b,
                    _ => index == 0,
                };
                GpuDescriptor {
                    index,
                    luid: gpu.luid,
                    name: gpu.name.clone(),
                    vendor: gpu.vendor.as_str().to_string(),
                    role,
                    is_primary,
                    usage_pct: gpu.usage_pct,
                    temp_c: gpu.temp_c,
                    temp_source: gpu.temp_source.as_str().to_string(),
                    vram_used_bytes: None,
                    vram_total_bytes: gpu.dedicated_vram_bytes,
                }
            })
            .collect();

        let primary_disk_idx = snapshot.disk.index;
        let disks = snapshot
            .disks
            .iter()
            .enumerate()
            .map(|(pos, disk)| {
                let idx = disk.index.unwrap_or(pos as u32);
                DiskDescriptor {
                    index: idx,
                    name: disk.name.clone(),
                    bus: if disk.is_nvme {
                        DiskBus::Nvme
                    } else {
                        DiskBus::Sata
                    },
                    drive_letters: Vec::new(),
                    is_primary: primary_disk_idx == Some(idx)
                        || (primary_disk_idx.is_none() && pos == 0),
                    activity_pct: disk.activity_pct,
                    temp_c: disk.temp_c,
                    temp_source: disk.temp_source.as_str().to_string(),
                    warning_temp_c: None,
                    critical_temp_c: None,
                }
            })
            .collect();

        let mut adapters = Vec::new();
        if !snapshot.network.adapter.is_empty() {
            adapters.push(AdapterDescriptor {
                luid: 0,
                alias: snapshot.network.adapter.clone(),
                description: snapshot.network.adapter.clone(),
                link_speed_bps: 0,
                is_wireless: snapshot
                    .network
                    .adapter
                    .to_ascii_lowercase()
                    .contains("wi-fi"),
                is_virtual: false,
                connected: snapshot.network.connected,
                is_active_route: true,
                up_bps: snapshot.network.up_bps,
                down_bps: snapshot.network.down_bps,
                ipv4: None,
            });
        }

        Self {
            cpu: CpuDescriptor {
                model_name: String::new(),
                logical_cores: 0,
                usage_pct: snapshot.cpu.usage_pct,
                per_core_pct: Vec::new(),
                freq_mhz: snapshot.cpu.freq_mhz,
                temp_c: snapshot.cpu.temp_c,
                temp_source: snapshot.cpu.temp_source.as_str().to_string(),
                acpi_temp_c: (snapshot.cpu.temp_source == TempSource::Acpi)
                    .then_some(snapshot.cpu.temp_c)
                    .flatten(),
            },
            memory_used_bytes: snapshot.memory.used_bytes,
            memory_total_bytes: snapshot.memory.total_bytes,
            memory_usage_pct: snapshot.memory.usage_pct,
            adapters,
            gpus,
            disks,
            providers: snapshot.providers.clone(),
            provider_updates: snapshot.provider_updates.clone(),
            pawnio: snapshot.pawnio.clone(),
            external_sensors: Vec::new(),
        }
    }
}

/// Heuristic classification of integrated vs discrete GPU based on vendor, name,
/// and dedicated VRAM size.
pub fn infer_gpu_role(vendor: GpuVendor, name: &str, dedicated_vram_bytes: Option<u64>) -> GpuRole {
    let lower = name.to_ascii_lowercase();
    if vendor == GpuVendor::Microsoft || lower.contains("basic render") || lower.contains("warp") {
        return GpuRole::Software;
    }
    if lower.contains("uhd")
        || lower.contains("iris")
        || lower.contains("vega")
        || lower.contains("radeon(tm) graphics")
        || lower.contains("adreno")
    {
        return GpuRole::Integrated;
    }
    if vendor == GpuVendor::Nvidia
        || lower.contains("geforce")
        || lower.contains("rtx")
        || lower.contains("gtx")
        || lower.contains("rx ")
    {
        return GpuRole::Discrete;
    }
    if let Some(vram) = dedicated_vram_bytes {
        // Dedicated GPUs typically report >= 1.5 GiB dedicated VRAM; iGPUs usually <= 1 GiB.
        if vram >= 1_500_000_000 {
            return GpuRole::Discrete;
        }
        return GpuRole::Integrated;
    }
    GpuRole::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_role_heuristic_distinguishes_igpu_and_dgpu() {
        assert_eq!(
            infer_gpu_role(
                GpuVendor::Nvidia,
                "NVIDIA GeForce GTX 1650",
                Some(4_294_967_296)
            ),
            GpuRole::Discrete
        );
        assert_eq!(
            infer_gpu_role(GpuVendor::Amd, "AMD Radeon(TM) Graphics", Some(536_870_912)),
            GpuRole::Integrated
        );
        assert_eq!(
            infer_gpu_role(
                GpuVendor::Microsoft,
                "Microsoft Basic Render Driver",
                Some(0)
            ),
            GpuRole::Software
        );
    }

    #[test]
    fn inventory_clones_provider_status_from_the_snapshot() {
        let mut snap = Snapshot::default();
        snap.providers = vec![ProviderStatus {
            id: "hwinfo".into(),
            display_name: "HWiNFO".into(),
            enabled: true,
            health: ProviderHealth::Connected,
            sensor_count: 2,
            detail: String::new(),
            last_update_age_ms: Some(250),
        }];
        snap.provider_updates = vec![crate::provider_update::ProviderUpdateStatus {
            id: "pawnio".into(),
            display_name: "PawnIO".into(),
            latest_version: Some("2.2.0".into()),
            ..Default::default()
        }];

        let inventory = HardwareInventory::from_snapshot(&snap);
        assert_eq!(inventory.providers, snap.providers);
        assert_eq!(inventory.provider_updates, snap.provider_updates);
    }
}

// ============================================================================
// Entity catalog (widget constructor)
// ============================================================================

/// What kind of device an entity group describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    Cpu,
    Memory,
    Gpu,
    Disk,
    Network,
    External,
}

/// One concrete metric of one concrete device, ready to become a widget item.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityFacet {
    /// Stable id for localization and UI actions (`usage`, `temp`, `read`, `sensor:<name>`).
    pub id: String,
    /// Fully targeted metric source (specific GPU/disk, or the auto adapter).
    pub source: MetricSource,
    /// Short label a new widget item starts with ("CPU", "SSD", "R").
    pub default_label: String,
    /// Default value color for the new item.
    pub default_color: Rgba,
}

/// A device (or the whole CPU/memory) and the facets it can contribute to the widget.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityGroup {
    /// Stable within one inventory (`cpu`, `gpu:<luid|index>`, `disk:<index>`, `net`, ...).
    pub id: String,
    pub kind: EntityKind,
    /// Device display name ("NVIDIA GeForce GTX 1650", "Apacer AS2280P4U 1TB").
    pub name: String,
    /// Secondary line: bus, role, link speed, sensor unit.
    pub detail: String,
    pub facets: Vec<EntityFacet>,
}

const COLOR_CPU: Rgba = Rgba::new(0xF0, 0xC6, 0x74, 0xFF);
const COLOR_GPU: Rgba = Rgba::new(0x7F, 0xBF, 0xEF, 0xFF);
const COLOR_MEM: Rgba = Rgba::new(0xF0, 0xC6, 0x74, 0xFF);
const COLOR_NET: Rgba = Rgba::new(0x7F, 0xD3, 0x7F, 0xFF);
const COLOR_DISK: Rgba = Rgba::new(0xE0, 0x80, 0x80, 0xFF);
const COLOR_TEMP: Rgba = Rgba::new(0xF0, 0xA0, 0x50, 0xFF);
const COLOR_EXT: Rgba = Rgba::new(0xC0, 0xA0, 0xE0, 0xFF);

fn facet(id: &str, source: MetricSource, label: &str, color: Rgba) -> EntityFacet {
    EntityFacet {
        id: id.to_string(),
        source,
        default_label: label.to_string(),
        default_color: color,
    }
}

fn disk_label(bus: DiskBus) -> &'static str {
    match bus {
        DiskBus::Nvme => "SSD",
        DiskBus::Usb => "USB",
        DiskBus::Raid => "RAID",
        DiskBus::Virtual => "VDISK",
        DiskBus::Sata | DiskBus::Unknown => "HDD",
    }
}

fn gpu_target(gpu: &GpuDescriptor) -> GpuTarget {
    match gpu.luid {
        Some(luid) => GpuTarget::Luid(luid),
        None => GpuTarget::Index(gpu.index),
    }
}

fn adapters_detail(adapter: &AdapterDescriptor) -> String {
    let mut parts: Vec<String> = Vec::new();
    if adapter.is_wireless {
        parts.push("Wi-Fi".into());
    } else if adapter.is_virtual {
        parts.push("virtual".into());
    }
    if adapter.link_speed_bps > 0 {
        let gbps = adapter.link_speed_bps as f64 / 1_000_000_000.0;
        parts.push(format!("{gbps:.1} Gb/s"));
    }
    if !adapter.connected {
        parts.push("disconnected".into());
    }
    parts.join(" · ")
}

/// Build the constructor palette from the live hardware inventory.
///
/// CPU and memory always produce a group; GPU/disk groups come from discovery and fall
/// back to one `Primary` group each when the inventory is still empty (early start, no
/// sensor data). Network facets target the automatically selected adapter because the
/// snapshot carries a single network sample.
pub fn entity_catalog(inventory: &HardwareInventory) -> Vec<EntityGroup> {
    let mut groups = Vec::new();

    groups.push(EntityGroup {
        id: "cpu".into(),
        kind: EntityKind::Cpu,
        name: if inventory.cpu.model_name.is_empty() {
            "CPU".into()
        } else {
            inventory.cpu.model_name.clone()
        },
        detail: if inventory.cpu.logical_cores > 0 {
            format!("{} threads", inventory.cpu.logical_cores)
        } else {
            String::new()
        },
        facets: vec![
            facet("usage", MetricSource::CpuUsage, "CPU", COLOR_CPU),
            facet("freq", MetricSource::CpuFreq, "FREQ", COLOR_CPU),
            facet(
                "temp",
                MetricSource::CpuTemp {
                    source: CpuTempSource::Auto,
                },
                "CPU",
                COLOR_TEMP,
            ),
        ],
    });

    groups.push(EntityGroup {
        id: "memory".into(),
        kind: EntityKind::Memory,
        name: "RAM".into(),
        detail: if inventory.memory_total_bytes > 0 {
            format!(
                "{:.1} GB",
                inventory.memory_total_bytes as f64 / 1_073_741_824.0
            )
        } else {
            String::new()
        },
        facets: vec![
            facet(
                "percent",
                MetricSource::MemoryUsage {
                    display_as: MemoryDisplayMode::Percent,
                },
                "MEM",
                COLOR_MEM,
            ),
            facet(
                "used",
                MetricSource::MemoryUsage {
                    display_as: MemoryDisplayMode::UsedGb,
                },
                "MEM",
                COLOR_MEM,
            ),
            facet(
                "used_total",
                MetricSource::MemoryUsage {
                    display_as: MemoryDisplayMode::UsedTotalGb,
                },
                "MEM",
                COLOR_MEM,
            ),
        ],
    });

    if inventory.gpus.is_empty() {
        groups.push(EntityGroup {
            id: "gpu:primary".into(),
            kind: EntityKind::Gpu,
            name: "GPU".into(),
            detail: String::new(),
            facets: vec![
                facet(
                    "usage",
                    MetricSource::GpuUsage {
                        target: GpuTarget::Primary,
                    },
                    "GPU",
                    COLOR_GPU,
                ),
                facet(
                    "temp",
                    MetricSource::GpuTemp {
                        target: GpuTarget::Primary,
                    },
                    "GPU",
                    COLOR_TEMP,
                ),
                facet(
                    "vram",
                    MetricSource::GpuVram {
                        target: GpuTarget::Primary,
                    },
                    "VRAM",
                    COLOR_GPU,
                ),
            ],
        });
    } else {
        for gpu in &inventory.gpus {
            let target = gpu_target(gpu);
            let id = match gpu.luid {
                Some(luid) => format!("gpu:{luid:x}"),
                None => format!("gpu:{}", gpu.index),
            };
            let detail = if gpu.vram_total_bytes.unwrap_or(0) > 0 {
                format!(
                    "{} · {:.1} GB VRAM",
                    gpu.vendor,
                    gpu.vram_total_bytes.unwrap_or(0) as f64 / 1_073_741_824.0
                )
            } else {
                gpu.vendor.clone()
            };
            groups.push(EntityGroup {
                id,
                kind: EntityKind::Gpu,
                name: gpu.name.clone(),
                detail,
                facets: vec![
                    facet(
                        "usage",
                        MetricSource::GpuUsage {
                            target: target.clone(),
                        },
                        "GPU",
                        COLOR_GPU,
                    ),
                    facet(
                        "temp",
                        MetricSource::GpuTemp {
                            target: target.clone(),
                        },
                        "GPU",
                        COLOR_TEMP,
                    ),
                    facet(
                        "vram",
                        MetricSource::GpuVram {
                            target: target.clone(),
                        },
                        "VRAM",
                        COLOR_GPU,
                    ),
                ],
            });
        }
    }

    if inventory.disks.is_empty() {
        groups.push(EntityGroup {
            id: "disk:primary".into(),
            kind: EntityKind::Disk,
            name: "Disk".into(),
            detail: String::new(),
            facets: vec![
                facet(
                    "activity",
                    MetricSource::DiskActivity {
                        target: DiskTarget::Primary,
                    },
                    "DISK",
                    COLOR_DISK,
                ),
                facet(
                    "temp",
                    MetricSource::DiskTemp {
                        target: DiskTarget::Primary,
                    },
                    "DISK",
                    COLOR_TEMP,
                ),
                facet(
                    "read",
                    MetricSource::DiskThroughput {
                        target: DiskTarget::Primary,
                        dir: ThroughputDir::Read,
                    },
                    "R",
                    COLOR_DISK,
                ),
                facet(
                    "write",
                    MetricSource::DiskThroughput {
                        target: DiskTarget::Primary,
                        dir: ThroughputDir::Write,
                    },
                    "W",
                    COLOR_DISK,
                ),
            ],
        });
    } else {
        for disk in &inventory.disks {
            let target = DiskTarget::Index(disk.index);
            let label = disk_label(disk.bus);
            let mut detail = Vec::new();
            if !disk.drive_letters.is_empty() {
                detail.push(disk.drive_letters.join(" "));
            }
            if disk.is_primary {
                detail.push("primary".into());
            }
            groups.push(EntityGroup {
                id: format!("disk:{}", disk.index),
                kind: EntityKind::Disk,
                name: disk.name.clone(),
                detail: detail.join(" · "),
                facets: vec![
                    facet(
                        "activity",
                        MetricSource::DiskActivity {
                            target: target.clone(),
                        },
                        label,
                        COLOR_DISK,
                    ),
                    facet(
                        "temp",
                        MetricSource::DiskTemp {
                            target: target.clone(),
                        },
                        label,
                        COLOR_TEMP,
                    ),
                    facet(
                        "read",
                        MetricSource::DiskThroughput {
                            target: target.clone(),
                            dir: ThroughputDir::Read,
                        },
                        "R",
                        COLOR_DISK,
                    ),
                    facet(
                        "write",
                        MetricSource::DiskThroughput {
                            target: target.clone(),
                            dir: ThroughputDir::Write,
                        },
                        "W",
                        COLOR_DISK,
                    ),
                    facet(
                        "rw",
                        MetricSource::DiskThroughput {
                            target: target.clone(),
                            dir: ThroughputDir::Rw,
                        },
                        "R/W",
                        COLOR_DISK,
                    ),
                ],
            });
        }
    }

    let active = inventory
        .adapters
        .iter()
        .find(|a| a.is_active_route)
        .or_else(|| inventory.adapters.iter().find(|a| a.connected))
        .or_else(|| inventory.adapters.first());
    groups.push(EntityGroup {
        id: "net".into(),
        kind: EntityKind::Network,
        name: active
            .map(|a| {
                if a.alias.is_empty() {
                    a.description.clone()
                } else {
                    a.alias.clone()
                }
            })
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "Network".into()),
        detail: active.map(adapters_detail).unwrap_or_default(),
        facets: vec![
            facet(
                "up",
                MetricSource::NetUp {
                    adapter: AdapterTarget::Auto,
                },
                "↑",
                COLOR_NET,
            ),
            facet(
                "down",
                MetricSource::NetDown {
                    adapter: AdapterTarget::Auto,
                },
                "↓",
                COLOR_NET,
            ),
            facet(
                "combined",
                MetricSource::NetCombined {
                    adapter: AdapterTarget::Auto,
                },
                "NET",
                COLOR_NET,
            ),
            facet(
                "total",
                MetricSource::NetTotalSpeed {
                    adapter: AdapterTarget::Auto,
                },
                "NET",
                COLOR_NET,
            ),
            facet(
                "today",
                MetricSource::NetTodayTotal {
                    adapter: AdapterTarget::Auto,
                },
                "TODAY",
                COLOR_NET,
            ),
        ],
    });

    // External provider sensors, grouped per provider.
    let mut providers: Vec<String> = Vec::new();
    for sensor in &inventory.external_sensors {
        if !providers.iter().any(|p| p == &sensor.provider) {
            providers.push(sensor.provider.clone());
        }
    }
    for provider in providers {
        let facets: Vec<EntityFacet> = inventory
            .external_sensors
            .iter()
            .filter(|sensor| sensor.provider == provider)
            .map(|sensor| {
                let label = if sensor.name.is_empty() {
                    provider.clone()
                } else {
                    sensor.name.clone()
                };
                facet(
                    &format!("sensor:{}", sensor.name),
                    MetricSource::ExternalSensor {
                        provider: sensor.provider.clone(),
                        sensor: sensor.name.clone(),
                    },
                    &label,
                    COLOR_EXT,
                )
            })
            .collect();
        if facets.is_empty() {
            continue;
        }
        groups.push(EntityGroup {
            id: format!("ext:{provider}"),
            kind: EntityKind::External,
            name: provider.clone(),
            detail: "external sensor".into(),
            facets,
        });
    }

    groups
}

#[cfg(test)]
mod entity_tests {
    use super::*;

    fn gpu(index: usize, luid: Option<u64>, name: &str, primary: bool) -> GpuDescriptor {
        GpuDescriptor {
            index,
            luid,
            name: name.into(),
            vendor: "nvidia".into(),
            role: GpuRole::Discrete,
            is_primary: primary,
            vram_total_bytes: Some(4 << 30),
            ..GpuDescriptor::default()
        }
    }

    fn disk(index: u32, name: &str, bus: DiskBus) -> DiskDescriptor {
        DiskDescriptor {
            index,
            name: name.into(),
            bus,
            drive_letters: vec![format!("{index}:")],
            ..DiskDescriptor::default()
        }
    }

    #[test]
    fn cpu_memory_and_network_are_always_available() {
        let groups = entity_catalog(&HardwareInventory::default());
        let ids: Vec<&str> = groups.iter().map(|g| g.id.as_str()).collect();
        assert!(ids.contains(&"cpu"));
        assert!(ids.contains(&"memory"));
        assert!(ids.contains(&"net"));
        // Fallback primary groups when discovery is still empty.
        assert!(ids.contains(&"gpu:primary"));
        assert!(ids.contains(&"disk:primary"));

        let cpu = groups.iter().find(|g| g.id == "cpu").unwrap();
        assert_eq!(cpu.facets.len(), 3);
        assert!(matches!(cpu.facets[0].source, MetricSource::CpuUsage));
    }

    #[test]
    fn discovered_devices_get_their_own_targeted_groups() {
        let mut inv = HardwareInventory::default();
        inv.gpus = vec![
            gpu(0, Some(0x1111), "iGPU", false),
            gpu(1, Some(0x2222), "dGPU", true),
        ];
        inv.disks = vec![
            disk(0, "NVMe A", DiskBus::Nvme),
            disk(1, "SATA B", DiskBus::Sata),
        ];
        inv.adapters = vec![AdapterDescriptor {
            luid: 7,
            alias: "Wi-Fi".into(),
            is_wireless: true,
            connected: true,
            is_active_route: true,
            link_speed_bps: 866_700_000,
            ..AdapterDescriptor::default()
        }];

        let groups = entity_catalog(&inv);

        // No fallback groups when discovery has data.
        assert!(!groups.iter().any(|g| g.id == "gpu:primary"));
        assert!(!groups.iter().any(|g| g.id == "disk:primary"));

        let dgpu = groups.iter().find(|g| g.id == "gpu:2222").unwrap();
        assert_eq!(dgpu.name, "dGPU");
        assert!(matches!(
            dgpu.facets[0].source,
            MetricSource::GpuUsage {
                target: GpuTarget::Luid(0x2222)
            }
        ));

        let nvme = groups.iter().find(|g| g.id == "disk:0").unwrap();
        assert_eq!(nvme.name, "NVMe A");
        assert_eq!(nvme.facets[0].default_label, "SSD");
        assert!(matches!(
            nvme.facets[0].source,
            MetricSource::DiskActivity {
                target: DiskTarget::Index(0)
            }
        ));
        // Every disk has read/write/rw throughput facets.
        assert_eq!(nvme.facets.len(), 5);
        assert!(matches!(
            nvme.facets[2].source,
            MetricSource::DiskThroughput {
                target: DiskTarget::Index(0),
                dir: ThroughputDir::Read
            }
        ));

        let net = groups.iter().find(|g| g.id == "net").unwrap();
        assert_eq!(net.name, "Wi-Fi");
        assert!(net.facets.iter().any(|f| f.id == "down"));
    }

    #[test]
    fn external_provider_sensors_become_facets() {
        let mut inv = HardwareInventory::default();
        inv.external_sensors = vec![
            ExternalSensorDescriptor {
                provider: "LHM".into(),
                group: "CPU".into(),
                name: "CPU Package".into(),
                unit: "°C".into(),
                value: 55.0,
            },
            ExternalSensorDescriptor {
                provider: "LHM".into(),
                group: "Motherboard".into(),
                name: "VRM".into(),
                unit: "°C".into(),
                value: 48.0,
            },
            ExternalSensorDescriptor {
                provider: "HWiNFO".into(),
                group: "GPU".into(),
                name: "GPU Hot Spot".into(),
                unit: "°C".into(),
                value: 70.0,
            },
        ];

        let groups = entity_catalog(&inv);
        let lhm = groups.iter().find(|g| g.id == "ext:LHM").unwrap();
        assert_eq!(lhm.kind, EntityKind::External);
        assert_eq!(lhm.facets.len(), 2);
        assert!(matches!(
            &lhm.facets[0].source,
            MetricSource::ExternalSensor { provider, sensor }
                if provider == "LHM" && sensor == "CPU Package"
        ));
        let hwinfo = groups.iter().find(|g| g.id == "ext:HWiNFO").unwrap();
        assert_eq!(hwinfo.facets.len(), 1);
    }
}
