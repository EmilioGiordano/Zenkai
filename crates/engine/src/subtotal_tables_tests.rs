// SUBTOTAL over a table whose own filter hides rows, after edits that move, drop or rename it.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use ironcalc::base::Model;
use rust_xlsxwriter::{Table, TableColumn, Workbook as Source};
use zenkai_types::{CellPos, Range, SheetId, StyleChange};

use crate::file::{Unsupported, open_xlsx, open_xlsx_with};
use crate::inserted_table_columns_tests::{assert_as_a_full_evaluation, cell};
use crate::save::{SaveTarget, save_xlsx};
use crate::table_shift_tests::Random;
use crate::workbook::{Engine, Workbook};
use crate::{GoalSeek, RecalcMode, XlsxReader};

const READERS: SheetId = SheetId(0);
const DATA: SheetId = SheetId(1);
const HEADER_ROW: usize = 2;
const PLACE: &str = "C3:F8";
const FUNCTIONS: [u32; 22] = [
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111,
];

type Edit = fn(&mut Workbook) -> Result<(), crate::EngineError>;

// The table Sales over C3:F8 of Data, whose filter on Kind hides rows 6 and 8, and row 10 below
// it, hidden by hand, which SUBTOTAL leaves out while that filter is on. Readers holds every
// SUBTOTAL over its first and last columns.
fn filtered_book(path: &Path) -> Workbook {
    book_with_filter(path, FILTER_ON_KIND)
}

const FILTER_ON_KIND: &str =
    r#"<filterColumn colId="2"><filters><filter val="keep"/></filters></filterColumn>"#;

fn source_with_table() -> Source {
    let mut source = Source::new();
    source.add_worksheet().set_name("Readers").unwrap();
    let sheet = source.add_worksheet().set_name("Data").unwrap();
    let rows = [
        (3, 1, "keep"),
        (4, 2, "keep"),
        (5, 4, "drop"),
        (6, 8, "keep"),
        (7, 16, "drop"),
        (9, 100, "below"),
    ];
    for (row, quantity, kind) in rows {
        sheet.write_number(row, 2, quantity).unwrap();
        sheet.write_string(row, 4, kind).unwrap();
        sheet.write_number(row, 5, quantity * 10).unwrap();
        if kind != "keep" {
            sheet.set_row_hidden(row).unwrap();
        }
    }
    let columns = ["Quantity", "Note", "Kind", "Price"];
    let columns = columns.map(|name| TableColumn::new().set_header(name));
    let table = Table::new().set_name("Sales").set_columns(&columns);
    sheet.add_table(2, 2, 7, 5, &table).unwrap();
    source
}

fn book_with_filter(path: &Path, filter: &str) -> Workbook {
    let file = source_with_table().save_to_buffer().unwrap();
    std::fs::write(path, with_table_filter(file, filter)).unwrap();

    let mut book = open_xlsx(path).unwrap().workbook;
    for (row, function) in FUNCTIONS.into_iter().enumerate() {
        for (column, range) in ["C4:C10", "F4:F10"].into_iter().enumerate() {
            let formula = format!("=SUBTOTAL({function},Data!{range})");
            book.set_input(READERS, cell(row, column), &formula)
                .unwrap();
        }
    }
    book.set_input(READERS, cell(0, 2), "=A9*2").unwrap();
    book.set_input(READERS, cell(0, 3), "=SUBTOTAL(9,Sales[Price])")
        .unwrap();
    book
}

// rust_xlsxwriter writes no criteria in the filter of a table.
fn with_table_filter(file: Vec<u8>, filter: &str) -> Vec<u8> {
    let bare = r#"<autoFilter ref="C3:F8"/>"#;
    let filter = format!(r#"<autoFilter ref="C3:F8">{filter}</autoFilter>"#);
    let mut archive = zip::ZipArchive::new(Cursor::new(file)).unwrap();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        if name == "xl/tables/table1.xml" {
            let text = String::from_utf8(body).unwrap();
            assert!(text.contains(bare), "{text}");
            body = text.replacen(bare, &filter, 1).into_bytes();
        }
        writer
            .start_file(name, zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(&body).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn shown(book: &Workbook) -> Vec<String> {
    (0..4)
        .flat_map(|column| (0..FUNCTIONS.len()).map(move |row| cell(row, column)))
        .map(|at| book.cell(READERS, at).text)
        .collect()
}

fn reader(book: &Workbook, row: usize, column: usize) -> String {
    book.cell(READERS, cell(row, column)).text
}

fn part(path: &Path, name: &str) -> String {
    let file = std::fs::File::open(path).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut text = String::new();
    let mut entry = archive.by_name(name).unwrap();
    entry.read_to_string(&mut text).unwrap();
    text
}

// What Readers gives when every hidden row was hidden by hand.
fn shown_without_filters(book: &Workbook) -> Vec<String> {
    let model = book.model.get_model();
    let mut unfiltered = Model::from_bytes(&model.to_bytes(), "en").unwrap();
    let mut tables = model.parser_tables().clone();
    for table in tables.values_mut() {
        table.has_filters = false;
    }
    unfiltered.set_parser_tables(tables);
    unfiltered.evaluate();
    (1..=4)
        .flat_map(|column| (1..=22).map(move |row| (row, column)))
        .map(|(row, column)| unfiltered.get_formatted_cell_value(0, row, column).unwrap())
        .collect()
}

// The saved file holds the table where the workbook has it. Without it, or without one for a
// copied sheet, the save says so.
fn assert_reopens(book: &Workbook, path: &Path, step: &str) -> Workbook {
    let model = book.model.get_model();
    let kept = model.parser_tables().get("Sales");
    let snapshot = book.save_snapshot(path, SaveTarget::Copy).unwrap();
    let says_so = snapshot.dropped().contains(&Unsupported::Tables);
    let copied = !book.carried.copy_sources().is_empty();
    assert_eq!(says_so, kept.is_none() || copied, "{step}");
    save_xlsx(snapshot).unwrap();

    let linked = part(path, "xl/worksheets/sheet2.xml").contains("<tablePart");
    assert_eq!(linked, kept.is_some(), "{step}");
    let values = match kept {
        Some(table) => {
            let xml = part(path, "xl/tables/table1.xml");
            let range = &table.reference;
            assert_eq!(
                xml.matches(&format!(r#" ref="{range}""#)).count(),
                2,
                "{step}: {xml}"
            );
            assert!(
                xml.contains(&format!(r#"<autoFilter ref="{range}""#)),
                "{step}: {xml}"
            );
            let filtered = xml.contains("<filterColumn");
            assert_eq!(filtered, table.has_filters, "{step}: {xml}");
            shown(book)
        }
        None => shown_without_filters(book),
    };
    let [fast, ironcalc] = [XlsxReader::Fast, XlsxReader::IronCalc]
        .map(|reader| open_xlsx_with(path, reader).unwrap().workbook);
    assert_eq!(shown(&fast), values, "{step}, reopened");
    assert_eq!(shown(&ironcalc), values, "{step}, reopened by IronCalc");
    fast
}

fn hide(book: &mut Workbook, at: CellPos) {
    book.set_rows_hidden(DATA, Range::single(at), true).unwrap();
}

#[test]
fn subtotal_skips_the_filtered_rows_of_a_table_that_moves() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sales.xlsx");
    let saved = dir.path().join("saved.xlsx");
    let edits: [(&str, Edit); 8] = [
        ("a row above", |book| {
            book.insert_rows(DATA, cell(0, 0).row, 1)
        }),
        ("rows above", |book| {
            book.insert_rows(DATA, cell(1, 0).row, 9)
        }),
        ("no row above", |book| {
            book.delete_rows(DATA, cell(0, 0).row, 1)
        }),
        ("a row inside", |book| {
            book.insert_rows(DATA, cell(4, 0).row, 1)
        }),
        ("a column before", |book| {
            book.insert_columns(DATA, cell(0, 0).col, 1)
        }),
        ("no column before", |book| {
            book.delete_columns(DATA, cell(0, 0).col, 1)
        }),
        ("a column inside", |book| {
            book.insert_columns(DATA, cell(0, 3).col, 1)
        }),
        ("no column inside", |book| {
            book.delete_columns(DATA, cell(0, 3).col, 1)
        }),
    ];
    for (step, edit) in edits {
        let mut book = filtered_book(&path);
        let before = shown(&book);
        assert_eq!(reader(&book, 8, 0), "11");
        assert_eq!(reader(&book, 19, 0), "11");
        assert_eq!(reader(&book, 8, 1), "110");
        assert_eq!(reader(&book, 0, 2), "22");
        assert_eq!(reader(&book, 0, 3), "110");

        edit(&mut book).unwrap();
        assert_eq!(shown(&book), before, "{step}");
        assert_as_a_full_evaluation(&book, step);
        assert_eq!(shown(&assert_reopens(&book, &saved, step)), before);
        book.undo().unwrap();
        assert_eq!(shown(&book), before, "{step}, undone");
        assert_as_a_full_evaluation(&book, step);
        book.redo().unwrap();
        assert_eq!(shown(&book), before, "{step}, redone");
        assert_as_a_full_evaluation(&book, step);
    }
}

// A hidden button, a sort or blank text in the filter of a table says nothing of its rows.
#[test]
fn a_table_filter_without_criteria_leaves_the_rows_hidden_by_hand_counted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sales.xlsx");
    for filter in [
        r#"<filterColumn colId="0" hiddenButton="1"/>"#,
        r#"<filterColumn colId="0" showButton="0"></filterColumn>"#,
        r#"<sortState ref="C4:F8"><sortCondition ref="C4:C8"/></sortState>"#,
        "\n  ",
    ] {
        let mut book = book_with_filter(&path, filter);
        assert_eq!(reader(&book, 8, 0), "131", "{filter}");
        assert_eq!(reader(&book, 19, 0), "11", "{filter}");
        assert_reads_the_same_with_either_reader(&book, &path, filter);
        book.insert_rows(DATA, cell(0, 0).row, 1).unwrap();
        assert_eq!(reader(&book, 8, 0), "131", "{filter}, moved");
        assert_as_a_full_evaluation(&book, filter);
    }
}

// The column that stays holds only its hidden button, which is no criterion.
#[test]
fn deleting_the_only_column_with_criteria_ends_the_filter_of_a_table() {
    let dir = tempfile::tempdir().unwrap();
    let filter = format!(r#"<filterColumn colId="0" hiddenButton="1"/>{FILTER_ON_KIND}"#);
    let mut book = book_with_filter(&dir.path().join("sales.xlsx"), &filter);
    assert_eq!(reader(&book, 8, 0), "11");
    book.delete_columns(DATA, cell(0, 4).col, 1).unwrap();
    assert_eq!(reader(&book, 8, 0), "131");
    assert_as_a_full_evaluation(&book, "deleted");
    book.undo().unwrap();
    assert_eq!(reader(&book, 8, 0), "11");
}

// Excel writes no white space there, other programs do.
#[test]
fn deleting_the_filtered_column_of_an_indented_table_part_ends_its_filter() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sales.xlsx");
    let filter = "\n    <filterColumn colId=\"2\">\n      <filters>\n        \
                  <filter val=\"keep\"/>\n      </filters>\n    </filterColumn>\n  ";
    let mut book = book_with_filter(&path, filter);
    assert_eq!(reader(&book, 8, 0), "11");
    assert_reads_the_same_with_either_reader(&book, &path, filter);
    book.delete_columns(DATA, cell(0, 4).col, 1).unwrap();
    assert_eq!(reader(&book, 8, 0), "131");
    assert_as_a_full_evaluation(&book, "deleted");
    book.undo().unwrap();
    assert_eq!(reader(&book, 8, 0), "11");
}

// The table Costs, beside Sales on the same rows, has no filter of its own.
#[test]
fn the_filter_of_a_table_reaches_every_subtotal_over_its_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two.xlsx");
    let mut source = source_with_table();
    let sheet = source.worksheet_from_name("Data").unwrap();
    for (row, cost) in (3..8).zip([1000, 2000, 4000, 8000, 16000]) {
        sheet.write_number(row, 7, cost).unwrap();
    }
    let costs = Table::new()
        .set_name("Costs")
        .set_columns(&[TableColumn::new().set_header("Cost")]);
    sheet.add_table(2, 7, 7, 7, &costs).unwrap();
    source
        .define_name("Shown", "=SUBTOTAL(9,Data!$C$4:$C$10)")
        .unwrap();
    let file = with_table_filter(source.save_to_buffer().unwrap(), FILTER_ON_KIND);
    std::fs::write(&path, file).unwrap();

    let mut book = open_xlsx(&path).unwrap().workbook;
    let formulas = [
        "=SUBTOTAL(9,Costs[Cost])",
        "=SUBTOTAL(9,Data!C:C)",
        "=ROUND(SUBTOTAL(9,Data!C4:C10)/2,0)",
        "=Shown",
    ];
    for (row, formula) in formulas.into_iter().enumerate() {
        book.set_input(READERS, cell(row, 0), formula).unwrap();
    }
    let read = |book: &Workbook| [0, 1, 2, 3].map(|row| reader(book, row, 0));
    let filtered = ["11000", "11", "6", "11"];
    assert_eq!(read(&book), filtered);

    let edits: [(&str, Edit, [&str; 4]); 3] = [
        (
            "a row above",
            |book| book.insert_rows(DATA, cell(0, 0).row, 1),
            filtered,
        ),
        (
            "another row hidden",
            |book| {
                hide(book, cell(3, 0));
                Ok(())
            },
            ["10000", "10", "5", "10"],
        ),
        (
            "no filtered column",
            |book| book.delete_columns(DATA, cell(0, 4).col, 1),
            ["31000", "131", "66", "131"],
        ),
    ];
    for (name, edit, expected) in edits {
        edit(&mut book).unwrap();
        assert_eq!(read(&book), expected, "{name}");
        assert_as_a_full_evaluation(&book, name);
        book.undo().unwrap();
        assert_eq!(read(&book), filtered, "{name}, undone");
        assert_as_a_full_evaluation(&book, name);
    }
}

#[test]
fn a_timed_step_says_whether_it_evaluated() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = filtered_book(&dir.path().join("sales.xlsx"));
    book.set_input(DATA, cell(3, 2), "5").unwrap();
    let header = Range::single(cell(HEADER_ROW, 2));
    book.apply_style(DATA, header, StyleChange::Bold(true))
        .unwrap();
    let modes = [
        book.undo_profiled(),
        book.redo_profiled(),
        book.undo_profiled(),
        book.undo_profiled(),
    ]
    .map(|profile| profile.unwrap().mode);
    let [style @ .., value] = modes;
    assert_eq!(style, [RecalcMode::Nothing; 3]);
    assert_ne!(value, RecalcMode::Nothing);
}

fn assert_reads_the_same_with_either_reader(book: &Workbook, path: &Path, filter: &str) {
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut opened = open_xlsx_with(path, reader).unwrap().workbook;
        let formula = "=SUBTOTAL(9,Data!C4:C10)";
        opened.set_input(READERS, cell(8, 0), formula).unwrap();
        assert_eq!(
            opened.cell(READERS, cell(8, 0)).text,
            book.cell(READERS, cell(8, 0)).text,
            "{filter}"
        );
    }
}

// Reading the tables where they were would evaluate every SUBTOTAL once for nothing.
#[test]
fn undo_and_redo_evaluate_each_subtotal_once() {
    const FORMULAS: u64 = 2 * FUNCTIONS.len() as u64 + 2;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sales.xlsx");
    let edits: [(&str, u64, Edit); 7] = [
        ("a row above", FORMULAS, |book| {
            book.insert_rows(DATA, cell(0, 0).row, 1)
        }),
        ("no row above", FORMULAS, |book| {
            book.delete_rows(DATA, cell(0, 0).row, 1)
        }),
        ("a column before", FORMULAS, |book| {
            book.insert_columns(DATA, cell(0, 0).col, 1)
        }),
        ("no header", FORMULAS, |book| {
            book.delete_rows(DATA, cell(HEADER_ROW, 0).row, 1)
        }),
        ("no filtered column", FORMULAS, |book| {
            book.delete_columns(DATA, cell(0, 4).col, 1)
        }),
        ("a row shown", FORMULAS, |book| {
            let hidden = Range::single(cell(5, 0));
            book.set_rows_hidden(DATA, hidden, false)
        }),
        ("bold", 0, |book| {
            let header = Range::single(cell(HEADER_ROW, 2));
            book.apply_style(DATA, header, StyleChange::Bold(true))
        }),
    ];
    let steps: [(&str, Edit); 4] = [
        ("undone", |book| book.undo()),
        ("redone", |book| book.redo()),
        ("undone and timed", |book| book.undo_profiled().map(|_| ())),
        ("redone and timed", |book| book.redo_profiled().map(|_| ())),
    ];
    for (name, expected, edit) in edits {
        let mut book = filtered_book(&path);
        let before = shown(&book);
        edit(&mut book).unwrap();
        let after = shown(&book);
        for ((step, take), values) in steps.into_iter().zip([&before, &after, &before, &after]) {
            let counted = book.model.get_model().formula_evaluations();
            take(&mut book).unwrap();
            let evaluated = book.model.get_model().formula_evaluations() - counted;
            assert_eq!(evaluated, expected, "{name}, {step}");
            assert_eq!(&shown(&book), values, "{name}, {step}");
            assert_as_a_full_evaluation(&book, name);
        }
    }
}

// Without the table nothing says that its rows were filtered, in the file either.
#[test]
fn rows_a_dropped_table_hid_count_as_hidden_by_hand() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = filtered_book(&dir.path().join("sales.xlsx"));
    let saved = dir.path().join("saved.xlsx");
    let before = shown(&book);
    book.insert_rows(DATA, cell(0, 0).row, 1).unwrap();

    book.delete_rows(DATA, cell(HEADER_ROW + 1, 0).row, 1)
        .unwrap();
    let snapshot = book.save_snapshot(&saved, SaveTarget::Copy).unwrap();
    assert!(snapshot.dropped().contains(&Unsupported::Tables));
    let dropped = shown(&book);
    assert_eq!(reader(&book, 8, 0), "131");
    assert_eq!(reader(&book, 19, 0), "11");
    assert_eq!(reader(&book, 0, 2), "262");
    assert_eq!(reader(&book, 0, 3), "310");
    assert_as_a_full_evaluation(&book, "dropped");
    assert_eq!(shown(&assert_reopens(&book, &saved, "dropped")), dropped);

    for _ in 0..2 {
        book.undo().unwrap();
        assert_eq!(shown(&book), before, "undone");
        assert_as_a_full_evaluation(&book, "undone");
    }
    book.redo().unwrap();
    assert_eq!(shown(&book), before, "redone");
    book.redo().unwrap();
    assert_eq!(shown(&book), dropped, "redone");
    assert_as_a_full_evaluation(&book, "redone");
}

// The criteria go with their column, in the file too, and leave the rows hidden.
#[test]
fn rows_hidden_by_the_filter_of_a_deleted_column_count_as_hidden_by_hand() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = filtered_book(&dir.path().join("sales.xlsx"));
    let before = shown(&book);
    book.delete_columns(DATA, cell(0, 4).col, 1).unwrap();
    let after = shown(&book);
    assert_eq!(reader(&book, 8, 0), "131");
    assert_eq!(reader(&book, 19, 0), "11");
    assert_eq!(reader(&book, 0, 2), "262");
    assert_eq!(reader(&book, 0, 3), "310");
    assert_as_a_full_evaluation(&book, "deleted");
    let saved = dir.path().join("saved.xlsx");
    assert_eq!(shown(&assert_reopens(&book, &saved, "deleted")), after);
    book.undo().unwrap();
    assert_eq!(shown(&book), before, "undone");
    book.redo().unwrap();
    assert_eq!(shown(&book), after, "redone");
    assert_as_a_full_evaluation(&book, "redone");
}

#[test]
fn subtotal_follows_the_table_of_a_renamed_copied_or_deleted_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sales.xlsx");
    let saved = dir.path().join("saved.xlsx");
    let edits: [(&str, Edit); 3] = [
        ("renamed", |book| book.rename_sheet(DATA, "Other")),
        ("copied", |book| book.duplicate_sheet(DATA)),
        ("copy moved", |book| {
            book.duplicate_sheet(DATA)?;
            book.insert_rows(SheetId(2), cell(0, 0).row, 2)
        }),
    ];
    for (step, edit) in edits {
        let mut book = filtered_book(&path);
        let before = shown(&book);
        let depth = book.undo_depth();
        book.insert_rows(DATA, cell(0, 0).row, 1).unwrap();
        edit(&mut book).unwrap();
        book.insert_rows(DATA, cell(0, 0).row, 1).unwrap();
        assert_eq!(shown(&book), before, "{step}");
        assert_as_a_full_evaluation(&book, step);
        assert_eq!(shown(&assert_reopens(&book, &saved, step)), before);
        let steps = book.undo_depth() - depth;
        for _ in 0..steps {
            book.undo().unwrap();
            assert_eq!(shown(&book), before, "{step}, undone");
            assert_as_a_full_evaluation(&book, step);
        }
        for _ in 0..steps {
            book.redo().unwrap();
            assert_eq!(shown(&book), before, "{step}, redone");
            assert_as_a_full_evaluation(&book, step);
        }
        for _ in 0..steps {
            book.undo().unwrap();
        }
        assert_eq!(shown(&assert_reopens(&book, &saved, "all undone")), before);
    }

    let mut book = filtered_book(&path);
    let before = shown(&book);
    book.insert_rows(DATA, cell(0, 0).row, 1).unwrap();
    book.delete_sheet(DATA).unwrap();
    assert_eq!(reader(&book, 8, 0), "#REF!");
    book.undo().unwrap();
    assert_eq!(shown(&book), before, "deletion undone");
    assert_as_a_full_evaluation(&book, "deletion undone");
}

#[test]
fn a_sheet_that_takes_the_name_of_a_deleted_one_has_no_filtered_table() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = filtered_book(&dir.path().join("sales.xlsx"));
    let before = shown(&book);
    let depth = book.undo_depth();
    book.delete_sheet(DATA).unwrap();
    assert_eq!(book.add_sheet().unwrap(), DATA);
    book.rename_sheet(DATA, "Data").unwrap();
    book.set_input(DATA, cell(3, 2), "5").unwrap();
    book.set_input(DATA, cell(5, 2), "9").unwrap();
    hide(&mut book, cell(5, 2));
    book.set_input(READERS, cell(0, 5), "=SUBTOTAL(9,Data!C4:C10)")
        .unwrap();
    assert_eq!(reader(&book, 0, 5), "14");
    while book.undo_depth() > depth {
        book.undo().unwrap();
    }
    assert_eq!(shown(&book), before);
    assert_as_a_full_evaluation(&book, "undone");
}

#[test]
fn a_woken_workbook_follows_the_table_it_moved_before() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = filtered_book(&dir.path().join("sales.xlsx"));
    let before = shown(&book);
    book.insert_rows(DATA, cell(0, 0).row, 1).unwrap();
    let dump = dir.path().join("book.zkh");
    let kept = book.hibernate(&dump).unwrap();
    let mut woken = Workbook::wake(&dump, &kept).unwrap();
    assert_eq!(shown(&woken), before, "woken");
    assert_as_a_full_evaluation(&woken, "woken");
    woken.undo().unwrap();
    assert_eq!(shown(&woken), before, "undone");
    woken.redo().unwrap();
    assert_eq!(shown(&woken), before, "redone");
    assert_as_a_full_evaluation(&woken, "redone");
}

#[test]
fn goal_seek_reads_a_table_where_it_moved() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = filtered_book(&dir.path().join("sales.xlsx"));
    book.insert_rows(DATA, cell(0, 0).row, 1).unwrap();
    let change = cell(0, 5);
    book.set_input(READERS, change, "0").unwrap();
    // 11 and 310 before what the changing cell adds.
    for (row, read, target) in [
        (0, "SUBTOTAL(9,Data!C5:C11)", 20.0),
        (1, "SUM(Sales[Price])", 319.0),
    ] {
        let set = cell(row, 6);
        book.set_input(READERS, set, &format!("=F1+{read}"))
            .unwrap();
        let request = GoalSeek {
            sheet: READERS,
            set,
            target,
            change,
        };
        let end = book.goal_seek(request, &AtomicBool::new(false)).unwrap();
        assert!(end.found, "{read}: {end:?}");
        assert!((end.input - 9.0).abs() < 0.01, "{read}: {end:?}");
    }
}

fn random_edit(random: &mut Random, book: &mut Workbook) -> Result<(), crate::EngineError> {
    let row = random.up_to(12) as usize - 1;
    let column = random.up_to(8) as usize - 1;
    let at = cell(row, column);
    match random.up_to(16) {
        1..=3 => book.insert_rows(DATA, at.row, random.up_to(2)),
        4 | 5 => book.delete_rows(DATA, at.row, 1),
        6 | 7 => book.insert_columns(DATA, at.col, 1),
        8 => book.delete_columns(DATA, at.col, 1),
        9 => book.set_rows_hidden(DATA, Range::single(at), random.up_to(2) == 1),
        10 => book.rename_sheet(DATA, ["Data", "Other"][random.up_to(2) as usize - 1]),
        11..=13 => book.undo(),
        _ => book.redo(),
    }
}

#[test]
fn random_edits_leave_the_subtotals_a_full_evaluation_and_the_saved_file_give() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sales.xlsx");
    let saved = dir.path().join("saved.xlsx");
    let mut random = Random(0x2545_F491_4F6C_DD1D);
    let (mut incremental, mut moved) = (0, 0);
    for round in 0..40 {
        let mut book = filtered_book(&path);
        assert_eq!(reader(&book, 8, 0), "11");
        for step in 0..12 {
            let before = book.model.get_model().full_evaluations();
            if random_edit(&mut random, &mut book).is_err() {
                continue;
            }
            let name = format!("round {round}, step {step}");
            let model = book.model.get_model();
            incremental += i32::from(model.full_evaluations() == before);
            let table = model.parser_tables().values().next();
            moved += i32::from(table.is_some_and(|table| table.reference != PLACE));
            assert_as_a_full_evaluation(&book, &name);
        }
        assert_reopens(&book, &saved, &format!("round {round}"));
    }
    assert!(incremental > 100, "{incremental} incremental");
    assert!(moved > 100, "{moved} with the table moved");
}
