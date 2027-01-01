// A save that writes every part has no table parts to copy. It writes the tables the model
// carries, and leaves out with a warning those it cannot.

use std::collections::{BTreeSet, HashMap, HashSet};

use ironcalc::base::types::Workbook;
use zenkai_xlsx_reader::relationships_part;

use crate::error::EngineError;
use crate::external_links::NamedLinks;
use crate::save::rejected;
use crate::saved::Remains;
use crate::sheet_settings::Carried;
use crate::table_cells::TablesAsCells;
use crate::table_headers::tables_on;
use crate::table_links::{STRICT_NAMESPACES, TableLink, table_relationships};
use crate::table_range::tables_valid_on_sheet;
use crate::table_shift::{CarriedTable, SheetTables, xml_digest};
use crate::table_xml::parse_table;
use crate::table_xml_edit::{escape_xml_text, is_main};

const CONTENT_TYPES_PART: &str = "[Content_Types].xml";
const FOLDER: &str = "xl/tables/";

#[derive(Clone, Debug)]
pub(crate) struct WholeTable {
    pub(crate) link: TableLink,
    pub(crate) xml: String,
    pub(crate) digest: u64,
    // Its style is defined in the styles of the file before, which a whole save does not write.
    loses_style: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct WholeTables {
    // By the place of the sheet.
    sheets: Vec<Vec<WholeTable>>,
    // As the workbook lists them.
    names: BTreeSet<String>,
}

impl WholeTables {
    pub(crate) fn of(book: &Workbook, carried: &Carried) -> WholeTables {
        let chosen = writable(book, carried);
        let names: BTreeSet<String> = book
            .tables
            .iter()
            .filter(|(_, table)| {
                let sheet = book
                    .worksheets
                    .iter()
                    .position(|sheet| sheet.name == table.sheet_name);
                sheet.and_then(|index| chosen.get(index)).is_some_and(|on| {
                    on.iter()
                        .any(|held| held.name.eq_ignore_ascii_case(&table.name))
                })
            })
            .map(|(name, _)| name.clone())
            .collect();
        let gone: BTreeSet<String> = book
            .tables
            .keys()
            .filter(|table| !names.contains(*table))
            .cloned()
            .collect();
        let defined = match gone.is_empty() {
            true => HashMap::new(),
            false => carried.defined_tables(book),
        };
        let mut cells = TablesAsCells::new(book, defined, &gone);
        let sheets = book
            .worksheets
            .iter()
            .zip(chosen)
            .map(|(sheet, on)| {
                on.into_iter()
                    .map(|table| {
                        let (xml, digest) = match cells.in_formulas_of(table, &sheet.name) {
                            Some(xml) => {
                                let digest = xml_digest(&xml);
                                (xml, digest)
                            }
                            None => (table.xml.to_string(), table.digest),
                        };
                        WholeTable {
                            link: TableLink::to(table),
                            loses_style: !has_built_in_style(&table.xml),
                            xml,
                            digest,
                        }
                    })
                    .collect()
            })
            .collect();
        WholeTables { sheets, names }
    }

    pub(crate) fn names(&self) -> &BTreeSet<String> {
        &self.names
    }

    pub(crate) fn on(&self, index: usize) -> &[WholeTable] {
        self.sheets.get(index).map(Vec::as_slice).unwrap_or(&[])
    }

    pub(crate) fn rel_ids(&self, index: usize) -> BTreeSet<String> {
        let links = self.on(index).iter().map(|table| &table.link);
        links.map(|link| link.rel_id.clone()).collect()
    }

    // What a file written whole holds of the sheet.
    pub(crate) fn remains(&self, index: usize) -> Remains {
        match self.on(index).is_empty() {
            true => Remains::Nothing,
            false => Remains::TablesAlone,
        }
    }

    pub(crate) fn any(&self) -> bool {
        self.sheets.iter().any(|tables| !tables.is_empty())
    }

    pub(crate) fn digests(&self) -> HashMap<String, u64> {
        let tables = self.sheets.iter().flatten();
        tables
            .map(|table| (table.link.part.clone(), table.digest))
            .collect()
    }

    // So that the file gets the links the formulas of the tables name.
    pub(crate) fn name_links(&self, named: &mut NamedLinks) {
        for formula in self.sheets.iter().flatten().flat_map(column_formulas) {
            named.add_text(&formula);
        }
    }

    // Whether the sheet has tables and each is written with its style.
    pub(crate) fn writes_all_of(&self, index: usize, tables: &SheetTables) -> bool {
        let written = self.on(index);
        !written.is_empty()
            && tables.list().len() == written.len()
            && !written.iter().any(|table| table.loses_style)
    }

    // Whether no sheet has a table that is left out or loses its style. `linked` are the sheets
    // the file before this one links a table to, which the model may know nothing of.
    pub(crate) fn hold_all(
        &self,
        book: &Workbook,
        carried: &Carried,
        linked: &HashSet<u32>,
    ) -> bool {
        book.worksheets.iter().enumerate().all(|(index, sheet)| {
            match carried.sheet_tables(sheet.sheet_id) {
                Some(tables @ SheetTables::Tracked(list)) => {
                    list.is_empty() || self.writes_all_of(index, tables)
                }
                Some(SheetTables::Unmanaged { .. }) | None => {
                    !linked.contains(&sheet.sheet_id) && tables_on(book, sheet).is_empty()
                }
            }
        })
    }

    // Adds the parts, with their types and the links of each sheet. `part_of` names the sheets.
    pub(crate) fn put_into(
        self,
        parts: &mut Vec<(String, Vec<u8>)>,
        part_of: impl Fn(usize) -> String,
    ) -> Result<(), EngineError> {
        if !self.any() {
            return Ok(());
        }
        let types = parts
            .iter_mut()
            .find(|(name, _)| name == CONTENT_TYPES_PART)
            .map(|(_, bytes)| bytes)
            .ok_or_else(|| rejected("the content types are missing"))?;
        let end = b"</Types>";
        let at = types
            .windows(end.len())
            .rposition(|window| window == end)
            .ok_or_else(|| rejected("the content types have no end"))?;
        let overrides: String = self
            .sheets
            .iter()
            .flatten()
            .map(|table| {
                format!(
                    r#"<Override PartName="/{}" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml"/>"#,
                    escape_xml_text(&table.link.part)
                )
            })
            .collect();
        types.splice(at..at, overrides.into_bytes());
        for (index, tables) in self.sheets.into_iter().enumerate() {
            if tables.is_empty() {
                continue;
            }
            let links: Vec<TableLink> = tables.iter().map(|table| table.link.clone()).collect();
            let rels = relationships_part(&part_of(index));
            parts.push((rels, table_relationships(&links).into_bytes()));
            let tables = tables.into_iter();
            parts.extend(tables.map(|table| (table.link.part, table.xml.into_bytes())));
        }
        Ok(())
    }
}

// The tables of each sheet that can be written, by the place of the sheet. As in a save that
// copies the parts, one header that does not name its column leaves out those of its sheet.
fn writable<'c>(book: &Workbook, carried: &'c Carried) -> Vec<Vec<&'c CarriedTable>> {
    let mut taken = Taken::default();
    let defined = book.defined_names.iter();
    taken
        .names
        .extend(defined.map(|defined| defined.name.to_lowercase()));
    book.worksheets
        .iter()
        .map(|sheet| {
            let Some(SheetTables::Tracked(tables)) = carried.sheet_tables(sheet.sheet_id) else {
                return Vec::new();
            };
            if tables.is_empty() || !tables_valid_on_sheet(tables, book, sheet) {
                return Vec::new();
            }
            let listed: BTreeSet<String> = carried
                .written(sheet)
                .map(|settings| settings.elements.left_in(Remains::TablesAlone))
                .map(|elements| elements.table_part_rel_ids().into_iter().collect())
                .unwrap_or_default();
            let mut rel_ids = HashSet::new();
            tables
                .iter()
                .filter(|table| listed.contains(&table.rel_id))
                .filter(|table| taken.takes(table) && rel_ids.insert(&table.rel_id))
                .collect()
        })
        .collect()
}

// What the package can hold once, compared without case.
#[derive(Default)]
struct Taken {
    parts: HashSet<String>,
    ids: HashSet<u32>,
    names: HashSet<String>,
}

impl Taken {
    fn takes(&mut self, table: &CarriedTable) -> bool {
        let Some((id, names)) = identity(table) else {
            return false;
        };
        let part = table.part.to_ascii_lowercase();
        let free = is_table_part(&part)
            && !self.parts.contains(&part)
            && !self.ids.contains(&id)
            && names.is_disjoint(&self.names);
        if free {
            self.parts.insert(part);
            self.ids.insert(id);
            self.names.extend(names);
        }
        free
    }
}

fn is_table_part(part: &str) -> bool {
    part.strip_prefix(FOLDER)
        .and_then(|name| name.strip_suffix(".xml"))
        .is_some_and(|name| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
        })
}

// The id of the table and its names, `None` for one whose part needs others, as that of a query,
// or does not tell what the model knows of it, or may name a sheet as it was.
fn identity(table: &CarriedTable) -> Option<(u32, HashSet<String>)> {
    if table.behind || table.xml.contains(STRICT_NAMESPACES) {
        return None;
    }
    let parsed = parse_table(&table.xml)?;
    if parsed.name != table.name || parsed.range != table.range {
        return None;
    }
    let document = roxmltree::Document::parse(&table.xml).ok()?;
    let root = document.root_element();
    let alone = is_main(root, "table")
        && root
            .attribute("tableType")
            .is_none_or(|kind| kind == "worksheet")
        && !document.descendants().any(names_another_part);
    if !alone {
        return None;
    }
    let id = root.attribute("id")?.trim().parse().ok()?;
    let names = [root.attribute("name"), root.attribute("displayName")];
    let names = names.into_iter().flatten().map(str::to_lowercase);
    Some((id, names.collect()))
}

// The connection, the field of a query or the XML map that fills a table or a column.
fn names_another_part(node: roxmltree::Node<'_, '_>) -> bool {
    let filled = ["connectionId", "queryTableFieldId"];
    filled.iter().any(|name| node.attribute(*name).is_some()) || is_main(node, "xmlColumnPr")
}

fn column_formulas(table: &WholeTable) -> Vec<String> {
    let Ok(document) = roxmltree::Document::parse(&table.xml) else {
        return Vec::new();
    };
    let formulas = document.descendants().filter(|node| {
        is_main(*node, "calculatedColumnFormula") || is_main(*node, "totalsRowFormula")
    });
    formulas
        .map(|formula| formula.children().filter_map(|text| text.text()).collect())
        .collect()
}

fn has_built_in_style(xml: &str) -> bool {
    let Ok(document) = roxmltree::Document::parse(xml) else {
        return false;
    };
    let mut styles = document.descendants();
    let style = styles.find(|node| is_main(*node, "tableStyleInfo"));
    style
        .and_then(|style| style.attribute("name"))
        .is_none_or(is_built_in_style)
}

fn is_built_in_style(name: &str) -> bool {
    [("Light", 21), ("Medium", 28), ("Dark", 11)]
        .iter()
        .any(|(kind, last)| {
            name.strip_prefix("TableStyle")
                .and_then(|name| name.strip_prefix(kind))
                .and_then(|number| number.parse::<u32>().ok())
                .is_some_and(|number| (1..=*last).contains(&number))
        })
}

#[cfg(test)]
mod tests {
    use super::{is_built_in_style, is_table_part};

    #[test]
    fn a_style_excel_lists_is_told_from_one_of_the_file() {
        for name in ["TableStyleLight1", "TableStyleMedium28", "TableStyleDark11"] {
            assert!(is_built_in_style(name), "{name}");
        }
        for name in [
            "TableStyleLight0",
            "TableStyleDark12",
            "TableStyle5",
            "Mine",
            "",
        ] {
            assert!(!is_built_in_style(name), "{name}");
        }
    }

    #[test]
    fn only_a_part_among_the_tables_is_written_as_one() {
        for part in ["xl/tables/table1.xml", "xl/tables/my-table_2.xml"] {
            assert!(is_table_part(part), "{part}");
        }
        for part in [
            "xl/workbook.xml",
            "xl/tables/.xml",
            "xl/tables/../workbook.xml",
            "xl/tables/_rels/table1.xml",
            "xl/tables/table1.bin",
            "/xl/tables/table1.xml",
        ] {
            assert!(!is_table_part(part), "{part}");
        }
    }
}
