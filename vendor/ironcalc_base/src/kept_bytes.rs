use std::mem::size_of;

use crate::cf_results::{list_bytes, table_bytes, BLOCK_BYTES};
use crate::cf_types::ConditionalFormatting;
use crate::open_budget::cell_text_bytes;
use crate::types::{
    Border, Cell, CellStyleXfs, CellStyles, CellXfs, Col, Comment, DefinedName, Dxf, Fill, Font,
    NumFmt, Row, SpillCellValue, Styles, TableColumn, Workbook, Worksheet,
};

// What a formula cell and a formula shape take once the file is open, over their cells and text.
// Only these are estimated, as the rest is counted: with it they reach the committed peak of every
// workbook with formulas that the costs of `open_budget` were fitted to. At rest a formula takes
// 30 to 95 B, and 150 to 185 B once the workbook is edited and saved (1M formulas, 2027-01-01).
const BYTES_PER_FORMULA: usize = 180;
const BYTES_PER_SHAPE: usize = 550;

/// What a workbook takes in memory, and how many cells were read to tell.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Kept {
    pub(crate) bytes: u64,
    pub(crate) cells: usize,
}

/// What an open workbook keeps, without what reading it took besides. It reads every cell.
pub(crate) fn kept_by(book: &Workbook) -> Kept {
    let mut kept = Kept { bytes: 0, cells: 0 };
    for sheet in &book.worksheets {
        kept.bytes += (cells_bytes(sheet, &mut kept.cells) + sheet_bytes(sheet)) as u64;
    }
    // A string is in the list of the workbook and in the table that finds it.
    let strings = list_bytes::<String>(book.shared_strings.capacity())
        + table_bytes::<String, usize>(book.shared_strings.len())
        + 2 * texts_bytes(&book.shared_strings);
    // A name is parsed as the formula of a cell is.
    let names = list_bytes::<DefinedName>(book.defined_names.capacity())
        + book.defined_names.len() * BYTES_PER_SHAPE
        + texts_bytes(
            book.defined_names
                .iter()
                .flat_map(|name| [&name.name, &name.formula]),
        )
        + attributes_bytes(&book.defined_names);
    let columns = book.tables.values().map(|table| {
        let names = table.columns.iter().map(|column| &column.name);
        list_bytes::<TableColumn>(table.columns.capacity()) + texts_bytes(names)
    });
    let others = strings + names + columns.sum::<usize>() + styles_bytes(&book.styles);
    kept.bytes += others as u64;
    kept
}

fn cells_bytes(sheet: &Worksheet, cells: &mut usize) -> usize {
    let of_cells = sheet.sheet_data.iter().map(|(_, _, cell)| {
        *cells += 1;
        let text = cell_text_bytes(cell) as usize;
        match cell {
            Cell::CellFormula { .. } | Cell::ArrayFormula(_) => text + BYTES_PER_FORMULA,
            Cell::SpillCell(_) => text + size_of::<SpillCellValue>() + BLOCK_BYTES,
            _ => text,
        }
    });
    sheet.sheet_data.bytes() + of_cells.sum::<usize>()
}

fn sheet_bytes(sheet: &Worksheet) -> usize {
    let comments = sheet
        .comments
        .iter()
        .flat_map(|comment| [&comment.text, &comment.author_name, &comment.cell_ref]);
    let ranges = sheet.conditional_formatting.iter().map(|rule| &rule.range);
    sheet.shared_formulas.len() * BYTES_PER_SHAPE
        + texts_bytes(&sheet.shared_formulas)
        + list_bytes::<Row>(sheet.rows.capacity())
        + list_bytes::<Col>(sheet.cols.capacity())
        + list_bytes::<String>(sheet.merge_cells.capacity())
        + texts_bytes(&sheet.merge_cells)
        + list_bytes::<Comment>(sheet.comments.capacity())
        + texts_bytes(comments)
        + list_bytes::<ConditionalFormatting>(sheet.conditional_formatting.capacity())
        + texts_bytes(ranges)
}

// Without the names of the fonts and the codes of the numbers, which are short.
fn styles_bytes(styles: &Styles) -> usize {
    list_bytes::<NumFmt>(styles.num_fmts.capacity())
        + list_bytes::<Font>(styles.fonts.capacity())
        + list_bytes::<Fill>(styles.fills.capacity())
        + list_bytes::<Border>(styles.borders.capacity())
        + list_bytes::<CellStyleXfs>(styles.cell_style_xfs.capacity())
        + list_bytes::<CellXfs>(styles.cell_xfs.capacity())
        + list_bytes::<CellStyles>(styles.cell_styles.capacity())
        + list_bytes::<Dxf>(styles.dxfs.capacity())
}

fn attributes_bytes(names: &[DefinedName]) -> usize {
    let of_names = names.iter().map(|name| {
        let texts = name.attributes.iter().flat_map(|(key, value)| [key, value]);
        list_bytes::<(String, String)>(name.attributes.capacity()) + texts_bytes(texts)
    });
    of_names.sum()
}

fn texts_bytes<'t>(texts: impl IntoIterator<Item = &'t String>) -> usize {
    let bytes = texts
        .into_iter()
        .map(|text| list_bytes::<u8>(text.capacity()));
    bytes.sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::FormulaValue;
    use crate::Model;

    fn empty_book() -> Workbook {
        let model = Model::new_empty("kept", "en", "UTC", "en").unwrap();
        model.workbook
    }

    // The measurements `open_budget` was fitted to, of workbooks with formulas, a hundred times
    // smaller. The text of a formula takes 20 bytes and a string 60.
    #[test]
    fn what_a_workbook_with_formulas_keeps_reaches_every_measured_peak() {
        const TIMES_SMALLER: usize = 100;
        // (cells, formulas, formula shapes, rows, strings, result text, committed peak in MiB).
        let measured = [
            (3_000_000, 859_659, 628_902, 200_000, 0, 0, 605),
            (3_000_000, 859_071, 13, 200_000, 0, 0, 206),
            (599_997, 420_144, 163, 22_334, 9_735, 0, 89),
            (1_478_987, 1_050_144, 163, 52_334, 16_869, 0, 233),
            (5_873_740, 4_200_144, 163, 202_334, 50_057, 0, 916),
            (11_733_601, 8_400_144, 163, 402_334, 92_439, 0, 1_808),
            (29_312_838, 21_000_143, 163, 1_002_334, 213_068, 0, 3_782),
            (400_000, 200_000, 1, 200_000, 0, 200, 94),
            (2_000_000, 1_000_000, 1, 1_000_000, 0, 200, 504),
        ];
        let empty = kept_by(&empty_book()).bytes;
        for (cells, formulas, shapes, rows, strings, result_text, peak) in measured {
            let text = |length: usize, number: usize| format!("{number:0length$}");
            let few = |many: usize| many / TIMES_SMALLER;
            let mut book = empty_book();
            book.shared_strings = (0..few(strings)).map(|number| text(60, number)).collect();
            let sheet = &mut book.worksheets[0];
            sheet.shared_formulas = (0..few(shapes)).map(|number| text(20, number)).collect();
            let cell = |number: usize| match number < few(formulas) {
                true => Cell::CellFormula {
                    f: 0,
                    s: 0,
                    v: match result_text {
                        0 => FormulaValue::Number(1.0),
                        length => FormulaValue::Text(text(length, number)),
                    },
                },
                false => Cell::NumberCell { v: 1.0, s: 0 },
            };
            for row in 0..few(rows) {
                let of_row = few(cells) * row / few(rows)..few(cells) * (row + 1) / few(rows);
                let placed = (1..).zip(of_row.map(cell));
                sheet.sheet_data.insert_row(row as i32 + 1, placed);
            }
            let kept = kept_by(&book);
            assert_eq!(kept.cells, few(cells));
            let bytes = (kept.bytes - empty) * TIMES_SMALLER as u64;
            assert!(bytes >= peak * 1024 * 1024, "{cells} cells: {bytes}");
        }
    }

    #[test]
    fn what_a_workbook_holds_besides_its_cells_counts() {
        const MANY: usize = 100;
        let text = || "x".repeat(1000);
        let empty = kept_by(&empty_book()).bytes;
        let assert_counts = |what: &str, least: usize, fill: fn(&mut Workbook, String)| {
            let mut book = empty_book();
            for _ in 0..MANY {
                fill(&mut book, text());
            }
            let bytes = (kept_by(&book).bytes - empty) as usize;
            assert!(bytes >= MANY * least, "{what}: {bytes}");
        };
        assert_counts("names", 1000, |book, formula| {
            book.defined_names.push(DefinedName {
                name: "name".to_string(),
                formula,
                sheet_id: None,
                attributes: Vec::new(),
            });
        });
        assert_counts("attributes of names", 1000, |book, text| {
            book.defined_names.push(DefinedName {
                name: "name".to_string(),
                formula: "1".to_string(),
                sheet_id: None,
                attributes: vec![("comment".to_string(), text)],
            });
        });
        assert_counts("comments", 1000, |book, text| {
            book.worksheets[0].comments.push(Comment {
                text,
                author_name: String::new(),
                author_id: None,
                cell_ref: "A1".to_string(),
            });
        });
        assert_counts("merged cells", 1000, |book, area| {
            book.worksheets[0].merge_cells.push(area);
        });
        assert_counts("columns", size_of::<Col>(), |book, _| {
            book.worksheets[0].cols.push(Col {
                min: 1,
                max: 1,
                width: 10.0,
                custom_width: true,
                hidden: false,
                style: None,
            });
        });
        assert_counts("styles", size_of::<CellXfs>(), |book, _| {
            let format = book.styles.cell_xfs[0].clone();
            book.styles.cell_xfs.push(format);
        });
    }
}
