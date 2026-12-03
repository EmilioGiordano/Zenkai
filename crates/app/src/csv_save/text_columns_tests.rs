// Spec: a Text column imports every field as a text cell, and saving the CSV writes each field
// exactly as it was read.
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::sync::atomic::AtomicBool;

use proptest::prelude::*;
use zenkai_engine::{Engine, FillMode, Workbook};
use zenkai_formats::{CsvFormat, CsvWriter, Delimiter, Encoding, LineEnding, TextColumns};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, ValueKind};

use super::{CsvSave, CsvSaveRequest, LargeWrite, save_csv_file};
use crate::csv_io;
use crate::csv_options::{CsvBinding, CsvOptions};
use crate::document::ChangedFile;
use crate::entry::CsvLoad;

fn col(index: u16) -> ColIdx {
    ColIdx::new(index).unwrap()
}

fn chosen(columns: &[u16]) -> TextColumns {
    TextColumns::chosen(columns.iter().filter_map(|column| ColIdx::new(*column)))
}

fn whole_column(index: u16) -> Range {
    Range::new(at_pos(0, index), CellPos::new(RowIdx::LAST, col(index)))
}

fn at_pos(row: u32, col: u16) -> CellPos {
    CellPos::new(RowIdx::new(row).unwrap(), ColIdx::new(col).unwrap())
}

fn at(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

// Opens `original` as the import does once the user chose `text`, with the delimiter and the
// number and date reading the file shows.
fn opened_with(dir: &Path, original: &[u8], text: TextColumns) -> (PathBuf, Workbook, CsvLoad) {
    let path = dir.join("ids.csv");
    std::fs::write(&path, original).unwrap();
    let found = csv_io::load_csv(&path, None).unwrap().csv.unwrap();
    opened_as(
        &path,
        CsvOptions {
            text,
            ..found.options
        },
    )
}

fn opened_as(path: &Path, options: CsvOptions) -> (PathBuf, Workbook, CsvLoad) {
    let mut load = csv_io::load_csv(path, Some(options)).unwrap();
    let csv = load.csv.take().unwrap();
    (path.to_path_buf(), load.workbook, csv)
}

// With the delimiter fixed, since arbitrary fields could make a guess pick another.
fn opened_as_comma(dir: &Path, original: &[u8], text: TextColumns) -> (PathBuf, Workbook, CsvLoad) {
    let path = dir.join("ids.csv");
    std::fs::write(&path, original).unwrap();
    opened_as(
        &path,
        CsvOptions {
            text,
            ..CsvOptions::exported_as(Delimiter::Comma)
        },
    )
}

fn request(path: &Path, csv: &CsvLoad) -> CsvSaveRequest {
    CsvSaveRequest {
        path: path.to_path_buf(),
        binding: CsvBinding::new(csv.options.clone()).with_sheet(csv.sheet),
        sheets: 1,
        sheet: SheetId(0),
        changed: ChangedFile::Ask,
        large: LargeWrite::Ask,
        guard: Some(csv.seen),
    }
}

// The bytes written, and the options the file was written with.
fn saved_as(asked: &CsvSaveRequest, workbook: Workbook) -> (Vec<u8>, CsvOptions) {
    let outcome = save_csv_file(&RwLock::new(workbook), asked, &AtomicBool::new(false)).unwrap();
    let CsvSave::Written(_, options, ..) = outcome else {
        panic!("the save was not written");
    };
    (std::fs::read(&asked.path).unwrap(), options)
}

fn saved(path: &Path, workbook: Workbook, csv: &CsvLoad) -> Vec<u8> {
    saved_as(&request(path, csv), workbook).0
}

fn assert_text(workbook: &Workbook, pos: CellPos, expected: &str) {
    let cell = workbook.cell(SheetId(0), pos);
    assert_eq!(cell.kind, ValueKind::Text, "{expected}");
    assert_eq!(cell.number, None, "{expected}");
    assert_eq!(cell.text, expected);
}

#[test]
fn a_leading_zero_id_and_a_19_digit_id_open_as_shown_and_save_unchanged() {
    let original = b"name,code,id\nAna,00123,9223372036854775807\nLuis,0045,1234567890123456789\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, workbook, csv) = opened_with(dir.path(), original, chosen(&[1, 2]));
    assert_text(&workbook, at(1, 1), "00123");
    assert_text(&workbook, at(1, 2), "9223372036854775807");
    assert_text(&workbook, at(2, 1), "0045");
    assert_text(&workbook, at(2, 2), "1234567890123456789");
    assert_eq!(workbook.cell(SheetId(0), at(1, 0)).kind, ValueKind::Text);
    assert_eq!(saved(&path, workbook, &csv), original);
}

#[test]
fn the_columns_detection_flags_open_as_text_and_save_unchanged() {
    let original = b"name,code,id\nAna,00123,9223372036854775807\nLuis,0045,1234567890123456789\n";
    let rows = zenkai_formats::parse_csv(original, None).unwrap().rows;
    let flagged = zenkai_formats::find_at_risk(&rows);
    assert_eq!(
        flagged.iter().map(|risk| risk.column).collect::<Vec<_>>(),
        [col(1), col(2)]
    );
    let text = TextColumns::chosen(flagged.iter().map(|risk| risk.column));
    let dir = tempfile::tempdir().unwrap();
    let (path, workbook, csv) = opened_with(dir.path(), original, text);
    assert_text(&workbook, at(1, 1), "00123");
    assert_text(&workbook, at(1, 2), "9223372036854775807");
    assert_text(&workbook, at(2, 2), "1234567890123456789");
    assert_eq!(saved(&path, workbook, &csv), original);
}

// Excel reads SEPT2 or MAR-3 as a date (#380); the engine only reads day, month and year
// together, so General keeps these as typed. Fails if the engine ever reads them as Excel does.
#[test]
fn gene_symbols_read_as_general_stay_text_while_dates_still_parse() {
    let genes = [
        "SEPT2", "MARCH1", "DEC1", "Oct4", "MAR-3", "2-SEP", "1MARCH", "sep 2", "MAR_3",
    ];
    let mut original = String::from(
        "gene,when
",
    );
    for gene in genes {
        original.push_str(&format!(
            "{gene},2026-04-05
"
        ));
    }
    let dir = tempfile::tempdir().unwrap();
    let (path, workbook, csv) =
        opened_with(dir.path(), original.as_bytes(), TextColumns::default());
    for (index, gene) in genes.iter().enumerate() {
        let row = index as i64 + 1;
        assert_text(&workbook, at(row, 0), gene);
        let date = workbook.cell(SheetId(0), at(row, 1));
        assert_eq!(date.kind, ValueKind::Number, "{gene}");
        assert_eq!(date.number, Some(46_117.0), "{gene}");
    }
    assert_eq!(saved(&path, workbook, &csv), original.as_bytes());
}

#[test]
fn the_same_file_read_as_general_turns_the_ids_into_numbers() {
    let original = b"code,id\n00123,9223372036854775807\n";
    let dir = tempfile::tempdir().unwrap();
    let (_, workbook, _) = opened_with(dir.path(), original, TextColumns::default());
    let code = workbook.cell(SheetId(0), at(1, 0));
    assert_eq!(code.kind, ValueKind::Number);
    assert_eq!(code.number, Some(123.0));
}

#[test]
fn a_text_column_keeps_what_decimal_and_date_reading_would_rewrite() {
    let original = b"price;when;note\n1,50;08/10/2026;x\n2,25;25/10/2026;y\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, workbook, csv) = opened_with(dir.path(), original, chosen(&[0, 1]));
    assert_text(&workbook, at(1, 0), "1,50");
    assert_text(&workbook, at(1, 1), "08/10/2026");
    assert_eq!(saved(&path, workbook, &csv), original);
}

#[test]
fn keep_everything_as_text_opens_formulas_signs_and_numbers_as_written() {
    let original = b"a,b,c,d,e\n=1+1,-5,TRUE,1E5,'quoted\n007,+34 600,2026-01-31,50%,\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, workbook, csv) = opened_with(dir.path(), original, TextColumns::Everything);
    for (pos, expected) in [
        (at(1, 0), "=1+1"),
        (at(1, 1), "-5"),
        (at(1, 2), "TRUE"),
        (at(1, 3), "1E5"),
        (at(1, 4), "'quoted"),
        (at(2, 0), "007"),
        (at(2, 1), "+34 600"),
        (at(2, 2), "2026-01-31"),
        (at(2, 3), "50%"),
    ] {
        assert_text(&workbook, pos, expected);
    }
    assert_eq!(saved(&path, workbook, &csv), original);
}

#[test]
fn the_choices_stored_in_the_session_read_the_file_the_same_way_on_reopening() {
    let original = b"code,qty\n00123,5\n0007,6\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, _, csv) = opened_with(dir.path(), original, chosen(&[0]));
    let stored = serde_json::to_string(&CsvBinding::new(csv.options.clone())).unwrap();
    let restored: CsvBinding = serde_json::from_str(&stored).unwrap();
    let mut again = csv_io::load_csv(&path, restored.options).unwrap();
    assert_text(&again.workbook, at(1, 0), "00123");
    assert_text(&again.workbook, at(2, 0), "0007");
    let quantity = again.workbook.cell(SheetId(0), at(1, 1));
    assert_eq!(quantity.number, Some(5.0));
    let csv = again.csv.take().unwrap();
    assert_eq!(saved(&path, again.workbook, &csv), original);
}

#[test]
fn an_edited_text_cell_is_written_as_typed_and_the_rest_stays() {
    let original = b"code,qty\n00123,5\n0007,6\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[0]));
    workbook.set_input(SheetId(0), at(2, 0), "0008").unwrap();
    assert_eq!(saved(&path, workbook, &csv), b"code,qty\n00123,5\n0008,6\n");

    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[0]));
    workbook.set_input(SheetId(0), at(2, 0), "'0008").unwrap();
    assert_text(&workbook, at(2, 0), "'0008");
    assert_eq!(
        saved(&path, workbook, &csv),
        b"code,qty\n00123,5\n'0008,6\n"
    );
}

const ALPHABET: &str = "0012345679abZ ,\"\n'=+-.%$/E;|\t@\u{e9}";

fn field() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop::sample::select(ALPHABET.chars().collect::<Vec<_>>()),
        0..10,
    )
    .prop_map(|characters| characters.into_iter().collect())
}

// The file as written for a program that reads it back as it is: no field is prefixed.
fn file_of(rows: &[Vec<String>]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let format = CsvFormat {
        delimiter: Delimiter::Comma,
        encoding: Encoding::Utf8,
        line_ending: LineEnding::Lf,
    };
    let mut writer = CsvWriter::in_format(&mut bytes, format).unwrap();
    for row in rows {
        for field in row {
            writer.write_verbatim_field(field).unwrap();
        }
        writer.end_row().unwrap();
    }
    writer.finish().unwrap();
    bytes
}

const COLUMNS: usize = 4;

fn grid() -> impl Strategy<Value = Vec<Vec<String>>> {
    prop::collection::vec(prop::collection::vec(field(), COLUMNS..=COLUMNS), 1..6)
}

fn check_text_cells(workbook: &Workbook, rows: &[Vec<String>], text: &TextColumns) {
    for (row, fields) in rows.iter().enumerate() {
        for (column, field) in fields.iter().enumerate() {
            if text.holds_field(column) && !field.is_empty() {
                assert_text(workbook, at(row as i64, column as i64), field);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn text_columns_are_read_and_saved_byte_for_byte(
        rows in grid(),
        mask in 0u8..(1 << COLUMNS),
    ) {
        let columns: Vec<u16> = (0..COLUMNS as u16)
            .filter(|column| (mask >> column) & 1 == 1)
            .collect();
        let text = chosen(&columns);
        let original = file_of(&rows);
        let dir = tempfile::tempdir().unwrap();
        let (path, workbook, csv) = opened_as_comma(dir.path(), &original, text.clone());
        check_text_cells(&workbook, &rows, &text);
        prop_assert_eq!(saved(&path, workbook, &csv), original);
    }

    #[test]
    fn keep_everything_as_text_reads_and_saves_every_field_byte_for_byte(rows in grid()) {
        let original = file_of(&rows);
        let dir = tempfile::tempdir().unwrap();
        let (path, workbook, csv) = opened_as_comma(dir.path(), &original, TextColumns::Everything);
        check_text_cells(&workbook, &rows, &TextColumns::Everything);
        prop_assert_eq!(saved(&path, workbook, &csv), original);
    }
}

fn reopened(path: &Path, options: CsvOptions) -> Workbook {
    csv_io::load_csv(path, Some(options)).unwrap().workbook
}

#[test]
fn deleting_a_column_before_the_text_columns_moves_the_choice_with_them() {
    let original = b"name,code,id\nAna,00123,9223372036854775807\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[1, 2]));
    workbook
        .delete_columns(SheetId(0), ColIdx::clamped(0), 1)
        .unwrap();
    let (bytes, options) = saved_as(&request(&path, &csv), workbook);
    assert_eq!(bytes, b"code,id\n00123,9223372036854775807\n");
    assert_eq!(options.text, chosen(&[0, 1]));
    let workbook = reopened(&path, options);
    assert_text(&workbook, at(1, 0), "00123");
    assert_text(&workbook, at(1, 1), "9223372036854775807");
}

#[test]
fn inserting_a_column_before_the_text_columns_moves_the_choice_with_them() {
    let original = b"name,code,id\nAna,00123,9223372036854775807\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[1, 2]));
    workbook
        .insert_columns(SheetId(0), ColIdx::clamped(0), 1)
        .unwrap();
    let (_, options) = saved_as(&request(&path, &csv), workbook);
    assert_eq!(options.text, chosen(&[2, 3]));
    let workbook = reopened(&path, options);
    assert_text(&workbook, at(1, 2), "00123");
    assert_text(&workbook, at(1, 3), "9223372036854775807");
}

#[test]
fn a_log_that_cannot_be_followed_gives_the_columns_a_fresh_open_would_choose() {
    let original = b"name,qty,code\nAna,5,00123\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, workbook, csv) = opened_with(dir.path(), original, chosen(&[2]));
    let mut asked = request(&path, &csv);
    asked.binding.log.lose(u64::MAX);
    asked.binding.accepted.moved_cells = true;
    let (_, options) = saved_as(&asked, workbook);
    assert!(options.text.holds_field(2) && !options.text.holds_field(1));
    assert_text(&reopened(&path, options), at(1, 2), "00123");
}

#[test]
fn moving_text_cells_keeps_them_text_whatever_they_look_like() {
    let original = b"a,b\n=1+1,00123\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, TextColumns::Everything);
    workbook
        .insert_rows(SheetId(0), RowIdx::clamped(1), 1)
        .unwrap();
    assert_text(&workbook, at(2, 0), "=1+1");
    assert_text(&workbook, at(2, 1), "00123");
    assert_eq!(saved(&path, workbook, &csv), b"a,b\n,\n=1+1,00123\n");
}

#[test]
fn a_file_opened_with_nothing_stored_has_its_ids_as_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ids.csv");
    std::fs::write(&path, b"name,code\nAna,00123\n").unwrap();
    let load = csv_io::load_csv(&path, None).unwrap();
    assert_text(&load.workbook, at(1, 1), "00123");
}

#[test]
fn sorting_text_cells_keeps_them_text_and_saves_verbatim() {
    let original = b"code,name\n00123,Bob\n=1+1,Ana\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, TextColumns::Everything);
    let range = Range::new(at_pos(1, 0), at_pos(2, 1));
    workbook
        .sort(SheetId(0), range, ColIdx::clamped(1), false)
        .unwrap();
    assert_text(&workbook, at(1, 0), "=1+1");
    assert_text(&workbook, at(2, 0), "00123");
    let mut asked = request(&path, &csv);
    asked.binding.accepted.moved_cells = true;
    let (bytes, _) = saved_as(&asked, workbook);
    assert_eq!(bytes, b"code,name\n=1+1,Ana\n00123,Bob\n");
}

#[test]
fn filling_down_text_cells_keeps_them_text() {
    let original = b"code\n00123\n=1+1\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, TextColumns::Everything);
    workbook
        .fill(SheetId(0), Range::single(at_pos(2, 0)), true)
        .unwrap();
    assert_text(&workbook, at(2, 0), "00123");
    let (bytes, _) = saved_as(&request(&path, &csv), workbook);
    assert_eq!(bytes, b"code\n00123\n00123\n");
}

#[test]
fn a_typed_number_does_not_take_a_column_of_ids_out_of_text_when_the_log_is_lost() {
    let original = b"name,code\nAna,00123\nLuis,0045\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[1]));
    workbook.set_input(SheetId(0), at(1, 1), "5").unwrap();
    let mut asked = request(&path, &csv);
    asked.binding.log.lose(u64::MAX);
    asked.binding.accepted.moved_cells = true;
    let (bytes, options) = saved_as(&asked, workbook);
    assert_eq!(bytes, b"name,code\nAna,5\nLuis,0045\n");
    assert!(options.text.holds_field(1) && !options.text.holds_field(0));
    assert_text(&reopened(&path, options), at(2, 1), "0045");
}

#[test]
fn booleans_and_errors_stay_what_they_are_when_the_log_is_lost() {
    let original = b"flag,err\nTRUE,#N/A\nFALSE,#N/A\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, workbook, csv) = opened_with(dir.path(), original, TextColumns::default());
    let kinds = |workbook: &Workbook| {
        [at(1, 0), at(2, 0), at(1, 1)].map(|pos| workbook.cell(SheetId(0), pos).kind)
    };
    let before = kinds(&workbook);
    let mut asked = request(&path, &csv);
    asked.binding.log.lose(u64::MAX);
    asked.binding.accepted.moved_cells = true;
    let (bytes, options) = saved_as(&asked, workbook);
    assert_eq!(bytes, original);
    assert!(options.text.is_empty());
    assert_eq!(kinds(&reopened(&path, options)), before);
}

#[test]
fn text_choice_survives_undo_of_row_insert() {
    let original = b"val;order\n=1+1;4\n08/10/2026;2\n'hello;1\n1,50;3\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[0]));
    workbook
        .insert_rows(SheetId(0), RowIdx::clamped(1), 1)
        .unwrap();
    workbook.undo().unwrap();
    let mut asked = request(&path, &csv);
    asked.binding.accepted.moved_cells = true;
    let (bytes, options) = saved_as(&asked, workbook);
    assert_eq!(bytes, original);
    assert_eq!(options.text, chosen(&[0]));
    let workbook = reopened(&path, options);
    assert_text(&workbook, at(1, 0), "=1+1");
    assert_text(&workbook, at(2, 0), "08/10/2026");
    assert_text(&workbook, at(3, 0), "'hello");
    assert_text(&workbook, at(4, 0), "1,50");
}

#[test]
fn text_choice_survives_undo_of_column_insert() {
    let original = b"val;order\n=1+1;4\n08/10/2026;2\n'hello;1\n1,50;3\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[0]));
    workbook
        .insert_columns(SheetId(0), ColIdx::clamped(0), 1)
        .unwrap();
    workbook.undo().unwrap();
    let mut asked = request(&path, &csv);
    asked.binding.accepted.moved_cells = true;
    let (bytes, options) = saved_as(&asked, workbook);
    assert_eq!(bytes, original);
    assert_eq!(options.text, chosen(&[0]));
    let workbook = reopened(&path, options);
    assert_text(&workbook, at(1, 0), "=1+1");
    assert_text(&workbook, at(2, 0), "08/10/2026");
    assert_text(&workbook, at(3, 0), "'hello");
    assert_text(&workbook, at(4, 0), "1,50");
}

#[test]
fn cutting_or_copying_cells_from_a_text_column_into_a_general_column_warns_of_lost_formatting() {
    let original = b"val;order\n=1+1;4\n08/10/2026;2\n'hello;1\n1,50;3\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[0]));
    let copied = workbook
        .copy(SheetId(0), Range::new(at_pos(0, 0), at_pos(4, 0)))
        .unwrap();
    workbook
        .paste(SheetId(0), at_pos(0, 2), &copied, true)
        .unwrap();
    assert_text(&workbook, at(1, 2), "=1+1");
    assert_text(&workbook, at(2, 2), "08/10/2026");
    assert_text(&workbook, at(3, 2), "'hello");
    assert_text(&workbook, at(4, 2), "1,50");
    let shared = RwLock::new(workbook);
    let mut asked = request(&path, &csv);
    asked.binding.accepted.moved_cells = true;
    let outcome = save_csv_file(&shared, &asked, &AtomicBool::new(false)).unwrap();
    assert!(matches!(outcome, CsvSave::WouldLose(found) if found.formatting && found.moved_cells));
    assert_eq!(std::fs::read(&path).unwrap(), original);

    asked.binding.accepted.formatting = true;
    let CsvSave::Written(_, options, ..) =
        save_csv_file(&shared, &asked, &AtomicBool::new(false)).unwrap()
    else {
        panic!("the save was not written");
    };
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b";order;val\n;4;=1+1\n;2;08/10/2026\n;1;'hello\n;3;1,50\n"
    );
    assert_eq!(options.text, chosen(&[0]));
    let mut workbook = reopened(&path, options);
    assert_eq!(workbook.cell(SheetId(0), at(1, 2)).number, Some(2.0));
    assert_eq!(workbook.cell(SheetId(0), at(2, 2)).number, Some(46_303.0));
    assert_text(&workbook, at(3, 2), "hello");
    assert_eq!(workbook.cell(SheetId(0), at(4, 2)).number, Some(1.5));
    workbook.set_input(SheetId(0), at(1, 0), "0008").unwrap();
    assert_text(&workbook, at(1, 0), "0008");

    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[0]));
    let copied = workbook
        .copy(SheetId(0), Range::new(at_pos(0, 0), at_pos(4, 0)))
        .unwrap();
    workbook
        .paste(SheetId(0), at_pos(0, 2), &copied, false)
        .unwrap();
    assert_text(&workbook, at(1, 2), "=1+1");
    assert_text(&workbook, at(2, 2), "08/10/2026");
    assert_text(&workbook, at(3, 2), "'hello");
    assert_text(&workbook, at(4, 2), "1,50");
    let shared = RwLock::new(workbook);
    let mut asked = request(&path, &csv);
    let outcome = save_csv_file(&shared, &asked, &AtomicBool::new(false)).unwrap();
    assert!(matches!(outcome, CsvSave::WouldLose(found) if found.formatting && !found.moved_cells));
    assert_eq!(std::fs::read(&path).unwrap(), original);

    asked.binding.accepted.formatting = true;
    let CsvSave::Written(_, options, ..) =
        save_csv_file(&shared, &asked, &AtomicBool::new(false)).unwrap()
    else {
        panic!("the save was not written");
    };
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"val;order;val\n=1+1;4;=1+1\n08/10/2026;2;08/10/2026\n'hello;1;'hello\n1,50;3;1,50\n"
    );
    assert_eq!(options.text, chosen(&[0]));
    let workbook = reopened(&path, options);
    assert_text(&workbook, at(1, 0), "=1+1");
    assert_text(&workbook, at(2, 0), "08/10/2026");
    assert_text(&workbook, at(3, 0), "'hello");
    assert_text(&workbook, at(4, 0), "1,50");
    assert_eq!(workbook.cell(SheetId(0), at(1, 2)).number, Some(2.0));
    assert_eq!(workbook.cell(SheetId(0), at(2, 2)).number, Some(46_303.0));
    assert_text(&workbook, at(3, 2), "hello");
    assert_eq!(workbook.cell(SheetId(0), at(4, 2)).number, Some(1.5));
}

#[test]
fn text_choice_survives_sort() {
    let original = b"val;order\n=1+1;4\n08/10/2026;2\n'hello;1\n1,50;3\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[0]));
    workbook
        .sort(
            SheetId(0),
            Range::new(at_pos(1, 0), at_pos(4, 1)),
            ColIdx::clamped(1),
            false,
        )
        .unwrap();
    let mut asked = request(&path, &csv);
    asked.binding.accepted.moved_cells = true;
    let (bytes, options) = saved_as(&asked, workbook);
    assert_eq!(
        bytes,
        b"val;order\n'hello;1\n08/10/2026;2\n1,50;3\n=1+1;4\n"
    );
    assert_eq!(options.text, chosen(&[0]));
    let workbook = reopened(&path, options);
    assert_text(&workbook, at(1, 0), "'hello");
    assert_text(&workbook, at(2, 0), "08/10/2026");
    assert_text(&workbook, at(3, 0), "1,50");
    assert_text(&workbook, at(4, 0), "=1+1");
}

#[test]
fn a_general_column_never_becomes_text_from_a_typed_quoted_value() {
    let original = b"qty,name\n5,Ana\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, TextColumns::default());
    workbook.set_input(SheetId(0), at(1, 0), "'00123").unwrap();
    let (bytes, options) = saved_as(&request(&path, &csv), workbook);
    assert_eq!(bytes, b"qty,name\n00123,Ana\n");
    assert!(options.text.is_empty());
}

#[test]
fn clear_formats_keeps_stored_strings_across_sort_fill_and_extend() {
    let original = b"code,order\n00123,2\n=1+1,1\n";
    let dir = tempfile::tempdir().unwrap();
    let (_, mut workbook, _) = opened_with(dir.path(), original, chosen(&[0]));
    workbook
        .clear_formats(SheetId(0), Range::new(at_pos(1, 0), at_pos(2, 0)))
        .unwrap();
    assert_eq!(workbook.cell(SheetId(0), at(1, 0)).style.num_fmt, "general");
    assert_eq!(workbook.cell(SheetId(0), at(2, 0)).style.num_fmt, "general");
    assert_text(&workbook, at(1, 0), "00123");
    assert_text(&workbook, at(2, 0), "=1+1");

    workbook
        .sort(
            SheetId(0),
            Range::new(at_pos(1, 0), at_pos(2, 1)),
            ColIdx::clamped(1),
            false,
        )
        .unwrap();
    assert_text(&workbook, at(1, 0), "=1+1");
    assert_text(&workbook, at(2, 0), "00123");

    workbook
        .fill(SheetId(0), Range::new(at_pos(1, 0), at_pos(3, 0)), true)
        .unwrap();
    assert_text(&workbook, at(2, 0), "=1+1");
    assert_text(&workbook, at(3, 0), "=1+1");

    let (_, mut workbook, _) = opened_with(dir.path(), b"code\n00123\n00124\n", chosen(&[0]));
    workbook
        .clear_formats(SheetId(0), Range::new(at_pos(1, 0), at_pos(2, 0)))
        .unwrap();
    workbook
        .extend(
            SheetId(0),
            Range::new(at_pos(1, 0), at_pos(2, 0)),
            Range::new(at_pos(1, 0), at_pos(4, 0)),
            FillMode::Auto,
        )
        .unwrap();
    assert_text(&workbook, at(3, 0), "00123");
    assert_text(&workbook, at(4, 0), "00124");

    workbook
        .clear_formats(SheetId(0), Range::single(at_pos(1, 0)))
        .unwrap();
    workbook
        .fill(SheetId(0), Range::new(at_pos(1, 0), at_pos(2, 0)), true)
        .unwrap();
    assert_text(&workbook, at(2, 0), "00123");
}

#[test]
fn fill_extend_and_copy_paste_in_a_text_column_do_not_warn_of_lost_formatting() {
    let original = b"code,qty\n00123,5\n=1+1,6\n";

    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[0]));
    workbook
        .fill(SheetId(0), Range::single(at_pos(2, 0)), true)
        .unwrap();
    let (bytes, options) = saved_as(&request(&path, &csv), workbook);
    assert_eq!(bytes, b"code,qty\n00123,5\n00123,6\n");
    assert_eq!(options.text, chosen(&[0]));

    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[0]));
    workbook
        .extend(
            SheetId(0),
            Range::single(at_pos(1, 0)),
            Range::new(at_pos(1, 0), at_pos(3, 0)),
            FillMode::Auto,
        )
        .unwrap();
    let (bytes, options) = saved_as(&request(&path, &csv), workbook);
    assert_eq!(bytes, b"code,qty\n00123,5\n00124,6\n00125,\n");
    assert_eq!(options.text, chosen(&[0]));

    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[0]));
    let copied = workbook
        .copy(SheetId(0), Range::single(at_pos(1, 0)))
        .unwrap();
    workbook
        .paste(SheetId(0), at_pos(3, 0), &copied, false)
        .unwrap();
    let (bytes, options) = saved_as(&request(&path, &csv), workbook);
    assert_eq!(bytes, b"code,qty\n00123,5\n=1+1,6\n00123,\n");
    assert_eq!(options.text, chosen(&[0]));
}

#[test]
fn general_column_fields_starting_with_an_apostrophe_save_unchanged() {
    let original = b"name\n'90s\n'\n''x\n' \n";
    let dir = tempfile::tempdir().unwrap();
    let (path, workbook, csv) = opened_with(dir.path(), original, TextColumns::default());
    assert_eq!(saved(&path, workbook, &csv), original);
}

#[test]
fn a_text_column_keeps_its_choice_across_row_and_cell_edits() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) =
        opened_with(dir.path(), b"name,code\nAna,00123\n", chosen(&[1]));
    workbook.set_input(SheetId(0), at(2, 0), "Luis").unwrap();
    workbook.set_input(SheetId(0), at(2, 1), "0008").unwrap();
    assert_text(&workbook, at(2, 1), "0008");
    let (bytes, options) = saved_as(&request(&path, &csv), workbook);
    assert_eq!(bytes, b"name,code\nAna,00123\nLuis,0008\n");
    assert_eq!(options.text, chosen(&[1]));

    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) =
        opened_with(dir.path(), b"name,code\nAna,00123\n", chosen(&[1]));
    workbook
        .insert_rows(SheetId(0), RowIdx::clamped(1), 1)
        .unwrap();
    workbook.set_input(SheetId(0), at(1, 1), "0099").unwrap();
    assert_text(&workbook, at(1, 1), "0099");
    let (bytes, options) = saved_as(&request(&path, &csv), workbook);
    assert_eq!(bytes, b"name,code\n,0099\nAna,00123\n");
    assert_eq!(options.text, chosen(&[1]));

    let dir = tempfile::tempdir().unwrap();
    let ragged = b"name,code\nAna,00123\nLuis\n";
    let (path, workbook, csv) = opened_with(dir.path(), ragged, chosen(&[1]));
    let (bytes, options) = saved_as(&request(&path, &csv), workbook);
    assert_eq!(bytes, ragged);
    assert_eq!(options.text, chosen(&[1]));

    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(
        dir.path(),
        b"name,code\nAna,00123\nLuis,0045\n",
        chosen(&[1]),
    );
    let copied = workbook
        .copy(SheetId(0), Range::single(at_pos(1, 0)))
        .unwrap();
    workbook
        .paste(SheetId(0), at_pos(1, 1), &copied, false)
        .unwrap();
    let (bytes, options) = saved_as(&request(&path, &csv), workbook);
    assert_eq!(bytes, b"name,code\nAna,Ana\nLuis,0045\n");
    assert_eq!(options.text, chosen(&[1]));

    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) =
        opened_with(dir.path(), b"name,code\nAna,00123\n", chosen(&[1]));
    workbook
        .set_input(SheetId(0), at(2, 1), "08/10/2026")
        .unwrap();
    assert_text(&workbook, at(2, 1), "08/10/2026");
    let (bytes, options) = saved_as(&request(&path, &csv), workbook);
    assert_eq!(bytes, b"name,code\nAna,00123\n,08/10/2026\n");
    assert_eq!(options.text, chosen(&[1]));

    let dir = tempfile::tempdir().unwrap();
    let original = b"name,code\nAna,00123\nLuis,0045\n";
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[1]));
    workbook
        .clear_formats(SheetId(0), Range::single(at_pos(1, 1)))
        .unwrap();
    let mut asked = request(&path, &csv);
    asked.binding.accepted.number_formats = true;
    asked.binding.accepted.formatting = true;
    let (bytes, options) = saved_as(&asked, workbook);
    assert_eq!(bytes, original);
    assert_eq!(options.text, chosen(&[1]));
}

#[test]
fn a_columns_text_state_changes_only_through_whole_column_formats() {
    let original = b"name,code\nAna,00123\n";

    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[1]));
    workbook.clear_formats(SheetId(0), whole_column(1)).unwrap();
    let mut asked = request(&path, &csv);
    asked.binding.accepted.number_formats = true;
    asked.binding.accepted.formatting = true;
    let (_, options) = saved_as(&asked, workbook);
    assert!(options.text.is_empty());

    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[1]));
    workbook
        .set_number_format(SheetId(0), whole_column(1), "0.00")
        .unwrap();
    let mut asked = request(&path, &csv);
    asked.binding.accepted.number_formats = true;
    let (_, options) = saved_as(&asked, workbook);
    assert!(options.text.is_empty());

    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[1]));
    workbook
        .set_number_format(SheetId(0), whole_column(0), "@")
        .unwrap();
    workbook.set_input(SheetId(0), at(2, 0), "0008").unwrap();
    assert_text(&workbook, at(2, 0), "0008");
    let mut asked = request(&path, &csv);
    asked.binding.accepted.number_formats = true;
    let (bytes, options) = saved_as(&asked, workbook);
    assert_eq!(bytes, b"name,code\nAna,00123\n0008,\n");
    assert_eq!(options.text, chosen(&[0, 1]));
}

#[test]
fn number_cells_under_text_format_still_use_the_number_path_at_save() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), b"id\n1\n", TextColumns::default());
    workbook
        .set_input(SheetId(0), at(1, 0), "12345678901234568")
        .unwrap();
    assert_eq!(workbook.cell(SheetId(0), at(1, 0)).kind, ValueKind::Number);
    workbook
        .set_number_format(SheetId(0), Range::single(at_pos(1, 0)), "@")
        .unwrap();
    let mut asked = request(&path, &csv);
    asked.binding.accepted.number_formats = true;
    asked.binding.accepted.formatting = true;
    let (bytes, _) = saved_as(&asked, workbook);
    assert_eq!(bytes, b"id\n12345678901234568\n");

    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), b"id\n001\n", chosen(&[0]));
    workbook
        .set_input(SheetId(0), at(2, 0), "12345678901234567")
        .unwrap();
    assert_text(&workbook, at(2, 0), "12345678901234567");
    assert_eq!(
        saved(&path, workbook, &csv),
        b"id\n001\n12345678901234567\n"
    );

    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) =
        opened_with(dir.path(), b"price;qty\n1,5;2\n", TextColumns::default());
    workbook.set_input(SheetId(0), at(1, 0), "3.25").unwrap();
    assert_eq!(workbook.cell(SheetId(0), at(1, 0)).kind, ValueKind::Number);
    workbook
        .set_number_format(SheetId(0), Range::single(at_pos(1, 0)), "@")
        .unwrap();
    let mut asked = request(&path, &csv);
    asked.binding.accepted.number_formats = true;
    asked.binding.accepted.formatting = true;
    let (bytes, _) = saved_as(&asked, workbook);
    assert_eq!(bytes, b"price;qty\n3,25;2\n");
}

#[test]
fn literal_text_saves_verbatim_and_formula_results_are_neutralized() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), b"code;note\n00123;ok\n", chosen(&[0]));
    workbook
        .set_input(SheetId(0), at(2, 0), "=HYPERLINK(\"http://example.com\")")
        .unwrap();
    workbook.set_input(SheetId(0), at(3, 0), "@maria").unwrap();
    workbook
        .set_input(SheetId(0), at(4, 0), "+54 11 5555-1234")
        .unwrap();
    workbook.set_input(SheetId(0), at(5, 0), "\tcmd").unwrap();
    workbook.set_input(SheetId(0), at(6, 0), "-Perez").unwrap();
    let copied = workbook
        .copy(SheetId(0), Range::single(at_pos(2, 0)))
        .unwrap();
    workbook
        .paste(SheetId(0), at_pos(1, 0), &copied, false)
        .unwrap();
    let bytes = saved(&path, workbook, &csv);
    let rows = zenkai_formats::parse_csv(&bytes, Some(Delimiter::Semicolon))
        .unwrap()
        .rows;
    assert_eq!(rows[1][0], "=HYPERLINK(\"http://example.com\")");
    assert_eq!(rows[2][0], "=HYPERLINK(\"http://example.com\")");
    assert_eq!(rows[3][0], "@maria");
    assert_eq!(rows[4][0], "+54 11 5555-1234");
    assert_eq!(rows[5][0], "\tcmd");
    assert_eq!(rows[6][0], "-Perez");

    let dir = tempfile::tempdir().unwrap();
    let original = b"code\n\"=HYPERLINK(\"\"http://example.com\"\")\"\n00123\n";
    let (path, mut workbook, csv) = opened_with(dir.path(), original, chosen(&[0]));
    workbook
        .fill(SheetId(0), Range::single(at_pos(2, 0)), true)
        .unwrap();
    let bytes = saved(&path, workbook, &csv);
    let rows = zenkai_formats::parse_csv(&bytes, Some(Delimiter::Comma))
        .unwrap()
        .rows;
    assert_eq!(rows[1][0], "=HYPERLINK(\"http://example.com\")");
    assert_eq!(rows[2][0], "=HYPERLINK(\"http://example.com\")");

    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), b"a;b\n1;2\n", TextColumns::default());
    workbook
        .set_input(SheetId(0), at(1, 0), "'=HYPERLINK(\"http://example.com\")")
        .unwrap();
    workbook.set_input(SheetId(0), at(2, 0), "'@maria").unwrap();
    workbook
        .set_input(SheetId(0), at(3, 0), "'+54 11 5555-1234")
        .unwrap();
    workbook.set_input(SheetId(0), at(4, 0), "'-Perez").unwrap();
    workbook.set_input(SheetId(0), at(5, 0), "'\tcmd").unwrap();
    let bytes = saved(&path, workbook, &csv);
    let rows = zenkai_formats::parse_csv(&bytes, Some(Delimiter::Semicolon))
        .unwrap()
        .rows;
    assert_eq!(rows[1][0], "=HYPERLINK(\"http://example.com\")");
    assert_eq!(rows[2][0], "@maria");
    assert_eq!(rows[3][0], "+54 11 5555-1234");
    assert_eq!(rows[4][0], "-Perez");
    assert_eq!(rows[5][0], "\tcmd");

    let dir = tempfile::tempdir().unwrap();
    let (path, mut workbook, csv) = opened_with(dir.path(), b"a;b\n1;2\n", TextColumns::default());
    workbook
        .set_input(
            SheetId(0),
            at(1, 0),
            "=\"=HYPERLINK(\"\"http://example.com\"\")\"",
        )
        .unwrap();
    workbook
        .set_input(SheetId(0), at(2, 0), "=\"@SUM(1,2)\"")
        .unwrap();
    workbook
        .set_input(SheetId(0), at(3, 0), "=\"+cmd\"")
        .unwrap();
    workbook
        .set_input(SheetId(0), at(4, 0), "=\"-cmd\"")
        .unwrap();
    workbook
        .set_input(SheetId(0), at(5, 0), "=CHAR(9)&\"cmd\"")
        .unwrap();
    let mut asked = request(&path, &csv);
    asked.binding.accepted.formulas = true;
    let (bytes, _) = saved_as(&asked, workbook);
    let rows = zenkai_formats::parse_csv(&bytes, Some(Delimiter::Semicolon))
        .unwrap()
        .rows;
    assert_eq!(rows[1][0], "'=HYPERLINK(\"http://example.com\")");
    assert_eq!(rows[2][0], "'@SUM(1,2)");
    assert_eq!(rows[3][0], "'+cmd");
    assert_eq!(rows[4][0], "'-cmd");
    assert_eq!(rows[5][0], "'\tcmd");
}

#[test]
fn a_formula_looking_field_beside_a_text_column_saves_unchanged() {
    let original = b",,,\n,0,,=b2 0\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, workbook, csv) = opened_as_comma(dir.path(), original, chosen(&[1]));
    assert_eq!(saved(&path, workbook, &csv), original);

    let original = b"id,total\n0042,=a2\n";
    let dir = tempfile::tempdir().unwrap();
    let (path, workbook, csv) = opened_as_comma(dir.path(), original, chosen(&[0]));
    assert_eq!(saved(&path, workbook, &csv), original);
}
