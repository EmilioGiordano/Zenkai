// Links to other workbooks that cannot go into another file: each is lost alone and told, and
// a list made to be slow is not followed.
use std::path::Path;
use std::time::{Duration, Instant};

use zenkai_engine::{Engine, EngineError, SaveTarget, Unsupported, Workbook, open_xlsx, save_xlsx};

use super::support::{external_links, part, refusals};
use super::{
    MAIN, Parts, RELATIONSHIPS, Saved, assert_excel_takes, at, edit_parts, link_rels, link_xml,
    linked_file,
};

const FIRST_RELS: &str = "xl/externalLinks/_rels/externalLink1.xml.rels";
const FIRST_XML: &str = "xl/externalLinks/externalLink1.xml";

#[test]
fn a_link_that_cannot_be_kept_is_told_and_the_others_keep_their_place() {
    type Damage = fn(&mut Parts);
    let damages: [(&str, Damage); 3] = [
        ("points into its package", |parts| {
            for (_, text) in parts.iter_mut().filter(|(name, _)| name == FIRST_RELS) {
                *text = text.replace(" TargetMode=\"External\"", "");
            }
        }),
        ("missing", |parts| {
            parts.retain(|(name, _)| name != FIRST_XML);
        }),
        ("not in the relationships", |parts| {
            for (_, text) in parts
                .iter_mut()
                .filter(|(name, _)| name == "xl/_rels/workbook.xml.rels")
            {
                *text = text.replace("Id=\"rId91\"", "Id=\"rId97\"");
            }
        }),
    ];
    for (way, damage) in damages {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("linked.xlsx");
        linked_file(&file);
        edit_parts(&file, damage);
        let mut book = open_xlsx(&file).unwrap().workbook;
        // Another kind of file makes the save write every part.
        let copy = dir.path().join("copy.xlsm");
        let snapshot = book.save_snapshot(&copy, SaveTarget::Document).unwrap();
        assert_eq!(snapshot.dropped(), [Unsupported::ExternalLinks], "{way}");
        assert_eq!(snapshot.kept(), [Unsupported::ExternalLinks], "{way}");
        save_xlsx(snapshot).unwrap();
        let links = external_links(&copy);
        assert_eq!(links.len(), 2, "{way}");
        // The first in the list is the second part, which is whole.
        assert_eq!(
            links[0],
            (link_xml("Precios"), link_rels("Precios")),
            "{way}"
        );
        assert!(
            links[1].0.contains("<sheetName val=\"Otra hoja\"/>"),
            "{way}"
        );
        assert!(links[1].1.contains("xlPathMissing"), "{way}");

        book.add_sheet().unwrap();
        let snapshot = book.save_snapshot(&copy, SaveTarget::Document).unwrap();
        assert_eq!(snapshot.dropped(), [], "{way}: the file no longer has it");
        save_xlsx(snapshot).unwrap();
        assert_excel_takes(&Saved {
            way,
            book,
            file: copy,
        });
    }
}

// `count` entries in the list, each with a relationship of its own, all to the same part.
fn file_with_links(path: &Path, count: usize) {
    linked_file(path);
    edit_parts(path, |parts| {
        for (name, text) in parts.iter_mut() {
            let (close, added): (&str, String) = match name.as_str() {
                "xl/workbook.xml" => (
                    "</externalReferences>",
                    (2..count)
                        .map(|n| format!(r#"<externalReference r:id="many{n}"/>"#))
                        .collect(),
                ),
                "xl/_rels/workbook.xml.rels" => (
                    "</Relationships>",
                    (2..count)
                        .map(|n| {
                            format!(
                                r#"<Relationship Id="many{n}" Type="{RELATIONSHIPS}/externalLink" Target="externalLinks/externalLink1.xml"/>"#
                            )
                        })
                        .collect(),
                ),
                _ => continue,
            };
            *text = text.replace(close, &format!("{added}{close}"));
        }
    });
}

#[test]
fn a_list_of_links_past_the_limit_is_lost_and_told_without_following_it() {
    for (count, kept) in [(1_024, true), (1_025, false), (100_000, false)] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("linked.xlsx");
        file_with_links(&file, count);
        let started = Instant::now();
        let book = open_xlsx(&file).unwrap().workbook;
        let copy = dir.path().join("copy.xlsm");
        let snapshot = book.save_snapshot(&copy, SaveTarget::Document).unwrap();
        let (dropped, listed) = match kept {
            true => (Vec::new(), count),
            false => (vec![Unsupported::ExternalLinks], 2),
        };
        assert_eq!(snapshot.dropped(), dropped, "{count}");
        save_xlsx(snapshot).unwrap();
        // Looking every link up among every relationship takes minutes.
        assert!(started.elapsed() < Duration::from_secs(60), "{count}");
        assert_eq!(external_links(&copy).len(), listed, "{count}");
        assert_eq!(refusals(&copy), Vec::<String>::new(), "{count}");
    }
}

// Excel would refuse the file, and a part for each number up to it could fill the disk. A copy
// for recovery is only read by Zenkai, so it is written.
#[test]
fn a_formula_that_names_a_link_past_the_limit_stops_the_save_and_says_which() {
    for way in ["rows", "sheet", "package"] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("linked.xlsx");
        linked_file(&file);
        let before = std::fs::read(&file).unwrap();
        let mut book = open_xlsx(&file).unwrap().workbook;
        book.set_input(MAIN, at("D1"), "=[5000]Datos!A1+1").unwrap();
        if way == "sheet" {
            book.set_frozen(MAIN, 1, 0).unwrap();
        }
        // Another kind of file makes the save write every part.
        let target = match way {
            "package" => dir.path().join("linked.xlsm"),
            _ => file.clone(),
        };
        let refused = book.save_snapshot(&target, SaveTarget::Document);
        assert!(
            matches!(refused, Err(EngineError::UnlistedLink(5000))),
            "{way}"
        );
        assert_eq!(std::fs::read(&file).unwrap(), before);
        let copy = dir.path().join("copy.xlsx");
        save_xlsx(book.save_snapshot(&copy, SaveTarget::Copy).unwrap()).unwrap();
        let reopened = open_xlsx(&copy).unwrap().workbook;
        assert_eq!(reopened.input(MAIN, at("D1")), "=[5000]Datos!A1+1");

        book.set_input(MAIN, at("D1"), "=[2]Datos!A1+1").unwrap();
        save_xlsx(book.save_snapshot(&target, SaveTarget::Document).unwrap()).unwrap();
        assert_eq!(refusals(&target), Vec::<String>::new(), "{way}");
    }
}

fn name_link(file: &Path, number: usize) {
    edit_parts(file, |parts| {
        for (_, text) in parts
            .iter_mut()
            .filter(|(name, _)| name == "xl/workbook.xml")
        {
            assert!(text.contains(">[1]Precios!"));
            *text = text.replace(">[1]Precios!", &format!(">[{number}]Precios!"));
        }
    });
}

// Zenkai writes back the names it read, so one that names such a link stops the save as well.
#[test]
fn a_defined_name_that_names_a_link_past_the_limit_stops_the_save_and_says_which() {
    for way in ["rows", "sheet", "package"] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("linked.xlsx");
        linked_file(&file);
        name_link(&file, 5_000);
        let before = std::fs::read(&file).unwrap();
        let mut book = open_xlsx(&file).unwrap().workbook;
        match way {
            "sheet" => book.set_frozen(MAIN, 1, 0).unwrap(),
            _ => book.set_input(MAIN, at("D1"), "7").unwrap(),
        }
        // Another kind of file makes the save write every part.
        let target = match way {
            "package" => dir.path().join("linked.xlsm"),
            _ => file.clone(),
        };
        let refused = book.save_snapshot(&target, SaveTarget::Document);
        assert!(
            matches!(refused, Err(EngineError::UnlistedLink(5_000))),
            "{way}"
        );
        assert_eq!(std::fs::read(&file).unwrap(), before);
        let copy = dir.path().join("copy.xlsx");
        save_xlsx(book.save_snapshot(&copy, SaveTarget::Copy).unwrap()).unwrap();
        assert!(part(&copy, "xl/workbook.xml").contains("[5000]Precios!"));
    }
}

// Another kind of file makes the save write every part.
fn assert_too_many_links(book: &Workbook, target: &Path, count: usize) {
    match book.save_snapshot(target, SaveTarget::Document) {
        Err(EngineError::TooManyLinks { listed, limit }) => {
            assert_eq!((listed, limit), (count, 1_024));
        }
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("saved without the links"),
    }
}

#[test]
fn a_defined_name_may_name_a_link_past_the_limit_while_the_file_lists_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("linked.xlsx");
    file_with_links(&file, 1_025);
    name_link(&file, 1_025);
    let mut book = open_xlsx(&file).unwrap().workbook;
    book.set_input(MAIN, at("D1"), "7").unwrap();
    save_xlsx(book.save_snapshot(&file, SaveTarget::Document).unwrap()).unwrap();
    assert_eq!(external_links(&file).len(), 1_025);
    assert!(part(&file, "xl/workbook.xml").contains("[1025]Precios!"));
    assert_too_many_links(&book, &file.with_extension("xlsm"), 1_025);
}

#[test]
fn a_formula_may_name_a_link_past_the_limit_while_the_file_lists_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("linked.xlsx");
    file_with_links(&file, 1_025);
    let mut book = open_xlsx(&file).unwrap().workbook;
    book.set_input(MAIN, at("D1"), "=[1025]Precios!A1").unwrap();
    // A column of a table that is not known, not a link.
    book.set_input(MAIN, at("D2"), "=[2024]*2").unwrap();
    save_xlsx(book.save_snapshot(&file, SaveTarget::Document).unwrap()).unwrap();
    assert_eq!(external_links(&file).len(), 1_025);
    assert_too_many_links(&book, &file.with_extension("xlsm"), 1_025);
}

// The second formula names none of the links the workbook has, so it is what has to be corrected.
#[test]
fn a_whole_save_of_too_many_links_says_how_many_unless_a_formula_names_none_of_them() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("linked.xlsx");
    file_with_links(&file, 1_030);
    let mut book = open_xlsx(&file).unwrap().workbook;
    let target = dir.path().join("linked.xlsm");
    book.set_input(MAIN, at("D1"), "=[1025]Precios!A1").unwrap();
    assert_too_many_links(&book, &target, 1_030);

    book.set_input(MAIN, at("D2"), "=[5000]Precios!A1").unwrap();
    let refused = book.save_snapshot(&target, SaveTarget::Document);
    assert!(matches!(refused, Err(EngineError::UnlistedLink(5_000))));
}
