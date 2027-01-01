// Spec: a sheet that an edit writes again goes on pointing at its printer settings for as long
// as its relationships are kept, and a save that leaves them out says so.

use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Chart, ChartType, Image, Note, Table, Workbook as Source, Worksheet};
use zenkai_engine::{
    Engine, SaveTarget, Unsupported, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{ColIdx, Range, RowIdx, SheetId, StyleChange};

use super::kinds::told_when_its_deletion_is_undone;
use super::support::pixel_png::PIXEL_PNG;
use super::{
    HELD_PART, HELD_RELS, RELATIONSHIPS, Saved, assert_sound, entries, part, pos, resolved, save,
    scan, set, source, with_held_sheet_replaced, with_part_replaced, write_entries,
};

const HELD: SheetId = SheetId(0);
const OTHER: SheetId = SheetId(1);
const OTHER_PART: &str = "xl/worksheets/sheet2.xml";
const PRINTER_PART: &str = "xl/printerSettings/printerSettings1.bin";
// Not text, as what a printer driver writes.
const PRINTER_BYTES: [u8; 6] = [0x00, 0xff, 0x48, 0x00, 0x50, 0x0d];

type Edit = (&'static str, fn(&mut Workbook));

const EDITS: [Edit; 13] = [
    ("number", |book| {
        book.set_input(HELD, pos("D10"), "5").unwrap();
    }),
    ("text", |book| {
        book.set_input(HELD, pos("D10"), "five").unwrap();
    }),
    ("formula", |book| {
        book.set_input(HELD, pos("D10"), "=SUM(A1:C3)").unwrap();
    }),
    ("format", |book| {
        let first = Range::new(pos("A1"), pos("B2"));
        book.apply_style(HELD, first, StyleChange::Bold(true))
            .unwrap();
    }),
    ("paste", |book| {
        let first = Range::new(pos("A1"), pos("B2"));
        let copied = book.copy(HELD, first).unwrap();
        book.paste(HELD, pos("E5"), &copied, false).unwrap();
    }),
    ("undo and redo", |book| {
        book.set_input(HELD, pos("D10"), "5").unwrap();
        book.undo().unwrap();
        book.redo().unwrap();
    }),
    ("column width", |book| {
        book.set_column_width(HELD, ColIdx::clamped(1), 200.0)
            .unwrap();
    }),
    ("insert rows", |book| {
        book.insert_rows(HELD, RowIdx::clamped(0), 2).unwrap();
    }),
    ("delete rows", |book| {
        book.delete_rows(HELD, RowIdx::clamped(0), 1).unwrap();
    }),
    ("insert columns", |book| {
        book.insert_columns(HELD, ColIdx::clamped(0), 1).unwrap();
    }),
    ("rows on another sheet", |book| {
        book.insert_rows(OTHER, RowIdx::clamped(0), 1).unwrap();
        book.set_input(HELD, pos("D10"), "5").unwrap();
    }),
    ("rename", |book| {
        book.set_input(HELD, pos("D10"), "5").unwrap();
        book.rename_sheet(HELD, "Renamed").unwrap();
    }),
    ("move undone", |book| {
        book.insert_rows(HELD, RowIdx::clamped(0), 1).unwrap();
        book.undo().unwrap();
        book.set_input(HELD, pos("D10"), "5").unwrap();
    }),
];

fn rels_of(sheet: &str) -> String {
    let (folder, name) = sheet.rsplit_once('/').unwrap();
    format!("{folder}/_rels/{name}.rels")
}

fn relationship(id: &str, kind: &str, target: &str) -> String {
    format!(r#"<Relationship Id="{id}" Type="{RELATIONSHIPS}/{kind}" Target="{target}"/>"#)
}

fn with_relationship(path: &Path, sheet: &str, added: &str) {
    let mut parts = entries(&std::fs::read(path).unwrap());
    let name = rels_of(sheet);
    if !parts.iter().any(|(part, _)| *part == name) {
        let empty = concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
            "</Relationships>"
        );
        parts.push((name.clone(), empty.as_bytes().to_vec()));
        write_entries(path, &parts);
    }
    let close = "</Relationships>";
    with_part_replaced(path, &name, &[(close, &format!("{added}{close}"))]);
}

fn with_printer_part(path: &Path) {
    let mut parts = entries(&std::fs::read(path).unwrap());
    parts.push((PRINTER_PART.to_string(), PRINTER_BYTES.to_vec()));
    write_entries(path, &parts);
    let binary = concat!(
        r#"<Default Extension="bin" ContentType="application/vnd.openxmlformats-officedocument"#,
        r#".spreadsheetml.printerSettings"/><Default "#
    );
    with_part_replaced(path, "[Content_Types].xml", &[("<Default ", binary)]);
}

fn with_page_setup_of(path: &Path, sheet: &str, id: &str) {
    let named = format!(r#"<pageSetup r:id="{id}" "#);
    with_part_replaced(path, sheet, &[("<pageSetup ", &named)]);
}

fn with_printer_settings(path: &Path) {
    with_printer_part(path);
    let target = "../printerSettings/printerSettings1.bin";
    with_relationship(
        path,
        HELD_PART,
        &relationship("rIdPrinter", "printerSettings", target),
    );
    with_page_setup_of(path, HELD_PART, "rIdPrinter");
}

fn printed(dir: &Path, add: impl FnOnce(&mut Worksheet)) -> PathBuf {
    let path = source(dir, |held| {
        held.set_paper_size(9);
        add(held);
    });
    with_printer_settings(&path);
    path
}

// What the page setup of a sheet points at. It never points at nothing, or at another part.
fn printer_of(bytes: &[u8], sheet: &str) -> Option<Vec<u8>> {
    let text = String::from_utf8(part(bytes, sheet).unwrap()).unwrap();
    let document = roxmltree::Document::parse(&text).unwrap();
    let setup = document
        .root_element()
        .children()
        .find(|node| node.tag_name().name() == "pageSetup")?;
    let id = setup.attribute((RELATIONSHIPS, "id"))?;
    let rels = part(bytes, &rels_of(sheet)).expect("the page setup points into no part");
    let rels = String::from_utf8(rels).unwrap();
    let rels = roxmltree::Document::parse(&rels).unwrap();
    let found = rels
        .descendants()
        .find(|node| node.attribute("Id") == Some(id))
        .expect("the page setup points at a missing relationship");
    assert!(
        found
            .attribute("Type")
            .unwrap()
            .ends_with("/printerSettings")
    );
    let (folder, _) = sheet.rsplit_once('/').unwrap();
    let target = resolved(folder, found.attribute("Target").unwrap());
    Some(part(bytes, &target).expect("the printer settings are not in the file"))
}

fn assert_printer_kept(saved: &Saved, edit: &str) {
    assert!(saved.dropped.is_empty(), "{edit}: {:?}", saved.dropped);
    assert_eq!(
        printer_of(&saved.bytes, HELD_PART).as_deref(),
        Some(PRINTER_BYTES.as_slice()),
        "{edit}"
    );
    assert!(
        saved.kept.contains(&Unsupported::PrinterSettings),
        "{edit}: {:?}",
        saved.kept
    );
    assert_eq!(saved.kept, scan(&saved.bytes), "{edit}");
}

#[test]
fn an_edit_of_the_sheet_keeps_its_printer_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = printed(dir.path(), |_| {});
    let original = std::fs::read(&path).unwrap();
    let in_place = dir.path().join("in_place.xlsx");
    for (edit, apply) in EDITS {
        std::fs::write(&in_place, &original).unwrap();
        let mut book = open_xlsx(&in_place).unwrap().workbook;
        apply(&mut book);
        let saved = save(&book, &in_place);
        assert_printer_kept(&saved, edit);
        assert_eq!(part(&saved.bytes, HELD_RELS), part(&original, HELD_RELS));
        assert_sound(&saved, &original);
    }
}

// Nothing ties what IronCalc reads to the parts of the file, so its first save is whole.
#[test]
fn a_whole_save_says_that_the_printer_settings_are_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let path = printed(dir.path(), |_| {});
    for (edit, apply) in EDITS {
        for (reader, name) in [
            (XlsxReader::IronCalc, "whole.xlsx"),
            (XlsxReader::Fast, "whole.xlsm"),
        ] {
            let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
            apply(&mut book);
            let target = dir.path().join(name);
            let saved = save(&book, &target);
            assert_eq!(saved.dropped, [Unsupported::PrinterSettings], "{edit}");
            assert_eq!(printer_of(&saved.bytes, HELD_PART), None, "{edit}");
            assert!(super::held_sheet(&saved.bytes).contains("<pageSetup "));
            assert!(part(&saved.bytes, PRINTER_PART).is_none());

            book.set_input(HELD, pos("D11"), "6").unwrap();
            let again = save(&book, &target);
            assert!(again.dropped.is_empty(), "{edit}: {:?}", again.dropped);
            assert_eq!(printer_of(&again.bytes, HELD_PART), None, "{edit}");
        }
    }
}

#[test]
fn printer_settings_stay_through_saves_and_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let path = printed(dir.path(), |_| {});
    let mut book = open_xlsx(&path).unwrap().workbook;
    for (edit, apply) in EDITS {
        apply(&mut book);
        assert_printer_kept(&save(&book, &path), edit);
        book.undo().unwrap();
        assert_printer_kept(&save(&book, &path), edit);
        book.redo().unwrap();
        assert_printer_kept(&save(&book, &path), edit);
        book = open_xlsx(&path).unwrap().workbook;
    }
    let elsewhere = dir.path().join("elsewhere.xlsx");
    book.set_input(HELD, pos("D12"), "7").unwrap();
    assert_printer_kept(&save(&book, &elsewhere), "Save As");
    book.set_input(HELD, pos("D13"), "8").unwrap();
    assert_printer_kept(&save(&book, &elsewhere), "after Save As");
}

// As the app saves a copy, which leaves the document where it was.
#[test]
fn a_copy_of_the_file_keeps_the_printer_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = printed(dir.path(), |_| {});
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(HELD, pos("D10"), "5").unwrap();
    let copy = dir.path().join("copy.xlsx");
    let snapshot = book.save_snapshot(&copy, SaveTarget::Copy).unwrap();
    assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
    save_xlsx(snapshot).unwrap();
    let bytes = std::fs::read(&copy).unwrap();
    assert_eq!(
        printer_of(&bytes, HELD_PART).as_deref(),
        Some(PRINTER_BYTES.as_slice())
    );
}

type Beside = (&'static str, fn(&mut Worksheet));

fn with_table(held: &mut Worksheet) {
    held.add_table(10, 0, 12, 1, &Table::new()).unwrap();
}

fn with_note(held: &mut Worksheet) {
    held.insert_note(10, 4, &Note::new("checked")).unwrap();
}

fn with_link(held: &mut Worksheet) {
    held.write_url(10, 5, "https://example.com").unwrap();
}

#[test]
fn printer_settings_stay_beside_what_else_the_sheet_points_at() {
    let beside: [Beside; 6] = [
        ("table", with_table),
        ("note", with_note),
        ("link", with_link),
        ("note and table", |held| {
            with_note(held);
            with_table(held);
        }),
        ("picture", |held| {
            let picture = Image::new_from_buffer(&PIXEL_PNG).unwrap();
            held.insert_image(10, 4, &picture).unwrap();
        }),
        ("chart", |held| {
            let mut chart = Chart::new(ChartType::Line);
            chart.add_series().set_values("Held!$A$1:$A$3");
            held.insert_chart(10, 4, &chart).unwrap();
        }),
    ];
    let dir = tempfile::tempdir().unwrap();
    for (name, add) in beside {
        let path = printed(dir.path(), add);
        let original = std::fs::read(&path).unwrap();
        let mut book = open_xlsx(&path).unwrap().workbook;
        for value in ["5", "6"] {
            book.set_input(HELD, pos("D10"), value).unwrap();
            let saved = save(&book, &path);
            assert_printer_kept(&saved, name);
            assert_eq!(part(&saved.bytes, HELD_RELS), part(&original, HELD_RELS));
            assert_sound(&saved, &original);
        }
    }
}

// Tables and notes go with their rows, and printer settings name no cell.
#[test]
fn rows_inserted_above_tables_and_notes_leave_the_printer_settings() {
    let beside: [Beside; 3] = [
        ("table", with_table),
        ("note", with_note),
        ("note and table", |held| {
            with_note(held);
            with_table(held);
        }),
    ];
    let dir = tempfile::tempdir().unwrap();
    for (name, add) in beside {
        let path = printed(dir.path(), add);
        let original = std::fs::read(&path).unwrap();
        let tables = super::children(&super::held_sheet(&original));
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.insert_rows(HELD, RowIdx::clamped(0), 2).unwrap();
        let moved = save(&book, &path);
        assert_printer_kept(&moved, name);
        assert_eq!(super::children(&super::held_sheet(&moved.bytes)), tables);
        if name != "note" {
            let table = part(&moved.bytes, "xl/tables/table1.xml").unwrap();
            let table = String::from_utf8(table).unwrap();
            assert!(table.contains(r#"ref="A13:B15""#), "{table}");
        }
        assert_sound(&moved, &original);
        book.undo().unwrap();
        assert_printer_kept(&save(&book, &path), name);
    }
}

// A link on its cell does not follow an inserted row, and its relationships go with it.
#[test]
fn printer_settings_that_go_with_the_relationships_are_told() {
    let both = set(&[Unsupported::Hyperlinks, Unsupported::PrinterSettings]);
    let dir = tempfile::tempdir().unwrap();
    let path = printed(dir.path(), with_link);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.insert_rows(HELD, RowIdx::clamped(0), 1).unwrap();
    let moved = save(&book, &path);
    assert_eq!(set(&moved.dropped), both);
    assert_eq!(printer_of(&moved.bytes, HELD_PART), None);

    book.undo().unwrap();
    let undone = save(&book, &path);
    assert_eq!(set(&undone.dropped), both);
    assert_eq!(printer_of(&undone.bytes, HELD_PART), None);
    let again = save(&book, &path);
    assert!(again.dropped.is_empty(), "{:?}", again.dropped);
}

#[test]
fn notes_added_and_deleted_leave_the_printer_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = printed(dir.path(), |_| {});
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.add_note(HELD, pos("B2"), Some("Ana"), "checked")
        .unwrap();
    assert_printer_kept(&save(&book, &path), "note added");
    book.insert_rows(HELD, RowIdx::clamped(0), 1).unwrap();
    assert_printer_kept(&save(&book, &path), "note moved");
    let all = Range::new(pos("A1"), pos("F20"));
    book.delete_notes(HELD, &[all]).unwrap();
    assert_printer_kept(&save(&book, &path), "note deleted");

    let mut reopened = open_xlsx(&path).unwrap().workbook;
    reopened.set_input(HELD, pos("D10"), "5").unwrap();
    assert_printer_kept(&save(&reopened, &path), "reopened");
}

// Each save either leaves the link right or tells that it went.
#[test]
fn no_pair_of_edits_loses_the_printer_settings_untold() {
    let beside: [Beside; 3] = [
        ("nothing", |_| {}),
        ("link", with_link),
        ("table", with_table),
    ];
    let dir = tempfile::tempdir().unwrap();
    for (name, add) in beside {
        let path = printed(dir.path(), add);
        let original = std::fs::read(&path).unwrap();
        for (first, apply_first) in EDITS {
            let after = EDITS
                .into_iter()
                .filter(|(name, _)| ["number", "insert rows"].contains(name));
            for (second, apply_second) in after {
                std::fs::write(&path, &original).unwrap();
                let mut book = open_xlsx(&path).unwrap().workbook;
                let mut held = true;
                let mut saved_after = |book: &Workbook, step: &str| {
                    let saved = save(book, &path);
                    let holds = printer_of(&saved.bytes, HELD_PART).is_some();
                    let told = saved.dropped.contains(&Unsupported::PrinterSettings);
                    assert!(holds || !held || told, "{name}: {first}, {second}, {step}");
                    assert!(!(holds && told), "{name}: {first}, {second}, {step}");
                    held = holds;
                };
                apply_first(&mut book);
                saved_after(&book, "first");
                book.undo().unwrap();
                saved_after(&book, "undone");
                apply_second(&mut book);
                saved_after(&book, "second");
            }
        }
    }
}

fn sheets_with_printer(bytes: &[u8]) -> Vec<String> {
    entries(bytes)
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| name.starts_with("xl/worksheets/") && name.ends_with(".xml"))
        .filter(|name| printer_of(bytes, name).is_some())
        .collect()
}

#[test]
fn a_copy_of_the_sheet_does_not_point_at_its_printer_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = printed(dir.path(), |_| {});
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.duplicate_sheet(HELD).unwrap();
    book.set_input(HELD, pos("D10"), "5").unwrap();
    let saved = save(&book, &path);
    assert_eq!(saved.dropped, [Unsupported::PrinterSettings]);
    assert_eq!(sheets_with_printer(&saved.bytes), [HELD_PART]);
    book.set_input(HELD, pos("D10"), "6").unwrap();
    book.set_input(SheetId(1), pos("D10"), "6").unwrap();
    let again = save(&book, &path);
    assert!(again.dropped.is_empty(), "{:?}", again.dropped);
    assert_eq!(sheets_with_printer(&again.bytes), [HELD_PART]);
}

#[test]
fn the_undo_of_a_saved_deletion_tells_the_printer_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = printed(dir.path(), |_| {});
    told_when_its_deletion_is_undone(&path, Unsupported::PrinterSettings);
}

#[test]
fn printer_settings_shared_by_two_sheets_stay_with_each() {
    let dir = tempfile::tempdir().unwrap();
    let path = printed(dir.path(), |_| {});
    let target = "../printerSettings/printerSettings1.bin";
    let shared = relationship("rIdShared", "printerSettings", target);
    with_relationship(&path, OTHER_PART, &shared);
    let setup = r#"<pageSetup r:id="rIdShared" paperSize="9"/></worksheet>"#;
    with_part_replaced(&path, OTHER_PART, &[("</worksheet>", setup)]);

    let mut book = open_xlsx(&path).unwrap().workbook;
    for sheet in [HELD, OTHER] {
        book.set_input(sheet, pos("D10"), "5").unwrap();
    }
    let both = save(&book, &path);
    assert!(both.dropped.is_empty(), "{:?}", both.dropped);
    assert_eq!(sheets_with_printer(&both.bytes), [HELD_PART, OTHER_PART]);

    book.delete_sheet(HELD).unwrap();
    book.set_input(HELD, pos("D10"), "6").unwrap();
    let one = save(&book, &path);
    assert!(one.dropped.is_empty(), "{:?}", one.dropped);
    assert_eq!(sheets_with_printer(&one.bytes), [OTHER_PART]);
}

// The id names nothing, or another part, so the sheet is written without it.
#[test]
fn a_page_setup_that_points_at_no_printer_settings_is_written_without_its_id() {
    let dir = tempfile::tempdir().unwrap();
    for id in ["rIdMissing", "rId1"] {
        let path = printed(dir.path(), with_link);
        let wrong = format!(r#"<pageSetup r:id="{id}""#);
        with_held_sheet_replaced(&path, &[(r#"<pageSetup r:id="rIdPrinter""#, &wrong)]);
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.set_input(HELD, pos("D10"), "5").unwrap();
        let saved = save(&book, &path);
        assert_eq!(saved.dropped, [Unsupported::PrinterSettings], "{id}");
        assert_eq!(printer_of(&saved.bytes, HELD_PART), None, "{id}");
        let sheet = super::held_sheet(&saved.bytes);
        assert!(
            sheet.contains(r#"<hyperlink ref="F11" r:id="rId1""#),
            "{sheet}"
        );
    }

    let path = printed(dir.path(), |_| {});
    let mut parts = entries(&std::fs::read(&path).unwrap());
    parts.retain(|(name, _)| name != PRINTER_PART);
    write_entries(&path, &parts);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(HELD, pos("D10"), "5").unwrap();
    assert_eq!(printer_of(&save(&book, &path).bytes, HELD_PART), None);
}

// As 0.1.5 left a file it wrote after saying so: nothing points at them any more.
#[test]
fn printer_settings_no_page_setup_points_at_are_not_lost_by_an_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = printed(dir.path(), |_| {});
    with_held_sheet_replaced(&path, &[(r#" r:id="rIdPrinter""#, "")]);
    let original = std::fs::read(&path).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(HELD, pos("D10"), "5").unwrap();
    let saved = save(&book, &path);
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
    assert_eq!(printer_of(&saved.bytes, HELD_PART), None);
    assert_eq!(part(&saved.bytes, HELD_RELS), part(&original, HELD_RELS));
    assert_eq!(saved.kept, scan(&saved.bytes));
}

// A custom view has a page setup of its own, which goes with the view.
#[test]
fn a_custom_view_goes_without_taking_the_printer_settings_of_the_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = printed(dir.path(), |_| {});
    let target = "../printerSettings/printerSettings1.bin";
    let of_view = relationship("rIdView", "printerSettings", target);
    with_relationship(&path, HELD_PART, &of_view);
    let view = concat!(
        r#"</sheetData><customSheetViews><customSheetView "#,
        r#"guid="{00000000-0000-0000-0000-000000000001}"><pageSetup r:id="rIdView"/>"#,
        r#"</customSheetView></customSheetViews>"#
    );
    with_held_sheet_replaced(&path, &[("</sheetData>", view)]);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(HELD, pos("D10"), "5").unwrap();
    let saved = save(&book, &path);
    assert_eq!(saved.dropped, [Unsupported::CustomViews]);
    assert_eq!(
        printer_of(&saved.bytes, HELD_PART).as_deref(),
        Some(PRINTER_BYTES.as_slice())
    );
    assert!(!super::held_sheet(&saved.bytes).contains("rIdView"));
}

// Chart sheets are not in the model; a save changes at most their tab.
#[test]
fn a_chart_sheet_keeps_its_printer_settings() {
    const CHART_SHEET: &str = "xl/chartsheets/sheet1.xml";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chart_sheet.xlsx");
    let mut book = Source::new();
    let data = book.add_worksheet().set_name("Data").unwrap();
    data.write_number(0, 0, 1.0).unwrap();
    let mut chart = Chart::new(ChartType::Line);
    chart.add_series().set_values("Data!$A$1:$A$3");
    let shown = book.add_chartsheet().set_name("Chart1").unwrap();
    shown.insert_chart(0, 0, &chart).unwrap();
    shown.set_active(true);
    book.save(&path).unwrap();
    with_printer_part(&path);
    let target = "../printerSettings/printerSettings1.bin";
    let printer = relationship("rIdPrinter", "printerSettings", target);
    with_relationship(&path, CHART_SHEET, &printer);
    let setup = r#"<pageSetup orientation="landscape" r:id="rIdPrinter"/><drawing "#;
    with_part_replaced(&path, CHART_SHEET, &[("<drawing ", setup)]);

    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(HELD, pos("D10"), "5").unwrap();
    book.select_sheet(HELD);
    let edited = save(&book, &path);
    book.rename_sheet(HELD, "Renamed").unwrap();
    let renamed = save(&book, &path);
    for saved in [edited, renamed] {
        assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
        assert_eq!(
            printer_of(&saved.bytes, CHART_SHEET).as_deref(),
            Some(PRINTER_BYTES.as_slice())
        );
    }
}
