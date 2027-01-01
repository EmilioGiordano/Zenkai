use std::{
    collections::HashMap,
    mem::{needs_drop, size_of},
};

use super::{
    CellStyleChange, ColumnData, Diff, EnteredCell, EnteredCells, FilledStyle, HeldCells, KeptCell,
    KeptFormula, RowChange, RowData,
};
use crate::{
    auto_filter::{FilterFrames, FlippedRows},
    cell_store::CellStore,
    cf_types::{
        CfRule, Cfvo, ColorScaleThreshold, ConditionalFormatting, DataBarLook, Icon, IconThreshold,
    },
    cut_paste::FormulaChange,
    data_table::{DataTable, DataTableAttribute},
    expressions::parser::structured_reference::TableMoves,
    line_edit::{ColumnRenames, LineLosses, LostFormula, LostName},
    name_rename::{RenamedFormula, RenamedTexts},
    sheet_references::{FormulaRun, LostRuleFormula, SheetLosses},
    types::{
        Alignment, ArrayFormulaCell, ArrayKind, AutoFilter, Border, BorderItem, CachedValue, Cell,
        Col, Color, Comment, DefinedName, ErrorValue, Fill, FilterColumn, FilterCriteria, Font,
        FormulaValue, Row, SortCondition, SortState, SpillCellValue, SpillValue, StoredValue,
        Style, Theme, Worksheet, WorksheetView,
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
    DataTableAttribute,
    FilledStyle,
    FormulaChange,
    FormulaRun,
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
            Cell::EmptyCell { s: _ }
            | Cell::BooleanCell { v: _, s: _ }
            | Cell::NumberCell { v: _, s: _ }
            | Cell::ErrorCell { ei: _, s: _ }
            | Cell::SharedString { si: _, s: _ } => 0,
            Cell::CellFormula { f: _, s: _, v } => v.heap_bytes(),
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
            kind,
            v,
        } = self;
        let of_kind = match kind {
            ArrayKind::Cse | ArrayKind::Dynamic => 0,
            ArrayKind::DataTable(table) => table.heap_bytes(),
        };
        of_kind + v.heap_bytes()
    }
}

impl HeapBytes for DataTable {
    fn heap_bytes(&self) -> usize {
        let DataTable { attributes } = self;
        attributes.heap_bytes()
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
            FormulaValue::Cached(cached) | FormulaValue::Circular(cached) => cached.heap_bytes(),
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
            attributes,
        } = self;
        name.heap_bytes() + formula.heap_bytes() + attributes.heap_bytes()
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
                operator: _,
                formula,
                formula2,
                dxf_id: _,
                stop_if_true: _,
            } => formula.heap_bytes() + formula2.heap_bytes(),
            CfRule::Formula {
                formula,
                dxf_id: _,
                stop_if_true: _,
            } => formula.heap_bytes(),
            CfRule::Text {
                operator: _,
                value,
                dxf_id: _,
                stop_if_true: _,
            } => value.heap_bytes(),
            CfRule::TimePeriod {
                time_period: _,
                date1,
                date2,
                dxf_id: _,
                stop_if_true: _,
            } => date1.heap_bytes() + date2.heap_bytes(),
            CfRule::DuplicateValues {
                dxf_id: _,
                stop_if_true: _,
            }
            | CfRule::UniqueValues {
                dxf_id: _,
                stop_if_true: _,
            }
            | CfRule::Blanks {
                dxf_id: _,
                stop_if_true: _,
            }
            | CfRule::NotBlanks {
                dxf_id: _,
                stop_if_true: _,
            }
            | CfRule::Errors {
                dxf_id: _,
                stop_if_true: _,
            }
            | CfRule::NoErrors {
                dxf_id: _,
                stop_if_true: _,
            }
            | CfRule::AboveAverage {
                dxf_id: _,
                stop_if_true: _,
            }
            | CfRule::BelowAverage {
                dxf_id: _,
                stop_if_true: _,
            }
            | CfRule::Top10 {
                rank: _,
                percent: _,
                dxf_id: _,
                stop_if_true: _,
            }
            | CfRule::Bottom10 {
                rank: _,
                percent: _,
                dxf_id: _,
                stop_if_true: _,
            } => 0,
            CfRule::DataBar {
                min,
                max,
                positive_color,
                negative_color,
                is_gradient: _,
                show_value: _,
                look,
            } => {
                min.heap_bytes()
                    + max.heap_bytes()
                    + positive_color.heap_bytes()
                    + negative_color.heap_bytes()
                    + look.heap_bytes()
            }
            CfRule::IconSet {
                thresholds,
                show_value: _,
            } => thresholds.heap_bytes(),
            CfRule::IconRating {
                icon: _,
                color,
                thresholds,
                show_value: _,
                reversed: _,
                is_boxes: _,
            } => color.heap_bytes() + thresholds.heap_bytes(),
        }
    }
}

impl HeapBytes for DataBarLook {
    fn heap_bytes(&self) -> usize {
        let DataBarLook {
            min_length: _,
            max_length: _,
            has_border: _,
            direction: _,
            axis_position: _,
            is_negative_color_same: _,
            is_negative_border_color_same: _,
            border_color,
            negative_border_color,
            axis_color,
        } = self;
        border_color.heap_bytes() + negative_border_color.heap_bytes() + axis_color.heap_bytes()
    }
}

impl HeapBytes for Cfvo {
    fn heap_bytes(&self) -> usize {
        match self {
            Cfvo::Formula(_, formula) => formula.heap_bytes(),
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
        let TableMoves {
            references,
            columns,
            deleted_later,
        } = self;
        references.heap_bytes() + columns.heap_bytes() + deleted_later.heap_bytes()
    }
}

impl HeapBytes for LineLosses {
    fn heap_bytes(&self) -> usize {
        let LineLosses {
            formulas,
            rules,
            merges,
            names,
            columns,
            rows,
        } = self;
        formulas.heap_bytes()
            + rules.heap_bytes()
            + merges.heap_bytes()
            + names.heap_bytes()
            + columns.heap_bytes()
            + rows.heap_bytes()
    }
}

impl HeapBytes for ColumnRenames {
    fn heap_bytes(&self) -> usize {
        let (table, names) = self.parts();
        table.heap_bytes() + names.heap_bytes()
    }
}

impl HeapBytes for SheetLosses {
    fn heap_bytes(&self) -> usize {
        let SheetLosses {
            formulas,
            names,
            rules,
            tables,
        } = self;
        formulas.heap_bytes() + names.heap_bytes() + rules.heap_bytes() + tables.heap_bytes()
    }
}

impl HeapBytes for LostRuleFormula {
    fn heap_bytes(&self) -> usize {
        let LostRuleFormula {
            sheet: _,
            rule: _,
            place: _,
            formula,
        } = self;
        formula.heap_bytes()
    }
}

impl HeapBytes for RenamedTexts {
    fn heap_bytes(&self) -> usize {
        let RenamedTexts { names, formulas } = self;
        names.heap_bytes() + formulas.heap_bytes()
    }
}

impl HeapBytes for RenamedFormula {
    fn heap_bytes(&self) -> usize {
        let RenamedFormula {
            sheet: _,
            place: _,
            text,
        } = self;
        text.heap_bytes()
    }
}

impl HeapBytes for LostName {
    fn heap_bytes(&self) -> usize {
        let LostName {
            place: _,
            name,
            sheet_id: _,
            formula,
        } = self;
        name.heap_bytes() + formula.heap_bytes()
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

impl HeapBytes for HeldCells {
    fn heap_bytes(&self) -> usize {
        match self {
            HeldCells::Nothing => 0,
            HeldCells::Cells(cells) => cells.heap_bytes(),
        }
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
                sheet: _,
                row: _,
                column: _,
                new_value,
                old_value,
            } => new_value.heap_bytes() + old_value.heap_bytes(),
            Diff::SetCellValues { sheet: _, cells } => cells.heap_bytes(),
            Diff::FillFormula {
                sheet: _,
                source_row: _,
                source_column: _,
                row: _,
                column: _,
                width: _,
                height: _,
                style: _,
                old_cells,
            } => old_cells.heap_bytes(),
            Diff::RepeatFormulas {
                sheet: _,
                column: _,
                source_row: _,
                source_height: _,
                row: _,
                height: _,
                old_cells,
            } => old_cells.heap_bytes(),
            Diff::SetArrayValue {
                sheet: _,
                row: _,
                column: _,
                width: _,
                height: _,
                new_value,
                old_values,
            } => new_value.heap_bytes() + old_values.heap_bytes(),
            Diff::RangeClearContents {
                sheet: _,
                row: _,
                column: _,
                width: _,
                height: _,
                old_value,
            } => old_value.heap_bytes(),
            Diff::RangeClearAll {
                sheet: _,
                row: _,
                column: _,
                width: _,
                height: _,
                old_value,
                old_style,
            } => old_value.heap_bytes() + old_style.heap_bytes(),
            Diff::RemoveCells {
                sheet: _,
                row: _,
                column: _,
                width: _,
                height: _,
                old_cells,
            } => old_cells.heap_bytes(),
            Diff::CellClearFormatting {
                sheet: _,
                row: _,
                column: _,
                old_style,
            } => old_style.heap_bytes(),
            Diff::SetCellStyle {
                sheet: _,
                row: _,
                column: _,
                old_value,
                new_value,
            } => old_value.heap_bytes() + new_value.heap_bytes(),
            Diff::SetColumnStyles {
                sheet: _,
                first: _,
                styles,
                old,
            } => styles.heap_bytes() + old.heap_bytes(),
            Diff::SetRowStyle {
                sheet: _,
                row: _,
                old_value,
                new_value,
            } => old_value.heap_bytes() + new_value.heap_bytes(),
            Diff::ApplyNamedStyle {
                sheet: _,
                row: _,
                column: _,
                old_value,
                name,
            } => old_value.heap_bytes() + name.heap_bytes(),
            Diff::DeleteRowStyle {
                sheet: _,
                row: _,
                old_value,
            } => old_value.heap_bytes(),
            Diff::InsertRows {
                sheet: _,
                row: _,
                count: _,
                from_below,
            } => from_below.heap_bytes(),
            Diff::DeleteRows {
                sheet: _,
                row: _,
                count: _,
                old_data,
            } => old_data.heap_bytes(),
            Diff::DeleteColumns {
                sheet: _,
                column: _,
                count: _,
                old_data,
            } => old_data.heap_bytes(),
            Diff::DeleteSheet {
                sheet: _,
                old_data,
                names,
                losses,
            } => old_data.heap_bytes() + names.heap_bytes() + losses.heap_bytes(),
            Diff::NewSheet {
                index: _,
                name,
                formulas,
            } => name.heap_bytes() + formulas.heap_bytes(),
            Diff::DuplicateSheet {
                source_index: _,
                new_index: _,
                formulas,
            } => formulas.heap_bytes(),
            Diff::RenameSheet {
                index: _,
                old_value,
                new_value,
                losses,
            } => old_value.heap_bytes() + new_value.heap_bytes() + losses.heap_bytes(),
            Diff::MoveSheet {
                sheet_index: _,
                new_index: _,
                losses,
            } => losses.heap_bytes(),
            Diff::RenameTableColumns { renames, losses } => {
                renames.heap_bytes() + losses.heap_bytes()
            }
            Diff::SetLocale {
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
                index: _,
                old_value,
                new_value,
            } => old_value.heap_bytes() + new_value.heap_bytes(),
            Diff::SetRowEntries { sheet: _, changes } => changes.heap_bytes(),
            Diff::SetColumnEntries { sheet: _, old, new } => old.heap_bytes() + new.heap_bytes(),
            Diff::SetAutoFilter {
                sheet: _,
                frames,
                flipped,
            } => frames.heap_bytes() + flipped.heap_bytes(),
            Diff::FlipRowsHidden {
                sheet: _,
                rows,
                created,
                dropped,
            } => rows.heap_bytes() + created.heap_bytes() + dropped.heap_bytes(),
            Diff::SetTheme {
                old_value,
                new_value,
            } => old_value.heap_bytes() + new_value.heap_bytes(),
            Diff::CreateDefinedName {
                name,
                scope: _,
                value,
            } => name.heap_bytes() + value.heap_bytes(),
            Diff::DeleteDefinedName {
                name,
                scope: _,
                old_value,
                old_attributes,
            } => name.heap_bytes() + old_value.heap_bytes() + old_attributes.heap_bytes(),
            Diff::UpdateDefinedName {
                name,
                scope: _,
                old_formula,
                new_name,
                new_scope: _,
                new_formula,
                renamed,
            } => {
                name.heap_bytes()
                    + old_formula.heap_bytes()
                    + new_name.heap_bytes()
                    + new_formula.heap_bytes()
                    + renamed.heap_bytes()
            }
            Diff::CreateNamedStyle {
                name,
                style,
                includes: _,
            } => name.heap_bytes() + style.heap_bytes(),
            Diff::DeleteNamedStyle { name, old_xf_id: _ } => name.heap_bytes(),
            Diff::UpdateNamedStyle {
                name,
                new_name,
                old_style,
                new_style,
                old_includes: _,
                new_includes: _,
            } => {
                name.heap_bytes()
                    + new_name.heap_bytes()
                    + old_style.heap_bytes()
                    + new_style.heap_bytes()
            }
            Diff::AddConditionalFormatting {
                sheet: _,
                range,
                rule,
                priority: _,
            } => range.heap_bytes() + rule.heap_bytes(),
            Diff::DeleteConditionalFormatting {
                sheet: _,
                index: _,
                old_range,
                old_rule,
                old_priority: _,
            } => old_range.heap_bytes() + old_rule.heap_bytes(),
            Diff::UpdateConditionalFormatting {
                sheet: _,
                index: _,
                old_range,
                old_rule,
                old_priority: _,
                new_range,
                new_rule,
            } => {
                old_range.heap_bytes()
                    + old_rule.heap_bytes()
                    + new_range.heap_bytes()
                    + new_rule.heap_bytes()
            }
            Diff::FillStyle {
                sheet: _,
                row: _,
                column: _,
                width: _,
                height: _,
                style_index: _,
                old_styles,
            } => old_styles.heap_bytes(),
            Diff::PaintFormat {
                sheet: _,
                row: _,
                column: _,
                width: _,
                height: _,
                old_cols,
                new_cols,
                row_changes,
                cell_changes,
            } => {
                old_cols.heap_bytes()
                    + new_cols.heap_bytes()
                    + row_changes.heap_bytes()
                    + cell_changes.heap_bytes()
            }
            Diff::SetCell {
                sheet: _,
                row: _,
                column: _,
                new_value,
                old_value,
            } => new_value.heap_bytes() + old_value.heap_bytes(),
            Diff::RemoveDuplicateRows {
                sheet: _,
                row: _,
                column: _,
                width: _,
                height: _,
                removed_rows,
                old_cells,
                empty_rows,
            } => removed_rows.heap_bytes() + old_cells.heap_bytes() + empty_rows.heap_bytes(),
            Diff::ReorderRows {
                sheet: _,
                row: _,
                column: _,
                width: _,
                height: _,
                moves,
                old_cells,
                empty_rows,
            } => moves.heap_bytes() + old_cells.heap_bytes() + empty_rows.heap_bytes(),
            Diff::RestoreFormulas {
                formulas,
                names,
                table_moves,
            } => formulas.heap_bytes() + names.heap_bytes() + table_moves.heap_bytes(),
            Diff::RestoreLineLosses { sheet: _, losses } => losses.heap_bytes(),
            Diff::SetFormulas { sheet: _, changes } => changes.heap_bytes(),
            Diff::SetColumnWidth {
                sheet: _,
                column: _,
                new_value: _,
                old_value: _,
            }
            | Diff::SetColumnHidden {
                sheet: _,
                column: _,
                new_value: _,
                old_value: _,
            }
            | Diff::SetRowHeight {
                sheet: _,
                row: _,
                new_value: _,
                old_value: _,
            }
            | Diff::SetRowHidden {
                sheet: _,
                row: _,
                new_value: _,
                old_value: _,
            }
            | Diff::InsertColumns {
                sheet: _,
                column: _,
                count: _,
            }
            | Diff::SetFrozenRowsCount {
                sheet: _,
                new_value: _,
                old_value: _,
            }
            | Diff::SetFrozenColumnsCount {
                sheet: _,
                new_value: _,
                old_value: _,
            }
            | Diff::SetSheetState {
                index: _,
                old_value: _,
                new_value: _,
            }
            | Diff::SetShowGridLines {
                sheet: _,
                old_value: _,
                new_value: _,
            }
            | Diff::SetDefaultSizes {
                sheet: _,
                old_value: _,
                new_value: _,
            }
            | Diff::SetShowRowColHeaders {
                sheet: _,
                old_value: _,
                new_value: _,
            }
            | Diff::MoveColumns {
                sheet: _,
                column: _,
                column_count: _,
                delta: _,
            }
            | Diff::MoveRows {
                sheet: _,
                row: _,
                row_count: _,
                delta: _,
            }
            | Diff::SwapConditionalFormattingPriority {
                sheet: _,
                index_a: _,
                index_b: _,
                priority_a: _,
                priority_b: _,
            } => 0,
        }
    }
}
