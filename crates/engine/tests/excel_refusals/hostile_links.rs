// Links to other workbooks that cannot go into another file: each is lost alone and told, and
// a list made to be slow is not followed.
use std::path::Path;
use std::time::{Duration, Instant};

use zenkai_engine::{Engine, SaveTarget, Unsupported, open_xlsx, save_xlsx};

use super::support::{external_links, refusals};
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
        // The base file has no part for texts, so one makes the save write every part.
        book.set_input(MAIN, at("D1"), "texto").unwrap();
        let copy = dir.path().join("copy.xlsx");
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
        let mut book = open_xlsx(&file).unwrap().workbook;
        book.set_input(MAIN, at("D1"), "texto").unwrap();
        let copy = dir.path().join("copy.xlsx");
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
