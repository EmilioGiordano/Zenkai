use std::{
    collections::HashMap,
    mem::{needs_drop, size_of},
};

use super::{
    CellStyleChange, ColumnData, Diff, EnteredCell, EnteredCells, KeptCell, KeptFormula, RowChange,
    RowData,
};
use crate::{
    auto_filter::{FilterFrames, FlippedRows},
    cell_store::CellStore,
    cf_types::{CfRule, Cfvo, ColorScaleThreshold, ConditionalFormatting, Icon, IconThreshold},
    expressions::parser::structured_reference::TableMoves,
    line_edit::{LineLosses, LostFormula},
    types::{
        Alignment, ArrayFormulaCell, AutoFilter, Border, BorderItem, CachedValue, Cell, Col, Color,
        Comment, DefinedName, ErrorValue, Fill, FilterColumn, FilterCriteria, Font, FormulaValue,
        Row, SortCondition, SortState, SpillCellValue, SpillValue, StoredValue, Style, Theme,
        Worksheet, WorksheetView,
    },
};

// What an allocator takes for each allocation besides the bytes asked for.
const ALLOCATION_BYTES: usize = 16;

fn allocated(bytes: usize) -> usize {
    match bytes {
        0 => 0,
        bytes => bytes + ALLOCATION_BYTES,
    }
}

/// The bytes a value holds outside itself, with the spare capacity of its vectors. It costs
/// what the value holds and nothing for a vector of plain numbers.
pub(super) trait HeapBytes {
    fn heap_bytes(&self) -> usize;
}

// A type that starts to hold something fails to build here instead of going uncounted.
macro_rules! holds_nothing {
    ($($type:ty),* $(,)?) => {$(
        const _: () = assert!(!needs_drop::<$type>());

        impl HeapBytes for $type {
            fn heap_bytes(&self) -> usize {
                0
            }
        }
    )*};
}

holds_nothing!(
    bool,
    i32,
    u32,
    Alignment,
    CellStyleChange,
    Col,
    Icon,
    LostFormula,
    Row,
    RowChange,
    WorksheetView,
);

impl HeapBytes for String {
    fn heap_bytes(&self) -> usize {
        allocated(self.capacity())
    }
}

impl<T: HeapBytes> HeapBytes for Vec<T> {
    fn heap_bytes(&self) -> usize {
        let held = if needs_drop::<T>() {
            self.iter().map(T::heap_bytes).sum()
        } else {
            0
        };
        allocated(self.capacity() * size_of::<T>()) + held
    }
}

impl<T: HeapBytes> HeapBytes for Option<T> {
    fn heap_bytes(&self) -> usize {
        self.as_ref().map_or(0, T::heap_bytes)
    }
}

impl<T: HeapBytes> HeapBytes for Box<T> {
    fn heap_bytes(&self) -> usize {
        allocated(size_of::<T>()) + T::heap_bytes(self)
    }
}

impl<A: HeapBytes, B: HeapBytes> HeapBytes for (A, B) {
    fn heap_bytes(&self) -> usize {
        self.0.heap_bytes() + self.1.heap_bytes()
    }
}

impl<K: HeapBytes, V: HeapBytes> HeapBytes for HashMap<K, V> {
    fn heap_bytes(&self) -> usize {
        // A table is at most seven eighths full and keeps a byte of its own per slot.
        let slots = self.capacity().div_ceil(7) * 8;
        let held: usize = self
            .iter()
            .map(|(key, value)| key.heap_bytes() + value.heap_bytes())
            .sum();
        allocated(slots * (size_of::<(K, V)>() + 1)) + held
    }
}

impl HeapBytes for CellStore {
    fn heap_bytes(&self) -> usize {
        // A row keeps its number and two vectors, one of columns and one of cells.
        let row = size_of::<i32>() + 2 * (size_of::<Vec<Cell>>() + ALLOCATION_BYTES);
        let cell = size_of::<i32>() + size_of::<Cell>();
        let cells: usize = self
            .iter()
            .map(|(_, _, held)| cell + held.heap_bytes())
            .sum();
        self.row_count() * row + cells
    }
}

impl HeapBytes for Cell {
    fn heap_bytes(&self) -> usize {
        match self {
            Cell::EmptyCell { .. }
            | Cell::BooleanCell { .. }
            | Cell::NumberCell { .. }
            | Cell::ErrorCell { .. }
            | Cell::SharedString { .. } => 0,
            Cell::CellFormula { v, .. } => v.heap_bytes(),
            Cell::ArrayFormula(array) => array.heap_bytes(),
            Cell::SpillCell(spill) => spill.heap_bytes(),
        }
    }
}

impl HeapBytes for ArrayFormulaCell {
    fn heap_bytes(&self) -> usize {
        let ArrayFormulaCell {
            f: _,
            s: _,
            r: _,
            kind: _,
            v,
        } = self;
        v.heap_bytes()
    }
}

impl HeapBytes for SpillCellValue {
    fn heap_bytes(&self) -> usize {
        let SpillCellValue { s: _, a: _, v } = self;
        match v {
            SpillValue::Text(text) => text.heap_bytes(),
            SpillValue::Boolean(_) | SpillValue::Number(_) | SpillValue::Error(_) => 0,
        }
    }
}

impl HeapBytes for FormulaValue {
    fn heap_bytes(&self) -> usize {
        match self {
            FormulaValue::Unevaluated | FormulaValue::Boolean(_) | FormulaValue::Number(_) => 0,
            FormulaValue::Text(text) => text.heap_bytes(),
            FormulaValue::Error(error) => error.heap_bytes(),
            FormulaValue::Cached(cached) => cached.heap_bytes(),
        }
    }
}

impl HeapBytes for CachedValue {
    fn heap_bytes(&self) -> usize {
        match self {
            CachedValue::Boolean(_) | CachedValue::Number(_) => 0,
            CachedValue::Text(text) => text.heap_bytes(),
            CachedValue::Error(error) => error.heap_bytes(),
        }
    }
}

impl HeapBytes for ErrorValue {
    fn heap_bytes(&self) -> usize {
        let ErrorValue {
            ei: _,
            o,
            m,
            stored,
        } = self;
        o.heap_bytes() + m.heap_bytes() + stored.heap_bytes()
    }
}

impl HeapBytes for StoredValue {
    fn heap_bytes(&self) -> usize {
        let StoredValue {
            kind: _,
            text,
            vm: _,
        } = self;
        text.heap_bytes()
    }
}

impl HeapBytes for Color {
    fn heap_bytes(&self) -> usize {
        match self {
            Color::Rgb(color) => color.heap_bytes(),
            Color::Theme(..) | Color::None => 0,
        }
    }
}

impl HeapBytes for Style {
    fn heap_bytes(&self) -> usize {
        let Style {
            alignment,
            num_fmt,
            fill: Fill { color },
            font,
            border,
            quote_prefix: _,
        } = self;
        alignment.heap_bytes()
            + num_fmt.heap_bytes()
            + color.heap_bytes()
            + font.heap_bytes()
            + border.heap_bytes()
    }
}

impl HeapBytes for Font {
    fn heap_bytes(&self) -> usize {
        let Font {
            strike: _,
            u: _,
            b: _,
            i: _,
            sz: _,
            color,
            name,
            family: _,
            scheme: _,
        } = self;
        color.heap_bytes() + name.heap_bytes()
    }
}

impl HeapBytes for Border {
    fn heap_bytes(&self) -> usize {
        let Border {
            diagonal_up: _,
            diagonal_down: _,
            left,
            right,
            top,
            bottom,
            diagonal,
        } = self;
        [left, right, top, bottom, diagonal]
            .into_iter()
            .map(HeapBytes::heap_bytes)
            .sum()
    }
}

impl HeapBytes for BorderItem {
    fn heap_bytes(&self) -> usize {
        let BorderItem { style: _, color } = self;
        color.heap_bytes()
    }
}

impl HeapBytes for Theme {
    fn heap_bytes(&self) -> usize {
        let Theme {
            name,
            dk1,
            lt1,
            dk2,
            lt2,
            accent1,
            accent2,
            accent3,
            accent4,
            accent5,
            accent6,
            hlink,
            fol_hlink,
        } = self;
        [
            name, dk1, lt1, dk2, lt2, accent1, accent2, accent3, accent4, accent5, accent6, hlink,
            fol_hlink,
        ]
        .into_iter()
        .map(HeapBytes::heap_bytes)
        .sum()
    }
}

impl HeapBytes for DefinedName {
    fn heap_bytes(&self) -> usize {
        let DefinedName {
            name,
            formula,
            sheet_id: _,
        } = self;
        name.heap_bytes() + formula.heap_bytes()
    }
}

impl HeapBytes for Comment {
    fn heap_bytes(&self) -> usize {
        let Comment {
            text,
            author_name,
            author_id,
            cell_ref,
        } = self;
        text.heap_bytes()
            + author_name.heap_bytes()
            + author_id.heap_bytes()
            + cell_ref.heap_bytes()
    }
}

impl HeapBytes for Worksheet {
    fn heap_bytes(&self) -> usize {
        let Worksheet {
            dimension,
            cols,
            rows,
            name,
            sheet_data,
            shared_formulas,
            sheet_id: _,
            state: _,
            color,
            merge_cells,
            comments,
            frozen_rows: _,
            frozen_columns: _,
            views,
            show_grid_lines: _,
            show_row_col_headers: _,
            conditional_formatting,
            auto_filter,
            default_sizes: _,
        } = self;
        dimension.heap_bytes()
            + cols.heap_bytes()
            + rows.heap_bytes()
            + name.heap_bytes()
            + sheet_data.heap_bytes()
            + shared_formulas.heap_bytes()
            + color.heap_bytes()
            + merge_cells.heap_bytes()
            + comments.heap_bytes()
            + views.heap_bytes()
            + conditional_formatting.heap_bytes()
            + auto_filter.heap_bytes()
    }
}

impl HeapBytes for AutoFilter {
    fn heap_bytes(&self) -> usize {
        let AutoFilter {
            first_row: _,
            first_column: _,
            last_row: _,
            last_column: _,
            columns,
            filtered_rows,
            kept_rows,
            sort_state,
            extensions,
        } = self;
        columns.heap_bytes()
            + filtered_rows.heap_bytes()
            + kept_rows.heap_bytes()
            + sort_state.heap_bytes()
            + extensions.heap_bytes()
    }
}

impl HeapBytes for FilterColumn {
    fn heap_bytes(&self) -> usize {
        let FilterColumn {
            column: _,
            criteria,
            hidden_button: _,
            show_button: _,
        } = self;
        match criteria {
            FilterCriteria::None => 0,
            FilterCriteria::Values { values, blank: _ } => values.heap_bytes(),
            FilterCriteria::Kept(rule) => rule.heap_bytes(),
        }
    }
}

impl HeapBytes for SortState {
    fn heap_bytes(&self) -> usize {
        let SortState {
            first_row: _,
            first_column: _,
            last_row: _,
            last_column: _,
            conditions,
            attributes,
            extensions,
        } = self;
        conditions.heap_bytes() + attributes.heap_bytes() + extensions.heap_bytes()
    }
}

impl HeapBytes for SortCondition {
    fn heap_bytes(&self) -> usize {
        let SortCondition {
            first_row: _,
            first_column: _,
            last_row: _,
            last_column: _,
            descending: _,
            attributes,
        } = self;
        attributes.heap_bytes()
    }
}

impl HeapBytes for FilterFrames {
    fn heap_bytes(&self) -> usize {
        match self {
            FilterFrames::Same => 0,
            FilterFrames::Changed {
                old_value,
                new_value,
            } => old_value.heap_bytes() + new_value.heap_bytes(),
        }
    }
}

impl HeapBytes for FlippedRows {
    fn heap_bytes(&self) -> usize {
        let FlippedRows { filtered, kept } = self;
        filtered.heap_bytes() + kept.heap_bytes()
    }
}

impl HeapBytes for ConditionalFormatting {
    fn heap_bytes(&self) -> usize {
        let ConditionalFormatting {
            range,
            cf_rule,
            priority: _,
        } = self;
        range.heap_bytes() + cf_rule.heap_bytes()
    }
}

impl HeapBytes for CfRule {
    fn heap_bytes(&self) -> usize {
        match self {
            CfRule::ColorScale { thresholds } => thresholds.heap_bytes(),
            CfRule::CellIs {
                formula, formula2, ..
            } => formula.heap_bytes() + formula2.heap_bytes(),
            CfRule::Formula { formula, .. } => formula.heap_bytes(),
            CfRule::Text { value, .. } => value.heap_bytes(),
            CfRule::TimePeriod { date1, date2, .. } => date1.heap_bytes() + date2.heap_bytes(),
            CfRule::DuplicateValues { .. }
            | CfRule::UniqueValues { .. }
            | CfRule::Blanks { .. }
            | CfRule::NotBlanks { .. }
            | CfRule::Errors { .. }
            | CfRule::NoErrors { .. }
            | CfRule::AboveAverage { .. }
            | CfRule::BelowAverage { .. }
            | CfRule::Top10 { .. }
            | CfRule::Bottom10 { .. } => 0,
            CfRule::DataBar {
                min,
                max,
                positive_color,
                negative_color,
                ..
            } => {
                min.heap_bytes()
                    + max.heap_bytes()
                    + positive_color.heap_bytes()
                    + negative_color.heap_bytes()
            }
            CfRule::IconSet { thresholds, .. } => thresholds.heap_bytes(),
            CfRule::IconRating {
                color, thresholds, ..
            } => color.heap_bytes() + thresholds.heap_bytes(),
        }
    }
}

impl HeapBytes for Cfvo {
    fn heap_bytes(&self) -> usize {
        match self {
            Cfvo::Formula(formula) => formula.heap_bytes(),
            Cfvo::Min | Cfvo::Max | Cfvo::Number(_) | Cfvo::Percent(_) | Cfvo::Percentile(_) => 0,
        }
    }
}

impl HeapBytes for ColorScaleThreshold {
    fn heap_bytes(&self) -> usize {
        let ColorScaleThreshold { cfvo, color } = self;
        cfvo.heap_bytes() + color.heap_bytes()
    }
}

impl HeapBytes for IconThreshold {
    fn heap_bytes(&self) -> usize {
        let IconThreshold {
            icon: _,
            cfvo,
            color,
            is_strict: _,
        } = self;
        cfvo.heap_bytes() + color.heap_bytes()
    }
}

impl HeapBytes for TableMoves {
    fn heap_bytes(&self) -> usize {
        let TableMoves { references } = self;
        references.heap_bytes()
    }
}

impl HeapBytes for LineLosses {
    fn heap_bytes(&self) -> usize {
        let LineLosses {
            formulas,
            rules,
            columns,
            rows,
        } = self;
        formulas.heap_bytes() + rules.heap_bytes() + columns.heap_bytes() + rows.heap_bytes()
    }
}

impl HeapBytes for RowData {
    fn heap_bytes(&self) -> usize {
        let RowData {
            row: _,
            stored: _,
            data,
        } = self;
        data.heap_bytes()
    }
}

impl HeapBytes for ColumnData {
    fn heap_bytes(&self) -> usize {
        let ColumnData { column: _, data } = self;
        data.heap_bytes()
    }
}

impl HeapBytes for KeptFormula {
    fn heap_bytes(&self) -> usize {
        let KeptFormula {
            sheet: _,
            row: _,
            column: _,
            formula,
        } = self;
        formula.heap_bytes()
    }
}

impl HeapBytes for KeptCell {
    fn heap_bytes(&self) -> usize {
        let KeptCell {
            row: _,
            column: _,
            cell,
        } = self;
        cell.heap_bytes()
    }
}

impl HeapBytes for EnteredCell {
    fn heap_bytes(&self) -> usize {
        let EnteredCell {
            row: _,
            column: _,
            old_value,
            input_end: _,
        } = self;
        old_value.heap_bytes()
    }
}

impl HeapBytes for EnteredCells {
    fn heap_bytes(&self) -> usize {
        let EnteredCells { cells, inputs } = self;
        cells.heap_bytes() + inputs.heap_bytes()
    }
}

impl HeapBytes for Diff {
    fn heap_bytes(&self) -> usize {
        match self {
            Diff::SetCellValue {
                new_value,
                old_value,
                ..
            } => new_value.heap_bytes() + old_value.heap_bytes(),
            Diff::SetCellValues { cells, .. } => cells.heap_bytes(),
            Diff::FillFormula { old_values, .. } => old_values.heap_bytes(),
            Diff::SetArrayValue {
                new_value,
                old_values,
                ..
            } => new_value.heap_bytes() + old_values.heap_bytes(),
            Diff::RangeClearContents { old_value, .. } => old_value.heap_bytes(),
            Diff::RangeClearAll {
                old_value,
                old_style,
                ..
            } => old_value.heap_bytes() + old_style.heap_bytes(),
            Diff::CellClearFormatting { old_style, .. } => old_style.heap_bytes(),
            Diff::SetCellStyle {
                old_value,
                new_value,
                ..
            }
            | Diff::SetColumnStyle {
                old_value,
                new_value,
                ..
            }
            | Diff::SetRowStyle {
                old_value,
                new_value,
                ..
            } => old_value.heap_bytes() + new_value.heap_bytes(),
            Diff::ApplyNamedStyle {
                old_value, name, ..
            } => old_value.heap_bytes() + name.heap_bytes(),
            Diff::DeleteColumnStyle { old_value, .. } | Diff::DeleteRowStyle { old_value, .. } => {
                old_value.heap_bytes()
            }
            Diff::DeleteRows { old_data, .. } => old_data.heap_bytes(),
            Diff::DeleteColumns { old_data, .. } => old_data.heap_bytes(),
            Diff::DeleteSheet {
                old_data, names, ..
            } => old_data.heap_bytes() + names.heap_bytes(),
            Diff::NewSheet { name, formulas, .. } => name.heap_bytes() + formulas.heap_bytes(),
            Diff::DuplicateSheet { formulas, .. } => formulas.heap_bytes(),
            Diff::RenameSheet {
                old_value,
                new_value,
                ..
            }
            | Diff::SetLocale {
                old_value,
                new_value,
            }
            | Diff::SetWorkbookName {
                old_value,
                new_value,
            }
            | Diff::SetTimezone {
                old_value,
                new_value,
            } => old_value.heap_bytes() + new_value.heap_bytes(),
            Diff::SetSheetColor {
                old_value,
                new_value,
                ..
            } => old_value.heap_bytes() + new_value.heap_bytes(),
            Diff::SetRowEntries { changes, .. } => changes.heap_bytes(),
            Diff::SetColumnEntries { old, new, .. } => old.heap_bytes() + new.heap_bytes(),
            Diff::SetAutoFilter {
                frames, flipped, ..
            } => frames.heap_bytes() + flipped.heap_bytes(),
            Diff::FlipRowsHidden {
                rows,
                created,
                dropped,
                ..
            } => rows.heap_bytes() + created.heap_bytes() + dropped.heap_bytes(),
            Diff::SetTheme {
                old_value,
                new_value,
            } => old_value.heap_bytes() + new_value.heap_bytes(),
            Diff::CreateDefinedName { name, value, .. } => name.heap_bytes() + value.heap_bytes(),
            Diff::DeleteDefinedName {
                name, old_value, ..
            } => name.heap_bytes() + old_value.heap_bytes(),
            Diff::UpdateDefinedName {
                name,
                old_formula,
                new_name,
                new_formula,
                ..
            } => {
                name.heap_bytes()
                    + old_formula.heap_bytes()
                    + new_name.heap_bytes()
                    + new_formula.heap_bytes()
            }
            Diff::CreateNamedStyle { name, style, .. } => name.heap_bytes() + style.heap_bytes(),
            Diff::DeleteNamedStyle { name, .. } => name.heap_bytes(),
            Diff::UpdateNamedStyle {
                name,
                new_name,
                old_style,
                new_style,
                ..
            } => {
                name.heap_bytes()
                    + new_name.heap_bytes()
                    + old_style.heap_bytes()
                    + new_style.heap_bytes()
            }
            Diff::AddConditionalFormatting { range, rule, .. } => {
                range.heap_bytes() + rule.heap_bytes()
            }
            Diff::DeleteConditionalFormatting {
                old_range,
                old_rule,
                ..
            } => old_range.heap_bytes() + old_rule.heap_bytes(),
            Diff::UpdateConditionalFormatting {
                old_range,
                old_rule,
                new_range,
                new_rule,
                ..
            } => {
                old_range.heap_bytes()
                    + old_rule.heap_bytes()
                    + new_range.heap_bytes()
                    + new_rule.heap_bytes()
            }
            Diff::FillStyle { old_styles, .. } => old_styles.heap_bytes(),
            Diff::PaintFormat {
                old_cols,
                new_cols,
                row_changes,
                cell_changes,
                ..
            } => {
                old_cols.heap_bytes()
                    + new_cols.heap_bytes()
                    + row_changes.heap_bytes()
                    + cell_changes.heap_bytes()
            }
            Diff::SetCell {
                new_value,
                old_value,
                ..
            } => new_value.heap_bytes() + old_value.heap_bytes(),
            Diff::RemoveDuplicateRows {
                removed_rows,
                old_cells,
                empty_rows,
                ..
            } => removed_rows.heap_bytes() + old_cells.heap_bytes() + empty_rows.heap_bytes(),
            Diff::ReorderRows {
                moves,
                old_cells,
                empty_rows,
                ..
            } => moves.heap_bytes() + old_cells.heap_bytes() + empty_rows.heap_bytes(),
            Diff::RestoreFormulas {
                formulas,
                table_moves,
            } => formulas.heap_bytes() + table_moves.heap_bytes(),
            Diff::RestoreLineLosses { losses, .. } => losses.heap_bytes(),
            Diff::SetColumnWidth { .. }
            | Diff::SetColumnHidden { .. }
            | Diff::SetRowHeight { .. }
            | Diff::SetRowHidden { .. }
            | Diff::InsertRows { .. }
            | Diff::InsertColumns { .. }
            | Diff::SetFrozenRowsCount { .. }
            | Diff::SetFrozenColumnsCount { .. }
            | Diff::MoveSheet { .. }
            | Diff::SetSheetState { .. }
            | Diff::SetShowGridLines { .. }
            | Diff::SetDefaultSizes { .. }
            | Diff::SetShowRowColHeaders { .. }
            | Diff::MoveColumns { .. }
            | Diff::MoveRows { .. }
            | Diff::SwapConditionalFormattingPriority { .. } => 0,
        }
    }
}
