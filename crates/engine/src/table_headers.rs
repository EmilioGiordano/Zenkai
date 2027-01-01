// Excel repairs a file whose table header cells differ from the column names the table
// part holds. Typing over one names its column (`table_header_names`); where nothing did, as
// for a formula or a blank, the sheet is written without its relationships, which drops its
// tables.

use ironcalc::base::types::{Cell, Table, Workbook, Worksheet};
use zenkai_types::Range;

use crate::sheet_elements::cell_position;

pub(crate) fn tables_on<'b>(book: &'b Workbook, sheet: &Worksheet) -> Vec<&'b Table> {
    book.tables
        .values()
        .filter(|table| table.sheet_name == sheet.name)
        .collect()
}

pub(crate) fn headers_match(book: &Workbook, sheet: &Worksheet) -> bool {
    tables_on(book, sheet)
        .into_iter()
        .all(|table| header_matches(book, sheet, table))
}

pub(crate) fn header_matches_at(
    book: &Workbook,
    sheet: &Worksheet,
    range: Range,
    header_rows: u32,
    columns: &[String],
) -> bool {
    if header_rows == 0 {
        return true;
    }
    if columns.len() != usize::from(range.cols()) {
        return false;
    }
    header_row_matches(
        book,
        sheet,
        range.start.row.get() + 1,
        u32::from(range.start.col.get()) + 1,
        columns.iter().map(String::as_str),
    )
}

fn header_matches(book: &Workbook, sheet: &Worksheet, table: &Table) -> bool {
    if table.header_row_count == 0 {
        return true;
    }
    let first = table.reference.split(':').next().and_then(cell_position);
    let Some((row, first_column)) = first else {
        return false;
    };
    header_row_matches(
        book,
        sheet,
        row,
        first_column,
        table.columns.iter().map(|column| column.name.as_str()),
    )
}

fn header_row_matches<'a>(
    book: &Workbook,
    sheet: &Worksheet,
    row: u32,
    first_column: u32,
    names: impl IntoIterator<Item = &'a str>,
) -> bool {
    let Ok(row) = i32::try_from(row) else {
        return false;
    };
    names.into_iter().enumerate().all(|(offset, name)| {
        let cell = u32::try_from(offset)
            .ok()
            .and_then(|offset| first_column.checked_add(offset))
            .and_then(|column| i32::try_from(column).ok())
            .and_then(|column| sheet.sheet_data.get(row, column));
        cell_text(book, cell).as_deref() == Some(name)
    })
}

// The text Excel takes a header cell's column name from; a formula or an empty cell has
// none.
fn cell_text(book: &Workbook, cell: Option<&Cell>) -> Option<String> {
    match cell? {
        Cell::SharedString { si, .. } => usize::try_from(*si)
            .ok()
            .and_then(|si| book.shared_strings.get(si))
            .cloned(),
        Cell::NumberCell { v, .. } => Some(v.to_string()),
        Cell::BooleanCell { v, .. } => Some(if *v { "TRUE" } else { "FALSE" }.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use ironcalc::base::Model;
    use ironcalc::base::types::{Table, TableColumn, TableStyleInfo};
    use zenkai_types::Range;

    use super::{header_matches_at, headers_match};

    fn table(reference: &str, header_row_count: u32, names: &[&str]) -> Table {
        let columns = names
            .iter()
            .zip(1..)
            .map(|(name, id)| TableColumn {
                id,
                name: name.to_string(),
                totals_row_label: None,
                header_row_dxf_id: None,
                data_dxf_id: None,
                totals_row_dxf_id: None,
                totals_row_function: None,
            })
            .collect();
        Table {
            name: "Table1".to_string(),
            display_name: "Table1".to_string(),
            sheet_name: "Sheet1".to_string(),
            reference: reference.to_string(),
            totals_row_count: 0,
            header_row_count,
            header_row_dxf_id: None,
            data_dxf_id: None,
            totals_row_dxf_id: None,
            columns,
            style_info: TableStyleInfo {
                name: None,
                show_first_column: false,
                show_last_column: false,
                show_row_stripes: true,
                show_column_stripes: false,
            },
            has_filters: true,
        }
    }

    fn matches(inputs: &[(i32, i32, &str)], table: Table) -> bool {
        let mut model = Model::new_empty("b", "en", "UTC", "en").unwrap();
        for (row, column, input) in inputs {
            model
                .set_user_input(0, *row, *column, input.to_string())
                .unwrap();
        }
        model.workbook.tables.insert(table.name.clone(), table);
        headers_match(&model.workbook, &model.workbook.worksheets[0])
    }

    #[test]
    fn a_header_matches_only_cells_that_hold_its_column_names() {
        let header = [(2, 2, "Name"), (2, 3, "2020"), (3, 2, "x")];
        assert!(matches(&header, table("B2:C5", 1, &["Name", "2020"])));
        assert!(!matches(&header, table("B2:C5", 1, &["Name", "2021"])));
        assert!(!matches(
            &header,
            table("B2:D5", 1, &["Name", "2020", "Empty"])
        ));
        let formula = [(2, 2, "=\"Name\""), (2, 3, "2020")];
        assert!(!matches(&formula, table("B2:C5", 1, &["Name", "2020"])));
        assert!(matches(&[], table("B2:C5", 0, &["Name", "2020"])));
        assert!(!matches(&header, table("not a range", 1, &["Name"])));
    }

    #[test]
    fn header_matches_at_checks_shifted_range_and_column_count() {
        let mut model = Model::new_empty("b", "en", "UTC", "en").unwrap();
        model.set_user_input(0, 4, 3, "Name".to_string()).unwrap();
        model.set_user_input(0, 4, 4, "2020".to_string()).unwrap();
        let ws = &model.workbook.worksheets[0];
        let cols = vec!["Name".to_string(), "2020".to_string()];
        let range = Range::parse_a1("C4:D7").unwrap();
        assert!(header_matches_at(&model.workbook, ws, range, 1, &cols));
        assert!(!header_matches_at(
            &model.workbook,
            ws,
            Range::parse_a1("C4:E7").unwrap(),
            1,
            &cols,
        ));
        assert!(header_matches_at(
            &model.workbook,
            ws,
            Range::parse_a1("A1:B2").unwrap(),
            0,
            &cols,
        ));
    }
}
