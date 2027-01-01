// A save that writes every part, as one into a file of another kind does, keeps the settings of
// xl/workbook.xml that Zenkai does not know, and tells of the ones it cannot keep (#1169).
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use zenkai_engine::{
    Engine, SaveTarget, Unsupported, Workbook, XlsxReader, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, SheetId};

const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];
const WORKBOOK_PART: &str = "xl/workbook.xml";
const COMPATIBILITY: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
// Only a save that copies the part from the file keeps it.
const COPIED: &str = r#"<fileVersion appName="xl"/>"#;

const ROOT: &str = concat!(
    r#"<workbook xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" "#,
    r#"mc:Ignorable="x15 made xr xr2" xmlns:made="urn:made-up" "#,
    r#"xmlns:x15="http://schemas.microsoft.com/office/spreadsheetml/2010/11/main" "#,
    r#"xmlns:xr="http://schemas.microsoft.com/office/spreadsheetml/2014/revision" "#,
    r#"xmlns:xr2="http://schemas.microsoft.com/office/spreadsheetml/2015/revision2" "#,
);
const BEFORE_VIEWS: &str = concat!(
    r#"<fileSharing readOnlyRecommended="1" userName="Ana &amp; Co"/>"#,
    r#"<workbookPr codeName="Libro" filterPrivacy="1" defaultThemeVersion="202300" made:kept="1"/>"#,
    r#"<mc:AlternateContent><mc:Choice Requires="x15"><x15ac:absPath url="C:\Ana\" "#,
    r#"xmlns:x15ac="http://schemas.microsoft.com/office/spreadsheetml/2010/11/ac"/>"#,
    r#"</mc:Choice></mc:AlternateContent>"#,
    r#"<xr:revisionPtr revIDLastSave="0" documentId="13_ncr:1_{0}"/>"#,
);
const VIEW: &str = concat!(
    r#"<workbookView xWindow="-120" yWindow="30" windowWidth="20000" windowHeight="9000" "#,
    r#"tabRatio="700" showSheetTabs="0" firstSheet="1" "#,
    r#"xr2:uid="{00000000-0000-0000-0000-000000000001}" "#,
);
const CALCULATION: &str = r#"<calcPr calcId="191029" iterate="1" made:precise="2"/>"#;
const AFTER_NAMES: &str = concat!(
    r#"<fileRecoveryPr autoRecover="0" repairLoad="1"/><extLst>"#,
    r#"<ext uri="{AAAAAAAA-0000-0000-0000-000000000001}" xmlns:own="urn:own">"#,
    r#"<own:setting level="3" own:note="a &lt; b"><own:part on="1"/></own:setting></ext>"#,
    r#"<ext uri="{140A7094-0E35-4892-8432-C4D2E57EDEB5}">"#,
    r#"<x15:workbookPr chartTrackingRefBase="1"/></ext></extLst>"#,
);

// What a whole save makes of them, in the order of the schema.
const KEPT: [&str; 12] = [
    "fileSharing readOnlyRecommended=1 userName=Ana & Co",
    "workbookPr codeName=Libro defaultThemeVersion=202300 filterPrivacy=1 {urn:made-up}kept=1",
    "bookViews",
    "workbookView activeTab=0 showSheetTabs=0 tabRatio=700 windowHeight=9000 windowWidth=20000 xWindow=-120 yWindow=30",
    "calcPr iterate=1 {urn:made-up}precise=2",
    "fileRecoveryPr autoRecover=0",
    "extLst",
    "ext uri={AAAAAAAA-0000-0000-0000-000000000001}",
    "{urn:own}setting level=3 {urn:own}note=a < b",
    "{urn:own}part on=1",
    "ext uri={140A7094-0E35-4892-8432-C4D2E57EDEB5}",
    "{http://schemas.microsoft.com/office/spreadsheetml/2010/11/main}workbookPr chartTrackingRefBase=1",
];

fn workbook_part(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name(WORKBOOK_PART)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

// The file with each part as `change` gives it from its name and its text, and with `added`.
fn rewrite(path: &Path, change: impl Fn(&str, String) -> String, added: &[(&str, String)]) {
    let mut plain = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..plain.len() {
        let mut entry = plain.by_index(index).unwrap();
        if entry.is_dir() {
            continue;
        }
        let mut text = String::new();
        entry.read_to_string(&mut text).unwrap();
        zip.start_file(entry.name(), zip::write::FileOptions::default())
            .unwrap();
        let text = change(entry.name(), text);
        zip.write_all(text.as_bytes()).unwrap();
    }
    for (name, text) in added {
        zip.start_file(*name, zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    std::fs::write(path, zip.finish().unwrap().into_inner()).unwrap();
}

// A workbook of three sheets, open on the first, whose workbook part has each of `changes`.
fn file_with(dir: &Path, changes: &[(&str, &str)]) -> PathBuf {
    let path = dir.join("book.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    book.add_sheet().unwrap();
    book.select_sheet(SheetId(0));
    save(&book, &path);
    let change = |name: &str, mut text: String| {
        if name == WORKBOOK_PART {
            text = text.replacen("<bookViews>", &format!("{COPIED}<bookViews>"), 1);
            for (from, to) in changes {
                assert!(text.contains(from), "{from} {text}");
                text = text.replacen(from, to, 1);
            }
        }
        text
    };
    rewrite(&path, change, &[]);
    path
}

fn file_with_settings(dir: &Path) -> PathBuf {
    let before_views = format!("{BEFORE_VIEWS}<bookViews>");
    let after_names = format!("{AFTER_NAMES}</workbook>");
    file_with(
        dir,
        &[
            ("<workbook ", ROOT),
            ("<bookViews>", &before_views),
            ("<workbookView ", VIEW),
            ("<calcPr/>", CALCULATION),
            ("</workbook>", &after_names),
        ],
    )
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None, "{reader:?}");
    opened.workbook
}

fn save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

// Another kind of file, so no part is copied.
fn saved_whole(book: &Workbook, dir: &Path) -> PathBuf {
    let path = dir.join("whole.xlsm");
    if path.exists() {
        std::fs::remove_file(&path).unwrap();
    }
    save(book, &path);
    assert!(
        !workbook_part(&path).contains(COPIED),
        "the part was copied"
    );
    path
}

fn expanded(namespace: Option<&str>, name: &str) -> String {
    match namespace {
        Some(namespace) if !namespace.ends_with("/spreadsheetml/2006/main") => {
            format!("{{{namespace}}}{name}")
        }
        _ => name.to_string(),
    }
}

// Every element of the workbook part but its sheets, its names and its links to other workbooks,
// with its attributes sorted.
fn settings(path: &Path) -> Vec<String> {
    let part = workbook_part(path);
    let document = roxmltree::Document::parse(&part).unwrap();
    document
        .root_element()
        .children()
        .filter(|node| {
            let listed = ["sheets", "externalReferences", "definedNames"];
            !listed.contains(&node.tag_name().name())
        })
        .flat_map(|node| node.descendants())
        .filter(roxmltree::Node::is_element)
        .map(|node| {
            let mut attributes: Vec<String> = node
                .attributes()
                .map(|held| {
                    let name = expanded(held.namespace(), held.name());
                    format!(" {name}={}", held.value())
                })
                .collect();
            attributes.sort();
            let tag = node.tag_name();
            format!(
                "{}{}",
                expanded(tag.namespace(), tag.name()),
                attributes.concat()
            )
        })
        .collect()
}

fn setting(path: &Path, name: &str) -> Option<String> {
    settings(path)
        .into_iter()
        .find(|setting| setting.split(' ').next() == Some(name))
}

#[test]
fn a_whole_save_keeps_the_settings_zenkai_does_not_know() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let source = file_with_settings(dir.path());
        let whole = saved_whole(&open(&source, reader), dir.path());
        assert_eq!(settings(&whole), KEPT, "{reader:?}");
        for reader in READERS {
            open(&whole, reader);
        }
    }
}

// Excel refuses a file with a prefix that nothing declares.
#[test]
fn the_prefixes_a_reader_may_skip_are_declared_and_listed() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_with_settings(dir.path());
    let whole = saved_whole(&open(&source, XlsxReader::Fast), dir.path());
    let part = workbook_part(&whole);
    let document = roxmltree::Document::parse(&part).unwrap();
    let root = document.root_element();
    let listed: Vec<&str> = root
        .attribute((COMPATIBILITY, "Ignorable"))
        .unwrap()
        .split(' ')
        .collect();
    assert!(listed.contains(&"made"), "{listed:?}");
    for prefix in listed {
        assert!(
            root.lookup_namespace_uri(Some(prefix)).is_some(),
            "{prefix}"
        );
    }
}

// Excel 365 keeps there how LEN and MID count an emoji.
#[test]
fn a_whole_save_keeps_the_compatibility_version_of_a_file_of_excel() {
    let dir = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../vendor/ironcalc/tests/DynamicArrays.xlsx");
    let name = "{http://schemas.microsoft.com/office/spreadsheetml/2024/workbookCompatibilityVersion}version";
    for reader in READERS {
        let opened = open_xlsx_with(&source, reader).unwrap();
        let whole = saved_whole(&opened.workbook, dir.path());
        assert_eq!(
            setting(&whole, name),
            Some(format!("{name} setVersion=2")),
            "{reader:?}"
        );
    }
}

fn assert_kept(path: &Path) {
    let settings: Vec<String> = settings(path)
        .into_iter()
        .map(|setting| setting.replace("activeTab=1", "activeTab=0"))
        .collect();
    assert_eq!(settings, KEPT);
}

const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

fn add_link_to_another_workbook(path: &Path) {
    let change = |name: &str, text: String| {
        let (before, added) = match name {
            "[Content_Types].xml" => (
                "</Types>",
                r#"<Override PartName="/xl/externalLinks/externalLink1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.externalLink+xml"/>"#.to_string(),
            ),
            "xl/_rels/workbook.xml.rels" => (
                "</Relationships>",
                format!(
                    r#"<Relationship Id="rIdOther" Type="{RELATIONSHIPS}/externalLink" Target="externalLinks/externalLink1.xml"/>"#
                ),
            ),
            WORKBOOK_PART => (
                "<definedNames>",
                r#"<externalReferences><externalReference r:id="rIdOther"/></externalReferences>"#
                    .to_string(),
            ),
            _ => return text,
        };
        assert!(text.contains(before), "{name}: {text}");
        text.replacen(before, &format!("{added}{before}"), 1)
            .replacen(
                "</definedNames>",
                r#"<definedName name="Prices">[1]List!$A$1</definedName></definedNames>"#,
                1,
            )
    };
    let link = format!(
        r#"<externalLink xmlns="{MAIN}"><externalBook xmlns:r="{RELATIONSHIPS}" r:id="rId1"><sheetNames><sheetName val="List"/></sheetNames></externalBook></externalLink>"#
    );
    let relationships = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{RELATIONSHIPS}/externalLinkPath" Target="other.xlsx" TargetMode="External"/></Relationships>"#
    );
    rewrite(
        path,
        change,
        &[
            ("xl/externalLinks/externalLink1.xml", link),
            (
                "xl/externalLinks/_rels/externalLink1.xml.rels",
                relationships,
            ),
        ],
    );
}

// The links are put in the same part after the settings.
#[test]
fn the_settings_and_the_links_to_other_workbooks_stay_together() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let source = file_with_settings(dir.path());
        add_link_to_another_workbook(&source);
        let whole = saved_whole(&open(&source, reader), dir.path());
        assert_eq!(settings(&whole), KEPT, "{reader:?}");
        let part = workbook_part(&whole);
        let document = roxmltree::Document::parse(&part).unwrap();
        let order: Vec<&str> = document
            .root_element()
            .children()
            .filter(roxmltree::Node::is_element)
            .map(|node| node.tag_name().name())
            .collect();
        assert_eq!(
            order,
            [
                "fileSharing",
                "workbookPr",
                "bookViews",
                "sheets",
                "externalReferences",
                "definedNames",
                "calcPr",
                "fileRecoveryPr",
                "extLst",
            ]
        );
        for reader in READERS {
            let reopened = open_xlsx_with(&whole, reader).unwrap();
            assert_eq!(reopened.fallback, None);
            assert_eq!(reopened.unsupported, [Unsupported::ExternalLinks]);
        }
    }
}

// The saves between two whole ones copy the part of the first. Undo may bring another sheet to
// the front.
#[test]
fn the_settings_stay_through_several_saves_with_edits_and_undo_between() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_with_settings(dir.path());
    let mut book = open(&source, XlsxReader::Fast);
    std::fs::remove_file(&source).unwrap();
    let first = saved_whole(&book, dir.path());
    assert_kept(&first);
    book.set_input(SheetId(0), CellPos::default(), "2").unwrap();
    save(&book, &first);
    assert_kept(&first);
    book.delete_sheet(SheetId(1)).unwrap();
    save(&book, &first);
    assert_kept(&first);
    book.undo().unwrap();
    save(&book, &first);
    assert_kept(&first);
    book.undo().unwrap();
    let second = dir.path().join("second.xlsx");
    save(&book, &second);
    assert_kept(&second);
    let third = saved_whole(&open(&second, XlsxReader::IronCalc), dir.path());
    assert_kept(&third);
}

#[test]
fn a_recovery_copy_and_a_workbook_that_left_memory_keep_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_with_settings(dir.path());
    let mut book = open(&source, XlsxReader::Fast);
    book.set_input(SheetId(0), CellPos::default(), "2").unwrap();
    let copy = dir.path().join("recovery.tmp");
    save_xlsx(book.save_snapshot(&copy, SaveTarget::Copy).unwrap()).unwrap();
    let recovered = saved_whole(&open(&copy, XlsxReader::Fast), dir.path());
    assert_eq!(settings(&recovered), KEPT);

    let dump = dir.path().join("dump.bin");
    let kept = book.hibernate(&dump).unwrap();
    drop(book);
    let woken = Workbook::wake(&dump, &kept).unwrap();
    assert_eq!(settings(&saved_whole(&woken, dir.path())), KEPT);
}

#[test]
fn what_zenkai_changes_itself_is_written_as_the_workbook_has_it() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_with(
        dir.path(),
        &[
            (
                "<bookViews>",
                r#"<workbookPr date1904="1" filterPrivacy="1"/><bookViews>"#,
            ),
            (
                r#"<workbookView activeTab="0"/>"#,
                r#"<workbookView firstSheet="2" activeTab="2" tabRatio="700"/>"#,
            ),
        ],
    );
    let mut book = open(&source, XlsxReader::Fast);
    book.delete_sheet(SheetId(2)).unwrap();
    let whole = saved_whole(&book, dir.path());
    assert_eq!(
        setting(&whole, "workbookPr").unwrap(),
        "workbookPr date1904=1 filterPrivacy=1"
    );
    let view = setting(&whole, "workbookView").unwrap();
    assert!(
        ["0", "1"]
            .iter()
            .any(|tab| view == format!("workbookView activeTab={tab} tabRatio=700")),
        "{view}"
    );
}

#[test]
fn a_value_outside_the_schema_is_left_out_and_the_others_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_with(
        dir.path(),
        &[
            (
                "<bookViews>",
                concat!(
                    r#"<fileSharing userName="Ana" algorithmName="SHA-512" hashValue="no hash"/>"#,
                    r#"<workbookPr showObjects="some" unknown="1" backupFile="yes" "#,
                    r#"codeName="" defaultThemeVersion="-1" filterPrivacy="1"/><bookViews>"#,
                ),
            ),
            (
                "<workbookView ",
                r#"<workbookView tabRatio="1001" xWindow="1.5" showSheetTabs="0" "#,
            ),
        ],
    );
    let whole = saved_whole(&open(&source, XlsxReader::Fast), dir.path());
    assert_eq!(setting(&whole, "fileSharing"), None);
    assert_eq!(
        setting(&whole, "workbookPr").unwrap(),
        "workbookPr filterPrivacy=1"
    );
    assert_eq!(
        setting(&whole, "workbookView").unwrap(),
        "workbookView activeTab=0 showSheetTabs=0"
    );
}

fn with_sharing(dir: &Path, sharing: &str) -> PathBuf {
    let before_views = format!("<fileSharing {sharing}/><bookViews>");
    file_with(dir, &[("<bookViews>", &before_views)])
}

#[test]
fn a_password_to_modify_is_kept_whole() {
    for (sharing, expected) in [
        (
            r#"readOnlyRecommended="1" userName="Ana" algorithmName="SHA-512" hashValue="aGFzaA==" saltValue="c2FsdA==" spinCount="100000""#,
            "fileSharing algorithmName=SHA-512 hashValue=aGFzaA== readOnlyRecommended=1 saltValue=c2FsdA== spinCount=100000 userName=Ana",
        ),
        (
            r#"userName="Ana" reservationPassword="CC1A""#,
            "fileSharing reservationPassword=CC1A userName=Ana",
        ),
    ] {
        for reader in READERS {
            let dir = tempfile::tempdir().unwrap();
            let opened = open_xlsx_with(&with_sharing(dir.path(), sharing), reader).unwrap();
            assert!(opened.unsupported.is_empty(), "{:?}", opened.unsupported);
            let whole = saved_whole(&opened.workbook, dir.path());
            assert_eq!(setting(&whole, "fileSharing").unwrap(), expected);
        }
    }
}

#[test]
fn a_restriction_to_write_that_cannot_be_kept_is_told() {
    for (sharing, is_told) in [
        (r#"readOnlyRecommended="1" spinCount="many""#, true),
        (r#"algorithmName="SHA-512" hashValue="no hash""#, true),
        (r#"reservationPassword="CC1A" spinCount="many""#, true),
        (r#"readOnlyRecommended="0" spinCount="many""#, false),
    ] {
        for reader in READERS {
            let dir = tempfile::tempdir().unwrap();
            let opened = open_xlsx_with(&with_sharing(dir.path(), sharing), reader).unwrap();
            let told: &[Unsupported] = match is_told {
                true => &[Unsupported::UnknownExtensions],
                false => &[],
            };
            assert_eq!(opened.unsupported, told, "{sharing}");
            let whole = dir.path().join("whole.xlsm");
            assert_eq!(save(&opened.workbook, &whole), told, "{sharing}");
            assert_eq!(setting(&whole, "fileSharing"), None, "{sharing}");
        }
    }
}

#[test]
fn a_file_without_settings_is_written_without_them() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_with(dir.path(), &[]);
    let whole = saved_whole(&open(&source, XlsxReader::Fast), dir.path());
    assert_eq!(
        settings(&whole),
        ["bookViews", "workbookView activeTab=0", "calcPr"]
    );
    assert!(!workbook_part(&whole).contains("Ignorable"));
}

const WITHOUT_NAMES: &str = "<definedNames></definedNames>";
const WITH_A_NAME: &str =
    r#"<definedNames><definedName name="Rate">0.2</definedName></definedNames>"#;

fn extension(inside: &str) -> String {
    format!(
        r#"<extLst><ext uri="{{BBBBBBBB-0000-0000-0000-000000000001}}" xmlns:b="urn:bound" xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main">{inside}</ext></extLst></workbook>"#
    )
}

fn file_with_extension(dir: &Path, names: &str, inside: &str) -> PathBuf {
    file_with(
        dir,
        &[(WITHOUT_NAMES, names), ("</workbook>", &extension(inside))],
    )
}

// Each points at something a whole save does not write, or writes elsewhere.
const BOUND: [&str; 6] = [
    r#"<b:cache r:id="rId1"/>"#,
    r#"<b:list><b:item sheetId="1"/></b:list>"#,
    r#"<b:list><b:item sheetName="Sheet1"/></b:list>"#,
    r#"<b:list><b:item><xm:f>Sheet1!$A$1</xm:f></b:item></b:list>"#,
    r#"<b:item range="Sheet1!$A$1"/>"#,
    "<b:definedNames/>",
];

#[test]
fn an_extension_that_points_at_the_package_is_left_out() {
    let model = r#"<b:dataModel><b:modelTables/></b:dataModel>"#;
    for inside in BOUND.into_iter().chain([model]) {
        for reader in READERS {
            let dir = tempfile::tempdir().unwrap();
            let source = file_with_extension(dir.path(), WITHOUT_NAMES, inside);
            let whole = saved_whole(&open(&source, reader), dir.path());
            let part = workbook_part(&whole);
            assert!(!part.contains("urn:bound"), "{inside} {part}");
            assert!(!part.contains("<extLst"), "{inside} {part}");
            open(&whole, reader);
        }
    }
}

#[test]
fn an_extension_that_cannot_be_kept_is_told_only_when_it_is_lost() {
    for inside in BOUND {
        for names in [WITHOUT_NAMES, WITH_A_NAME] {
            for reader in READERS {
                let dir = tempfile::tempdir().unwrap();
                let source = file_with_extension(dir.path(), names, inside);
                let opened = open_xlsx_with(&source, reader).unwrap();
                let told = [Unsupported::UnknownExtensions];
                assert_eq!(opened.unsupported, told, "{inside} {reader:?}");
                let mut book = opened.workbook;
                if reader == XlsxReader::Fast {
                    book.set_input(SheetId(0), CellPos::default(), "2").unwrap();
                    assert!(save(&book, &source).is_empty(), "{inside}");
                    assert!(workbook_part(&source).contains("urn:bound"));
                }
                let whole = dir.path().join("whole.xlsm");
                assert_eq!(save(&book, &whole), told, "{inside} {reader:?}");
                let reopened = open_xlsx_with(&whole, reader).unwrap();
                assert!(reopened.unsupported.is_empty(), "{inside} {reader:?}");
            }
        }
    }
}

#[test]
fn extensions_past_the_limit_are_left_out_and_told() {
    let dir = tempfile::tempdir().unwrap();
    let many: String = (0..20_000).map(|n| format!("{n} ")).collect();
    let inside = format!(
        r#"<b:small on="1"/></ext><ext uri="{{2}}" xmlns:b="urn:bound"><b:large held="{many}"/>"#
    );
    let source = file_with_extension(dir.path(), WITHOUT_NAMES, &inside);
    let opened = open_xlsx_with(&source, XlsxReader::Fast).unwrap();
    assert_eq!(opened.unsupported, [Unsupported::UnknownExtensions]);
    let whole = saved_whole(&opened.workbook, dir.path());
    assert!(setting(&whole, "{urn:bound}small").is_some());
    assert_eq!(setting(&whole, "{urn:bound}large"), None);
}
