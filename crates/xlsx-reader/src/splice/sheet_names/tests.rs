use std::io::{self, Read};

use proptest::prelude::*;

use super::{
    MAX_FORMULA_BYTES, Place, Renamed, RowFormulas, SheetRenames, names_renamed_sheet,
    percent_encoded, reads_several_sheets, with_sheets_renamed_in_xml,
};
use crate::is_cannot_splice;
use crate::stream::CHUNK_BYTES;

fn renamed(xml: &str, renames: &[(&str, &str)]) -> io::Result<Option<String>> {
    with_sheets_renamed_in_xml(xml, &SheetRenames::new(renames.iter().copied()))
}

fn assert_renamed(before: &str, after: &str) {
    let renames = [("Data", "R&D's \"plan\"")];
    assert_eq!(renamed(before, &renames).unwrap().as_deref(), Some(after));
}

fn assert_kept(xml: &str) {
    assert_eq!(renamed(xml, &[("Data", "New")]).unwrap(), None, "{xml}");
}

fn assert_refused(xml: &str) {
    let error = renamed(xml, &[("Data", "New")]).unwrap_err();
    assert!(is_cannot_splice(&error), "{xml}: {error}");
}

#[test]
fn every_place_that_names_a_sheet_gets_the_new_name_escaped() {
    const NEW: &str = "&apos;R&amp;D&apos;&apos;s &quot;plan&quot;&apos;";
    for (before, after) in [
        ("<c:s><c:f>Data!$A$1:$A$3</c:f></c:s>", format!("<c:s><c:f>{NEW}!$A$1:$A$3</c:f></c:s>")),
        ("<a><xm:f>'data'!A1</xm:f></a>", format!("<a><xm:f>{NEW}!A1</xm:f></a>")),
        ("<a><formula1>Data&#33;$A$1</formula1></a>", format!("<a><formula1>{NEW}!$A$1</formula1></a>")),
        (
            "<a><hyperlink ref=\"A1\" location='Data!B2' display=\"Data!B2\"/></a>",
            format!("<a><hyperlink ref=\"A1\" location='{NEW}!B2' display=\"Data!B2\"/></a>"),
        ),
        ("<x><x:FmlaLink>Data!$C$1</x:FmlaLink></x>", format!("<x><x:FmlaLink>{NEW}!$C$1</x:FmlaLink></x>")),
        ("<cfvo type=\"num\" val=\"Data!$A$1\"/>", format!("<cfvo type=\"num\" val=\"{NEW}!$A$1\"/>")),
        ("<xdr:sp textlink=\"Data!$A$1\"/>", format!("<xdr:sp textlink=\"{NEW}!$A$1\"/>")),
        (
            "<a><worksheetSource ref=\"A1:B3\" sheet=\"Data\"/></a>",
            "<a><worksheetSource ref=\"A1:B3\" sheet=\"R&amp;D&apos;s &quot;plan&quot;\"/></a>".to_string(),
        ),
        (
            "<R><Relationship Id=\"rId1\" Target=\"#Data!A1\"/></R>",
            "<R><Relationship Id=\"rId1\" Target=\"#&apos;R&amp;D&apos;&apos;s%20%22plan%22&apos;!A1\"/></R>".to_string(),
        ),
    ] {
        assert_renamed(before, &after);
    }
}

#[test]
fn only_sheets_that_went_past_each_other_keep_a_part_from_a_copy() {
    let in_file = [(1, "Data"), (2, "My Sheet"), (3, "Q&A's"), (4, "Año")];
    // `Data` went past `My Sheet` alone.
    let moved = SheetRenames::moved(in_file, &[2, 1, 3, 4]);
    for (formula, passed) in [
        ("'Data:My Sheet'!$A$1", true),
        ("'my sheet:DATA'!$A$1", true),
        ("'Data:Q&A''s'!$A$1", false),
        ("Data:Año!$A$1", false),
        ("Data!$A$1:$A$3", false),
        // The quote left open keeps these from being read.
        ("'Data:My Sheet'!$A$1&\"", true),
        ("SUM('Data':'My Sheet'!$A$1)&\"", true),
        ("SUM(data:'my sheet'!$A$1)&\"", true),
        ("'Data:Q&A''s'!$A$1&\"", false),
        ("'Q&A''s:Año'!$A$1&\"", false),
        ("Data!$A$1:$A$3,'My Sheet'!$A$1&\"", false),
        ("Data!$A$1:'My Sheet'!$B$2&\"", false),
        (": Data, My Sheet!&\"", false),
        ("Data:My Sheet&\"", false),
    ] {
        let part = format!("<c><f>{}</f></c>", super::escaped(formula));
        let named = names_renamed_sheet(part.as_bytes(), &moved, RowFormulas::OfThePart);
        assert_eq!(named.unwrap(), passed, "{formula}");
    }
}

#[test]
fn of_two_sheets_alike_in_upper_case_the_one_spelled_so_is_meant() {
    let in_file = [(1, "Straße"), (2, "Data"), (3, "STRASSE")];
    // `Straße` went past `Data`, and `STRASSE` stayed.
    let moved = SheetRenames::moved(in_file, &[2, 1, 3]);
    for (formula, passed) in [
        ("Straße:Data!A1", true),
        ("strasse:Data!A1", true),
        ("Data:STRASSE!A1", false),
        ("'Straße':Data!A1&\"", true),
        ("Data:'STRASSE'!A1&\"", false),
    ] {
        let part = format!("<c><f>{}</f></c>", super::escaped(formula));
        let named = names_renamed_sheet(part.as_bytes(), &moved, RowFormulas::OfThePart);
        assert_eq!(named.unwrap(), passed, "{formula}");
    }
}

#[test]
fn a_worksheet_tells_whether_it_reads_several_sheets_outside_its_rows() {
    for (held, several) in [
        (
            "<sheetData><row><c><f>SUM(Data:Plots!A1)</f></c></row></sheetData>",
            false,
        ),
        (
            "<hyperlinks><hyperlink location=\"Data!A1:B2\"/></hyperlinks>",
            false,
        ),
        (
            "<dataValidations><dataValidation prompt=\"Data:Plots!A1\"/></dataValidations>",
            false,
        ),
        ("<extLst><xm:f>Data!A2:A4</xm:f></extLst>", false),
        ("<extLst><xm:f>Data:Plots!A2:A4</xm:f></extLst>", true),
        (
            "<extLst><xm:f>&apos;Data:My Plots&apos;&#33;A2</xm:f></extLst>",
            true,
        ),
        (
            "<controls><controlPr linkedCell=\"Data:Plots!A1\"/></controls>",
            true,
        ),
        ("<extLst><xm:f>Data:<!-- -->Plots!A2</xm:f></extLst>", true),
    ] {
        let worksheet = format!("<worksheet>{held}</worksheet>");
        assert_eq!(reads_several_sheets(&worksheet), several, "{held}");
    }
}

#[test]
fn a_reference_elsewhere_and_prose_stay() {
    for xml in [
        "<c:s><c:f>Other!$A$1</c:f><c:f>[1]Data!$A$1</c:f><c:f>Data2!A1</c:f></c:s>",
        "<a><t>See Data!A1</t></a>",
        "<a descr=\"Data!A1\" name=\"Data\"/>",
        "<a><hyperlink r:id=\"rId1\" location=\"Data!B2\"/></a>",
        "<a><worksheetSource r:id=\"rId1\" sheet=\"Data\"/></a>",
        "<R><Relationship Target=\"other.xlsx#Data!A1\" TargetMode=\"External\"/></R>",
        "<sst><si><f>Data!A1</f></si></sst>",
        "<c:s><c:f>Data😀!$A$1</c:f><c:f>Sales📈Data!A1</c:f><c:f>Data\u{301}!A1</c:f></c:s>",
        "<a><!-- x --><unknown>text<!-- x --></unknown><!-- x --><other>Other!A1</other></a>",
        "not <xml",
        "",
    ] {
        assert_kept(xml);
    }
    let picture = [0x89, b'P', b'N', b'G', b'<', 0xFF, b'!'];
    let renames = SheetRenames::new([("Data", "New")]);
    let mut copied = Vec::new();
    Renamed::new(&picture[..], &renames, RowFormulas::OfThePart)
        .read_to_end(&mut copied)
        .unwrap();
    assert_eq!(copied, picture);
}

#[test]
fn a_reference_that_is_not_certain_is_refused() {
    for xml in [
        "<c:s><c:f>Data:Other!$A$1</c:f></c:s>",
        "<c:s><c:f>My\u{A0}Data!$A$1</c:f></c:s>",
        "<c:s><c:f>'Data!$A$1</c:f></c:s>",
        "<c:s><c:f>Da<!-- -->ta!$A$1</c:f></c:s>",
        "<c:s><c:f><![CDATA[Data!$A$1]]></c:f></c:s>",
        "<!DOCTYPE a [<!ENTITY d \"Data\">]><a><f>&d;!A1</f></a>",
        "<a><f>&d;!A1</f></a>",
        "<a unknown=\"Data!A1\"/>",
        "<a><unknown>Data!A1</unknown></a>",
        "<a><unknown><![CDATA[Data!A1]]></unknown></a>",
        "<a><unknown>Da<!-- -->ta!A1</unknown></a>",
        "<a><unknown>Data<?x?>\n<!-- -->!A1</unknown></a>",
        "<a><unknown sheet=\"Data\"/></a>",
        "<a x=\"Data!A1\" y></a>",
        "<a><f>Data!A1",
        "\u{feff}<a><unknown>Data!A1</unknown></a>",
    ] {
        assert_refused(xml);
    }
    let renames = SheetRenames::new([("Data", "New")]);
    let utf16: Vec<u8> = "\u{feff}<a><f>Data!A1</f></a>"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    for bytes in [&utf16[..], &utf16[2..]] {
        let mut out = Vec::new();
        let error = Renamed::new(bytes, &renames, RowFormulas::OfThePart)
            .read_to_end(&mut out)
            .unwrap_err();
        assert!(is_cannot_splice(&error), "{error}");
    }
}

#[test]
fn a_formula_the_new_name_makes_too_long_is_refused() {
    let formula = |rows: usize| {
        let list = vec!["Data!A1"; rows].join(",");
        format!("<a><f>{list}</f></a>")
    };
    // 1,024 references of 8 characters, commas included, less the last comma: 8,191.
    let same_length = renamed(&formula(1_024), &[("Data", "Date")]).unwrap();
    assert!(same_length.is_some());
    let error = renamed(&formula(1_024), &[("Data", "Dates")]).unwrap_err();
    assert!(is_cannot_splice(&error));
}

#[test]
fn a_long_text_is_copied_unless_it_may_name_a_sheet() {
    let long = "x".repeat(MAX_FORMULA_BYTES * 3);
    assert_kept(&format!("<a><unknown>{long}</unknown></a>"));
    assert_refused(&format!("<a><unknown>{long}!</unknown></a>"));
}

#[test]
fn a_character_reference_cut_in_two_by_a_long_text_is_refused() {
    // The first window ends right after the `&`.
    let head = "<a><unknown>";
    let long = "x".repeat(CHUNK_BYTES - head.len() - 1);
    assert_refused(&format!("{head}{long}&#33;{long}</unknown></a>"));
}

// However long a text is, a step holds no more than a window of it.
#[test]
fn a_long_text_is_copied_a_window_at_a_time() {
    let renames = SheetRenames::new([("Data", "New")]);
    let long = "x".repeat(CHUNK_BYTES * 20);
    for xml in [
        format!("<a><t>{long}</t></a>"),
        format!("<a><unknown>{long}</unknown></a>"),
        format!("<worksheet><sheetData>{long}</sheetData></worksheet>"),
        format!("<a/>{long}"),
        format!("picture{long}"),
    ] {
        let mut part = Renamed::new(xml.as_bytes(), &renames, RowFormulas::OfTheModel);
        let mut copy = Vec::new();
        while part.place != Place::End {
            part.ready.clear();
            part.step().unwrap();
            assert!(part.ready.len() <= 2 * CHUNK_BYTES);
            copy.extend_from_slice(&part.ready);
        }
        assert!(copy == xml.as_bytes());
        let named = names_renamed_sheet(xml.as_bytes(), &renames, RowFormulas::OfTheModel);
        assert!(!named.unwrap());
    }
}

#[test]
fn a_character_a_part_cannot_hold_is_coded_or_refused() {
    assert_eq!(percent_encoded("a\u{1}\u{7f}\u{85}é"), "a%01%7F%C2%85é");
    for new in ["a\u{1}b", "a\u{FFFE}b", "a\u{FFFF}b"] {
        for xml in [
            "<a><f>Data!A1</f></a>",
            "<a textlink=\"Data!A1\"/>",
            "<a><dataRef sheet=\"Data\"/></a>",
        ] {
            let error = renamed(xml, &[("Data", new)]).unwrap_err();
            assert!(is_cannot_splice(&error), "{xml}: {error}");
        }
    }
    let target = "<R><Relationship Target=\"#Data!A1\"/></R>";
    assert!(renamed(target, &[("Data", "a\u{FFFE}b")]).is_err());
}

fn copied(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let renames = SheetRenames::new([("Data", "New")]);
    let mut copy = Vec::new();
    Renamed::new(bytes, &renames, RowFormulas::OfThePart).read_to_end(&mut copy)?;
    Ok(copy)
}

#[test]
fn markup_the_first_window_does_not_show_is_refused() {
    let xml = "<a><f>Data!A1</f></a>";
    let utf16: Vec<u8> = xml.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let utf32: Vec<u8> = xml
        .chars()
        .flat_map(|c| u32::from(c).to_be_bytes())
        .collect();
    let after_blank = format!("{}{xml}", " ".repeat(CHUNK_BYTES));
    let spaced = [&[0, b' '][..], &utf16].concat();
    for bytes in [&utf16[..], &utf32, &spaced, after_blank.as_bytes()] {
        assert!(is_cannot_splice(&copied(bytes).unwrap_err()));
    }
    // An icon, and a part with nothing but blank space.
    for bytes in [&[0, 0, 1, 0, 1, 0, b'<', b'!'][..], b" \n "] {
        assert_eq!(copied(bytes).unwrap(), bytes);
    }
}

#[test]
fn a_part_in_another_encoding_is_refused_when_it_can_name_a_sheet() {
    let declared = |encoding: &str, root: &str| {
        format!("<?xml version=\"1.0\" encoding=\"{encoding}\"?><{root}><f>x</f></{root}>")
    };
    for encoding in ["windows-1252", "UTF-16", "ISO-2022-JP", "US-ASCII"] {
        assert_refused(&declared(encoding, "a"));
        assert_kept(&declared(encoding, "sst"));
    }
    assert_refused("<?xml version='1.0' encoding='utf-8?><a/>");
    assert_kept(&declared("utf-8", "a"));
    assert_kept("<?xml version=\"1.0\"?><a><f>x</f></a>");
}

#[test]
fn the_rows_of_a_worksheet_of_the_model_are_left_alone() {
    let xml = "<worksheet><sheetData><row r=\"1\"><c r=\"A1\"><f>Data!A1</f></c></row></sheetData>\
               <extLst><xm:f>Data!A1</xm:f></extLst></worksheet>";
    let renames = SheetRenames::new([("Data", "New")]);
    let mut copy = String::new();
    Renamed::new(xml.as_bytes(), &renames, RowFormulas::OfTheModel)
        .read_to_string(&mut copy)
        .unwrap();
    assert_eq!(copy, xml.replace("<xm:f>Data", "<xm:f>New"));
    let rows_only = xml.replace("<xm:f>Data!A1</xm:f>", "");
    for (rows, named) in [
        (RowFormulas::OfTheModel, false),
        (RowFormulas::OfThePart, true),
    ] {
        assert_eq!(
            names_renamed_sheet(rows_only.as_bytes(), &renames, rows).unwrap(),
            named
        );
    }
}

#[test]
fn a_pivot_chart_keeps_the_way_its_source_is_quoted() {
    let source =
        |name: &str| format!("<c><c:pivotSource><c:name>{name}</c:name></c:pivotSource></c>");
    for (old, new, before, after) in [
        ("Data", "New", "[Book.xlsx]Data!P1", "[Book.xlsx]New!P1"),
        (
            "My data",
            "My new",
            "[a'!.xlsx]My data!P1",
            "[a&apos;!.xlsx]My new!P1",
        ),
        (
            "My data",
            "My new",
            "[B.xlsx]'My data'!P1",
            "[B.xlsx]&apos;My new&apos;!P1",
        ),
    ] {
        assert_eq!(
            renamed(&source(before), &[(old, new)]).unwrap(),
            Some(source(after))
        );
    }
    let error = renamed(&source("[B.xlsx]Data!P1"), &[("Data", "My new")]).unwrap_err();
    assert!(is_cannot_splice(&error));
    // The name of anything but the source is prose.
    assert_kept("<c><c:pivotSource/><c:name>[B.xlsx]Other!P1</c:name></c>");
}

#[test]
fn a_sheet_called_with_a_symbol_is_followed_without_quotes() {
    for old in ["Data😀", "Cafe\u{301}"] {
        assert_eq!(
            renamed(&format!("<a><f>{old}!$A$1</f></a>"), &[(old, "New")]).unwrap(),
            Some("<a><f>New!$A$1</f></a>".to_string())
        );
    }
}

#[test]
fn a_bracket_after_a_followed_reference_is_escaped() {
    assert_eq!(
        renamed("<a><f>Data!A1\"\"?></f></a>", &[("Data", "New")]).unwrap(),
        Some("<a><f>New!A1&quot;&quot;?&gt;</f></a>".to_string())
    );
}

#[test]
fn two_sheets_swap_their_names() {
    let xml = "<a><f>One!A1+Two!B1</f><dataRef sheet=\"Two\"/></a>";
    assert_eq!(
        renamed(xml, &[("One", "Two"), ("Two", "One")]).unwrap(),
        Some("<a><f>Two!A1+One!B1</f><dataRef sheet=\"One\"/></a>".to_string())
    );
}

proptest! {
    #[test]
    fn any_bytes_are_copied_or_refused(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
        let renames = SheetRenames::new([("Data", "New")]);
        let mut copy = Vec::new();
        let mut part = Renamed::new(&bytes[..], &renames, RowFormulas::OfThePart);
        if part.read_to_end(&mut copy).is_ok() && !part.changed {
            prop_assert_eq!(copy, bytes);
        }
    }

    #[test]
    fn any_markup_is_copied_or_refused(xml in "(<a>|</a>|<f>|</f>|<f x=\"|\"/>|Data!A1|'|&#33;|<!--|-->|<\\?|\\?>|é|sheet=|\"){0,24}") {
        let renames = [("Data", "New")];
        let plain = |xml: &str| {
            let quotes = xml.replace("&apos;", "'").replace("&quot;", "\"");
            quotes.replace("&#33;", "!").replace("&gt;", ">")
        };
        if let Ok(Some(copy)) = renamed(&xml, &renames) {
            prop_assert_eq!(plain(&copy.replace("New", "Data")), plain(&xml));
        }
    }

    #[test]
    fn any_name_reads_back_as_the_sheet_it_names(new in "[^\\\\/*?:\\[\\]!\\p{C}]{1,31}") {
        let xml = "<a><f>Data!A1</f><dataRef sheet=\"Data\"/></a>";
        let Some(copy) = renamed(xml, &[("Data", &new)]).unwrap() else {
            return Err(TestCaseError::fail("the sheet is named"));
        };
        let document = roxmltree::Document::parse(&copy).unwrap();
        let sheet = document.descendants().find_map(|node| node.attribute("sheet"));
        prop_assert_eq!(sheet, Some(new.as_str()));
        prop_assert_eq!(renamed(&copy, &[(&new, "Data")]).unwrap(), Some(xml.to_string()));
    }
}

#[test]
fn a_renamed_formula_keeps_the_line_ends_xml_reads() {
    let xml = "<a><f>Data!A1&amp;\"x\r\ny&#13;\"</f></a>";
    assert_eq!(
        renamed(xml, &[("Data", "New")]).unwrap().as_deref(),
        Some("<a><f>New!A1&amp;&quot;x&#10;y&#13;&quot;</f></a>")
    );
}
