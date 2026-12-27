// Spec: conditional formats and data validations follow the sheets they read, as in Excel 2021:
// a rename gives them the new name, quoted when it needs it, and a deletion turns the
// reference into #REF!, on every save, with undo and redo giving back exactly what there was.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use proptest::prelude::*;
use rust_xlsxwriter::{ConditionalFormatFormula, Format, Formula, Workbook as Source};
use zenkai_engine::{
    Engine, EngineError, SaveTarget, Unsupported, Workbook, XlsxReader, open_xlsx, open_xlsx_with,
    save_xlsx, scan_unsupported,
};
use zenkai_types::{CellPos, RowIdx, SheetId};

const READER: SheetId = SheetId(0);
const DATA: SheetId = SheetId(1);
const READER_PART: &str = "xl/worksheets/sheet1.xml";

const RULES: [&str; 3] = [
    "@!$A$1>0",
    "'Data 2'!$A$1>0",
    "AND($A$1=\"Data!$A$1\",@!$A$2>0)",
];

// The `@` stands for the sheet the tests rename.
const VALIDATIONS: &str = concat!(
    r#"<dataValidations count="4">"#,
    r#"<dataValidation type="list" allowBlank="1" sqref="C1"><formula1>@!$A$1:$A$3</formula1></dataValidation>"#,
    r#"<dataValidation type="whole" sqref="C2"><formula1>@!$A$1</formula1><formula2>MAX(@!$A$2,'Data 2'!$A$1)</formula2></dataValidation>"#,
    r#"<dataValidation type="custom" sqref="C3"><formula1>AND(@!$A$1&lt;&gt;"Data!$A$1",C3&gt;0)</formula1></dataValidation>"#,
    r#"<dataValidation type="list" sqref="C4"><formula1>"Data!A1,no"</formula1></dataValidation>"#,
    r#"</dataValidations>"#
);

// Where Excel keeps a validation that reads another sheet.
const EXTENDED: &str = concat!(
    r#"<extLst><ext uri="{CCE6A557-97BC-4b89-ADB6-D9C93CAAB3DF}" "#,
    r#"xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main">"#,
    r#"<x14:dataValidations count="1" xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main">"#,
    r#"<x14:dataValidation type="list" allowBlank="1" xr:uid="{00000000-0002-0000-0000-000000000000}" "#,
    r#"xmlns:xr="http://schemas.microsoft.com/office/spreadsheetml/2014/revision">"#,
    r#"<x14:formula1><xm:f>@!$A$1:$A$3</xm:f></x14:formula1><xm:sqref>D1:D9 F2</xm:sqref>"#,
    r#"</x14:dataValidation></x14:dataValidations></ext></extLst>"#
);

const OWN: [&str; 5] = [
    "@!$A$1:$A$3",
    "@!$A$1",
    "MAX(@!$A$2,'Data 2'!$A$1)",
    "AND(@!$A$1<>\"Data!$A$1\",C3>0)",
    "\"Data!A1,no\"",
];

fn reading(formulas: &[&str], sheet: &str) -> Vec<String> {
    formulas.iter().map(|f| f.replace('@', sheet)).collect()
}

fn lost(formulas: &[&str]) -> Vec<String> {
    formulas
        .iter()
        .map(|formula| {
            ["@!$A$1:$A$3", "@!$A$1", "@!$A$2"]
                .iter()
                .fold(formula.to_string(), |text, cells| {
                    text.replace(cells, "#REF!")
                })
        })
        .collect()
}

fn part(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn replace_part(path: &Path, name: &str, edit: impl Fn(&str) -> String) {
    let bytes = std::fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut content = Vec::new();
        entry.read_to_end(&mut content).unwrap();
        if entry.name() == name {
            content = edit(std::str::from_utf8(&content).unwrap()).into_bytes();
        }
        writer
            .start_file(entry.name(), zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(&content).unwrap();
    }
    std::fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
}

fn source(dir: &Path, extended: &str) -> PathBuf {
    let path = dir.join("book.xlsx");
    let mut source = Source::new();
    let reader = source.add_worksheet().set_name("Reader").unwrap();
    reader.write_number(0, 0, 1).unwrap();
    for rule in reading(&RULES, "Data") {
        let rule = ConditionalFormatFormula::new()
            .set_rule(Formula::new(rule))
            .set_format(Format::new().set_bold());
        reader.add_conditional_format(0, 1, 2, 1, &rule).unwrap();
    }
    for name in ["Data", "Data 2"] {
        let sheet = source.add_worksheet().set_name(name).unwrap();
        for row in 0..3 {
            sheet.write_number(row, 0, row + 1).unwrap();
        }
    }
    source.save(&path).unwrap();
    let own = VALIDATIONS.replace('@', "Data");
    let extended = extended.replace('@', "Data");
    replace_part(&path, READER_PART, |sheet| {
        assert!(sheet.contains("<pageMargins"), "{sheet}");
        sheet
            .replacen("<pageMargins", &format!("{own}<pageMargins"), 1)
            .replacen("</worksheet>", &format!("{extended}</worksheet>"), 1)
    });
    path
}

fn own_text<'a>(node: roxmltree::Node<'a, '_>) -> Option<&'a str> {
    node.is_text().then(|| node.text()).flatten()
}

// In file order, and read the same from the sheet and from its extension list.
fn formulas_in(xml: &str, container: &str, names: &[&str]) -> Vec<String> {
    let document = roxmltree::Document::parse(xml).unwrap();
    document
        .descendants()
        .filter(|node| names.contains(&node.tag_name().name()))
        .filter(|node| node.ancestors().any(|above| above.has_tag_name(container)))
        .map(|node| node.descendants().filter_map(own_text).collect())
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
struct Written {
    rules: Vec<String>,
    validations: Vec<String>,
}

impl Written {
    fn in_file(path: &Path) -> Written {
        Written::in_sheet(path, READER_PART)
    }

    fn in_sheet(path: &Path, sheet: &str) -> Written {
        let xml = part(path, sheet);
        let mut rules = formulas_in(&xml, "conditionalFormatting", &["formula"]);
        rules.sort();
        Written {
            rules,
            validations: formulas_in(&xml, "dataValidations", &["formula1", "formula2"]),
        }
    }

    fn of(book: &Workbook) -> Written {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("copy.xlsx");
        assert_eq!(save(book, &path, SaveTarget::Copy), []);
        Written::in_file(&path)
    }

    fn expected(rules: Vec<String>, validations: Vec<String>) -> Written {
        let mut rules = rules;
        rules.sort();
        Written { rules, validations }
    }

    fn naming(sheet: &str) -> Written {
        Written::expected(reading(&RULES, sheet), reading(&OWN, sheet))
    }

    fn lost() -> Written {
        Written::expected(lost(&RULES), lost(&OWN))
    }
}

// Returns what the save says it drops.
fn save(book: &Workbook, path: &Path, target: SaveTarget) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, target).unwrap();
    let dropped = snapshot.dropped().to_vec();
    let kept = snapshot.kept().to_vec();
    save_xlsx(snapshot).unwrap();
    assert_eq!(
        kept,
        scan_unsupported(&std::fs::read(path).unwrap()).unwrap()
    );
    dropped
}

#[test]
fn a_rename_reaches_the_rules_and_validations_of_the_saved_file() {
    for (name, written) in [
        ("Sales", "Sales"),
        ("New data", "'New data'"),
        ("R&D", "'R&D'"),
        ("It's", "'It''s'"),
        ("hey!", "'hey!'"),
        ("a'!b", "'a''!b'"),
        ("data", "data"),
    ] {
        for target in [SaveTarget::Document, SaveTarget::Copy] {
            let dir = tempfile::tempdir().unwrap();
            let path = source(dir.path(), "");
            let mut book = open_xlsx(&path).unwrap().workbook;
            book.rename_sheet(DATA, name).unwrap();
            let saved = match target {
                SaveTarget::Document => path,
                SaveTarget::Copy => dir.path().join("copy.xlsx"),
            };
            assert_eq!(save(&book, &saved, target), [], "{name}");
            assert_eq!(Written::in_file(&saved), Written::naming(written), "{name}");
            for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
                let mut again = open_xlsx_with(&saved, reader).unwrap().workbook;
                again.rename_sheet(DATA, "Last").unwrap();
                let copy = dir.path().join("again.xlsx");
                save_xlsx(again.save_snapshot(&copy, SaveTarget::Copy).unwrap()).unwrap();
                assert_eq!(Written::in_file(&copy), Written::naming("Last"), "{name}");
            }
        }
    }
}

#[test]
fn renames_and_a_deletion_are_undone_and_redone_one_by_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), "");
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.rename_sheet(DATA, "R&D").unwrap();
    assert_eq!(Written::of(&book), Written::naming("'R&D'"));
    book.rename_sheet(DATA, "Sales").unwrap();
    assert_eq!(Written::of(&book), Written::naming("Sales"));
    book.delete_sheet(DATA).unwrap();
    assert_eq!(Written::of(&book), Written::lost());
    for _ in 0..2 {
        for sheet in ["Sales", "'R&D'", "Data"] {
            book.undo().unwrap();
            assert_eq!(Written::of(&book), Written::naming(sheet));
        }
        for sheet in ["'R&D'", "Sales"] {
            book.redo().unwrap();
            assert_eq!(Written::of(&book), Written::naming(sheet));
        }
        book.redo().unwrap();
        assert_eq!(Written::of(&book), Written::lost());
    }
}

#[test]
fn a_later_save_and_an_undone_rename_keep_the_file_right() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), "");
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.rename_sheet(DATA, "New data").unwrap();
    assert_eq!(save(&book, &path, SaveTarget::Document), []);
    for (sheet, cell) in [(DATA, "B1"), (READER, "A2")] {
        book.set_input(sheet, CellPos::parse_a1(cell).unwrap(), "5")
            .unwrap();
        assert_eq!(save(&book, &path, SaveTarget::Document), []);
        assert_eq!(Written::in_file(&path), Written::naming("'New data'"));
    }
    for _ in 0..3 {
        book.undo().unwrap();
    }
    assert_eq!(save(&book, &path, SaveTarget::Document), []);
    assert_eq!(Written::in_file(&path), Written::naming("Data"));
}

#[test]
fn an_edit_after_an_undone_rename_forgets_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), "");
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.rename_sheet(DATA, "Sales").unwrap();
    book.undo().unwrap();
    let cell = CellPos::parse_a1("A5").unwrap();
    book.set_input(READER, cell, "5").unwrap();
    book.undo().unwrap();
    book.redo().unwrap();
    assert_eq!(Written::of(&book), Written::naming("Data"));
}

// A move drops the validations that may read other cells, and undoing it brings them back
// as the rename left them.
#[test]
fn a_rename_and_a_row_move_are_undone_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), "");
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.rename_sheet(DATA, "Sales").unwrap();
    book.insert_rows(DATA, RowIdx::clamped(9), 1).unwrap();
    let copy = dir.path().join("moved.xlsx");
    let dropped = save(&book, &copy, SaveTarget::Copy);
    assert_eq!(dropped, [Unsupported::DataValidation]);
    book.undo().unwrap();
    assert_eq!(Written::of(&book), Written::naming("Sales"));
    book.undo().unwrap();
    assert_eq!(Written::of(&book), Written::naming("Data"));
}

#[test]
fn validations_excel_keeps_in_the_extension_list_follow_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), EXTENDED);
    let validations = |sheet: &str| {
        let mut texts = reading(&OWN, sheet);
        texts.push(format!("{sheet}!$A$1:$A$3"));
        texts
    };
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.rename_sheet(DATA, "R&D").unwrap();
        let copy = dir.path().join("copy.xlsx");
        save_xlsx(book.save_snapshot(&copy, SaveTarget::Copy).unwrap()).unwrap();
        assert_eq!(Written::in_file(&copy).validations, validations("'R&D'"));
        let sheet = part(&copy, READER_PART);
        assert!(
            sheet.contains(r#"<dataValidation type="list" allowBlank="1" sqref="D1:D9 F2">"#),
            "{sheet}"
        );
        assert!(sheet.contains(r#"<dataValidations count="5">"#), "{sheet}");
    }
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.rename_sheet(DATA, "R&D").unwrap();
    assert_eq!(Written::of(&book).validations, validations("'R&D'"));
    book.delete_sheet(DATA).unwrap();
    let mut texts = lost(&OWN);
    texts.push("#REF!".to_string());
    assert_eq!(Written::of(&book).validations, texts);
    book.undo().unwrap();
    book.undo().unwrap();
    assert_eq!(Written::of(&book).validations, validations("Data"));
}

// What the copy reads of the sheet it was made from is its own, as in Excel, and the rest is
// what the first sheet reads.
fn assert_copied(book: &Workbook, part_name: &str, copy: &str, data: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.xlsx");
    assert_eq!(save(book, &path, SaveTarget::Copy), []);
    let xml = part(&path, part_name);
    let mut texts = reading(&OWN, data);
    texts.push(format!("{copy}!$A$1:$A$3"));
    assert_eq!(
        formulas_in(&xml, "dataValidations", &["formula1", "formula2"]),
        texts
    );
}

fn source_naming_itself(dir: &Path) -> PathBuf {
    source(dir, &EXTENDED.replace("@!", "Reader!"))
}

#[test]
fn a_copy_of_a_sheet_takes_its_validations_along() {
    let dir = tempfile::tempdir().unwrap();
    let path = source_naming_itself(dir.path());
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.duplicate_sheet(READER).unwrap();
    let copy_part = "xl/worksheets/sheet4.xml";
    for _ in 0..2 {
        assert_eq!(book.sheets()[1].name, "Reader (1)");
        assert_copied(&book, copy_part, "'Reader (1)'", "Data");
        assert_copied(&book, READER_PART, "Reader", "Data");
        book.undo().unwrap();
        assert_copied(&book, READER_PART, "Reader", "Data");
        book.redo().unwrap();
    }
    let data = book.sheets()[2].id;
    book.rename_sheet(data, "Sales").unwrap();
    assert_copied(&book, copy_part, "'Reader (1)'", "Sales");
    book.rename_sheet(SheetId(1), "Copy").unwrap();
    assert_copied(&book, copy_part, "Copy", "Sales");
    book.delete_sheet(READER).unwrap();
    assert_copied(&book, copy_part, "Copy", "Sales");
    assert_eq!(save(&book, &path, SaveTarget::Document), []);
    for _ in 0..4 {
        book.undo().unwrap();
    }
    assert_copied(&book, READER_PART, "Reader", "Data");
    // The next sheet takes the identity the copy had, and none of its validations.
    let added = book.add_sheet().unwrap();
    book.move_sheet(added, 1).unwrap();
    let copy = dir.path().join("added.xlsx");
    save(&book, &copy, SaveTarget::Copy);
    assert!(!part(&copy, "xl/worksheets/sheet2.xml").contains("dataValidation"));
}

// A sheet added once the copy is undone takes the identity the file has for the copy.
#[test]
fn an_undone_copy_leaves_no_warning_about_its_validations() {
    let dir = tempfile::tempdir().unwrap();
    let whole = dir.path().join("whole.xlsm");
    let saved_with_a_copy = || {
        let path = source_naming_itself(dir.path());
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.duplicate_sheet(READER).unwrap();
        assert_eq!(save(&book, &path, SaveTarget::Document), []);
        book
    };
    let copied = dir.path().join("copied.xlsx");
    for path in [&whole, &copied] {
        let mut book = saved_with_a_copy();
        book.undo().unwrap();
        book.add_sheet().unwrap();
        assert_eq!(save(&book, path, SaveTarget::Copy), []);
        assert_eq!(sheets_with_validations(path), 1);
        assert_eq!(
            save(
                &open_xlsx(path).unwrap().workbook,
                path,
                SaveTarget::Document
            ),
            []
        );

        let mut book = saved_with_a_copy();
        book.undo().unwrap();
        book.duplicate_sheet(DATA).unwrap();
        assert_eq!(save(&book, path, SaveTarget::Copy), []);
        let names = |book: &Workbook| -> Vec<String> {
            book.sheets().into_iter().map(|sheet| sheet.name).collect()
        };
        assert_eq!(names(&open_xlsx(path).unwrap().workbook), names(&book));
        assert!(part(path, READER_PART).contains("dataValidation"));
        assert_eq!(sheets_with_validations(path), 1);

        // Those of a copy that stays are still told when they are lost.
        let mut book = saved_with_a_copy();
        let data = book.sheets()[2].id;
        book.insert_rows(data, RowIdx::clamped(9), 1).unwrap();
        book.delete_sheet(READER).unwrap();
        let lost = [Unsupported::DataValidation];
        assert_eq!(save(&book, path, SaveTarget::Copy), lost);
    }
}

fn sheets_with_validations(path: &Path) -> usize {
    let archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let sheets = archive
        .file_names()
        .filter(|name| name.starts_with("xl/worksheets/sheet"));
    sheets
        .filter(|name| part(path, name).contains("dataValidation"))
        .count()
}

#[test]
fn a_copy_keeps_the_print_settings_of_its_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), "");
    replace_part(&path, READER_PART, |sheet| {
        let setup = r#"<pageSetup paperSize="9" orientation="landscape"/></worksheet>"#;
        sheet.replacen("</worksheet>", setup, 1)
    });
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.duplicate_sheet(READER).unwrap();
    assert_eq!(save(&book, &path, SaveTarget::Document), []);
    let copy = part(&path, "xl/worksheets/sheet4.xml");
    assert!(copy.contains(r#"orientation="landscape""#), "{copy}");
}

const UNREADABLE: &str = concat!(
    r#"<extLst><ext uri="{CCE6A557-97BC-4b89-ADB6-D9C93CAAB3DF}" "#,
    r#"xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main">"#,
    r#"<x14:dataValidations count="1"><x14:dataValidation/></x14:dataValidations></ext></extLst>"#
);

// The fallback reader leaves no file to copy from, so every save writes all of it.
#[test]
fn a_book_with_no_file_to_copy_from_warns_only_about_what_it_loses() {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("copy.xlsx");
    let lost = [Unsupported::DataValidation];
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let path = source(dir.path(), "");
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.rename_sheet(DATA, "Sales").unwrap();
        assert_eq!(save(&book, &copy, SaveTarget::Copy), []);
        assert_eq!(Written::in_file(&copy), Written::naming("Sales"));
        book.insert_rows(DATA, RowIdx::clamped(9), 1).unwrap();
        assert_eq!(save(&book, &copy, SaveTarget::Copy), lost);
        book.undo().unwrap();
        assert_eq!(save(&book, &copy, SaveTarget::Copy), []);
        assert_eq!(save(&book, &path, SaveTarget::Document), []);

        let path = source(dir.path(), UNREADABLE);
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.rename_sheet(DATA, "Sales").unwrap();
        assert_eq!(save(&book, &copy, SaveTarget::Copy), lost);
        book.duplicate_sheet(READER).unwrap();
        book.delete_sheet(READER).unwrap();
        assert_eq!(save(&book, &copy, SaveTarget::Copy), lost);
        book.delete_sheet(READER).unwrap();
        assert_eq!(save(&book, &copy, SaveTarget::Copy), []);
    }
}

// Read as one text, whatever the file cuts it with.
#[test]
fn a_formula_cut_by_a_comment_follows_the_rename() {
    let dir = tempfile::tempdir().unwrap();
    for cut in ["1<!-- -->+Data!$A$1", "1<![CDATA[+Data!$A$1]]>"] {
        let path = source(dir.path(), "");
        replace_part(&path, READER_PART, |sheet| {
            let list = VALIDATIONS.replace('@', "Data");
            let only = format!(
                r#"<dataValidations count="1"><dataValidation sqref="C1"><formula1>{cut}</formula1></dataValidation></dataValidations>"#
            );
            assert!(sheet.contains(&list));
            sheet.replacen(&list, &only, 1)
        });
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.rename_sheet(DATA, "Sales").unwrap();
        // The parts of the file are copied only when every reference in them reads for sure.
        let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
        let refused = save_xlsx(snapshot);
        assert!(
            matches!(refused, Err(EngineError::SheetListNotCopied { .. })),
            "{refused:?}"
        );
        assert_eq!(Written::of(&book).validations, ["1+Sales!$A$1"], "{cut}");
    }
}

// The validations of a deleted sheet go with it, as its cells do, so nothing is lost.
#[test]
fn deleting_the_sheet_that_holds_the_validations_warns_about_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), "");
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.delete_sheet(READER).unwrap();
    assert_eq!(
        save(&book, &dir.path().join("copy.xlsx"), SaveTarget::Copy),
        []
    );
    book.add_sheet().unwrap();
    assert_eq!(save(&book, &path, SaveTarget::Document), []);
}

const NAMES: [&str; 6] = ["Data", "Data 2", "R&D", "It's", "a'!b", "Sales"];

#[derive(Clone, Debug)]
enum Op {
    Rename(usize, &'static str),
    Delete(usize),
    Duplicate(usize),
    Move(usize, u32),
    Add,
    InsertRow(usize),
    Undo,
    Redo,
    Save,
}

fn op() -> impl Strategy<Value = Op> {
    let sheet = 1usize..4;
    prop_oneof![
        5 => (sheet.clone(), prop::sample::select(NAMES.to_vec()))
            .prop_map(|(sheet, name)| Op::Rename(sheet, name)),
        2 => sheet.clone().prop_map(Op::Delete),
        2 => (0usize..4).prop_map(Op::Duplicate),
        1 => (sheet.clone(), 1u32..4).prop_map(|(sheet, to)| Op::Move(sheet, to)),
        1 => Just(Op::Add),
        1 => sheet.prop_map(Op::InsertRow),
        4 => Just(Op::Undo),
        3 => Just(Op::Redo),
        1 => Just(Op::Save),
    ]
}

// `None` when the sheet is not there or the edit is refused.
fn edited(book: &mut Workbook, op: &Op) -> Option<()> {
    let at = |index: &usize| book.sheets().get(*index).map(|sheet| sheet.id);
    match op {
        Op::Rename(index, name) => {
            let sheet = at(index)?;
            book.rename_sheet(sheet, name).ok()
        }
        Op::Delete(index) => {
            let sheet = at(index)?;
            book.delete_sheet(sheet).ok()
        }
        Op::Duplicate(index) => {
            let sheet = at(index)?;
            book.duplicate_sheet(sheet).ok()
        }
        Op::Move(index, to) => {
            let sheet = at(index)?;
            book.move_sheet(sheet, *to).ok()
        }
        Op::Add => book.add_sheet().ok().map(|_| ()),
        Op::InsertRow(index) => {
            let sheet = at(index)?;
            book.insert_rows(sheet, RowIdx::clamped(9), 1).ok()
        }
        Op::Undo | Op::Redo | Op::Save => None,
    }
}

fn written(book: &Workbook) -> Vec<Written> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.xlsx");
    save(book, &path, SaveTarget::Copy);
    in_every_sheet(book, &path)
}

// In the order of the workbook, as a new sheet goes into a part after the ones the file has.
fn sheet_parts(path: &Path) -> Vec<String> {
    let workbook = part(path, "xl/workbook.xml");
    let relationships = part(path, "xl/_rels/workbook.xml.rels");
    let workbook = roxmltree::Document::parse(&workbook).unwrap();
    let relationships = roxmltree::Document::parse(&relationships).unwrap();
    let target = |sheet: roxmltree::Node| {
        let id = sheet.attributes().find(|held| held.name() == "id").unwrap();
        let mut listed = relationships.descendants();
        let listed = listed.find(|node| node.attribute("Id") == Some(id.value()));
        let target = listed.unwrap().attribute("Target").unwrap();
        match target.strip_prefix('/') {
            Some(target) => target.to_string(),
            None => format!("xl/{target}"),
        }
    };
    workbook
        .descendants()
        .filter(|node| node.tag_name().name() == "sheet")
        .map(target)
        .collect()
}

fn in_every_sheet(book: &Workbook, path: &Path) -> Vec<Written> {
    let parts = sheet_parts(path);
    assert_eq!(parts.len(), book.sheets().len());
    parts
        .iter()
        .map(|sheet| Written::in_sheet(path, sheet))
        .collect()
}

// Every sheet a formula names outside a text is one the workbook has.
fn names_only_sheets_there(book: &Workbook, written: &[Written]) -> bool {
    let sheets: Vec<String> = book.sheets().into_iter().map(|sheet| sheet.name).collect();
    let formulas = |sheet: &Written| [&sheet.rules[..], &sheet.validations[..]].concat();
    written
        .iter()
        .flat_map(formulas)
        .map(|formula| {
            formula
                .replace("\"Data!$A$1\"", "")
                .replace("\"Data!A1,no\"", "")
        })
        .all(|formula| {
            let gone = NAMES
                .iter()
                .filter(|name| !sheets.iter().any(|sheet| sheet == *name));
            gone.map(|name| match *name {
                "Data" | "Sales" => format!("{name}!"),
                _ => format!("'{}'!", name.replace('\'', "''")),
            })
            .all(|reference| !formula.contains(&reference))
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn every_step_gives_back_its_rules_and_validations(
        extended in any::<bool>(),
        ops in prop::collection::vec(op(), 1..16)
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = source(dir.path(), if extended { EXTENDED } else { "" });
        let mut book = open_xlsx(&path).unwrap().workbook;
        let mut steps = vec![written(&book)];
        for op in &ops {
            match op {
                Op::Undo => book.undo().unwrap(),
                Op::Redo => book.redo().unwrap(),
                Op::Save => {
                    save(&book, &path, SaveTarget::Document);
                    prop_assert_eq!(&in_every_sheet(&book, &path), &written(&book));
                }
                _ => {
                    let depth = book.undo_depth();
                    if edited(&mut book, op).is_some() && book.undo_depth() > depth {
                        steps.truncate(depth + 1);
                        steps.push(written(&book));
                    }
                }
            }
            let now = written(&book);
            prop_assert_eq!(&now, &steps[book.undo_depth()], "after {:?}", op);
            prop_assert!(names_only_sheets_there(&book, &now), "{:?} {:?}", op, now);
        }
    }
}
