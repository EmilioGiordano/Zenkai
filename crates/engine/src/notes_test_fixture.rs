use std::io::{Cursor, Read, Write};
use std::path::Path;

use zenkai_types::{CellPos, NoteKind, Range, SheetId};

use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};

pub(crate) const SHEET: SheetId = SheetId(0);
pub(crate) const SECOND: SheetId = SheetId(1);

pub(crate) fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

pub(crate) fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

#[derive(Default)]
pub(crate) struct Fixture<'a> {
    pub(crate) second_sheet: bool,
    pub(crate) with_header_picture: bool,
    pub(crate) with_form_control: bool,
    pub(crate) with_foreign_shape: bool,
    pub(crate) with_merge: bool,
    pub(crate) with_array_formula: bool,
    pub(crate) with_text_numbers: bool,
    pub(crate) with_header_row: bool,
    pub(crate) comments: &'a str,
    pub(crate) vml_cells: &'a [&'a str],
    pub(crate) threaded: Option<&'a str>,
    pub(crate) persons: Option<&'a str>,
}

fn vml_shape(id: u32, a1: &str) -> String {
    let pos = at(a1);
    format!(
        concat!(
            r##"<v:shape id="_x0000_s{}" type="#_x0000_t202" style='width:300pt'>"##,
            r#"<v:textbox><div style='text-align:left'></div></v:textbox>"#,
            r#"<x:ClientData ObjectType="Note"><x:Anchor>1, 2, 3, 4, 5, 6, 7, 8</x:Anchor>"#,
            r#"<x:Row>{}</x:Row><x:Column>{}</x:Column></x:ClientData></v:shape>"#,
        ),
        id,
        pos.row.get(),
        pos.col.get()
    )
}

const CONTROL_SHAPE: &str = concat!(
    r##"<v:shape id="_x0000_s2001" type="#_x0000_t201">"##,
    r#"<x:ClientData ObjectType="Button"><x:Anchor>2, 0, 2, 0, 3, 0, 3, 0</x:Anchor>"#,
    r#"</x:ClientData></v:shape>"#,
);

pub(crate) const HEADER_PICTURE_VML: &str = concat!(
    r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" "#,
    r#"xmlns:o="urn:schemas-microsoft-com:office:office">"#,
    r#"<o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="2"/></o:shapelayout>"#,
    r##"<v:shape id="LF" type="#_x0000_t75"><v:imagedata o:title="logo"/></v:shape></xml>"##,
);

fn build_vml(cells: &[&str], with_control: bool) -> String {
    let mut shapes: String = cells
        .iter()
        .enumerate()
        .map(|(index, a1)| vml_shape(1025 + index as u32, a1))
        .collect();
    if with_control {
        shapes.push_str(CONTROL_SHAPE);
    }
    format!(
        concat!(
            r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" "#,
            r#"xmlns:o="urn:schemas-microsoft-com:office:office" "#,
            r#"xmlns:x="urn:schemas-microsoft-com:office:excel">"#,
            r#"<o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout>"#,
            r#"<v:shapetype id="_x0000_t202"/>{}</xml>"#,
        ),
        shapes
    )
}

pub(crate) fn write_fixture(path: &Path, fixture: &Fixture<'_>) {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    if fixture.with_header_row {
        sheet.write_string(0, 0, "Num").unwrap();
        sheet.write_string(0, 1, "Label").unwrap();
        sheet.write_number(1, 0, 10.0).unwrap();
        sheet.write_string(1, 1, "ten").unwrap();
        sheet.write_number(2, 0, 20.0).unwrap();
        sheet.write_string(2, 1, "twenty").unwrap();
    } else {
        for (row, (number, label)) in [(30.0, "thirty"), (10.0, "ten"), (20.0, "twenty")]
            .into_iter()
            .enumerate()
        {
            sheet.write_number(row as u32, 0, number).unwrap();
            sheet.write_string(row as u32, 1, label).unwrap();
        }
    }
    if fixture.with_text_numbers {
        sheet.write_string(0, 2, "42").unwrap();
        sheet.write_string(1, 2, "99").unwrap();
    }
    if fixture.second_sheet {
        let second = source.add_worksheet();
        second.write_number(0, 0, 1.0).unwrap();
    }
    let base = source.save_to_buffer().unwrap();

    let mut archive = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::FileOptions::default();
    let mut existing_rels = None;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        if name.eq_ignore_ascii_case("xl/worksheets/_rels/sheet1.xml.rels") {
            existing_rels = Some(String::from_utf8(body).unwrap());
            continue;
        }
        if fixture.persons.is_some() && name.eq_ignore_ascii_case("xl/_rels/workbook.xml.rels") {
            let xml = String::from_utf8(body).unwrap().replacen(
                "</Relationships>",
                concat!(
                    r#"<Relationship Id="rId99" "#,
                    r#"Type="http://schemas.microsoft.com/office/2017/10/relationships/person" "#,
                    r#"Target="persons/person.xml"/></Relationships>"#,
                ),
                1,
            );
            body = xml.into_bytes();
        }
        if name == "xl/worksheets/sheet1.xml" {
            let mut xml = String::from_utf8(body).unwrap();
            if !xml.contains("xmlns:r=") {
                xml = xml.replacen(
                    "<worksheet",
                    r#"<worksheet xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#,
                    1,
                );
            }
            if fixture.with_array_formula {
                xml = xml.replacen(
                    "</sheetData>",
                    concat!(
                        r#"<row r="4"><c r="C4"><f t="array" ref="C4:C5">A1:A2*2</f><v>60</v></c></row>"#,
                        r#"<row r="5"><c r="C5"><v>20</v></c></row></sheetData>"#,
                    ),
                    1,
                );
            }
            if fixture.with_merge {
                xml = xml.replacen(
                    "</sheetData>",
                    r#"</sheetData><mergeCells count="1"><mergeCell ref="F1:G2"/></mergeCells>"#,
                    1,
                );
            }
            let mut drawings = String::from(r#"<legacyDrawing r:id="rId10"/>"#);
            if fixture.with_header_picture {
                drawings.push_str(r#"<legacyDrawingHF r:id="rId14"/>"#);
            }
            xml = xml.replacen("</worksheet>", &format!("{drawings}</worksheet>"), 1);
            body = xml.into_bytes();
        }
        out.start_file(name, options).unwrap();
        out.write_all(&body).unwrap();
    }

    let mut extra_rels = String::from(concat!(
        r#"<Relationship Id="rId10" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/>"#,
        r#"<Relationship Id="rId11" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/>"#,
    ));
    if fixture.threaded.is_some() {
        extra_rels.push_str(
            r#"<Relationship Id="rId12" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/threadedComment1.xml"/>"#,
        );
    }
    if fixture.with_header_picture {
        extra_rels.push_str(
            r#"<Relationship Id="rId14" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vmlDrawing2.vml"/>"#,
        );
    }
    let rels = match existing_rels {
        Some(existing) => existing.replacen(
            "</Relationships>",
            &format!("{extra_rels}</Relationships>"),
            1,
        ),
        None => format!(
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
                "{}</Relationships>",
            ),
            extra_rels
        ),
    };
    out.start_file("xl/worksheets/_rels/sheet1.xml.rels", options)
        .unwrap();
    out.write_all(rels.as_bytes()).unwrap();
    out.start_file("xl/comments1.xml", options).unwrap();
    out.write_all(fixture.comments.as_bytes()).unwrap();
    out.start_file("xl/drawings/vmlDrawing1.vml", options)
        .unwrap();
    let mut vml = build_vml(fixture.vml_cells, fixture.with_form_control);
    if fixture.with_foreign_shape {
        vml = vml.replace("</xml>", "<v:rect/></xml>");
    }
    out.write_all(vml.as_bytes()).unwrap();
    if let Some(threaded) = fixture.threaded {
        out.start_file("xl/threadedComments/threadedComment1.xml", options)
            .unwrap();
        out.write_all(threaded.as_bytes()).unwrap();
    }
    if let Some(persons) = fixture.persons {
        out.start_file("xl/persons/person.xml", options).unwrap();
        out.write_all(persons.as_bytes()).unwrap();
    }
    if fixture.with_header_picture {
        out.start_file("xl/drawings/vmlDrawing2.vml", options)
            .unwrap();
        out.write_all(HEADER_PICTURE_VML.as_bytes()).unwrap();
    }
    std::fs::write(path, out.finish().unwrap().into_inner()).unwrap();
}

pub(crate) fn read_part(path: &Path, name: &str) -> String {
    let bytes = std::fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut entry = archive.by_name(name).unwrap();
    let mut text = String::new();
    entry.read_to_string(&mut text).unwrap();
    text
}

pub(crate) fn note_summary(book: &Workbook, sheet: SheetId) -> Vec<(CellPos, NoteKind, String)> {
    book.cell_notes(sheet)
        .unwrap()
        .iter()
        .map(|note| (note.at, note.kind, note.text.to_string()))
        .collect()
}

pub(crate) fn save_over(book: &Workbook, path: &Path) {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
    save_xlsx(snapshot).unwrap();
}
