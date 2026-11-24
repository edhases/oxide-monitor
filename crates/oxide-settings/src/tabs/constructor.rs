//! Tab: Widget constructor — a watch-face style designer.
//!
//! The left column lists every entity of the live hardware inventory
//! ([`oxide_core::entity_catalog`]); clicking a facet adds a widget item for that exact
//! metric and device. The right column shows the widget as a grid: chips can be dragged
//! to another cell, resized with a corner handle, selected and edited in a compact
//! inspector that links to the full editor in the Items tab.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Rect, Sense, Stroke, StrokeKind,
};
use oxide_core::{
    ColorRule, ColorSpec, Config, EntityFacet, EntityGroup, GridSlot, HardwareInventory,
    ItemConfig, ItemVisual, LayoutMode, enable_grid, grid_columns, grid_rows, next_free_slot,
    place_item, slot_is_free, suggested_height_dip,
};

use crate::i18n::SettingsI18n;
use crate::state::{SettingsState, SettingsTab};
use crate::tabs::items_aliases::{ItemsAliasesUiState, metric_source_short, preview_swatch_color};
use crate::theme::card_frame;
use crate::win32_host::BackdropKind;

/// Height of one grid cell in DIP.
const CELL_H: f32 = 40.0;
/// Gap between cells in DIP.
const CELL_GAP: f32 = 2.0;
/// Hard limit `LayoutConfig::normalize` applies to `layout.rows`.
const MAX_LAYOUT_ROWS: u16 = 4;
/// Rows drawn at most, so a hand-edited `grid.row` cannot produce a huge canvas.
const MAX_CANVAS_ROWS: u16 = 8;
/// Below this per-row height the rows look squeezed and we offer "fit height".
const MIN_ROW_HEIGHT_DIP: f32 = 12.0;

/// Facet id → Fluent key, resolved indirectly at runtime. `i18n.rs` checks every entry.
pub const FACET_LABEL_KEYS: [&str; 16] = [
    "constructor-facet-usage",
    "constructor-facet-freq",
    "constructor-facet-temp",
    "constructor-facet-vram",
    "constructor-facet-percent",
    "constructor-facet-used",
    "constructor-facet-used_total",
    "constructor-facet-activity",
    "constructor-facet-read",
    "constructor-facet-write",
    "constructor-facet-rw",
    "constructor-facet-up",
    "constructor-facet-down",
    "constructor-facet-combined",
    "constructor-facet-total",
    "constructor-facet-today",
];

/// Generic names for the fallback groups (no discovery data yet). Checked by `i18n.rs`.
pub const GROUP_NAME_KEYS: [&str; 3] = [
    "constructor-group-gpu",
    "constructor-group-disk",
    "constructor-group-net",
];

/// `t_args` keys with placeholders; the source guard cannot see them because `rustfmt`
/// moves the literal to the next line, so it checks [`ARG_KEYS`] instead.
pub const GRID_SIZE_KEY: &str = "constructor-grid-size";
pub const HEIGHT_LINE_KEY: &str = "constructor-height-line";
pub const HEIGHT_WARNING_KEY: &str = "constructor-height-warning";
/// Read only by the `i18n.rs` source guard (hence `dead_code` in shipped builds).
#[allow(dead_code)]
pub const ARG_KEYS: [&str; 3] = [GRID_SIZE_KEY, HEIGHT_LINE_KEY, HEIGHT_WARNING_KEY];

/// A chip currently being dragged on the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConstructorDrag {
    pub item: usize,
    pub from: GridSlot,
}

/// UI-only state of the constructor tab (never persisted).
#[derive(Default)]
pub struct ConstructorUiState {
    pub selected_idx: usize,
    pub drag: Option<ConstructorDrag>,
    /// Palette search text (filters group names and facets).
    pub filter: String,
    /// Group chosen in the inspector picker (index into `groups`) before a facet is picked.
    pub picker_group: Option<usize>,
    groups: Vec<EntityGroup>,
    stamp: Option<InventoryStamp>,
}

impl ConstructorUiState {
    /// Rebuild the cached palette when the live inventory changed.
    ///
    /// A full rebuild per frame would also be fine, but the stamp keeps chip ids and the
    /// inspector's group picker stable while telemetry ticks.
    pub fn refresh_catalog(&mut self, inventory: &HardwareInventory) {
        let stamp = InventoryStamp::capture(inventory);
        if self.stamp.as_ref() == Some(&stamp) {
            return;
        }
        self.groups = oxide_core::entity_catalog(inventory);
        self.stamp = Some(stamp);
        if self
            .picker_group
            .is_some_and(|idx| idx >= self.groups.len())
        {
            self.picker_group = None;
        }
    }
}

/// Cheap fingerprint of the inventory fields `entity_catalog` depends on.
#[derive(Clone, PartialEq, Eq, Default)]
struct InventoryStamp {
    cpu: String,
    memory_total: u64,
    gpus: Vec<String>,
    disks: Vec<String>,
    adapters: Vec<String>,
    sensors: Vec<String>,
}

impl InventoryStamp {
    fn capture(inv: &HardwareInventory) -> Self {
        Self {
            cpu: inv.cpu.model_name.clone(),
            memory_total: inv.memory_total_bytes,
            gpus: inv
                .gpus
                .iter()
                .map(|gpu| format!("{}|{}", gpu.index, gpu.name))
                .collect(),
            disks: inv
                .disks
                .iter()
                .map(|disk| format!("{}|{}", disk.index, disk.name))
                .collect(),
            adapters: inv.adapters.iter().map(|a| a.alias.clone()).collect(),
            sensors: inv
                .external_sensors
                .iter()
                .map(|sensor| format!("{}|{}", sensor.provider, sensor.name))
                .collect(),
        }
    }
}

// ============================================================================
// Pure helpers (unit-tested below)
// ============================================================================

/// Clamp a selection index to `0..len` (0 when the list is empty).
pub(crate) fn clamp_selection(selected: usize, len: usize) -> usize {
    if len == 0 { 0 } else { selected.min(len - 1) }
}

/// Localized chip label for a facet; sensor facets keep their own sensor name.
pub(crate) fn facet_label(id: &str, default_label: &str, i18n: &SettingsI18n) -> String {
    match facet_label_key(id) {
        Some(key) => i18n.t(key),
        None => default_label.to_string(),
    }
}

fn facet_label_key(id: &str) -> Option<&'static str> {
    FACET_LABEL_KEYS
        .iter()
        .copied()
        .find(|key| key.strip_prefix("constructor-facet-") == Some(id))
}

/// Display name of a group: the real device name, or a generic name for fallback groups.
pub(crate) fn group_display_name(group: &EntityGroup, i18n: &SettingsI18n) -> String {
    let fallback_key = match group.id.as_str() {
        "gpu:primary" => Some(GROUP_NAME_KEYS[0]),
        "disk:primary" => Some(GROUP_NAME_KEYS[1]),
        "net" if group.name.trim().is_empty() || group.name.eq_ignore_ascii_case("network") => {
            Some(GROUP_NAME_KEYS[2])
        }
        _ => None,
    };
    match fallback_key {
        Some(key) => i18n.t(key),
        None => group.name.clone(),
    }
}

/// `ctor_usage`, `ctor_sensor_cpu_package`, ...
fn uid_base(facet: &EntityFacet) -> String {
    let mut out = String::from("ctor_");
    for ch in facet.id.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_end_matches('_').to_string()
}

/// `base`, `base_2`, `base_3`, ... — the first one not used by an existing item.
fn unique_uid(items: &[ItemConfig], base: &str) -> String {
    if !items.iter().any(|item| item.uid == base) {
        return base.to_string();
    }
    let mut n = 2;
    loop {
        let candidate = format!("{base}_{n}");
        if !items.iter().any(|item| item.uid == candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// Add one facet as a new widget item in the first free grid cell.
///
/// Returns the index of the new item.
pub(crate) fn add_facet(items: &mut Vec<ItemConfig>, rows: u16, facet: &EntityFacet) -> usize {
    let slot = next_free_slot(items, rows.max(1));
    let uid = unique_uid(items, &uid_base(facet));
    let mut item = ItemConfig::new_v2(
        uid,
        facet.default_label.clone(),
        facet.source.clone(),
        ItemVisual::Text,
        Some(ColorRule::Static {
            color: ColorSpec::Static(facet.default_color),
        }),
    );
    item.grid = Some(slot);
    items.push(item);
    items.len() - 1
}

/// Add every facet of one group; returns the index of the first new item.
pub(crate) fn add_group(
    items: &mut Vec<ItemConfig>,
    rows: u16,
    group: &EntityGroup,
) -> Option<usize> {
    let first = items.len();
    for facet in &group.facets {
        add_facet(items, rows, facet);
    }
    (first < items.len()).then_some(first)
}

/// Clone an item at `idx` into the next free cell.
pub(crate) fn duplicate_item(items: &mut Vec<ItemConfig>, rows: u16, idx: usize) -> Option<usize> {
    let mut copy = items.get(idx)?.clone();
    let slot = next_free_slot(items, rows.max(1));
    copy.uid = unique_uid(items, &format!("{}_copy", copy.uid));
    copy.grid = Some(slot);
    items.insert(idx + 1, copy);
    Some(idx + 1)
}

/// Remove one item; the last remaining item is kept (the config must stay non-empty).
pub(crate) fn delete_item(items: &mut Vec<ItemConfig>, idx: usize) -> bool {
    if items.len() <= 1 || idx >= items.len() {
        return false;
    }
    items.remove(idx);
    true
}

/// Resize a chip, clamped to the model's span limits (rows 1..=8, cols 1..=16).
///
/// A resize that would cover another chip is refused, so a drag of the corner handle
/// stops at the neighbour instead of hiding it.
pub(crate) fn set_item_span(
    items: &mut [ItemConfig],
    idx: usize,
    row_span: u16,
    col_span: u16,
) -> bool {
    let Some(item) = items.get(idx) else {
        return false;
    };
    let base = item.grid.unwrap_or(GridSlot {
        row: 0,
        col: 0,
        row_span: 1,
        col_span: 1,
    });
    let mut slot = base;
    slot.row_span = row_span.clamp(1, 8);
    slot.col_span = col_span.clamp(1, 16);
    if slot == base || !slot_is_free(items, slot, Some(idx)) {
        return false;
    }
    items[idx].grid = Some(slot);
    true
}

/// Move a chip to `(row, col)`, keeping its spans. Occupied cells are a no-op.
pub(crate) fn set_item_position(items: &mut [ItemConfig], idx: usize, row: u16, col: u16) -> bool {
    let Some(item) = items.get(idx) else {
        return false;
    };
    let spans = item.grid.unwrap_or(GridSlot {
        row: 0,
        col: 0,
        row_span: 1,
        col_span: 1,
    });
    place_item(
        items,
        idx,
        GridSlot {
            row,
            col,
            row_span: spans.row_span,
            col_span: spans.col_span,
        },
    )
}

/// Point an existing item at another facet, keeping uid, grid slot and colour.
///
/// The label only follows when it was still the previous facet's default label, so a
/// user-typed label is never overwritten.
pub(crate) fn retarget_item(
    item: &mut ItemConfig,
    facet: &EntityFacet,
    previous_default_label: Option<&str>,
) -> bool {
    let mut changed = false;
    let label_follows = previous_default_label
        .map(|prev| item.label.trim().eq_ignore_ascii_case(prev.trim()))
        .unwrap_or(false);
    if item.source.as_ref() != Some(&facet.source) {
        item.source = Some(facet.source.clone());
        item.id = facet.source.legacy_id();
        changed = true;
    }
    if label_follows && item.label != facet.default_label {
        item.label = facet.default_label.clone();
        changed = true;
    }
    changed
}

/// Effective grid slot of `items[idx]`: its explicit slot, or the implicit renderer flow
/// (column-major with `rows` rows) for items written before grid mode existed.
pub(crate) fn item_slot(items: &[ItemConfig], idx: usize, rows: u16) -> GridSlot {
    items[idx].grid.unwrap_or_else(|| {
        let rows = rows.max(1);
        GridSlot {
            row: (idx as u16) % rows,
            col: (idx as u16) / rows,
            row_span: 1,
            col_span: 1,
        }
    })
}

/// Cell under a pointer position relative to the canvas origin.
pub(crate) fn drop_cell(
    rel: egui::Vec2,
    cell: egui::Vec2,
    cols: u16,
    rows: u16,
) -> Option<(u16, u16)> {
    if cell.x <= 0.0 || cell.y <= 0.0 || rel.x < 0.0 || rel.y < 0.0 {
        return None;
    }
    let col = (rel.x / cell.x).floor() as i64;
    let row = (rel.y / cell.y).floor() as i64;
    if col < 0 || row < 0 || col >= cols as i64 || row >= rows as i64 {
        return None;
    }
    Some((row as u16, col as u16))
}

/// Rows the canvas must draw: the configured rows or whatever the grid really uses.
pub(crate) fn display_rows(config: &Config) -> u16 {
    let model = config.layout.rows.max(1) as u16;
    model.max(grid_rows(&config.items, model))
}

/// Switch to grid mode after an add when the widget still flows rows.
///
/// Without this the new entity gets a `grid` slot the renderer ignores (flow mode), so the
/// canvas would show a position the widget never uses. Returns `true` when it switched.
pub(crate) fn ensure_grid_mode(config: &mut Config, added: bool) -> bool {
    if !added || config.layout.mode == LayoutMode::Grid {
        return false;
    }
    config.layout.mode = LayoutMode::Grid;
    let rows_hint = config.layout.rows.max(1) as u16;
    enable_grid(&mut config.items, rows_hint);
    true
}

/// Grow `layout.rows` so the grid's real extent is reachable, clamped to the model limit.
///
/// Only ever grows: `grid` coordinates beyond `layout.rows` are legal in the renderer, but
/// the widget height and the known `rows` limit must follow the content.
pub(crate) fn reconcile_rows(config: &mut Config) -> bool {
    let model = config.layout.rows as u16;
    let needed = grid_rows(&config.items, model).min(MAX_LAYOUT_ROWS);
    if needed > model {
        config.layout.rows = needed as usize;
        return true;
    }
    false
}

/// True when the configured height squeezes the number of rows we now have.
pub(crate) fn height_needs_fit(height: i32, rows: u16) -> bool {
    height > 0 && (height as f32 / rows.max(1) as f32) < MIN_ROW_HEIGHT_DIP
}

/// Set an explicit height that fits `rows`. Never called automatically.
pub(crate) fn fit_height(config: &mut Config, rows: u16) -> bool {
    let suggested = suggested_height_dip(config, rows.max(1).min(MAX_LAYOUT_ROWS));
    if config.layout.height == suggested {
        return false;
    }
    config.layout.height = suggested;
    true
}

// ============================================================================
// Tab entry point
// ============================================================================

pub fn ui(
    ui: &mut egui::Ui,
    state: &mut SettingsState,
    tab_state: &mut ConstructorUiState,
    items_tab: &mut ItemsAliasesUiState,
    i18n: &SettingsI18n,
    dark: bool,
    backdrop: BackdropKind,
) -> bool {
    tab_state.refresh_catalog(&state.inventory);
    let mut changed = false;

    tab_state.selected_idx = clamp_selection(tab_state.selected_idx, state.draft.items.len());

    // 1. Grid mode gate: the constructor only edits grid slots.
    if state.draft.layout.mode != LayoutMode::Grid {
        card_frame(dark, backdrop).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(i18n.t("constructor-need-grid"));
                if ui.button(i18n.t("constructor-enable-grid")).clicked() {
                    state.draft.layout.mode = LayoutMode::Grid;
                    let rows_hint = state.draft.layout.rows.max(1) as u16;
                    enable_grid(&mut state.draft.items, rows_hint);
                    changed = true;
                }
            });
        });
        ui.add_space(10.0);
    }

    // 2. Palette (left) + canvas and inspector (right).
    let available = ui.available_width();
    let palette_w = (available * 0.38).clamp(220.0, 340.0);

    let items_before = state.draft.items.len();

    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(palette_w);
            card_frame(dark, backdrop).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if palette_ui(
                    ui,
                    &mut state.draft.items,
                    &mut tab_state.selected_idx,
                    &mut tab_state.filter,
                    &tab_state.groups,
                    state.draft.layout.rows.max(1) as u16,
                    i18n,
                ) {
                    changed = true;
                }
            });
        });

        ui.add_space(10.0);

        ui.vertical(|ui| {
            ui.set_width(ui.available_width());

            card_frame(dark, backdrop).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if canvas_ui(
                    ui,
                    &mut state.draft,
                    &mut tab_state.selected_idx,
                    &mut tab_state.drag,
                    i18n,
                ) {
                    changed = true;
                }
            });

            ui.add_space(10.0);

            card_frame(dark, backdrop).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let rows_now = display_rows(&state.draft);
                if inspector_ui(
                    ui,
                    &mut state.draft.items,
                    &mut tab_state.selected_idx,
                    &mut tab_state.picker_group,
                    &tab_state.groups,
                    rows_now,
                    i18n,
                    &mut state.active_tab,
                    &mut items_tab.selected_idx,
                ) {
                    changed = true;
                }
            });
        });
    });

    // 3. Adding an entity while the widget still flows rows would place it in a grid the
    // renderer ignores: switch to grid mode and give every item a slot instead of letting
    // the user wonder why the new metric is not where the canvas shows it.
    let added = state.draft.items.len() != items_before;
    if ensure_grid_mode(&mut state.draft, added) {
        changed = true;
    }

    // 4. Keep `layout.rows` and the height hint in sync with what the edits produced.
    if changed {
        reconcile_rows(&mut state.draft);
    }

    changed
}

// ============================================================================
// Palette
// ============================================================================

fn palette_ui(
    ui: &mut egui::Ui,
    items: &mut Vec<ItemConfig>,
    selected: &mut usize,
    filter: &mut String,
    groups: &[EntityGroup],
    rows: u16,
    i18n: &SettingsI18n,
) -> bool {
    let mut changed = false;

    ui.horizontal(|ui| {
        ui.heading(i18n.t("section-constructor-palette"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button(i18n.t("constructor-clear")).clicked() {
                filter.clear();
            }
        });
    });
    ui.add_space(4.0);
    ui.add(
        egui::TextEdit::singleline(filter)
            .hint_text(i18n.t("constructor-search-hint"))
            .desired_width(f32::INFINITY),
    );
    ui.add_space(4.0);

    let needle = filter.trim().to_ascii_lowercase();
    let mut any = false;

    egui::ScrollArea::vertical()
        .id_salt("constructor_palette_scroll")
        .max_height(380.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for group in groups {
                let name = group_display_name(group, i18n);
                let group_matches = needle.is_empty()
                    || name.to_ascii_lowercase().contains(&needle)
                    || group.detail.to_ascii_lowercase().contains(&needle)
                    || group.id.to_ascii_lowercase().contains(&needle);

                let facets: Vec<&EntityFacet> = group
                    .facets
                    .iter()
                    .filter(|facet| group_matches || facet_matches(facet, &needle, i18n))
                    .collect();
                if facets.is_empty() {
                    continue;
                }
                any = true;

                ui.horizontal(|ui| {
                    ui.strong(&name);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button(i18n.t("constructor-add-all"))
                            .on_hover_text(i18n.t("constructor-add-all-hint"))
                            .clicked()
                            && let Some(first) = add_group(items, rows, group)
                        {
                            *selected = first;
                            changed = true;
                        }
                    });
                });
                if !group.detail.is_empty() {
                    ui.weak(&group.detail);
                }

                ui.horizontal_wrapped(|ui| {
                    for facet in facets {
                        let label = facet_label(&facet.id, &facet.default_label, i18n);
                        let color = color32(facet.default_color);
                        let chip =
                            egui::Button::new(egui::RichText::new(label).color(color)).small();
                        if ui
                            .add(chip)
                            .on_hover_text(format!("{name} — {}", facet.default_label))
                            .clicked()
                        {
                            *selected = add_facet(items, rows, facet);
                            changed = true;
                        }
                    }
                });
                ui.add_space(8.0);
            }

            if !any {
                ui.weak(i18n.t("constructor-no-match"));
            }
        });

    changed
}

fn facet_matches(facet: &EntityFacet, needle: &str, i18n: &SettingsI18n) -> bool {
    if needle.is_empty() {
        return true;
    }
    facet.id.to_ascii_lowercase().contains(needle)
        || facet.default_label.to_ascii_lowercase().contains(needle)
        || facet_label(&facet.id, &facet.default_label, i18n)
            .to_ascii_lowercase()
            .contains(needle)
}

// ============================================================================
// Canvas
// ============================================================================

fn canvas_ui(
    ui: &mut egui::Ui,
    config: &mut Config,
    selected: &mut usize,
    drag: &mut Option<ConstructorDrag>,
    i18n: &SettingsI18n,
) -> bool {
    let mut changed = false;
    let grid_mode = config.layout.mode == LayoutMode::Grid;
    let flow_rows = config.layout.rows.max(1) as u16;
    let rows = display_rows(config).min(MAX_CANVAS_ROWS);
    let cols = grid_columns(&config.items).max(1);

    ui.horizontal(|ui| {
        ui.heading(i18n.t("section-constructor-canvas"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.weak(grid_size_text(i18n, rows, cols));
        });
    });
    ui.weak(i18n.t("constructor-hint-drag"));
    ui.add_space(4.0);

    let avail_w = ui.available_width().min(860.0);
    let cell_w = ((avail_w - CELL_GAP * (cols as f32 - 1.0)) / cols as f32).clamp(26.0, 120.0);
    let canvas_size = egui::vec2(
        cell_w * cols as f32 + CELL_GAP * (cols as f32 - 1.0),
        CELL_H * rows as f32 + CELL_GAP * (rows as f32 - 1.0),
    );
    let (canvas_rect, _) = ui.allocate_exact_size(canvas_size, Sense::hover());

    let visuals = ui.visuals().clone();
    let painter = ui.painter();
    let border = visuals.widgets.noninteractive.bg_stroke;
    let empty_fill = if visuals.dark_mode {
        Color32::from_rgba_unmultiplied(255, 255, 255, 8)
    } else {
        Color32::from_rgba_unmultiplied(0, 0, 0, 8)
    };
    for row in 0..rows {
        for col in 0..cols {
            let rect = cell_rect(canvas_rect, cell_w, row, col, 1, 1);
            painter.rect_filled(rect, CornerRadius::same(4), empty_fill);
            painter.rect_stroke(rect, CornerRadius::same(4), border, StrokeKind::Inside);
        }
    }

    if config.items.is_empty() {
        ui.weak(i18n.t("constructor-empty"));
        return changed;
    }

    let cell_step = egui::vec2(cell_w + CELL_GAP, CELL_H + CELL_GAP);
    let mut pending_select: Option<usize> = None;
    let mut pending_delete: Option<usize> = None;
    let mut pending_drop: Option<(usize, GridSlot)> = None;
    let mut pending_drag: Option<ConstructorDrag> = None;

    for idx in 0..config.items.len() {
        let slot = item_slot(&config.items, idx, flow_rows);
        let rect = cell_rect(
            canvas_rect,
            cell_w,
            slot.row,
            slot.col,
            slot.row_span,
            slot.col_span,
        )
        .intersect(canvas_rect);
        if rect.width() < 6.0 || rect.height() < 6.0 {
            continue;
        }

        let is_selected = *selected == idx;
        let color = preview_swatch_color(&config.items[idx]);
        let response = ui.interact(
            rect,
            ui.make_persistent_id(("constructor_chip", idx)),
            Sense::click_and_drag(),
        );
        paint_chip(
            painter,
            rect,
            &config.items[idx],
            color,
            is_selected,
            i18n,
            &visuals,
        );

        if response.clicked() {
            pending_select = Some(idx);
        }
        if grid_mode {
            if response.drag_started() {
                pending_drag = Some(ConstructorDrag {
                    item: idx,
                    from: slot,
                });
            }
            if response.drag_stopped()
                && let Some(pos) = response
                    .interact_pointer_pos()
                    .or_else(|| ui.input(|i| i.pointer.latest_pos()))
                && let Some((row, col)) = drop_cell(pos - canvas_rect.min, cell_step, cols, rows)
            {
                pending_drop = Some((
                    idx,
                    GridSlot {
                        row,
                        col,
                        row_span: slot.row_span,
                        col_span: slot.col_span,
                    },
                ));
            }
        }

        if is_selected {
            // Delete button (top-right corner).
            let delete_rect = Rect::from_min_size(
                egui::pos2(rect.right() - 16.0, rect.top() + 2.0),
                egui::vec2(14.0, 14.0),
            );
            let delete = ui
                .interact(
                    delete_rect,
                    ui.make_persistent_id(("constructor_delete", idx)),
                    Sense::click(),
                )
                .on_hover_text(i18n.t("constructor-delete"));
            painter.rect_filled(delete_rect, CornerRadius::same(3), empty_fill);
            painter.text(
                delete_rect.center(),
                Align2::CENTER_CENTER,
                "✕",
                FontId::proportional(11.0),
                visuals.weak_text_color(),
            );
            if delete.clicked() {
                pending_delete = Some(idx);
            }

            // Resize handle (bottom-right corner).
            let handle_rect = Rect::from_min_size(
                egui::pos2(rect.right() - 13.0, rect.bottom() - 13.0),
                egui::vec2(11.0, 11.0),
            );
            let handle = ui.interact(
                handle_rect,
                ui.make_persistent_id(("constructor_span", idx)),
                Sense::drag(),
            );
            painter.rect_filled(handle_rect, CornerRadius::same(2), color);
            if handle.hovered() || handle.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeNwSe);
            }
            if handle.dragged()
                && let Some(pos) = handle.interact_pointer_pos()
            {
                let span_cols = ((pos.x - rect.left()) / cell_step.x).round() as i64;
                let span_rows = ((pos.y - rect.top()) / cell_step.y).round() as i64;
                if set_item_span(
                    config.items.as_mut_slice(),
                    idx,
                    span_rows.clamp(1, 8) as u16,
                    span_cols.clamp(1, 16) as u16,
                ) {
                    changed = true;
                }
            }
        }
    }

    if let Some(dragged) = pending_drag {
        *drag = Some(dragged);
    }
    if let Some(idx) = pending_select {
        *selected = idx;
        // A new selection starts from the item's own group in the inspector.
        *drag = None;
    }
    if let Some((idx, slot)) = pending_drop {
        if place_item(config.items.as_mut_slice(), idx, slot) {
            *selected = idx;
            changed = true;
        }
        *drag = None;
    }
    if let Some(idx) = pending_delete {
        if delete_item(&mut config.items, idx) {
            *selected = clamp_selection(idx, config.items.len());
            changed = true;
        }
        *drag = None;
    }
    if ui.input(|i| !i.pointer.any_down()) {
        *drag = None;
    }

    // Ghost of the chip under the pointer while dragging.
    if let Some(dragged) = *drag
        && let Some(item) = config.items.get(dragged.item)
        && let Some(pos) = ui.input(|i| i.pointer.latest_pos())
    {
        let ghost = Rect::from_center_size(pos, egui::vec2(90.0, 24.0));
        let color = preview_swatch_color(item);
        // Outline the cell the chip came from, so the drop target is obvious.
        let source = cell_rect(
            canvas_rect,
            cell_w,
            dragged.from.row,
            dragged.from.col,
            dragged.from.row_span,
            dragged.from.col_span,
        );
        painter.rect_stroke(
            source,
            CornerRadius::same(4),
            Stroke::new(1.0, color),
            StrokeKind::Inside,
        );
        painter.rect_filled(
            ghost,
            CornerRadius::same(5),
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 150),
        );
        painter.text(
            ghost.center(),
            Align2::CENTER_CENTER,
            clip_text(&item.label, 14),
            FontId::proportional(11.0),
            visuals.strong_text_color(),
        );
    }

    if changed {
        reconcile_rows(config);
    }
    if height_assist_ui(ui, config, display_rows(config), i18n) {
        changed = true;
    }

    changed
}

/// Height strip under the grid: current height, the suggested one, and an explicit
/// "fit height" action when the rows are squeezed. The height is never changed
/// automatically.
fn height_assist_ui(
    ui: &mut egui::Ui,
    config: &mut Config,
    rows: u16,
    i18n: &SettingsI18n,
) -> bool {
    let mut changed = false;
    let rows = rows.max(1);
    let suggested = suggested_height_dip(config, rows.min(MAX_LAYOUT_ROWS));
    let current = if config.layout.height == 0 {
        i18n.t("constructor-height-auto")
    } else {
        config.layout.height.to_string()
    };

    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.weak(height_line_text(i18n, &current, suggested));
        if height_needs_fit(config.layout.height, rows) {
            let per_row = (config.layout.height as f32 / rows as f32).round() as i32;
            ui.colored_label(
                ui.visuals().warn_fg_color,
                height_warning_text(i18n, per_row),
            );
            if ui.button(i18n.t("constructor-fit-height")).clicked() && fit_height(config, rows) {
                changed = true;
            }
        }
    });
    changed
}

fn grid_size_text(i18n: &SettingsI18n, rows: u16, cols: u16) -> String {
    let rows = rows.to_string();
    let cols = cols.to_string();
    i18n.t_args(GRID_SIZE_KEY, &[("rows", &rows), ("cols", &cols)])
}

fn height_line_text(i18n: &SettingsI18n, current: &str, suggested: i32) -> String {
    let suggested = suggested.to_string();
    i18n.t_args(
        HEIGHT_LINE_KEY,
        &[("current", current), ("suggested", &suggested)],
    )
}

fn height_warning_text(i18n: &SettingsI18n, per_row: i32) -> String {
    let per_row = per_row.to_string();
    i18n.t_args(HEIGHT_WARNING_KEY, &[("per_row", &per_row)])
}

fn cell_rect(canvas: Rect, cell_w: f32, row: u16, col: u16, row_span: u16, col_span: u16) -> Rect {
    let x = canvas.left() + col as f32 * (cell_w + CELL_GAP);
    let y = canvas.top() + row as f32 * (CELL_H + CELL_GAP);
    let w = cell_w * col_span as f32 + CELL_GAP * (col_span as f32 - 1.0);
    let h = CELL_H * row_span as f32 + CELL_GAP * (row_span as f32 - 1.0);
    Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h)).shrink(1.0)
}

fn paint_chip(
    painter: &egui::Painter,
    rect: Rect,
    item: &ItemConfig,
    color: Color32,
    selected: bool,
    i18n: &SettingsI18n,
    visuals: &egui::Visuals,
) {
    let fill_alpha = if selected { 96 } else { 48 };
    painter.rect_filled(
        rect,
        CornerRadius::same(5),
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), fill_alpha),
    );
    let stroke = if selected {
        Stroke::new(1.5, color)
    } else {
        Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 130),
        )
    };
    painter.rect_stroke(rect, CornerRadius::same(5), stroke, StrokeKind::Inside);

    let dot_center = egui::pos2(rect.left() + 9.0, rect.top() + 11.0);
    painter.circle_filled(dot_center, 3.0, color);

    let clipped = painter.with_clip_rect(rect.shrink(2.0));
    let label = if item.label.trim().is_empty() {
        item.uid.clone()
    } else {
        item.label.clone()
    };
    clipped.text(
        egui::pos2(rect.left() + 16.0, rect.top() + 11.0),
        Align2::LEFT_CENTER,
        clip_text(&label, 16),
        FontId::proportional(11.0),
        visuals.strong_text_color(),
    );

    if rect.height() >= 28.0 {
        let sub = metric_source_short(&item.effective_source(), i18n);
        clipped.text(
            egui::pos2(rect.left() + 9.0, rect.bottom() - 10.0),
            Align2::LEFT_CENTER,
            clip_text(&sub, 22),
            FontId::proportional(9.0),
            visuals.weak_text_color(),
        );
    }
}

fn clip_text(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in text.chars().enumerate() {
        if idx >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn color32(rgba: oxide_core::Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(rgba.r, rgba.g, rgba.b, rgba.a)
}

// ============================================================================
// Quick inspector
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn inspector_ui(
    ui: &mut egui::Ui,
    items: &mut Vec<ItemConfig>,
    selected: &mut usize,
    picker_group: &mut Option<usize>,
    groups: &[EntityGroup],
    rows: u16,
    i18n: &SettingsI18n,
    active_tab: &mut SettingsTab,
    items_tab_selected: &mut usize,
) -> bool {
    let mut changed = false;
    ui.heading(i18n.t("section-constructor-inspector"));

    if items.is_empty() {
        ui.weak(i18n.t("constructor-selected-none"));
        return changed;
    }
    *selected = clamp_selection(*selected, items.len());

    let item_count = items.len();
    let cols_now = grid_columns(items).max(1);
    let mut pending_span: Option<(u16, u16)> = None;
    let mut pending_position: Option<(u16, u16)> = None;
    let mut pending_delete = false;
    let mut pending_duplicate = false;
    let mut open_full_inspector = false;

    {
        let Some(item) = items.get_mut(*selected) else {
            return changed;
        };
        ui.weak(format!("#{} · {}", *selected + 1, item.uid));
        ui.weak(grid_size_text(i18n, rows, cols_now));
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.label(i18n.t("constructor-field-label"));
            if ui
                .add(egui::TextEdit::singleline(&mut item.label).desired_width(180.0))
                .changed()
            {
                changed = true;
            }
        });

        if groups.is_empty() {
            ui.weak(i18n.t("constructor-no-match"));
        } else {
            let current_group = groups.iter().position(|group| {
                item.source
                    .as_ref()
                    .is_some_and(|src| group.facets.iter().any(|facet| &facet.source == src))
            });
            let shown = picker_group
                .filter(|idx| *idx < groups.len())
                .or(current_group)
                .unwrap_or(0);
            let shown_group = &groups[shown];

            ui.horizontal(|ui| {
                ui.label(i18n.t("constructor-field-group"));
                let mut next = shown;
                egui::ComboBox::from_id_salt("constructor_group_picker")
                    .width(200.0)
                    .selected_text(group_display_name(shown_group, i18n))
                    .show_ui(ui, |ui| {
                        for (idx, group) in groups.iter().enumerate() {
                            ui.selectable_value(&mut next, idx, group_display_name(group, i18n));
                        }
                    });
                if next != shown {
                    *picker_group = Some(next);
                }
            });

            ui.horizontal(|ui| {
                ui.label(i18n.t("constructor-field-facet"));
                let current_facet = item.source.as_ref().and_then(|src| {
                    shown_group
                        .facets
                        .iter()
                        .position(|facet| &facet.source == src)
                });
                let selected_text = current_facet
                    .map(|idx| {
                        let facet = &shown_group.facets[idx];
                        facet_label(&facet.id, &facet.default_label, i18n)
                    })
                    .unwrap_or_else(|| i18n.t("hint-none"));
                let mut next_facet = current_facet;
                egui::ComboBox::from_id_salt("constructor_facet_picker")
                    .width(200.0)
                    .selected_text(selected_text)
                    .show_ui(ui, |ui| {
                        for (idx, facet) in shown_group.facets.iter().enumerate() {
                            ui.selectable_value(
                                &mut next_facet,
                                Some(idx),
                                facet_label(&facet.id, &facet.default_label, i18n),
                            );
                        }
                    });
                if let Some(idx) = next_facet
                    && next_facet != current_facet
                    && let Some(facet) = shown_group.facets.get(idx)
                {
                    let previous = current_facet
                        .and_then(|cur| shown_group.facets.get(cur))
                        .map(|facet| facet.default_label.clone());
                    if retarget_item(item, facet, previous.as_deref()) {
                        changed = true;
                    }
                    *picker_group = None;
                }
            });
        }

        // Grid slot: position plus spans (clamped to the model's limits).
        let slot = item.grid.unwrap_or(GridSlot {
            row: 0,
            col: 0,
            row_span: 1,
            col_span: 1,
        });
        ui.horizontal(|ui| {
            ui.label(i18n.t("constructor-field-slot"));
            let mut row = slot.row;
            let mut col = slot.col;
            let row_changed = ui
                .add(egui::DragValue::new(&mut row).range(0..=15))
                .on_hover_text(i18n.t("field-grid-row"))
                .changed();
            let col_changed = ui
                .add(egui::DragValue::new(&mut col).range(0..=31))
                .on_hover_text(i18n.t("field-grid-col"))
                .changed();
            if row_changed || col_changed {
                pending_position = Some((row, col));
            }
        });
        ui.horizontal(|ui| {
            ui.label(i18n.t("constructor-field-span"));
            let mut row_span = slot.row_span;
            let mut col_span = slot.col_span;
            let row_changed = ui
                .add(egui::DragValue::new(&mut row_span).range(1..=8))
                .on_hover_text(i18n.t("field-grid-row-span"))
                .changed();
            let col_changed = ui
                .add(egui::DragValue::new(&mut col_span).range(1..=16))
                .on_hover_text(i18n.t("field-grid-col-span"))
                .changed();
            if row_changed || col_changed {
                pending_span = Some((row_span, col_span));
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button(i18n.t("constructor-duplicate")).clicked() {
                pending_duplicate = true;
            }
            if ui
                .add_enabled(
                    item_count > 1,
                    egui::Button::new(i18n.t("constructor-delete")),
                )
                .clicked()
            {
                pending_delete = true;
            }
            if ui.button(i18n.t("constructor-open-items")).clicked() {
                open_full_inspector = true;
            }
        });
    }

    if let Some((row_span, col_span)) = pending_span
        && set_item_span(items.as_mut_slice(), *selected, row_span, col_span)
    {
        changed = true;
    }
    if let Some((row, col)) = pending_position
        && set_item_position(items.as_mut_slice(), *selected, row, col)
    {
        changed = true;
    }
    if pending_duplicate && let Some(new_idx) = duplicate_item(items, rows, *selected) {
        *selected = new_idx;
        changed = true;
    }
    if pending_delete {
        if delete_item(items, *selected) {
            *selected = clamp_selection(*selected, items.len());
            changed = true;
        }
    }
    if open_full_inspector {
        *items_tab_selected = *selected;
        *active_tab = SettingsTab::ItemsAndAliases;
    }

    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_core::MetricSource;

    fn facet(id: &str, label: &str) -> EntityFacet {
        EntityFacet {
            id: id.into(),
            source: MetricSource::CpuUsage,
            default_label: label.into(),
            default_color: oxide_core::Rgba::rgb(0x7F, 0xD3, 0x7F),
        }
    }

    fn config_with_rows(rows: usize) -> Config {
        let mut config = Config::default();
        config.layout.rows = rows;
        config.items.clear();
        config
    }

    #[test]
    fn adding_a_facet_switches_flow_layout_to_grid() {
        let mut config = Config::default();
        config.layout.mode = LayoutMode::FlowRows;
        config.layout.rows = 2;
        config.items.clear();

        // Not an add: nothing to do.
        assert!(!ensure_grid_mode(&mut config, false));
        assert_eq!(config.layout.mode, LayoutMode::FlowRows);

        add_facet(&mut config.items, 2, &facet("usage", "CPU"));
        assert!(ensure_grid_mode(&mut config, true));
        assert_eq!(config.layout.mode, LayoutMode::Grid);
        assert!(config.items.iter().all(|item| item.grid.is_some()));

        // Second call is a no-op.
        assert!(!ensure_grid_mode(&mut config, true));
    }

    #[test]
    fn grid_layout_is_untouched_by_the_switch() {
        let mut config = Config::default();
        config.layout.mode = LayoutMode::Grid;
        config.items.clear();
        add_facet(&mut config.items, 2, &facet("usage", "CPU"));
        let before = config.items[0].grid;
        assert!(!ensure_grid_mode(&mut config, true));
        assert_eq!(config.items[0].grid, before);
    }

    #[test]
    fn adding_a_facet_uses_the_first_free_cell() {
        let mut items: Vec<ItemConfig> = Vec::new();
        let usage = facet("usage", "CPU");

        let first = add_facet(&mut items, 2, &usage);
        assert_eq!(
            items[first].grid,
            Some(GridSlot {
                row: 0,
                col: 0,
                row_span: 1,
                col_span: 1
            })
        );

        let second = add_facet(&mut items, 2, &facet("freq", "FREQ"));
        assert_eq!(items[second].grid.unwrap().row, 1);
        assert_eq!(items[second].grid.unwrap().col, 0);

        let third = add_facet(&mut items, 2, &facet("temp", "TEMP"));
        assert_eq!(items[third].grid.unwrap().row, 0);
        assert_eq!(items[third].grid.unwrap().col, 1);

        // Uids are unique even for the same facet twice.
        let fourth = add_facet(&mut items, 2, &usage);
        assert_ne!(items[first].uid, items[fourth].uid);
        assert!(items.iter().all(|item| !item.uid.is_empty()));
    }

    #[test]
    fn new_items_carry_the_facet_source_label_and_static_color() {
        let mut items: Vec<ItemConfig> = Vec::new();
        let disk_read = EntityFacet {
            id: "read".into(),
            source: MetricSource::DiskThroughput {
                target: oxide_core::DiskTarget::Index(1),
                dir: oxide_core::ThroughputDir::Read,
            },
            default_label: "R".into(),
            default_color: oxide_core::Rgba::rgb(0xE0, 0x80, 0x80),
        };
        let idx = add_facet(&mut items, 1, &disk_read);
        let item = &items[idx];
        assert_eq!(item.label, "R");
        assert!(matches!(
            item.source,
            Some(MetricSource::DiskThroughput {
                target: oxide_core::DiskTarget::Index(1),
                dir: oxide_core::ThroughputDir::Read,
            })
        ));
        assert!(matches!(
            item.color_rule,
            Some(ColorRule::Static {
                color: ColorSpec::Static(_)
            })
        ));
    }

    #[test]
    fn add_all_yields_one_item_per_facet_with_unique_uids() {
        let group = EntityGroup {
            id: "disk:0".into(),
            kind: oxide_core::EntityKind::Disk,
            name: "NVMe".into(),
            detail: String::new(),
            facets: vec![
                facet("activity", "SSD"),
                facet("temp", "SSD"),
                facet("read", "R"),
                facet("write", "W"),
                facet("rw", "R/W"),
            ],
        };
        let mut items: Vec<ItemConfig> = Vec::new();
        let first = add_group(&mut items, 2, &group).expect("group adds items");
        assert_eq!(first, 0);
        assert_eq!(items.len(), 5);

        let mut uids: Vec<&str> = items.iter().map(|item| item.uid.as_str()).collect();
        uids.sort_unstable();
        uids.dedup();
        assert_eq!(uids.len(), 5, "uids must be unique");

        // Every item landed in its own 1x1 cell.
        for (idx, item) in items.iter().enumerate() {
            let slot = item.grid.expect("grid slot");
            assert_eq!((slot.row_span, slot.col_span), (1, 1));
            assert!(!items[..idx].iter().any(|other| {
                let other = other.grid.unwrap();
                other.row == slot.row && other.col == slot.col
            }));
        }
    }

    #[test]
    fn selection_is_clamped_to_the_item_list() {
        assert_eq!(clamp_selection(9, 3), 2);
        assert_eq!(clamp_selection(1, 3), 1);
        assert_eq!(clamp_selection(4, 0), 0);
    }

    #[test]
    fn facet_labels_fall_back_to_the_default_label() {
        let i18n = SettingsI18n::new("en");
        assert_eq!(
            facet_label("usage", "CPU", &i18n),
            i18n.t("constructor-facet-usage")
        );
        // External sensors keep their own name.
        assert_eq!(
            facet_label("sensor:CPU Package", "CPU Package", &i18n),
            "CPU Package"
        );
        // Unknown ids never render the raw key.
        assert_eq!(facet_label("unknown_facet", "XYZ", &i18n), "XYZ");
    }

    #[test]
    fn retarget_keeps_uid_and_grid_and_follows_only_default_labels() {
        let mut items: Vec<ItemConfig> = Vec::new();
        let idx = add_facet(&mut items, 2, &facet("usage", "CPU"));
        let item = &mut items[idx];
        let uid = item.uid.clone();
        let grid = item.grid;

        let mut tmp = facet("temp", "TEMP");
        tmp.source = MetricSource::CpuTemp {
            source: oxide_core::CpuTempSource::Auto,
        };
        assert!(retarget_item(item, &tmp, Some("CPU")));
        assert_eq!(item.label, "TEMP", "default label follows the facet");
        assert_eq!(item.uid, uid);
        assert_eq!(item.grid, grid);

        // A user-typed label is preserved.
        item.label = "My CPU".into();
        let mut freq = facet("freq", "FREQ");
        freq.source = MetricSource::CpuFreq;
        assert!(retarget_item(item, &freq, Some("TEMP")));
        assert_eq!(item.label, "My CPU");
    }

    #[test]
    fn spans_are_clamped_and_never_cover_a_neighbour() {
        let mut items = vec![
            ItemConfig::new_v2("a", "A", MetricSource::CpuUsage, ItemVisual::Text, None),
            ItemConfig::new_v2("b", "B", MetricSource::CpuFreq, ItemVisual::Text, None),
        ];
        items[0].grid = Some(GridSlot {
            row: 0,
            col: 0,
            row_span: 1,
            col_span: 1,
        });
        items[1].grid = Some(GridSlot {
            row: 10,
            col: 0,
            row_span: 1,
            col_span: 1,
        });

        // Clamped to the model limits (rows 1..=8, cols 1..=16).
        assert!(set_item_span(&mut items, 0, 99, 99));
        let slot = items[0].grid.unwrap();
        assert_eq!((slot.row_span, slot.col_span), (8, 16));

        // Going back to 1x1 works; growing into an occupied neighbour is refused.
        assert!(set_item_span(&mut items, 0, 1, 1));
        items[1].grid = Some(GridSlot {
            row: 0,
            col: 1,
            row_span: 1,
            col_span: 1,
        });
        assert!(!set_item_span(&mut items, 0, 1, 2));
        assert_eq!(items[0].grid.unwrap().col_span, 1);
    }

    #[test]
    fn dropping_on_an_occupied_cell_is_a_noop() {
        let mut items = vec![
            ItemConfig::new_v2("a", "A", MetricSource::CpuUsage, ItemVisual::Text, None),
            ItemConfig::new_v2("b", "B", MetricSource::CpuFreq, ItemVisual::Text, None),
        ];
        items[0].grid = Some(GridSlot {
            row: 0,
            col: 0,
            row_span: 1,
            col_span: 1,
        });
        items[1].grid = Some(GridSlot {
            row: 0,
            col: 1,
            row_span: 1,
            col_span: 1,
        });

        let cell = egui::vec2(60.0, 40.0);
        assert_eq!(drop_cell(egui::vec2(65.0, 5.0), cell, 3, 2), Some((0, 1)));
        assert_eq!(drop_cell(egui::vec2(-1.0, 5.0), cell, 3, 2), None);
        assert_eq!(drop_cell(egui::vec2(5.0, 200.0), cell, 3, 2), None);

        // `place_item` refuses the occupied cell, so a drop there changes nothing.
        assert!(!place_item(
            &mut items,
            0,
            GridSlot {
                row: 0,
                col: 1,
                row_span: 1,
                col_span: 1
            }
        ));
        assert_eq!(items[0].grid.unwrap().col, 0);
    }

    #[test]
    fn rows_follow_the_grid_extent_and_stop_at_four() {
        let mut config = config_with_rows(2);
        let mut items: Vec<ItemConfig> = Vec::new();
        for id in ["usage", "freq", "temp", "percent"] {
            add_facet(&mut items, 2, &facet(id, "X"));
        }
        config.items = items;
        assert!(!reconcile_rows(&mut config), "two rows still fit");

        // A two-row-tall chip in the second row needs a third row on the canvas.
        assert!(set_item_span(&mut config.items, 3, 2, 1));
        assert_eq!(display_rows(&config), 3);
        assert!(reconcile_rows(&mut config));
        assert_eq!(config.layout.rows, 3);

        // Hand-edited slots beyond the model limit are clamped, not honoured.
        assert!(set_item_position(&mut config.items, 0, 9, 0));
        assert_eq!(display_rows(&config), 10);
        reconcile_rows(&mut config);
        assert_eq!(config.layout.rows, 4);
    }

    #[test]
    fn fit_height_sets_the_suggested_value_and_never_runs_alone() {
        let mut config = config_with_rows(2);
        config.surface.padding.top = 4;
        config.surface.padding.bottom = 4;
        config.layout.gap_y = 2;
        config.typography.value.size_pt = 10.0;
        config.layout.height = 20;

        // 4 + 4 padding, two rows of max(10 * 1.8, 16) = 18, one 2 DIP gap.
        let expected = 4 + 4 + 18 * 2 + 2;
        assert_eq!(suggested_height_dip(&config, 2), expected);
        assert!(
            height_needs_fit(config.layout.height, 2),
            "10 DIP per row is squeezed"
        );

        assert!(fit_height(&mut config, 2));
        assert_eq!(config.layout.height, expected);
        assert!(!height_needs_fit(config.layout.height, 2));
        assert!(!fit_height(&mut config, 2), "already fits");

        // Auto height is never treated as squeezed.
        config.layout.height = 0;
        assert!(!height_needs_fit(config.layout.height, 4));
    }

    #[test]
    fn display_rows_uses_layout_rows_as_the_floor() {
        let mut config = config_with_rows(3);
        config.items.clear();
        assert_eq!(display_rows(&config), 3);
        add_facet(&mut config.items, 3, &facet("usage", "CPU"));
        add_facet(&mut config.items, 3, &facet("freq", "FREQ"));
        assert_eq!(display_rows(&config), 3);
    }

    #[test]
    fn duplicate_and_delete_keep_the_list_usable() {
        let mut items: Vec<ItemConfig> = Vec::new();
        add_facet(&mut items, 2, &facet("usage", "CPU"));
        add_facet(&mut items, 2, &facet("freq", "FREQ"));

        let new_idx = duplicate_item(&mut items, 2, 0).expect("duplicate works");
        assert_eq!(items.len(), 3);
        assert_eq!(new_idx, 1);
        assert!(items[1].uid.ends_with("_copy"));
        assert_ne!(items[1].grid, items[0].grid, "copy gets its own cell");

        assert!(delete_item(&mut items, 1));
        assert_eq!(items.len(), 2);

        assert!(delete_item(&mut items, 0));
        assert_eq!(items.len(), 1);
        assert!(!delete_item(&mut items, 0), "the last item is kept");
    }
}
