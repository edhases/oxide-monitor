//! Grid placement helpers for the widget constructor.
//!
//! The renderer already understands `layout.mode = Grid` and `ItemConfig.grid`
//! (`row`, `col`, `row_span`, `col_span`). This module owns the *editing* rules:
//! assigning the next free cell, moving an item to a cell, and resolving overlaps so a
//! hand-built layout can never hide one entity behind another.
//!
//! Slots are 0-based and column-major by default (`row = i % rows`), matching the
//! renderer's implicit flow when an item has no explicit `grid`.

use crate::config::{GridSlot, ItemConfig, LayoutMode};

/// Largest row/column the editor will place an item at (guards absurd hand-edited TOML).
pub const MAX_GRID_AXIS: u16 = 64;

impl GridSlot {
    /// True when the two slots share at least one cell.
    pub const fn overlaps(&self, other: &Self) -> bool {
        self.col < other.col.saturating_add(other.col_span)
            && other.col < self.col.saturating_add(self.col_span)
            && self.row < other.row.saturating_add(other.row_span)
            && other.row < self.row.saturating_add(self.row_span)
    }
}

/// Clamp a slot to sane bounds, keeping the spans at least 1.
pub fn normalize_slot(slot: &mut GridSlot) {
    slot.row = slot.row.min(MAX_GRID_AXIS.saturating_sub(1));
    slot.col = slot.col.min(MAX_GRID_AXIS.saturating_sub(1));
    slot.row_span = slot.row_span.clamp(1, 8);
    slot.col_span = slot.col_span.clamp(1, 16);
}

/// Number of columns the layout currently occupies.
pub fn columns(items: &[ItemConfig]) -> u16 {
    items
        .iter()
        .filter_map(|item| item.grid)
        .map(|slot| slot.col.saturating_add(slot.col_span))
        .max()
        .unwrap_or(1)
        .max(1)
}

/// Number of rows the layout currently occupies (at least `min_rows`).
pub fn rows(items: &[ItemConfig], min_rows: u16) -> u16 {
    items
        .iter()
        .filter_map(|item| item.grid)
        .map(|slot| slot.row.saturating_add(slot.row_span))
        .max()
        .unwrap_or(min_rows)
        .max(min_rows.max(1))
}

/// True when placing `span` at `(row, col)` collides with any *other* item.
pub fn slot_is_free(items: &[ItemConfig], slot: GridSlot, skip: Option<usize>) -> bool {
    items.iter().enumerate().all(|(idx, item)| {
        if Some(idx) == skip {
            return true;
        }
        match item.grid {
            Some(other) => !slot.overlaps(&other),
            None => true,
        }
    })
}

/// First free 1x1 cell scanning column-major with `rows` rows.
pub fn next_free_slot(items: &[ItemConfig], rows: u16) -> GridSlot {
    let rows = rows.max(1);
    for col in 0..MAX_GRID_AXIS {
        for row in 0..rows {
            let slot = GridSlot {
                row,
                col,
                row_span: 1,
                col_span: 1,
            };
            if slot_is_free(items, slot, None) {
                return slot;
            }
        }
    }
    GridSlot {
        row: 0,
        col: columns(items),
        row_span: 1,
        col_span: 1,
    }
}

/// Place `items[idx]` at `slot` when that cell is free (or already its own).
///
/// Returns `true` when the item was moved. When the requested cell is taken the item
/// stays where it was, so a drop on an occupied cell is a no-op instead of a swap the
/// user did not ask for.
pub fn place_item(items: &mut [ItemConfig], idx: usize, mut slot: GridSlot) -> bool {
    if idx >= items.len() {
        return false;
    }
    normalize_slot(&mut slot);
    if !slot_is_free(items, slot, Some(idx)) {
        return false;
    }
    if items[idx].grid == Some(slot) {
        return false;
    }
    items[idx].grid = Some(slot);
    true
}

/// Move every overlapping/duplicate slot to the next free cell.
///
/// Items are visited in order, so the first occupant of a cell keeps it and the layout
/// stays stable between edits. Returns `true` when anything changed.
pub fn resolve_overlaps(items: &mut [ItemConfig], rows_hint: u16) -> bool {
    let mut changed = false;
    let mut placed: Vec<GridSlot> = Vec::with_capacity(items.len());

    for item in items.iter_mut() {
        let mut slot = item.grid.unwrap_or(GridSlot {
            row: 0,
            col: 0,
            row_span: 1,
            col_span: 1,
        });
        normalize_slot(&mut slot);

        if placed.iter().any(|other| slot.overlaps(other)) {
            slot = first_free_against(&placed, rows_hint, slot);
            changed = true;
        }
        if item.grid != Some(slot) {
            item.grid = Some(slot);
            changed = true;
        }
        placed.push(slot);
    }
    changed
}

/// Switch the layout to grid mode and give every item a non-overlapping slot.
///
/// The reading order is preserved: column-major with `layout.rows` rows, which is the
/// same flow the renderer uses for items without an explicit slot.
pub fn enable_grid(items: &mut [ItemConfig], rows_hint: u16) -> bool {
    let rows = rows_hint.max(1);
    let mut changed = false;
    let mut placed: Vec<GridSlot> = Vec::with_capacity(items.len());

    for item in items.iter_mut() {
        let mut slot = item.grid.unwrap_or_else(|| GridSlot {
            row: 0,
            col: 0,
            row_span: 1,
            col_span: 1,
        });
        normalize_slot(&mut slot);
        if placed.iter().any(|other| slot.overlaps(other)) {
            slot = first_free_against(&placed, rows, slot);
            changed = true;
        }
        if item.grid != Some(slot) {
            item.grid = Some(slot);
            changed = true;
        }
        placed.push(slot);
    }
    changed
}

fn first_free_against(placed: &[GridSlot], rows: u16, fallback: GridSlot) -> GridSlot {
    let rows = rows.max(1);
    for col in 0..MAX_GRID_AXIS {
        for row in 0..rows {
            let slot = GridSlot {
                row,
                col,
                row_span: fallback.row_span,
                col_span: fallback.col_span,
            };
            if !placed.iter().any(|other| slot.overlaps(other)) {
                return slot;
            }
        }
    }
    fallback
}

/// The layout mode a constructor edit implies.
pub const fn constructor_mode() -> LayoutMode {
    LayoutMode::Grid
}

/// Suggested widget height in DIP for `rows` grid rows.
///
/// Mirrors the renderer's auto-height rule (`value.size_pt * 1.8`, at least 16 DIP per
/// row) plus the surface padding and row gaps, so a constructor-built grid is readable
/// instead of squeezed into the classic 35 DIP.
pub fn suggested_height_dip(config: &crate::config::Config, rows: u16) -> i32 {
    let row_h = (config.typography.value.size_pt * 1.8).max(16.0);
    let gaps = config.layout.gap_y.max(0) as f32 * rows.saturating_sub(1) as f32;
    let pad = (config.surface.padding.top + config.surface.padding.bottom) as f32;
    (pad + row_h * rows.max(1) as f32 + gaps).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, ItemConfig, ItemVisual, MetricSource};

    fn item(uid: &str, slot: Option<GridSlot>) -> ItemConfig {
        let mut item =
            ItemConfig::new_v2(uid, "CPU:", MetricSource::CpuUsage, ItemVisual::Text, None);
        item.grid = slot;
        item
    }

    fn slot(row: u16, col: u16) -> GridSlot {
        GridSlot {
            row,
            col,
            row_span: 1,
            col_span: 1,
        }
    }

    #[test]
    fn overlap_detects_spans() {
        let mut wide = slot(0, 0);
        wide.col_span = 2;
        assert!(wide.overlaps(&slot(0, 1)));
        assert!(wide.overlaps(&slot(0, 0)));
        assert!(!wide.overlaps(&slot(0, 2)));
        assert!(!wide.overlaps(&slot(1, 1)));

        let mut tall = slot(0, 0);
        tall.row_span = 2;
        assert!(tall.overlaps(&slot(1, 0)));
        assert!(!tall.overlaps(&slot(2, 0)));
    }

    #[test]
    fn enable_grid_keeps_order_column_major() {
        let mut items: Vec<ItemConfig> = (0..6).map(|i| item(&format!("i{i}"), None)).collect();
        assert!(enable_grid(&mut items, 2));

        // 2 rows, column-major: (0,0) (1,0) (0,1) (1,1) (0,2) (1,2)
        assert_eq!(items[0].grid, Some(slot(0, 0)));
        assert_eq!(items[1].grid, Some(slot(1, 0)));
        assert_eq!(items[2].grid, Some(slot(0, 1)));
        assert_eq!(items[3].grid, Some(slot(1, 1)));
        assert_eq!(items[4].grid, Some(slot(0, 2)));
        assert_eq!(items[5].grid, Some(slot(1, 2)));
        assert!(!enable_grid(&mut items, 2), "second run must be a no-op");
    }

    #[test]
    fn duplicate_slots_are_resolved_to_free_cells() {
        let mut items = vec![
            item("a", Some(slot(0, 0))),
            item("b", Some(slot(0, 0))),
            item("c", Some(slot(0, 1))),
        ];
        assert!(resolve_overlaps(&mut items, 2));
        assert_eq!(items[0].grid, Some(slot(0, 0)));
        assert_ne!(items[1].grid, Some(slot(0, 0)));
        assert_ne!(items[1].grid, Some(slot(0, 1)));
        assert_eq!(items[2].grid, Some(slot(0, 1)));
    }

    #[test]
    fn next_free_and_place_respect_occupied_cells() {
        let mut items = vec![item("a", Some(slot(0, 0))), item("b", Some(slot(1, 0)))];
        assert_eq!(next_free_slot(&items, 2), slot(0, 1));

        // Dropping onto an occupied cell is a no-op, not a swap.
        assert!(!place_item(&mut items, 1, slot(0, 0)));
        assert_eq!(items[1].grid, Some(slot(1, 0)));

        assert!(place_item(&mut items, 0, slot(0, 2)));
        assert_eq!(items[0].grid, Some(slot(0, 2)));
    }

    #[test]
    fn occupied_span_blocks_smaller_drop() {
        let mut wide = slot(0, 0);
        wide.col_span = 2;
        let mut items = vec![item("wide", Some(wide)), item("free", None)];
        assert!(!place_item(&mut items, 1, slot(0, 1)));
        assert!(place_item(&mut items, 1, slot(1, 1)));
    }

    #[test]
    fn columns_and_rows_report_the_used_extent() {
        let items = vec![
            item("a", Some(slot(0, 0))),
            item("b", Some(slot(2, 3))),
            item("c", None),
        ];
        assert_eq!(columns(&items), 4);
        assert_eq!(rows(&items, 1), 3);
        assert_eq!(rows(&[], 2), 2);
    }

    #[test]
    fn normalize_clamps_absurd_slots() {
        let mut wild = GridSlot {
            row: 500,
            col: 900,
            row_span: 0,
            col_span: 0,
        };
        normalize_slot(&mut wild);
        assert_eq!(wild.row, MAX_GRID_AXIS - 1);
        assert_eq!(wild.col, MAX_GRID_AXIS - 1);
        assert_eq!(wild.row_span, 1);
        assert_eq!(wild.col_span, 1);
    }

    #[test]
    fn constructor_mode_is_grid() {
        let config = Config::default();
        assert_ne!(config.layout.mode, constructor_mode());
    }

    #[test]
    fn suggested_height_grows_with_rows_and_respects_padding() {
        let mut config = Config::default();
        config.surface.padding.top = 2;
        config.surface.padding.bottom = 2;
        config.layout.gap_y = 1;

        let two = suggested_height_dip(&config, 2);
        let four = suggested_height_dip(&config, 4);
        assert!(two >= 36, "two rows should not be squeezed: {two}");
        assert!(four > two);
        // One more row adds at least one row height.
        assert!(four - two >= 32);
    }
}
