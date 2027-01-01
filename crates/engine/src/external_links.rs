use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ironcalc::base::expressions::parser::Node;
use ironcalc::base::expressions::parser::static_analysis::StaticResult;
use ironcalc::base::expressions::parser::structured_reference::any_node;
use ironcalc::base::new_empty::APPLICATION;
use ironcalc::base::types::Workbook;
use zenkai_xlsx_reader::{ExternalLink, ExternalLinks, MAX_EXTERNAL_LINKS, MovedLinks};

use crate::error::EngineError;
use crate::table_xml_edit::escape_xml_text;

// Read with the workbook and kept in memory, so a save that writes every part has them even
// when the file they came from is gone.
#[derive(Clone, Debug, Default)]
pub(crate) struct CarriedLinks {
    links: Arc<ExternalLinks>,
    // The file whose folder their relative paths are read from, None when it is not known.
    of: Option<PathBuf>,
}

impl CarriedLinks {
    // A file whose links cannot be listed still opens; its saves tell they are lost.
    pub(crate) fn read<R: Read + Seek>(source: R) -> CarriedLinks {
        match zenkai_xlsx_reader::external_links(source) {
            Ok(links) => CarriedLinks {
                links: Arc::new(links),
                of: None,
            },
            Err(error) => {
                tracing::warn!(%error, "the links to other workbooks could not be read");
                // How many the file has is not known, so none is ever added to it.
                CarriedLinks {
                    links: Arc::new(ExternalLinks {
                        listed: usize::MAX,
                        parts: Vec::new(),
                    }),
                    of: None,
                }
            }
        }
    }

    pub(crate) fn read_from(&mut self, file: Option<&Path>) {
        self.of = file.map(Path::to_path_buf);
    }

    pub(crate) fn listed(&self) -> usize {
        self.links.listed
    }

    pub(crate) fn kept(&self) -> bool {
        self.links.parts.iter().any(Option::is_some)
    }

    pub(crate) fn all_kept(&self) -> bool {
        self.kept() && self.links.parts.iter().all(Option::is_some)
    }

    // Every link a save that writes all the parts gives the file. Formulas name a link by its
    // place, so one that cannot be kept leaves another in its own. Their relative paths are
    // written to be read from the folder of `file`.
    pub(crate) fn with_missing(
        &self,
        named: &NamedLinks,
        file: Option<&Path>,
    ) -> Vec<ExternalLink> {
        let moved = self
            .of
            .as_deref()
            .zip(file)
            .and_then(|(from, to)| MovedLinks::between(from, to));
        let mut links: Vec<ExternalLink> = (1..)
            .zip(&self.links.parts)
            .map(|(number, link)| match link {
                Some(link) => match &moved {
                    Some(moved) => moved_link(link, moved),
                    None => link.clone(),
                },
                None => link_to_unknown(number, named.sheets.get(&number)),
            })
            .collect();
        links.extend(named.missing_from(links.len()));
        links
    }

    // A formula may name a link the file has, and then the formula is not what is wrong. A list
    // that could not be read counts as `usize::MAX`.
    pub(crate) fn tell_too_many(&self, error: EngineError) -> EngineError {
        let listed = self.listed();
        match error {
            EngineError::UnlistedLink(number) if number <= listed && listed != usize::MAX => {
                EngineError::TooManyLinks {
                    listed,
                    limit: MAX_EXTERNAL_LINKS,
                }
            }
            other => other,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct NamedLinks {
    // The links that formulas and defined names use, by number, with the sheets they read of
    // each.
    sheets: BTreeMap<usize, BTreeSet<String>>,
    // The largest number past the limit that any of them names.
    past_limit: Option<usize>,
}

impl NamedLinks {
    pub(crate) fn add_formulas(&mut self, formulas: &[(Node, StaticResult)]) {
        for (formula, _) in formulas {
            self.add_formula(formula);
        }
    }

    fn add_formula(&mut self, formula: &Node) {
        let found = RefCell::new(Vec::new());
        any_node(formula, &|node| {
            match node {
                Node::ReferenceKind {
                    sheet_name: Some(sheet),
                    ..
                }
                | Node::RangeKind {
                    sheet_name: Some(sheet),
                    ..
                }
                | Node::WrongReferenceKind {
                    sheet_name: Some(sheet),
                    ..
                }
                | Node::WrongRangeKind {
                    sheet_name: Some(sheet),
                    ..
                } => found.borrow_mut().extend(link_of(sheet)),
                Node::ParseErrorKind { formula, .. } => {
                    found.borrow_mut().extend(links_in_text(formula));
                }
                _ => {}
            }
            false
        });
        for (number, sheet) in found.into_inner() {
            self.add(number, &sheet);
        }
    }

    pub(crate) fn add_names(&mut self, book: &Workbook) {
        for name in &book.defined_names {
            self.add_text(&name.formula);
        }
    }

    pub(crate) fn add_text(&mut self, formula: &str) {
        for (number, sheet) in links_in_text(formula) {
            self.add(number, &sheet);
        }
    }

    fn add(&mut self, number: usize, sheet: &str) {
        // Excel numbers links from 1. A part for each up to a number past the limit could fill
        // the disk; `check_listed` stops the save instead.
        if number > MAX_EXTERNAL_LINKS {
            self.past_limit = self.past_limit.max(Some(number));
            return;
        }
        if number == 0 {
            return;
        }
        let sheets = self.sheets.entry(number).or_default();
        // `[1]First:Last!A1` reads both, and `[1]!Name` none.
        sheets.extend(
            sheet
                .split(':')
                .filter(|sheet| !sheet.is_empty())
                .map(str::to_string),
        );
    }

    fn last(&self) -> usize {
        self.sheets
            .last_key_value()
            .map_or(0, |(number, _)| *number)
    }

    fn unlisted(&self, listed: usize) -> Option<usize> {
        self.past_limit.filter(|number| *number > listed)
    }

    // `listed` is how many links the written file has. A sheet keeps the formulas an undo may
    // bring back, which the file does not get, so `written` gives the links of the ones that are
    // written and of the names; it walks the cells, only once a link past the limit is named.
    pub(crate) fn check_listed(
        &self,
        listed: usize,
        written: impl FnOnce() -> NamedLinks,
    ) -> Result<(), EngineError> {
        if self.unlisted(listed).is_none() {
            return Ok(());
        }
        match written().unlisted(listed) {
            Some(number) => Err(EngineError::UnlistedLink(number)),
            None => Ok(()),
        }
    }

    // Excel refuses a file for a formula that names a link it does not have. Where a link
    // points cannot be told from the formula, so Excel asks for it, as for any lost workbook.
    pub(crate) fn missing_from(&self, there: usize) -> Vec<ExternalLink> {
        (there.saturating_add(1)..=self.last())
            .map(|number| link_to_unknown(number, self.sheets.get(&number)))
            .collect()
    }
}

// `[1]Sheet`, as the engine keeps the sheet of a reference to another workbook.
fn link_of(sheet: &str) -> Option<(usize, String)> {
    let (number, sheet) = sheet.strip_prefix('[')?.split_once(']')?;
    Some((number.parse().ok()?, sheet.to_string()))
}

// The sheet named in `rest`, the text after `[1]`: up to a `!`, and quoted with the number when
// it holds anything else. Without it `[1]` is a column of a table, as in `[1]*2`.
fn sheet_after(rest: &str, quoted: bool) -> Option<String> {
    if quoted {
        return quoted_sheet(rest);
    }
    let (sheet, _) = rest.split_once('!')?;
    let whole =
        !sheet.contains(|c: char| c.is_whitespace() || "+-*/^&=<>(),;{}[]\"'%@#".contains(c));
    whole.then(|| sheet.to_string())
}

// A doubled apostrophe is one of the name, even before a `!`, as in `'[1]a''!b'!A1`.
fn quoted_sheet(rest: &str) -> Option<String> {
    let mut sheet = String::new();
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' && chars.next_if_eq(&'\'').is_none() {
            return (chars.next() == Some('!')).then_some(sheet);
        }
        sheet.push(c);
    }
    None
}

// For a formula kept as it was written. A bracket after a name is of a table.
fn links_in_text(formula: &str) -> Vec<(usize, String)> {
    let mut links = Vec::new();
    let mut before = ' ';
    let mut in_text = false;
    let mut depth = 0usize;
    for (at, c) in formula.char_indices() {
        if c == '"' {
            in_text = !in_text;
        }
        let of_a_table = depth > 0 || before.is_alphanumeric() || matches!(before, '_' | '.');
        match c {
            _ if in_text => {}
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if c == '['
            && !in_text
            && !of_a_table
            && let Some((number, rest)) = link_of(&formula[at..])
            && let Some(sheet) = sheet_after(&rest, before == '\'')
        {
            links.push((number, sheet));
        }
        before = c;
    }
    links
}

fn sheet_element(sheet: &str) -> String {
    // None of these is XML, and no sheet of Excel has one in its name.
    let name: String = sheet
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{FFFE}' | '\u{FFFF}'))
        .collect();
    let name = escape_xml_text(&name).replace('"', "&quot;");
    format!(r#"<sheetName val="{name}"/>"#)
}

fn moved_link(link: &ExternalLink, moved: &MovedLinks) -> ExternalLink {
    let relationships = link.relationships.as_ref().map(|held| {
        moved.of_external_link(held).unwrap_or_else(|error| {
            tracing::warn!(%error, "the path of an external workbook is written as it was");
            held.clone()
        })
    });
    ExternalLink {
        xml: link.xml.clone(),
        relationships,
    }
}

fn link_to_unknown(number: usize, sheets: Option<&BTreeSet<String>>) -> ExternalLink {
    let names: String = sheets
        .into_iter()
        .flatten()
        .map(|sheet| sheet_element(sheet))
        .collect();
    let names = match names.is_empty() {
        true => names,
        false => format!("<sheetNames>{names}</sheetNames>"),
    };
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<externalLink xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><externalBook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="rId1">{names}</externalBook></externalLink>"#
    );
    // The relationship Excel writes for a link whose workbook has no known path.
    let relationships = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.microsoft.com/office/2006/relationships/xlExternalLinkPath/xlPathMissing" Target="{number}" TargetMode="External"/></Relationships>"#
    );
    ExternalLink {
        xml: xml.into_bytes(),
        relationships: Some(relationships.into_bytes()),
    }
}

// Whether the formulas name a link the file does not list, which an earlier Zenkai saved. Only
// a file Zenkai wrote whole is looked at, so no other pays for the walk.
pub(crate) fn names_unlisted(
    book: &Workbook,
    formulas: &[(Node, StaticResult)],
    listed: usize,
) -> bool {
    if book.metadata.application != APPLICATION {
        return false;
    }
    let mut named = NamedLinks::default();
    named.add_formulas(formulas);
    named.last() > listed
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn found(formula: &str) -> Vec<(usize, String)> {
        links_in_text(formula)
    }

    #[test]
    fn a_sheet_name_is_written_without_the_characters_xml_forbids() {
        assert_eq!(
            sheet_element("a\u{1}b\u{FFFE}c\u{FFFF}\u{E000}"),
            "<sheetName val=\"abc\u{E000}\"/>"
        );
    }

    #[test]
    fn links_are_told_from_columns_of_tables_and_texts() {
        assert_eq!(
            found("[1]Datos!A1+'[2]Otra ''hoja'!B2+[3]!Nombre"),
            [
                (1, "Datos".to_string()),
                (2, "Otra 'hoja".to_string()),
                (3, String::new())
            ]
        );
        assert_eq!(found("Tabla[1]+Tabla[[1]:[2]]"), []);
        assert_eq!(found("\"[1]Datos!A1\"&[Libro.xlsx]Hoja!A1"), []);
        assert_eq!(found("[2024]*2+Datos!A1"), []);
        assert_eq!(found("[@[2024]]+[2024]"), []);
        assert_eq!(
            found("SUM([4]Ene:Mar!A1,'[5]A!B'!A1)"),
            [(4, "Ene:Mar".to_string()), (5, "A!B".to_string())]
        );
        assert_eq!(
            found("'[6]a''!b'!A1+'[7]it''s!'!A1+[8]C!A1"),
            [
                (6, "a'!b".to_string()),
                (7, "it's!".to_string()),
                (8, "C".to_string())
            ]
        );
        assert_eq!(found("'[1]a''!b"), []);
    }

    #[test]
    fn every_number_up_to_the_last_named_gets_a_link_and_a_made_up_one_does_not() {
        let mut named = NamedLinks::default();
        named.add(3, "A & B:C");
        named.add(0, "Zero");
        named.add(MAX_EXTERNAL_LINKS + 1, "Far");
        let links = named.missing_from(1);
        assert_eq!(links.len(), 2);
        let xml = String::from_utf8(links[1].xml.clone()).unwrap();
        let document = roxmltree::Document::parse(&xml).unwrap();
        let sheets: Vec<&str> = document
            .descendants()
            .filter_map(|node| node.attribute("val"))
            .collect();
        assert_eq!(sheets, ["A & B", "C"]);
        named.add(MAX_EXTERNAL_LINKS, "Last");
        assert_eq!(named.missing_from(0).len(), MAX_EXTERNAL_LINKS);
    }

    #[test]
    fn a_list_that_could_not_be_read_is_never_said_to_be_too_long() {
        let unread = CarriedLinks::read(std::io::Cursor::new(b"not a package"));
        let told = unread.tell_too_many(EngineError::UnlistedLink(1_025));
        assert!(matches!(told, EngineError::UnlistedLink(1_025)), "{told}");
    }
}
