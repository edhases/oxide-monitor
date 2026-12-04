//! Config schema tests (moved out of `config.rs`).

use super::*;
use crate::find_builtin_preset;
use std::fs;

#[test]
fn default_items_are_eight() {
    let cfg = Config::default();
    assert_eq!(cfg.version, CONFIG_VERSION);
    assert_eq!(cfg.items.len(), 8);
}

#[test]
fn default_layout_keeps_the_legacy_294x35_exact_size() {
    let cfg = Config::default();
    assert_eq!(cfg.layout.size_mode, None);
    assert_eq!(cfg.layout.scale_pct, 100);
    assert!(cfg.layout.fit_to_taskbar);

    for dpi in [96u32, 106, 144, 192] {
        for taskbar_height in [40u32, 48, 56, 64, 72] {
            let size =
                cfg.layout
                    .render_size(294.0, 35.0, dpi, false, Some(1920), Some(taskbar_height));
            assert_eq!(
                (size.width_px, size.height_px),
                (294, 35),
                "classic must stay exact at dpi {dpi} / taskbar {taskbar_height}"
            );
        }
    }
}

#[test]
fn scale_presets_produce_expected_physical_sizes() {
    let mut cfg = Config::default();
    cfg.layout.size_mode = Some(SizeMode::ExactPhysical);
    for (scale, expected) in [
        (75u16, (221u32, 27u32)),
        (100, (294, 35)),
        (125, (368, 44)),
        (150, (441, 53)),
        (200, (588, 70)),
    ] {
        cfg.layout.scale_pct = scale;
        let size = cfg.layout.render_size(294.0, 35.0, 144, false, None, None);
        assert_eq!((size.width_px, size.height_px), expected, "scale {scale}");
    }
}

#[test]
fn fit_shrinks_uniformly_and_never_crops() {
    let mut cfg = Config::default();
    cfg.layout.size_mode = Some(SizeMode::ExactPhysical);
    for scale in [100u16, 150, 200, 300] {
        cfg.layout.scale_pct = scale;
        for taskbar_height in [40u32, 48, 56, 64, 72] {
            for (screen_w, _screen_h) in
                [(1366u32, 768u32), (1920, 1080), (2560, 1440), (3840, 2160)]
            {
                let size = cfg.layout.render_size(
                    294.0,
                    35.0,
                    96,
                    false,
                    Some(screen_w),
                    Some(taskbar_height),
                );
                assert!(
                    size.height_px <= taskbar_height,
                    "scale {scale}: {} > {taskbar_height}",
                    size.height_px
                );
                assert!(size.width_px <= screen_w);
                if scale == 100 {
                    assert_eq!((size.width_px, size.height_px), (294, 35));
                }
                // Both axes are ceil-rounded independently, so the DIB can carry up to
                // one extra transparent pixel row; the drawn content keeps the exact
                // aspect ratio and nothing is clipped.
                let expected_w = size.height_px as f32 * 294.0 / 35.0;
                assert!(
                    (size.width_px as f32 - expected_w).abs() <= 294.0 / 35.0 + 1.0,
                    "scale {scale}: aspect drift {} vs {}",
                    size.width_px,
                    expected_w
                );
                let exact_w = 294.0 * size.dpi / 96.0;
                let exact_h = 35.0 * size.dpi / 96.0;
                assert!(size.width_px as f32 >= exact_w - 0.01);
                assert!(size.height_px as f32 >= exact_h - 0.01);
            }
        }
    }
}

#[test]
fn fit_never_lets_a_tall_layout_overflow_the_taskbar() {
    // 200 DIP at 200 % is 400 px natural height on a 48 px taskbar. The 48 DPI floor
    // used to stop the shrink at 100 px, so the widget painted over the app above.
    let mut cfg = Config::default();
    cfg.layout.size_mode = Some(SizeMode::ExactPhysical);
    cfg.layout.height = 200;
    cfg.layout.scale_pct = 200;

    let size = cfg
        .layout
        .render_size(294.0, 200.0, 96, false, Some(1920), Some(48));

    assert!(
        size.height_px <= 48,
        "fitted height {} overflows a 48 px taskbar",
        size.height_px
    );
    assert!(size.width_px <= 1920);
}

#[test]
fn size_mode_normalizes_the_geometry_fields() {
    let mut cfg = Config::default();
    cfg.layout.size_mode = Some(SizeMode::AutoContent);
    cfg.layout.normalize();
    assert!(matches!(cfg.layout.width_mode, WidthMode::Auto));
    assert!(!cfg.layout.exact_physical_size);

    cfg.layout.size_mode = Some(SizeMode::FixedDip);
    cfg.layout.normalize();
    assert!(matches!(cfg.layout.width_mode, WidthMode::Fixed(294)));
    assert!(!cfg.layout.exact_physical_size);

    cfg.layout.size_mode = Some(SizeMode::ExactPhysical);
    cfg.layout.normalize();
    assert!(matches!(cfg.layout.width_mode, WidthMode::Fixed(294)));
    assert!(cfg.layout.exact_physical_size);

    cfg.layout.scale_pct = 900;
    cfg.layout.normalize();
    assert_eq!(cfg.layout.scale_pct, 300);
    cfg.layout.scale_pct = 1;
    cfg.layout.normalize();
    assert_eq!(cfg.layout.scale_pct, 50);
}

#[test]
fn sizing_fields_round_trip_and_defaults_stay_implicit() {
    let mut cfg = Config::default();
    let text = toml::to_string_pretty(&cfg).unwrap();
    assert!(!text.contains("scale_pct"));
    assert!(!text.contains("size_mode"));
    assert!(!text.contains("fit_to_taskbar"));
    let legacy = Config::from_toml_str(&text).unwrap();
    assert_eq!(legacy.layout.size_mode, None);
    assert_eq!(legacy.layout.scale_pct, 100);
    assert!(legacy.layout.fit_to_taskbar);

    cfg.layout.size_mode = Some(SizeMode::FixedDip);
    cfg.layout.scale_pct = 150;
    cfg.layout.fit_to_taskbar = false;
    cfg.layout.width_mode = WidthMode::Fixed(420);
    cfg.layout.height = 44;
    let text = toml::to_string_pretty(&cfg).unwrap();
    let loaded = Config::from_toml_str(&text).unwrap();
    assert_eq!(loaded.layout.size_mode, Some(SizeMode::FixedDip));
    assert_eq!(loaded.layout.scale_pct, 150);
    assert!(!loaded.layout.fit_to_taskbar);
    assert_eq!(loaded.layout.width_mode, WidthMode::Fixed(420));
    assert_eq!(loaded.layout.height, 44);
}

#[test]
fn lhm_auto_update_defaults_off_and_roundtrips() {
    let cfg = Config::default();
    assert!(!cfg.providers.lhm_auto_update);

    let mut cfg = Config::default();
    cfg.providers.lhm_http = true;
    cfg.providers.lhm_auto_update = true;
    let text = toml::to_string_pretty(&cfg).unwrap();
    assert!(text.contains("lhm_auto_update = true"));
    let loaded = Config::from_toml_str(&text).unwrap();
    assert!(loaded.providers.lhm_auto_update);
    assert!(loaded.providers.lhm_http);
}

#[test]
fn pawnio_defaults_off_and_roundtrips() {
    let cfg = Config::default();
    assert!(!cfg.providers.pawnio);

    let mut cfg = Config::default();
    cfg.providers.pawnio = true;
    let text = toml::to_string_pretty(&cfg).unwrap();
    assert!(text.contains("pawnio = true"));
    let loaded = Config::from_toml_str(&text).unwrap();
    assert!(loaded.providers.pawnio);
}

#[test]
fn presets_preserve_the_user_sizing_preferences() {
    use crate::format::{DecimalSeparator, TempUnit};

    let mut cfg = Config::default();
    cfg.layout.size_mode = Some(SizeMode::FixedDip);
    cfg.layout.width_mode = WidthMode::Fixed(400);
    cfg.layout.height = 40;
    cfg.layout.scale_pct = 150;
    cfg.layout.fit_to_taskbar = false;
    // Plate, units and interactions are user-owned as well.
    cfg.surface.background_mode = BackgroundMode::Transparent;
    cfg.surface.border_width = 2.0;
    cfg.format.temp_unit = TempUnit::Fahrenheit;
    cfg.format.decimal_separator = DecimalSeparator::Comma;
    cfg.format.hide_unit = true;
    cfg.interactions.left_click = ClickAction::CopySummary;
    cfg.interactions.wheel_action = WheelAction::CyclePreset;
    cfg.interactions.cycle_presets = vec!["minimal-1row".into()];

    find_builtin_preset("gamer-sparklines")
        .unwrap()
        .apply_to(&mut cfg);

    assert_eq!(cfg.general.active_preset, "gamer-sparklines");
    assert_eq!(cfg.layout.size_mode, Some(SizeMode::FixedDip));
    assert_eq!(cfg.layout.width_mode, WidthMode::Fixed(400));
    assert_eq!(cfg.layout.height, 40);
    assert_eq!(cfg.layout.scale_pct, 150);
    assert!(!cfg.layout.fit_to_taskbar);
    // A preset must not repaint the plate or reset units/interactions. The outline
    // (border) is part of the preset's look, so it follows the preset.
    assert_eq!(cfg.surface.background_mode, BackgroundMode::Transparent);
    assert_eq!(
        cfg.surface.border_width,
        find_builtin_preset("gamer-sparklines")
            .unwrap()
            .surface
            .border_width
    );
    assert_eq!(cfg.format.temp_unit, TempUnit::Fahrenheit);
    assert_eq!(cfg.format.decimal_separator, DecimalSeparator::Comma);
    assert!(cfg.format.hide_unit);
    assert_eq!(cfg.interactions.left_click, ClickAction::CopySummary);
    assert_eq!(cfg.interactions.wheel_action, WheelAction::CyclePreset);
    assert_eq!(
        cfg.interactions.cycle_presets,
        vec!["minimal-1row".to_string()]
    );
    // Content still comes from the preset.
    assert!(cfg.items.len() >= 5);
}

#[test]
fn auto_content_mode_ignores_a_fixed_width() {
    let mut cfg = Config::default();
    cfg.layout.size_mode = Some(SizeMode::AutoContent);
    cfg.layout.width_mode = WidthMode::Fixed(500);
    cfg.layout.normalize();
    assert!(matches!(cfg.layout.width_mode, WidthMode::Auto));
    let size = cfg.layout.render_size(369.4, 31.0, 106, false, None, None);
    // 369.4 DIP at 106 DPI = 407.9 -> 408 px (no exact-pixel shortcut).
    assert_eq!((size.width_px, size.height_px), (408, 35));
}

#[test]
fn roundtrip_and_backup() {
    let dir = std::env::temp_dir().join("oxide-core-test-v2");
    let _ = fs::remove_dir_all(&dir);
    let path = dir.join("config.toml");

    let mut config = Config::default();
    config.general.autostart = true;
    config
        .aliases
        .disks
        .insert("Apacer AS2280P4U 1TB".into(), "NVMe".into());
    config.game_mode.process_rules.push("cs2.exe".into());
    config.save_to_path(&path).unwrap();

    // Second save should create a .bak file.
    config.surface.corner_radius = 8.0;
    config.save_to_path(&path).unwrap();
    assert!(path.with_extension("toml.bak").exists());

    let loaded = Config::load_from_path(&path).unwrap();
    assert_eq!(loaded.version, 2);
    assert!(loaded.general.autostart);
    assert_eq!(loaded.surface.corner_radius, 8.0);
    assert_eq!(
        loaded.aliases.disk_alias("Apacer AS2280P4U 1TB"),
        Some("NVMe")
    );
    assert_eq!(loaded.game_mode.process_rules, vec!["cs2.exe".to_string()]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn migrates_v1_config_seamlessly() {
    let v1_toml = r##"
version = 1

[general]
language = "uk"
theme = "dark"
cpu_temp_source = "provider"
gpu_poll_ms = 2500

[taskbar]
show = true
width = 320
height = 40
x_offset = 12
y_offset = -2
opacity = 210
font_name = "Cascadia Code"
font_size = 9
rows = 2
item_space = 8

[[items]]
id = "up"
label = "↑"
visible = true
color = "#7FD37F"

[[items]]
id = "cpu_temp"
label = "Tcpu:"
visible = true
color = "#F0A050"
"##;

    let migrated = Config::from_toml_str(v1_toml).unwrap();
    assert_eq!(migrated.version, 2);
    assert_eq!(migrated.layout.width_mode, WidthMode::Fixed(320));
    assert_eq!(migrated.layout.height, 40);
    assert_eq!(migrated.layout.gap_x, 8);
    assert_eq!(migrated.surface.opacity, 210);
    assert_eq!(migrated.typography.value.family, "Cascadia Code");
    assert_eq!(migrated.typography.value.size_pt, 9.0);
    assert_eq!(migrated.items.len(), 2);
    assert_eq!(
        migrated.items[0].effective_source(),
        MetricSource::NetUp {
            adapter: AdapterTarget::Auto
        }
    );
    assert!(migrated.items[1].color_rule.is_some());
    assert_eq!(migrated.taskbar.width, 320);
}

#[test]
fn unknown_top_level_toml_keys_survive_roundtrip() {
    let raw = r#"
version = 2
custom_flag = "keep-me"

[general]
language = "uk"

[future_experimental]
threshold = 42
enabled = true
"#;
    let cfg = Config::from_toml_str(raw).unwrap();
    assert_eq!(
        cfg.extra.get("custom_flag").and_then(|v| v.as_str()),
        Some("keep-me")
    );
    let serialized = toml::to_string_pretty(&cfg).unwrap();
    let reloaded = Config::from_toml_str(&serialized).unwrap();
    assert_eq!(
        reloaded.extra.get("custom_flag").and_then(|v| v.as_str()),
        Some("keep-me")
    );
    assert_eq!(
        reloaded
            .extra
            .get("future_experimental")
            .and_then(|t| t.get("threshold"))
            .and_then(|v| v.as_integer()),
        Some(42)
    );
}

#[test]
fn a_newer_config_version_is_refused_instead_of_downgraded() {
    let text = format!("version = {}\n[general]\n", CONFIG_VERSION + 1);
    let err = Config::from_toml_str(&text).expect_err("newer version must be rejected");
    assert!(
        err.to_string().contains("newer than supported"),
        "unexpected error: {err}"
    );
}

#[test]
fn poll_interval_clamps_use_the_shared_bounds() {
    let mut cfg = Config::default();
    cfg.general.poll_interval_ms = 1;
    cfg.general.gpu_poll_ms = 1;
    cfg.normalize();
    assert_eq!(cfg.general.poll_interval_ms, MIN_POLL_INTERVAL_MS);
    assert_eq!(cfg.general.gpu_poll_ms, MIN_GPU_POLL_MS);

    cfg.general.poll_interval_ms = u64::MAX;
    cfg.general.gpu_poll_ms = u64::MAX;
    cfg.normalize();
    assert_eq!(cfg.general.poll_interval_ms, MAX_POLL_INTERVAL_MS);
    assert_eq!(cfg.general.gpu_poll_ms, MAX_GPU_POLL_MS);
}
