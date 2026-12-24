use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};
use std::sync::Arc;

use ironcalc::base::expressions::parser::Node;
use ironcalc::base::expressions::parser::static_analysis::StaticResult;
use ironcalc::base::expressions::parser::structured_reference::any_node;
use ironcalc::base::new_empty::APPLICATION;
use ironcalc::base::types::Workbook;
use zenkai_xlsx_reader::{ExternalLink, ExternalLinks, MAX_EXTERNAL_LINKS};

use crate::table_xml_edit::escape_xml_text;

// Read with the workbook and kept in memory, so a save that writes every part has them even
// when the file they came from is gone.
#[derive(Clone, Debug, Default)]
pub(crate) struct CarriedLinks(Arc<ExternalLinks>);

impl CarriedLinks {
    // A file whose links cannot be listed still opens; its saves tell they are lost.
    pub(crate) fn read<R: Read + Seek>(source: R) -> CarriedLinks {
        match zenkai_xlsx_reader::external_links(source) {
            Ok(links) => CarriedLinks(Arc::new(links)),
            Err(error) => {
                tracing::warn!(%error, "the links to other workbooks could not be read");
                // How many the file has is not known, so none is ever added to it.
                CarriedLinks(Arc::new(ExternalLinks {
                    listed: usize::MAX,
                    parts: Vec::new(),
                }))
            }
        }
    }

    pub(crate) fn listed(&self) -> usize {
        self.0.listed
    }

    pub(crate) fn kept(&self) -> bool {
        self.0.parts.iter().any(Option::is_some)
    }

    pub(crate) fn all_kept(&self) -> bool {
        self.kept() && self.0.parts.iter().all(Option::is_some)
    }

    // Every link a save that writes all the parts gives the file. Formulas name a link by its
    // place, so one that cannot be kept leaves another in its own.
    pub(crate) fn with_missing(&self, named: &NamedLinks) -> Vec<ExternalLink> {
        let mut links: Vec<ExternalLink> = (1..)
            .zip(&self.0.parts)
            .map(|(number, link)| match link {
                Some(link) => link.clone(),
                None => link_to_unknown(number, named.0.get(&number)),
            })
            .collect();
        links.extend(named.missing_from(links.len()));
        links
    }
}

// The links the formulas name, by number, with the sheets they read of each.
#[derive(Debug, Default)]
pub(crate) struct NamedLinks(BTreeMap<usize, BTreeSet<String>>);

impl NamedLinks {
    pub(crate) fn add_formulas(&mut self, formulas: &[(Node, StaticResult)]) {
        for (formula, _) in formulas {
            self.add_formula(formula);
        }
    }

    fn add_formula(&mut self, formula: &Node) {
        let found = std::cell::RefCell::new(Vec::new());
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
            for (number, sheet) in links_in_text(&name.formula) {
                self.add(number, &sheet);
            }
        }
    }

    fn add(&mut self, number: usize, sheet: &str) {
        // Excel numbers links from 1. A number past the limit was made up, and a part for each
        // up to it could fill the disk.
        if number == 0 || number > MAX_EXTERNAL_LINKS {
            return;
        }
        let sheets = self.0.entry(number).or_default();
        // `[1]First:Last!A1` reads both, and `[1]!Name` none.
        sheets.extend(
            sheet
                .split(':')
                .filter(|sheet| !sheet.is_empty())
                .map(str::to_string),
        );
    }

    fn last(&self) -> usize {
        self.0.last_key_value().map_or(0, |(number, _)| *number)
    }

    // Excel refuses a file for a formula that names a link it does not have. Where a link
    // points cannot be told from the formula, so Excel asks for it, as for any lost workbook.
    pub(crate) fn missing_from(&self, there: usize) -> Vec<ExternalLink> {
        (there.saturating_add(1)..=self.last())
            .map(|number| link_to_unknown(number, self.0.get(&number)))
            .collect()
    }
}

// `[1]Sheet`, as the engine keeps the sheet of a reference to another workbook.
fn link_of(sheet: &str) -> Option<(usize, String)> {
    let (number, sheet) = sheet.strip_prefix('[')?.split_once(']')?;
    Some((number.parse().ok()?, sheet.to_string()))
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
        {
            let sheet = rest.split_once('!').map_or("", |(sheet, _)| sheet);
            let sheet = sheet.strip_suffix('\'').unwrap_or(sheet);
            links.push((number, sheet.replace("''", "'")));
        }
        before = c;
    }
    links
}

fn sheet_element(sheet: &str) -> String {
    // A control character is not XML, and no sheet of Excel has one in its name.
    let name: String = sheet.chars().filter(|c| !c.is_control()).collect();
    let name = escape_xml_text(&name).replace('"', "&quot;");
    format!(r#"<sheetName val="{name}"/>"#)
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
}
