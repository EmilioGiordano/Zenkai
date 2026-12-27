// Content Zenkai reads past and never writes back. A save keeps it only by copying the
// part holding it from the file, and says so whenever it writes that part itself.

use std::path::{Path, PathBuf};

use rust_xlsxwriter::{ConditionalFormatDataBar, Note, Sparkline};
use zenkai_engine::{Engine, Unsupported, open_xlsx};
use zenkai_types::{RowIdx, SheetId};

use super::{
    Edit, HELD_PART, HELD_RELS, assert_sound, held_sheet, inserted_row, kept_by_each_path, part,
    pos, save, saved_after, scan, source, with_held_sheet_replaced, with_part_replaced, with_parts,
};

const WORKBOOK_PART: &str = "xl/workbook.xml";

fn warned_on_open(path: &Path) -> Vec<Unsupported> {
    let found = scan(&std::fs::read(path).unwrap());
    assert_eq!(open_xlsx(path).unwrap().unsupported, found);
    found
}

// A save that copies the held sheet keeps the content; one that writes the sheet again
// leaves out `marker`, the text holding it, and says it drops `kind`, as a whole save does.
fn dropped_when_its_sheet_is_written(source: &Path, kind: Unsupported, marker: &str) {
    let original = std::fs::read(source).unwrap();
    let found = warned_on_open(source);
    assert!(found.contains(&kind), "{found:?}");
    assert!(held_sheet(&original).contains(marker), "{marker}");

    let other = saved_after(source, Edit::OtherSheet);
    assert!(other.dropped.is_empty(), "{:?}", other.dropped);
    assert_eq!(part(&other.bytes, HELD_PART), part(&original, HELD_PART));
    assert_eq!(other.kept, scan(&other.bytes));
    assert_eq!(scan(&other.bytes), found);

    let same = saved_after(source, Edit::SameSheet);
    assert_eq!(same.dropped, [kind]);
    assert_eq!(same.kept, scan(&same.bytes));
    let sheet = held_sheet(&same.bytes);
    assert!(!sheet.contains(marker), "{sheet}");
    assert_sound(&same, &original);

    let full = saved_after(source, Edit::OtherKind);
    assert_eq!(full.dropped, found);
    assert!(full.kept.is_empty(), "{:?}", full.kept);
    assert!(scan(&full.bytes).is_empty(), "{:?}", scan(&full.bytes));

    told_when_its_deletion_is_undone(source, kind);
}

// The save after the deletion takes the content out of the file, so the undo brings the sheet
// back without it. Undone before any save, the file still holds it.
fn told_when_its_deletion_is_undone(source: &Path, kind: Unsupported) {
    for extension in ["xlsx", "xlsm"] {
        let path = source.with_file_name(format!("undone.{extension}"));
        let mut book = open_xlsx(source).unwrap().workbook;
        book.delete_sheet(SheetId(0)).unwrap();
        save(&book, &path);
        book.undo().unwrap();
        let told = save(&book, &path).dropped;
        assert!(told.contains(&kind), "{extension}: {told:?}");
        let again = save(&book, &path).dropped;
        assert!(again.is_empty(), "{extension} told twice: {again:?}");
    }

    let mut book = open_xlsx(source).unwrap().workbook;
    book.delete_sheet(SheetId(0)).unwrap();
    book.undo().unwrap();
    book.set_input(SheetId(1), pos("D10"), "5").unwrap();
    let unsaved = save(&book, &source.with_file_name("unsaved.xlsx"));
    assert!(!unsaved.dropped.contains(&kind), "{:?}", unsaved.dropped);
    assert!(unsaved.kept.contains(&kind), "{:?}", unsaved.kept);
}

fn after_cells(dir: &Path, element: &str) -> PathBuf {
    let path = source(dir, |_| {});
    let element = format!("</sheetData>{element}");
    with_held_sheet_replaced(&path, &[("</sheetData>", element.as_str())]);
    path
}

fn at_the_end(dir: &Path, element: &str) -> PathBuf {
    let path = source(dir, |_| {});
    let element = format!("{element}</worksheet>");
    with_held_sheet_replaced(&path, &[("</worksheet>", element.as_str())]);
    path
}

#[test]
fn sparklines_are_reported_when_their_sheet_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |held| {
        let sparkline = Sparkline::new().set_range("Held!$A$1:$C$1");
        held.add_sparkline(0, 4, &sparkline).unwrap();
    });
    dropped_when_its_sheet_is_written(&path, Unsupported::Sparklines, "sparklineGroups");
}

// The new sheet takes the id of the deleted one, the last of the file.
#[test]
fn a_new_sheet_does_not_lose_what_a_deleted_one_held() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |held| {
        let sparkline = Sparkline::new().set_range("Held!$A$1:$C$1");
        held.add_sparkline(0, 4, &sparkline).unwrap();
    });
    with_part_replaced(
        &path,
        WORKBOOK_PART,
        &[(r#"sheetId="1""#, r#"sheetId="3""#)],
    );
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.delete_sheet(SheetId(0)).unwrap();
    save(&book, &path);
    book.add_sheet().unwrap();
    let saved = save(&book, &path.with_extension("xlsm"));
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);

    book.undo().unwrap();
    book.undo().unwrap();
    let saved = save(&book, &path.with_extension("xlsm"));
    assert!(
        saved.dropped.contains(&Unsupported::Sparklines),
        "{:?}",
        saved.dropped
    );
}

#[test]
fn an_unknown_extension_list_is_reported_when_its_sheet_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let list = concat!(
        r#"<extLst><ext uri="{F7C9EE02-42E1-4005-9D12-6889AFFD525C}" "#,
        r#"xmlns:x15="http://schemas.microsoft.com/office/spreadsheetml/2010/11/main">"#,
        r#"<x15:webExtensions/></ext></extLst>"#
    );
    let path = at_the_end(dir.path(), list);
    dropped_when_its_sheet_is_written(&path, Unsupported::UnknownExtensions, "webExtensions");
}

#[test]
fn an_attribute_of_another_namespace_is_reported_when_its_sheet_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |_| {});
    let root = r#"<worksheet xmlns:other="urn:other" other:note="1" "#;
    with_held_sheet_replaced(&path, &[("<worksheet ", root)]);
    dropped_when_its_sheet_is_written(&path, Unsupported::UnknownExtensions, "other:note");
}

// Excel writes a rule comparing with another sheet into the extension list, where IronCalc
// reads only data bars, icon sets and expressions.
#[test]
fn an_extended_rule_ironcalc_does_not_read_is_reported_when_its_sheet_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let rule = concat!(
        r#"<extLst><ext uri="{78C0D931-6437-407d-A8EE-F0AAD7539E65}" "#,
        r#"xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main">"#,
        r#"<x14:conditionalFormattings><x14:conditionalFormatting "#,
        r#"xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main">"#,
        r#"<x14:cfRule type="cellIs" priority="1" operator="greaterThan" "#,
        r#"id="{00000000-0000-0000-0000-000000000001}"><xm:f>Other!$A$1</xm:f>"#,
        r#"<x14:dxf><font><b/></font></x14:dxf></x14:cfRule><xm:sqref>A1:C3</xm:sqref>"#,
        r#"</x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst>"#
    );
    let path = at_the_end(dir.path(), rule);
    dropped_when_its_sheet_is_written(
        &path,
        Unsupported::ExtendedConditionalFormats,
        "conditionalFormattings",
    );
}

// IronCalc reads a data bar's extension and writes it back, so it is not reported.
#[test]
fn a_data_bar_with_its_extension_is_not_reported() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |held| {
        held.add_conditional_format(0, 0, 2, 0, &ConditionalFormatDataBar::new())
            .unwrap();
    });
    let original = std::fs::read(&path).unwrap();
    assert!(held_sheet(&original).contains("conditionalFormattings"));
    assert!(warned_on_open(&path).is_empty());
    let full = saved_after(&path, Edit::OtherKind);
    assert!(full.dropped.is_empty(), "{:?}", full.dropped);
}

const SLICER_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.microsoft.com/office/2007/relationships/slicer" Target="../slicers/slicer1.xml"/></Relationships>"#;
const SLICER: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<slicers xmlns="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><slicer name="Region" cache="Slicer_Region" caption="Region" rowHeight="241300"/></slicers>"#;
const SLICER_CACHE: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<slicerCacheDefinition xmlns="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" name="Slicer_Region" sourceName="Region"/>"#;

// The slicer parts stay in the file, but a sheet written again without its slicer list no
// longer shows them.
#[test]
fn a_slicer_is_reported_when_its_sheet_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let list = concat!(
        r#"<extLst><ext uri="{A8765BA9-456A-4dab-B4F3-ACF838C121DE}" "#,
        r#"xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main">"#,
        r#"<x14:slicerList><x14:slicer r:id="rId1"/></x14:slicerList></ext></extLst>"#
    );
    let path = at_the_end(dir.path(), list);
    with_parts(
        &path,
        &[
            ("xl/worksheets/_rels/sheet1.xml.rels", "", SLICER_RELS),
            (
                "xl/slicers/slicer1.xml",
                "application/vnd.ms-excel.slicer+xml",
                SLICER,
            ),
            (
                "xl/slicerCaches/slicerCache1.xml",
                "application/vnd.ms-excel.slicerCache+xml",
                SLICER_CACHE,
            ),
        ],
    );
    dropped_when_its_sheet_is_written(&path, Unsupported::Slicers, "slicerList");
}

#[test]
fn custom_sheet_views_are_reported_when_their_sheet_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = after_cells(
        dir.path(),
        r#"<customSheetViews><customSheetView guid="{00000000-0000-0000-0000-000000000001}" scale="90"/></customSheetViews>"#,
    );
    dropped_when_its_sheet_is_written(&path, Unsupported::CustomViews, "customSheetViews");
}

const PHONETIC_TEXT: &str = r#"<t>東京</t><rPh sb="0" eb="2"><t>トウキョウ</t></rPh>"#;

// The reading is not part of the text, as in Excel, and the shared strings part is copied
// whole by every save that does not write the strings again.
#[test]
fn phonetic_runs_in_shared_strings_are_dropped_only_by_a_full_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |held| {
        held.write_string(7, 0, "東京").unwrap();
    });
    with_part_replaced(
        &path,
        "xl/sharedStrings.xml",
        &[("<t>東京</t>", PHONETIC_TEXT)],
    );
    assert_eq!(warned_on_open(&path), [Unsupported::Phonetic]);
    let book = open_xlsx(&path).unwrap().workbook;
    assert_eq!(book.input(SheetId(0), pos("A8")), "東京");
    kept_by_each_path(&path, None);
}

// The streaming reader leaves a sheet whose inline text holds a phonetic run to IronCalc's,
// which reads the text without it.
#[test]
fn phonetic_runs_in_an_inline_string_are_read_past_and_reported() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |_| {});
    let cell = format!(r#"<c r="E1" t="inlineStr"><is>{PHONETIC_TEXT}</is></c></row>"#);
    with_held_sheet_replaced(&path, &[("</row>", cell.as_str())]);
    let opened = open_xlsx(&path).unwrap();
    assert!(opened.fallback.is_some());
    assert_eq!(opened.unsupported, [Unsupported::Phonetic]);
    assert_eq!(opened.workbook.input(SheetId(0), pos("E1")), "東京");
    let saved = saved_after(&path, Edit::OtherSheet);
    assert_eq!(saved.dropped, [Unsupported::Phonetic]);
    assert!(scan(&saved.bytes).is_empty(), "{:?}", scan(&saved.bytes));
}

#[test]
fn scenarios_are_reported_when_their_sheet_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = after_cells(
        dir.path(),
        r#"<scenarios><scenario name="High" count="1" user="Zenkai"><inputCells r="A1" val="20"/></scenario></scenarios>"#,
    );
    dropped_when_its_sheet_is_written(&path, Unsupported::Scenarios, "<scenarios");
}

#[test]
fn cell_watches_are_reported_when_their_sheet_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = at_the_end(
        dir.path(),
        r#"<cellWatches><cellWatch r="A1"/></cellWatches>"#,
    );
    dropped_when_its_sheet_is_written(&path, Unsupported::CellWatches, "cellWatches");
}

// As Excel writes them: a choice that a reader of the first format skips.
fn as_a_choice(element: &str) -> String {
    format!(
        concat!(
            r#"<mc:AlternateContent "#,
            r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">"#,
            r#"<mc:Choice Requires="x14">{}</mc:Choice></mc:AlternateContent>"#
        ),
        element
    )
}

#[test]
fn form_controls_are_reported_when_their_sheet_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let controls = as_a_choice(r#"<controls><control shapeId="1025" name="Check 1"/></controls>"#);
    let path = at_the_end(dir.path(), &controls);
    dropped_when_its_sheet_is_written(&path, Unsupported::FormControls, "<controls>");
}

#[test]
fn embedded_objects_are_reported_when_their_sheet_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let object = as_a_choice(r#"<oleObject progId="Word.Document.12" shapeId="1025"/>"#);
    let path = at_the_end(dir.path(), &format!("<oleObjects>{object}</oleObjects>"));
    dropped_when_its_sheet_is_written(&path, Unsupported::EmbeddedObjects, "<oleObjects>");
}

#[test]
fn controls_and_objects_that_are_written_back_are_not_reported_as_lost() {
    for (element, tag) in [
        (
            r#"<controls><control shapeId="1025" name="Check 1"/></controls>"#,
            "<controls>",
        ),
        (
            r#"<oleObjects><oleObject progId="Word.Document.12" shapeId="1025"/></oleObjects>"#,
            "<oleObjects>",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = at_the_end(dir.path(), element);
        let same = saved_after(&path, Edit::SameSheet);
        assert!(same.dropped.is_empty(), "{tag}: {:?}", same.dropped);
        assert!(held_sheet(&same.bytes).contains(tag));
    }
}

#[test]
fn a_consolidation_is_reported_when_its_sheet_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = after_cells(
        dir.path(),
        r#"<dataConsolidate><dataRefs count="1"><dataRef ref="A1:B2"/></dataRefs></dataConsolidate>"#,
    );
    dropped_when_its_sheet_is_written(&path, Unsupported::OtherSheetContent, "dataConsolidate");
}

#[test]
fn content_only_older_versions_of_excel_write_is_reported_when_its_sheet_is_written() {
    for (element, name) in [
        (
            r#"<customProperties><customPr name="a"/></customProperties>"#,
            "customProperties",
        ),
        (
            r#"<smartTags><cellSmartTags r="A1"><cellSmartTag type="0"/></cellSmartTags></smartTags>"#,
            "smartTags",
        ),
        (
            r#"<webPublishItems count="1"><webPublishItem id="1"/></webPublishItems>"#,
            "webPublishItems",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = at_the_end(dir.path(), element);
        dropped_when_its_sheet_is_written(&path, Unsupported::OtherSheetContent, name);
    }
}

const PRINTER_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/printerSettings" Target="../printerSettings/printerSettings1.bin"/></Relationships>"#;

// The page setup is written back without the link to its printer settings, which stay in
// the file unused.
#[test]
fn printer_settings_are_reported_when_their_sheet_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |held| {
        held.set_paper_size(9);
    });
    with_held_sheet_replaced(&path, &[("<pageSetup ", r#"<pageSetup r:id="rId1" "#)]);
    with_parts(
        &path,
        &[
            ("xl/worksheets/_rels/sheet1.xml.rels", "", PRINTER_RELS),
            (
                "xl/printerSettings/printerSettings1.bin",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.printerSettings",
                "printer",
            ),
        ],
    );
    dropped_when_its_sheet_is_written(&path, Unsupported::PrinterSettings, "r:id=");
}

// Printer settings name no cell, so rows moved on another sheet leave the sheet pointing at
// them, and its notes, as they are.
#[test]
fn a_move_on_another_sheet_keeps_a_sheet_with_printer_settings_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |held| {
        held.set_paper_size(9);
        held.insert_note(0, 0, &Note::new("checked")).unwrap();
    });
    with_held_sheet_replaced(
        &path,
        &[("<pageSetup ", r#"<pageSetup r:id="rIdPrinter" "#)],
    );
    with_part_replaced(
        &path,
        HELD_RELS,
        &[(
            "</Relationships>",
            concat!(
                r#"<Relationship Id="rIdPrinter" "#,
                r#"Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/printerSettings" "#,
                r#"Target="../printerSettings/printerSettings1.bin"/></Relationships>"#
            ),
        )],
    );
    with_parts(
        &path,
        &[(
            "xl/printerSettings/printerSettings1.bin",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.printerSettings",
            "printer",
        )],
    );
    let original = std::fs::read(&path).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.insert_rows(SheetId(1), RowIdx::clamped(20), 1)
        .unwrap();
    let saved = save(&book, &dir.path().join("moved.xlsx"));
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
    assert_eq!(part(&saved.bytes, HELD_PART), part(&original, HELD_PART));
    assert_eq!(part(&saved.bytes, HELD_RELS), part(&original, HELD_RELS));
    assert_eq!(saved.kept, scan(&saved.bytes));
    assert!(saved.kept.contains(&Unsupported::PrinterSettings));
}

const CONNECTIONS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<connections xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><connection id="1" name="data" type="6" refreshedVersion="6" background="1" saveData="1"><textPr codePage="65001" sourceFile="C:\data.csv" comma="1"/></connection></connections>"#;
const CONNECTIONS_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.connections+xml";

#[test]
fn connections_are_dropped_only_by_a_full_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |_| {});
    with_parts(
        &path,
        &[("xl/connections.xml", CONNECTIONS_TYPE, CONNECTIONS)],
    );
    assert_eq!(warned_on_open(&path), [Unsupported::Connections]);
    kept_by_each_path(&path, None);
}

const QUERY_TABLE: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<queryTable xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="data" connectionId="1" autoFormatId="16" applyNumberFormats="0" applyBorderFormats="0" applyFontFormats="0" applyPatternFormats="0" applyAlignmentFormats="0" applyWidthHeightFormats="0"/>"#;
const QUERY_TABLE_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/queryTable" Target="../queryTables/queryTable1.xml"/></Relationships>"#;

// The sheet's relationships point at a kind no reader lists, so it is taken to own every
// part a sheet can point at; its relationships go along with it, so an edit loses none.
#[test]
fn a_query_table_is_dropped_only_by_a_full_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |_| {});
    with_parts(
        &path,
        &[
            ("xl/connections.xml", CONNECTIONS_TYPE, CONNECTIONS),
            (
                "xl/queryTables/queryTable1.xml",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.queryTable+xml",
                QUERY_TABLE,
            ),
            ("xl/worksheets/_rels/sheet1.xml.rels", "", QUERY_TABLE_RELS),
        ],
    );
    assert_eq!(
        warned_on_open(&path),
        [Unsupported::Connections, Unsupported::QueryTables]
    );
    kept_by_each_path(&path, None);
}

// The connections part is copied whole, whatever happens to the sheet's relationships.
#[test]
fn a_sheet_written_without_its_unknown_links_drops_only_what_a_sheet_can_point_at() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |_| {});
    with_parts(
        &path,
        &[
            ("xl/connections.xml", CONNECTIONS_TYPE, CONNECTIONS),
            (
                "xl/queryTables/queryTable1.xml",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.queryTable+xml",
                QUERY_TABLE,
            ),
            ("xl/worksheets/_rels/sheet1.xml.rels", "", QUERY_TABLE_RELS),
        ],
    );
    let saved = inserted_row(&path, 1, "inserted.xlsx");
    assert_eq!(saved.dropped, [Unsupported::QueryTables]);
    assert_eq!(saved.kept, scan(&saved.bytes));
}

#[test]
fn custom_xml_is_dropped_only_by_a_full_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |_| {});
    with_parts(
        &path,
        &[
            (
                "customXml/item1.xml",
                "application/xml",
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><properties xmlns="urn:zenkai:test"><owner>Finance</owner></properties>"#,
            ),
            (
                "customXml/itemProps1.xml",
                "application/vnd.openxmlformats-officedocument.customXmlProperties+xml",
                r#"<?xml version="1.0" encoding="UTF-8" standalone="no"?><ds:datastoreItem ds:itemID="{00000000-0000-0000-0000-000000000001}" xmlns:ds="http://schemas.openxmlformats.org/officeDocument/2006/customXml"><ds:schemaRefs/></ds:datastoreItem>"#,
            ),
        ],
    );
    assert_eq!(warned_on_open(&path), [Unsupported::CustomXml]);
    kept_by_each_path(&path, None);
}

#[test]
fn a_data_model_is_dropped_only_by_a_full_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |_| {});
    with_parts(
        &path,
        &[(
            "xl/model/item.data",
            "application/vnd.openxmlformats-officedocument.model+data",
            "model",
        )],
    );
    assert_eq!(warned_on_open(&path), [Unsupported::DataModel]);
    kept_by_each_path(&path, None);
}

#[test]
fn workbook_protection_and_custom_views_are_dropped_only_by_a_full_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |_| {});
    with_part_replaced(
        &path,
        WORKBOOK_PART,
        &[
            (
                "<bookViews>",
                r#"<workbookProtection lockStructure="1"/><bookViews>"#,
            ),
            (
                "</workbook>",
                concat!(
                    r#"<customWorkbookViews><customWorkbookView name="Review" "#,
                    r#"guid="{00000000-0000-0000-0000-000000000001}" windowWidth="16000" "#,
                    r#"windowHeight="9000" activeSheetId="1"/></customWorkbookViews></workbook>"#
                ),
            ),
        ],
    );
    assert_eq!(
        warned_on_open(&path),
        [Unsupported::CustomViews, Unsupported::WorkbookProtection]
    );
    kept_by_each_path(&path, None);
}

fn with_workbook_protection(dir: &Path, protection: &str) -> PathBuf {
    let path = source(dir, |_| {});
    let protection = format!("{protection}<bookViews>");
    with_part_replaced(
        &path,
        WORKBOOK_PART,
        &[("<bookViews>", protection.as_str())],
    );
    path
}

// openpyxl writes an empty <workbookProtection/> in every workbook; like a lock set to false
// it locks nothing, so a save that drops it loses nothing.
#[test]
fn workbook_protection_is_a_loss_only_when_it_locks_something() {
    let hash_only = concat!(
        r#"<workbookProtection workbookAlgorithmName="SHA-512" "#,
        r#"workbookHashValue="aGFzaA==" workbookSaltValue="c2FsdA==" "#,
        r#"workbookSpinCount="100000"/>"#
    );
    let cases = [
        ("<workbookProtection/>", false),
        (
            r#"<workbookProtection lockStructure="false" lockWindows="0" lockRevision="false"/>"#,
            false,
        ),
        (r#"<workbookProtection lockStructure="1"/>"#, true),
        (hash_only, true),
    ];
    for (protection, locks) in cases {
        let dir = tempfile::tempdir().unwrap();
        let path = with_workbook_protection(dir.path(), protection);
        let found = warned_on_open(&path);
        assert_eq!(
            found.contains(&Unsupported::WorkbookProtection),
            locks,
            "{protection}"
        );
        let whole = saved_after(&path, Edit::OtherKind);
        let lost: Vec<&str> = whole.dropped.iter().map(|kind| kind.label()).collect();
        assert_eq!(lost.contains(&"workbook protection"), locks, "{protection}");
        assert_eq!(whole.dropped, found);
    }
}

#[test]
fn a_workbook_with_an_empty_protection_saves_in_place_keeping_every_cell() {
    let dir = tempfile::tempdir().unwrap();
    let path = with_workbook_protection(dir.path(), "<workbookProtection/>");
    assert!(warned_on_open(&path).is_empty());
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(SheetId(0), pos("D10"), "5").unwrap();
    let patched = save(&book, &path);
    assert!(patched.dropped.is_empty(), "{:?}", patched.dropped);
    assert!(scan(&patched.bytes).is_empty());
    let path = path.with_extension("xlsm");
    let whole = save(&book, &path);
    assert!(whole.dropped.is_empty(), "{:?}", whole.dropped);

    let reopened = open_xlsx(&path).unwrap().workbook;
    let names: Vec<String> = reopened.sheets().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["Held", "Other"]);
    assert_eq!(reopened.input(SheetId(0), pos("C3")), "8");
    assert_eq!(reopened.input(SheetId(0), pos("D10")), "5");
    for sheet in [SheetId(0), SheetId(1)] {
        for column in ["A", "B", "C", "D", "E"] {
            for row in 1..=12 {
                let at = pos(&format!("{column}{row}"));
                assert_eq!(reopened.input(sheet, at), book.input(sheet, at), "{at:?}");
                assert_eq!(reopened.cell(sheet, at).text, book.cell(sheet, at).text);
            }
        }
    }
}
