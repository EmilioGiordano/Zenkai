// Spec: inserted columns take the format of the column on their left and inserted rows that of
// the row above, as in Excel: the format alone, in the same undo step, and a saved file keeps it.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::Path;

use rust_xlsxwriter::{Format, Table, TableColumn, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, ColIdx, LineAxis, Range, RowIdx, SheetId, StyleChange, ValueKind};

const SHEET: SheetId = SheetId(0);
const DATE: &str = "yyyy-mm-dd";

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn row(number: u32) -> RowIdx {
    RowIdx::new(number - 1).unwrap()
}

fn column(letter: &str) -> ColIdx {
    at(&format!("{letter}1")).col
}

fn format(book: &mut Workbook, area: &str, code: &str) {
    let area = Range::parse_a1(area).unwrap();
    book.set_number_format(SHEET, area, code).unwrap();
}

fn bold(book: &mut Workbook, area: &str) {
    let area = Range::parse_a1(area).unwrap();
    book.apply_style(SHEET, area, StyleChange::Bold(true))
        .unwrap();
}

fn enter(book: &mut Workbook, cell: &str, text: &str) {
    book.set_input(SHEET, at(cell), text).unwrap();
}

fn text(book: &Workbook, cell: &str) -> String {
    book.cell(SHEET, at(cell)).text
}

fn code(book: &Workbook, cell: &str) -> String {
    book.cell(SHEET, at(cell)).style.num_fmt
}

fn codes<const N: usize>(book: &Workbook, cells: [&str; N]) -> [String; N] {
    cells.map(|cell| code(book, cell))
}

fn is_bold(book: &Workbook, cell: &str) -> bool {
    book.cell(SHEET, at(cell)).style.bold
}

fn plain() -> String {
    code(&Workbook::new_empty().unwrap(), "A1")
}

// All that A1:H12 shows, and where the sheet ends.
fn shown(book: &Workbook) -> (Vec<(String, String, bool)>, CellPos) {
    let cells = (0..12)
        .flat_map(|row| (0..8).map(move |col| (row, col)))
        .map(|(row, col)| {
            let pos = CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col));
            let cell = book.cell(SHEET, pos);
            (book.input(SHEET, pos), cell.style.num_fmt, cell.style.bold)
        })
        .collect();
    (cells, book.used_end(SHEET))
}

fn saved(book: &Workbook, path: &Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

#[test]
fn zeros_typed_in_a_column_inserted_beside_a_text_one_stay() {
    for area in ["B1:B3", "B1:B1048576"] {
        let mut book = Workbook::new_empty().unwrap();
        format(&mut book, area, "@");
        enter(&mut book, "B2", "001");
        book.insert_columns(SHEET, column("C"), 1).unwrap();
        enter(&mut book, "C2", "007");
        assert_eq!(text(&book, "C2"), "007", "{area}");
        assert_eq!(book.cell(SHEET, at("C2")).kind, ValueKind::Text, "{area}");
        assert_eq!(code(&book, "D2"), plain(), "{area}");
    }
}

#[test]
fn a_date_column_gives_its_format_and_nothing_it_holds() {
    let mut book = Workbook::new_empty().unwrap();
    enter(&mut book, "B1", "45000");
    enter(&mut book, "B2", "=B1+1");
    format(&mut book, "B1:B3", DATE);
    book.insert_columns(SHEET, column("C"), 1).unwrap();
    for cell in ["C1", "C2", "C3"] {
        assert_eq!(book.input(SHEET, at(cell)), "");
        assert_eq!(code(&book, cell), DATE);
    }
    assert_eq!(code(&book, "C4"), plain());
    enter(&mut book, "C1", "45001");
    assert_eq!(text(&book, "C1"), "2023-03-16");
}

#[test]
fn several_lines_all_take_the_format_of_the_one_before_them() {
    let mut book = Workbook::new_empty().unwrap();
    format(&mut book, "B2", "@");
    format(&mut book, "C2", "0.00");
    let start = shown(&book);

    book.insert_columns(SHEET, column("C"), 3).unwrap();
    assert_eq!(
        codes(&book, ["B2", "C2", "D2", "E2", "F2"]),
        ["@", "@", "@", "@", "0.00"]
    );
    book.undo().unwrap();
    assert_eq!(shown(&book), start);

    book.insert_rows(SHEET, row(3), 3).unwrap();
    for line in 2..=5 {
        assert_eq!(code(&book, &format!("B{line}")), "@");
        assert_eq!(code(&book, &format!("C{line}")), "0.00");
    }
    assert_eq!(codes(&book, ["A3", "B6"]), [plain(), plain()]);
}

#[test]
fn lines_inserted_first_have_no_format() {
    let mut book = Workbook::new_empty().unwrap();
    format(&mut book, "A1:B2", "@");
    book.insert_columns(SHEET, column("A"), 1).unwrap();
    assert_eq!(
        codes(&book, ["A1", "A2", "B1"]),
        [plain(), plain(), "@".into()]
    );
    book.insert_rows(SHEET, row(1), 2).unwrap();
    assert_eq!(
        codes(&book, ["B1", "B2", "B3"]),
        [plain(), plain(), "@".into()]
    );
}

#[test]
fn one_undo_takes_back_the_lines_and_redo_gives_the_same_ones() {
    let mut book = Workbook::new_empty().unwrap();
    enter(&mut book, "A1", "1");
    enter(&mut book, "B1", "'007");
    format(&mut book, "C1:C1048576", DATE);
    format(&mut book, "A3:XFD3", "0%");
    format(&mut book, "B2", "@");
    bold(&mut book, "C2:C4");
    for insert in [
        |book: &mut Workbook| book.insert_columns(SHEET, column("D"), 2),
        |book: &mut Workbook| book.insert_columns(SHEET, column("C"), 1),
        |book: &mut Workbook| book.insert_rows(SHEET, row(4), 2),
        |book: &mut Workbook| book.insert_rows(SHEET, row(3), 1),
    ] {
        let (start, depth) = (shown(&book), book.undo_depth());
        insert(&mut book).unwrap();
        assert_eq!(book.undo_depth(), depth + 1);
        let inserted = shown(&book);
        for _ in 0..2 {
            book.undo().unwrap();
            assert_eq!(shown(&book), start);
            book.redo().unwrap();
            assert_eq!(shown(&book), inserted);
        }
        book.undo().unwrap();
    }
}

// Undoing the deletion of a line puts the line back, not one like the line before it.
#[test]
fn undoing_a_deletion_inherits_nothing() {
    let mut book = Workbook::new_empty().unwrap();
    format(&mut book, "A1:B2", "@");
    enter(&mut book, "D4", "1");
    let start = shown(&book);
    book.delete_columns(SHEET, column("C"), 1).unwrap();
    book.undo().unwrap();
    assert_eq!(shown(&book), start);
    book.delete_rows(SHEET, row(3), 1).unwrap();
    book.undo().unwrap();
    assert_eq!(shown(&book), start);
}

#[test]
fn a_cell_keeps_its_own_format_over_the_one_of_its_line() {
    let mut book = Workbook::new_empty().unwrap();
    format(&mut book, "B1:B1048576", "@");
    format(&mut book, "B2", "0.00");
    book.insert_columns(SHEET, column("C"), 1).unwrap();
    assert_eq!(codes(&book, ["C1", "C2", "C9000"]), ["@", "0.00", "@"]);

    format(&mut book, "A5:XFD5", "0%");
    bold(&mut book, "E5");
    book.insert_rows(SHEET, row(6), 1).unwrap();
    assert_eq!(codes(&book, ["A6", "E6", "ZZ6"]), ["0%", "0%", "0%"]);
    assert!(is_bold(&book, "E6") && !is_bold(&book, "F6"));
    assert_eq!(codes(&book, ["C7", "D7"]), ["@".into(), plain()]);
}

#[test]
fn a_whole_column_format_makes_no_cell() {
    let mut book = Workbook::new_empty().unwrap();
    enter(&mut book, "A1", "1");
    format(&mut book, "C1:C1048576", "@");
    book.insert_columns(SHEET, column("D"), 2).unwrap();
    assert_eq!(
        codes(&book, ["D1048576", "E1", "F1"]),
        ["@".into(), "@".into(), plain()]
    );
    assert_eq!(book.used_end(SHEET), at("A1"));
}

#[test]
fn an_apostrophe_is_not_inherited() {
    let mut book = Workbook::new_empty().unwrap();
    enter(&mut book, "A1", "'007");
    book.insert_columns(SHEET, column("B"), 1).unwrap();
    assert_eq!(book.used_end(SHEET), at("A1"));
    enter(&mut book, "B1", "007");
    assert_eq!(text(&book, "B1"), "7");
}

#[test]
fn sizes_are_inherited_and_hidden_lines_and_merges_are_not() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("merged.xlsx");
    let mut source = Source::new();
    source
        .add_worksheet()
        .merge_range(0, 0, 0, 1, "title", &Format::new().set_bold())
        .unwrap();
    source.save(&path).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    let merged = book.merged(SHEET);
    book.set_column_width(SHEET, column("B"), 200.0).unwrap();
    book.insert_columns(SHEET, column("C"), 1).unwrap();
    assert!(is_bold(&book, "C1"));
    assert_eq!(book.merged(SHEET), merged);
    let width = book.column_sizes(SHEET, &[column("C")])[0];
    assert_eq!((width.pixels, width.own), (200.0, true));

    book.set_row_height(SHEET, row(1), 60.0).unwrap();
    book.set_rows_hidden(SHEET, Range::single(at("A1")), true)
        .unwrap();
    book.insert_rows(SHEET, row(2), 1).unwrap();
    assert!(is_bold(&book, "A2") && is_bold(&book, "B2"));
    assert_eq!(book.merged(SHEET), merged);
    let height = book.row_sizes(SHEET, &[row(2)])[0];
    assert_eq!((height.pixels, height.own), (60.0, true));
}

#[test]
fn an_array_spills_over_the_formatted_cells_inserted_in_it() {
    let mut book = Workbook::new_empty().unwrap();
    enter(&mut book, "A1", "=SEQUENCE(1,3)");
    format(&mut book, "A1", "0.00");
    let start = shown(&book);
    book.insert_columns(SHEET, column("B"), 1).unwrap();
    assert_eq!(
        ["A1", "B1", "C1"].map(|cell| text(&book, cell)),
        ["1.00", "2.00", "3"]
    );
    assert_eq!(text(&book, "D1"), "");
    book.undo().unwrap();
    assert_eq!(shown(&book), start);
}

#[test]
fn a_calculated_column_formatted_as_text_still_calculates_its_new_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for line in 1..=3 {
        sheet.write_number(line, 0, line * 10).unwrap();
    }
    let columns = [
        TableColumn::new().set_header("Jan"),
        TableColumn::new()
            .set_header("Twice")
            .set_formula("Table1[@[Jan]]*2"),
    ];
    let table = Table::new().set_name("Table1").set_columns(&columns);
    sheet.add_table(0, 0, 3, 1, &table).unwrap();
    source.save(&path).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    let formula = book.input(SHEET, at("B2"));
    format(&mut book, "A2:A4", "0.00");
    format(&mut book, "B2:B4", "@");
    let (start, depth) = (shown(&book), book.undo_depth());

    book.insert_rows(SHEET, row(3), 2).unwrap();
    assert_eq!(book.undo_depth(), depth + 1);
    enter(&mut book, "A4", "4");
    assert_eq!(text(&book, "A4"), "4.00");
    assert_eq!(book.input(SHEET, at("B3")), formula);
    assert_eq!(["B3", "B4"].map(|cell| text(&book, cell)), ["0", "8"]);
    assert_eq!(codes(&book, ["B3", "B4"]), ["@", "@"]);
    book.undo().unwrap();
    let inserted = shown(&book);
    book.undo().unwrap();
    assert_eq!(shown(&book), start);
    book.redo().unwrap();
    assert_eq!(shown(&book), inserted);

    book.insert_columns(SHEET, column("B"), 1).unwrap();
    assert_eq!(text(&book, "B1"), "Column1");
    assert_eq!(code(&book, "B2"), "0.00");
}

#[test]
fn a_saved_file_holds_the_formats_of_the_new_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    let date = Format::new().set_num_format(DATE);
    let whole = Format::new().set_num_format("@");
    sheet.write_number_with_format(0, 1, 45000, &date).unwrap();
    sheet.set_column_format(3, &whole).unwrap();
    sheet.set_row_format(4, &date).unwrap();
    source.save(&path).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.insert_columns(SHEET, column("E"), 1).unwrap();
    book.insert_columns(SHEET, column("C"), 1).unwrap();
    book.insert_rows(SHEET, row(6), 1).unwrap();
    book.insert_rows(SHEET, row(2), 1).unwrap();
    enter(&mut book, "F9", "007");
    saved(&book, &path);
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let reopened = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_eq!(shown(&reopened), shown(&book));
        assert_eq!(codes(&reopened, ["B2", "C1", "C2"]), [DATE, DATE, DATE]);
        assert_eq!(codes(&reopened, ["A7", "Z7"]), [DATE, DATE]);
        assert_eq!(codes(&reopened, ["E9", "F20"]), ["@", "@"]);
        assert_eq!(text(&reopened, "F9"), "007");
    }
}

// The `<col>` elements of the first sheet of a file.
fn column_elements(path: &Path) -> Vec<String> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml.split("<col ")
        .skip(1)
        .map(|rest| rest.split("/>").next().unwrap().to_string())
        .collect()
}

fn pixels(book: &Workbook, letter: &str) -> f32 {
    book.column_sizes(SHEET, &[column(letter)])[0].pixels
}

// Another program draws a column at the width of its `<col>`, marked as set by hand or not.
#[test]
fn an_inserted_column_with_a_style_is_written_at_the_default_width_of_the_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    enter(&mut book, "A1", "1");
    book.set_default_column_width(SHEET, 145.0).unwrap();
    format(&mut book, "B1:B1048576", "@");
    let start = book.sizes(SHEET);
    book.insert_columns(SHEET, column("C"), 2).unwrap();
    let inserted = book.sizes(SHEET);
    assert_eq!([pixels(&book, "C"), pixels(&book, "D")], [145.0, 145.0]);
    book.undo().unwrap();
    assert_eq!(book.sizes(SHEET), start);
    book.redo().unwrap();
    assert_eq!(book.sizes(SHEET), inserted);

    // Once with the width set here and once with the one the file gives.
    for (added, end) in [("C", 4), ("E", 5)] {
        if added == "E" {
            book = open_xlsx(&path).unwrap().workbook;
            book.insert_columns(SHEET, column(added), 1).unwrap();
        }
        saved(&book, &path);
        let columns = column_elements(&path);
        let written = columns
            .iter()
            .find(|col| col.contains(&format!(r#" max="{end}""#)));
        let written = written.unwrap();
        assert!(
            written.contains(r#" width="20.7109375" customWidth="0" style="#),
            "{columns:?}"
        );
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let reopened = open_xlsx_with(&path, reader).unwrap().workbook;
            assert_eq!(pixels(&reopened, added), 145.0);
            assert_eq!(code(&reopened, &format!("{added}9")), "@");
        }
    }
}

#[test]
fn an_inserted_column_with_a_style_follows_the_default_width() {
    let mut book = Workbook::new_empty().unwrap();
    let plain = pixels(&book, "C");
    format(&mut book, "B1:B1048576", "@");
    book.insert_columns(SHEET, column("C"), 1).unwrap();
    assert_eq!(pixels(&book, "C"), plain);
    for width in [145.0, 201.0] {
        book.set_default_column_width(SHEET, width).unwrap();
        assert_eq!([pixels(&book, "C"), pixels(&book, "H")], [width, width]);
        book.undo().unwrap();
        assert_eq!([pixels(&book, "C"), pixels(&book, "H")], [plain, plain]);
    }
    let widths = |book: &Workbook| ["B", "C", "H"].map(|letter| pixels(book, letter));
    book.set_default_column_width(SHEET, 145.0).unwrap();
    let first = book.sizes(SHEET);
    book.set_default_column_width(SHEET, 201.0).unwrap();
    assert_eq!(widths(&book), [201.0; 3]);
    assert!(!book.column_sizes(SHEET, &[column("C")])[0].own);
    book.undo().unwrap();
    assert_eq!(widths(&book), [145.0; 3]);
    assert_eq!(book.sizes(SHEET), first);
    book.undo().unwrap();
    assert_eq!(widths(&book), [plain; 3]);
    book.redo().unwrap();
    book.redo().unwrap();
    assert_eq!(widths(&book), [201.0; 3]);
}

#[test]
fn cells_edited_in_inserted_lines_undo_and_redo_with_them() {
    for insert in [
        |book: &mut Workbook| book.insert_columns(SHEET, column("C"), 1),
        |book: &mut Workbook| book.insert_rows(SHEET, row(3), 1),
    ] {
        let mut book = Workbook::new_empty().unwrap();
        format(&mut book, "A2:D2", "@");
        format(&mut book, "B1:B4", "@");
        bold(&mut book, "B2");
        let start = shown(&book);
        insert(&mut book).unwrap();
        let inserted = shown(&book);
        enter(&mut book, "C3", "007");
        enter(&mut book, "C2", "008");
        format(&mut book, "C2:C3", DATE);
        let edited = shown(&book);
        for expected in [&start, &edited] {
            for _ in 0..4 {
                if *expected == start {
                    book.undo().unwrap();
                } else {
                    book.redo().unwrap();
                }
            }
            assert_eq!(&shown(&book), expected);
        }
        for _ in 0..3 {
            book.undo().unwrap();
        }
        assert_eq!(shown(&book), inserted);
    }
}

// Redo of the insert reads the neighbour again, which the undo of its deletion gave back.
#[test]
fn deleting_the_line_the_format_came_from_undoes_and_redoes_with_the_insert() {
    let steps: [[fn(&mut Workbook); 2]; 2] = [
        [
            |book| book.insert_columns(SHEET, column("C"), 2).unwrap(),
            |book| book.delete_columns(SHEET, column("B"), 1).unwrap(),
        ],
        [
            |book| book.insert_rows(SHEET, row(3), 2).unwrap(),
            |book| book.delete_rows(SHEET, row(2), 1).unwrap(),
        ],
    ];
    for [insert, delete_neighbour] in steps {
        let mut book = Workbook::new_empty().unwrap();
        format(&mut book, "B1:B1048576", "@");
        format(&mut book, "A2:XFD2", "0%");
        bold(&mut book, "B2:C2");
        enter(&mut book, "B2", "1");
        let start = shown(&book);
        insert(&mut book);
        let inserted = shown(&book);
        delete_neighbour(&mut book);
        let deleted = shown(&book);
        for _ in 0..2 {
            book.undo().unwrap();
            assert_eq!(shown(&book), inserted);
            book.undo().unwrap();
            assert_eq!(shown(&book), start);
            book.redo().unwrap();
            assert_eq!(shown(&book), inserted);
            book.redo().unwrap();
            assert_eq!(shown(&book), deleted);
        }
    }
}

// A column with no width of its own is the one that widens for a date typed in it.
#[test]
fn an_inserted_column_with_a_style_has_no_width_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("styled.xlsx");
    for default in [None, Some(145.0)] {
        let mut book = Workbook::new_empty().unwrap();
        if let Some(width) = default {
            book.set_default_column_width(SHEET, width).unwrap();
        }
        format(&mut book, "B1:B1048576", DATE);
        book.insert_columns(SHEET, column("C"), 1).unwrap();
        let by_default = book.column_sizes(SHEET, &[column("H")]);
        assert!(!by_default[0].own);
        assert_eq!(book.column_sizes(SHEET, &[column("C")]), by_default);
        assert!(book.sizes(SHEET).columns.is_empty());

        saved(&book, &path);
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let reopened = open_xlsx_with(&path, reader).unwrap().workbook;
            assert_eq!(reopened.column_sizes(SHEET, &[column("C")]), by_default);
        }
        book.set_column_width(SHEET, column("C"), by_default[0].pixels)
            .unwrap();
        assert!(book.column_sizes(SHEET, &[column("C")])[0].own);
    }
}

// Two tables of three data rows with bold headers: A1:B4, and D1:E4 or, lower, D2:E5. Column
// F is outside both.
fn beside_tables(dir: &Path, second_header: u32) -> Workbook {
    let path = dir.join(format!("beside_{second_header}.xlsx"));
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (name, top, left) in [("Left", 0, 0), ("Right", second_header, 3)] {
        let columns = ["One", "Two"].map(|header| TableColumn::new().set_header(header));
        let table = Table::new().set_name(name).set_columns(&columns);
        sheet
            .add_table(top, left, top + 3, left + 1, &table)
            .unwrap();
    }
    source.save(&path).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    let row = second_header + 1;
    bold(&mut book, "A1:B1");
    bold(&mut book, &format!("D{row}:E{row}"));
    format(&mut book, "A2:A4", DATE);
    format(&mut book, &format!("E{}:E{}", row + 1, row + 3), "0.00");
    book
}

fn looks<const N: usize>(book: &Workbook, cells: [&str; N]) -> [(String, bool); N] {
    cells.map(|cell| (code(book, cell), is_bold(book, cell)))
}

#[test]
fn rows_inserted_under_the_header_of_a_table_take_the_format_of_its_first_data_row() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = beside_tables(dir.path(), 0);
    enter(&mut book, "A2", "45000");
    format(&mut book, "F1", "@");
    format(&mut book, "F2", "0%");
    let (start, depth) = (shown(&book), book.undo_depth());
    book.insert_rows(SHEET, row(2), 2).unwrap();
    assert_eq!(book.undo_depth(), depth + 1);
    let plain = (plain(), false);
    let (date, number) = ((DATE.to_string(), false), ("0.00".to_string(), false));
    for line in 2..=4 {
        let cells = ["A", "B", "D", "E"].map(|letter| format!("{letter}{line}"));
        assert_eq!(
            looks(&book, cells.each_ref().map(String::as_str)),
            [date.clone(), plain.clone(), plain.clone(), number.clone()],
            "row {line}"
        );
    }
    assert_eq!(codes(&book, ["F2", "F3", "F4"]), ["@", "@", "0%"]);
    assert_eq!(text(&book, "A2"), "");
    let inserted = shown(&book);
    for _ in 0..2 {
        book.undo().unwrap();
        assert_eq!(shown(&book), start);
        book.redo().unwrap();
        assert_eq!(shown(&book), inserted);
    }
}

#[test]
fn a_row_under_one_header_is_an_ordinary_row_of_the_table_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = beside_tables(dir.path(), 1);
    // Row 2 is the first data row of the left table and the header of the right one.
    bold(&mut book, "A2:B2");
    book.insert_rows(SHEET, row(3), 1).unwrap();
    assert_eq!(
        looks(&book, ["A3", "B3", "D3", "E3"]),
        [
            (DATE.to_string(), true),
            (plain(), true),
            (plain(), false),
            ("0.00".to_string(), false)
        ]
    );
}

// The style of the whole row above reaches the new row, but not the columns of the table.
#[test]
fn a_table_under_a_formatted_row_keeps_the_look_of_its_data() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = beside_tables(dir.path(), 0);
    bold(&mut book, "A1:XFD1");
    book.insert_rows(SHEET, row(2), 1).unwrap();
    assert!(
        ["A2", "B2", "D2", "E2"]
            .iter()
            .all(|cell| !is_bold(&book, cell))
    );
    assert!(["C2", "F2", "XFD2"].iter().all(|cell| is_bold(&book, cell)));
}

#[test]
fn the_first_row_of_a_table_without_a_header_is_like_any_other() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("headless.xlsx");
    let mut source = Source::new();
    let table = Table::new().set_header_row(false);
    source
        .add_worksheet()
        .add_table(1, 0, 3, 1, &table)
        .unwrap();
    source.save(&path).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    format(&mut book, "A2", "@");
    format(&mut book, "A3", "0%");
    book.insert_rows(SHEET, row(3), 1).unwrap();
    assert_eq!(codes(&book, ["A2", "A3", "A4"]), ["@", "@", "0%"]);
}

#[test]
fn the_cells_a_table_row_gives_count_for_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let book = beside_tables(dir.path(), 0);
    let (start, depth) = (shown(&book), book.undo_depth());
    // Two cells of the data row have a format; the four bold ones of the header do not count,
    // or five of these runs would pass the limit of 16 full columns.
    let runs = |count: usize| vec![(1, 1_048_570); count];
    assert!(book.check_inserts(SHEET, LineAxis::Row, &runs(7)).is_ok());
    assert!(book.check_inserts(SHEET, LineAxis::Row, &runs(9)).is_err());
    assert_eq!((shown(&book), book.undo_depth()), (start, depth));
}

// As Excel saves it: B 25 characters wide and Text, C 5, and a column inserted at C.
#[test]
fn inserted_columns_take_the_width_of_the_one_on_their_left() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sized.xlsx");
    for styled in [true, false] {
        let mut book = Workbook::new_empty().unwrap();
        enter(&mut book, "A1", "1");
        book.set_column_width(SHEET, column("B"), 180.0).unwrap();
        book.set_column_width(SHEET, column("C"), 40.0).unwrap();
        if styled {
            format(&mut book, "B1:B1048576", "@");
        }
        let start = book.sizes(SHEET);
        book.insert_columns(SHEET, column("C"), 2).unwrap();
        let widths = |book: &Workbook| ["B", "C", "D", "E"].map(|letter| pixels(book, letter));
        assert_eq!(widths(&book), [180.0, 180.0, 180.0, 40.0]);
        assert_eq!(code(&book, "D9") == "@", styled);
        let inserted = book.sizes(SHEET);
        for _ in 0..2 {
            book.undo().unwrap();
            assert_eq!(book.sizes(SHEET), start);
            book.redo().unwrap();
            assert_eq!(book.sizes(SHEET), inserted);
        }
        saved(&book, &path);
        let columns = column_elements(&path);
        let of_the_left = r#" width="25.7109375" customWidth="1""#;
        assert!(
            columns
                .iter()
                .any(|col| col.contains(r#" max="4""#) && col.contains(of_the_left)),
            "{columns:?}"
        );
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let reopened = open_xlsx_with(&path, reader).unwrap().workbook;
            assert_eq!(widths(&reopened), widths(&book));
        }
    }
}

#[test]
fn inserted_rows_take_the_height_set_by_hand_above_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sized.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    enter(&mut book, "A3", "1");
    book.set_row_height(SHEET, row(3), 40.0).unwrap();
    book.set_row_height(SHEET, row(4), 25.0).unwrap();
    let start = book.sizes(SHEET);
    book.insert_rows(SHEET, row(4), 2).unwrap();
    let heights = |book: &Workbook| {
        let rows = [3, 4, 5, 6].map(row);
        book.row_sizes(SHEET, &rows)
            .iter()
            .map(|size| (size.pixels, size.own))
            .collect::<Vec<_>>()
    };
    let expected = [(40.0, true), (40.0, true), (40.0, true), (25.0, true)];
    assert_eq!(heights(&book), expected);
    let inserted = book.sizes(SHEET);
    book.undo().unwrap();
    assert_eq!(book.sizes(SHEET), start);
    book.redo().unwrap();
    assert_eq!(book.sizes(SHEET), inserted);
    saved(&book, &path);
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let reopened = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_eq!(heights(&reopened), expected);
    }
}

// A row that wraps its text is as high as the text needs, which a new row does not.
#[test]
fn a_height_that_comes_from_the_content_is_not_inherited() {
    let mut book = Workbook::new_empty().unwrap();
    enter(&mut book, "A1", "one\ntwo\nthree");
    let area = Range::parse_a1("A1").unwrap();
    book.apply_style(SHEET, area, StyleChange::Wrap(true))
        .unwrap();
    let by_default = book.row_sizes(SHEET, &[row(9)]);
    assert!(book.row_sizes(SHEET, &[row(1)])[0].pixels > by_default[0].pixels);
    book.insert_rows(SHEET, row(2), 1).unwrap();
    assert_eq!(book.row_sizes(SHEET, &[row(2)]), by_default);
}

#[test]
fn lines_inserted_beside_hidden_ones_are_shown_at_their_size() {
    let hide_columns = |book: &mut Workbook, area: &str| {
        let area = Range::parse_a1(area).unwrap();
        book.set_columns_hidden(SHEET, area, true).unwrap();
    };
    // Inside the hidden columns B to D and after them, with a width of their own and without.
    for (width, at_column) in [
        (None, "C"),
        (None, "E"),
        (Some(180.0), "C"),
        (Some(180.0), "E"),
    ] {
        let mut book = Workbook::new_empty().unwrap();
        let by_default = pixels(&book, "H");
        if let Some(width) = width {
            for letter in ["B", "C", "D"] {
                book.set_column_width(SHEET, column(letter), width).unwrap();
            }
        }
        hide_columns(&mut book, "B1:D1");
        let start = book.sizes(SHEET);
        book.insert_columns(SHEET, column(at_column), 1).unwrap();
        assert_eq!(pixels(&book, at_column), width.unwrap_or(by_default));
        assert_eq!(pixels(&book, "B"), 0.0);
        let inserted = book.sizes(SHEET);
        book.undo().unwrap();
        assert_eq!(book.sizes(SHEET), start);
        book.redo().unwrap();
        assert_eq!(book.sizes(SHEET), inserted);
    }

    let mut book = Workbook::new_empty().unwrap();
    let by_default = book.row_sizes(SHEET, &[row(9)])[0].pixels;
    book.set_row_height(SHEET, row(2), 40.0).unwrap();
    book.set_rows_hidden(SHEET, Range::parse_a1("A2:A3").unwrap(), true)
        .unwrap();
    book.insert_rows(SHEET, row(4), 1).unwrap();
    book.insert_rows(SHEET, row(3), 1).unwrap();
    let heights: Vec<f32> = book
        .row_sizes(SHEET, &[2, 3, 4, 5].map(row))
        .iter()
        .map(|size| size.pixels)
        .collect();
    assert_eq!(heights, [0.0, 40.0, 0.0, by_default]);
}

fn edit_part(path: &Path, part: &str, from: &str, to: &str) {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        if entry.name() == part {
            let text = String::from_utf8(bytes).unwrap();
            assert!(text.contains(from), "{text}");
            bytes = text.replace(from, to).into_bytes();
        }
        entries.push((entry.name().to_string(), bytes));
    }
    drop(archive);
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, bytes) in entries {
        writer
            .start_file(name, zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(&bytes).unwrap();
    }
    writer.finish().unwrap();
}

const TABLE_PART: &str = "xl/tables/table1.xml";

#[test]
fn a_table_with_only_a_header_and_totals_has_no_data_row_to_take_a_format_from() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.xlsx");
    let mut source = Source::new();
    let table = Table::new().set_total_row(true);
    source
        .add_worksheet()
        .add_table(0, 0, 2, 1, &table)
        .unwrap();
    source.save(&path).unwrap();
    // The library writes no table without a data row: its totals become row 2.
    edit_part(&path, TABLE_PART, "A1:B2", "A1:B1");
    edit_part(&path, TABLE_PART, "A1:B3", "A1:B2");
    let mut book = open_xlsx(&path).unwrap().workbook;
    bold(&mut book, "A1:B1");
    format(&mut book, "A2:B2", "0%");
    let start = shown(&book);
    book.insert_rows(SHEET, row(2), 1).unwrap();
    let (header, totals) = ((plain(), true), ("0%".to_string(), false));
    assert_eq!(
        looks(&book, ["A2", "B2", "A3", "B3"]),
        [header.clone(), header, totals.clone(), totals]
    );
    book.undo().unwrap();
    assert_eq!(shown(&book), start);
}

#[test]
fn a_hidden_first_data_row_gives_its_format_to_a_row_that_is_shown() {
    let dir = tempfile::tempdir().unwrap();
    for filtered in [false, true] {
        let path = dir.path().join("hidden.xlsx");
        let mut source = Source::new();
        let sheet = source.add_worksheet();
        for (line, value) in [(1, 10), (2, 20), (3, 30)] {
            sheet.write_number(line, 0, value).unwrap();
        }
        sheet.add_table(0, 0, 3, 1, &Table::new()).unwrap();
        sheet.set_row_hidden(1).unwrap();
        source.save(&path).unwrap();
        if filtered {
            edit_part(
                &path,
                TABLE_PART,
                r#"<autoFilter ref="A1:B4"/>"#,
                r#"<autoFilter ref="A1:B4"><filterColumn colId="0"><filters><filter val="20"/><filter val="30"/></filters></filterColumn></autoFilter>"#,
            );
        }
        let mut book = open_xlsx(&path).unwrap().workbook;
        bold(&mut book, "A1:B1");
        format(&mut book, "A2:B2", "0.00");
        let heights = |book: &Workbook| {
            let sizes = book.row_sizes(SHEET, &[2, 3, 4].map(row));
            [0, 1, 2].map(|index| sizes[index].pixels > 0.0)
        };
        assert_eq!(heights(&book), [false, true, true]);
        let start = shown(&book);
        book.insert_rows(SHEET, row(2), 1).unwrap();
        let data = ("0.00".to_string(), false);
        assert_eq!(looks(&book, ["A2", "B2"]), [data.clone(), data]);
        assert_eq!(text(&book, "A3"), "10.00");
        assert_eq!(heights(&book), [true, false, true], "filtered: {filtered}");
        let inserted = shown(&book);
        book.undo().unwrap();
        assert_eq!((shown(&book), heights(&book)), (start, [false, true, true]));
        book.redo().unwrap();
        assert_eq!(
            (shown(&book), heights(&book)),
            (inserted, [true, false, true])
        );
    }
}

#[test]
fn a_size_changed_after_the_insertion_undoes_and_redoes_with_it() {
    let steps: [[fn(&mut Workbook); 2]; 2] = [
        [
            |book| book.insert_columns(SHEET, column("C"), 2).unwrap(),
            |book| book.set_column_width(SHEET, column("C"), 90.0).unwrap(),
        ],
        [
            |book| book.insert_rows(SHEET, row(3), 2).unwrap(),
            |book| book.set_row_height(SHEET, row(3), 90.0).unwrap(),
        ],
    ];
    for [insert, resize] in steps {
        let mut book = Workbook::new_empty().unwrap();
        format(&mut book, "B1:B1048576", "@");
        book.set_column_width(SHEET, column("B"), 180.0).unwrap();
        book.set_row_height(SHEET, row(2), 40.0).unwrap();
        // By line: undoing a width leaves a run of equal columns in two entries.
        let state = |book: &Workbook| {
            let columns = ["A", "B", "C", "D", "E", "F"].map(column);
            let rows = [1, 2, 3, 4, 5, 6].map(row);
            (
                shown(book),
                book.column_sizes(SHEET, &columns),
                book.row_sizes(SHEET, &rows),
            )
        };
        let start = state(&book);
        insert(&mut book);
        let inserted = state(&book);
        resize(&mut book);
        let resized = state(&book);
        assert_ne!(resized, inserted);
        for _ in 0..2 {
            book.undo().unwrap();
            assert_eq!(state(&book), inserted);
            book.undo().unwrap();
            assert_eq!(state(&book), start);
            book.redo().unwrap();
            assert_eq!(state(&book), inserted);
            book.redo().unwrap();
            assert_eq!(state(&book), resized);
        }
    }
}
