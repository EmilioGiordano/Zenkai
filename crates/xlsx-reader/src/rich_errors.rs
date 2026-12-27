use std::io::{Cursor, Read, Seek};

use ironcalc::base::expressions::token::Error;
use ironcalc::import::{PartEntries, RichErrors, relationship_part_name};
use roxmltree::{Document, Node};

use crate::ReadError;
use crate::base::{WORKBOOK_PART, WORKBOOK_RELS_PART};
use crate::stream::{Budgets, CompressedMeter, read_part_to_peek};

const RICH_VALUE_TYPE: &str = "XLRICHVALUE";

// The errors the engine has among those Excel numbers.
fn error_of(number: &str) -> Option<Error> {
    match number {
        "8" => Some(Error::SPILL),
        "13" => Some(Error::CALC),
        _ => None,
    }
}

fn elements<'a, 'input>(
    of: Node<'a, 'input>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    of.children().filter(move |node| node.has_tag_name(name))
}

fn number(node: Node, attribute: &str) -> Option<usize> {
    node.attribute(attribute)?.parse().ok()
}

// For each structure of a rich value, which of its values numbers an error.
fn error_keys(structures: &Document) -> Vec<Option<usize>> {
    elements(structures.root_element(), "s")
        .map(|structure| match structure.attribute("t") {
            Some("_error") => {
                elements(structure, "k").position(|key| key.attribute("n") == Some("errorType"))
            }
            _ => None,
        })
        .collect()
}

fn errors_of_values(values: &Document, keys: &[Option<usize>]) -> Vec<Option<Error>> {
    elements(values.root_element(), "rv")
        .map(|value| {
            let key = (*keys.get(number(value, "s")?)?)?;
            error_of(elements(value, "v").nth(key)?.text()?)
        })
        .collect()
}

// The error each value metadata index leads to, the first one first.
fn by_index(metadata: &Document, errors: &[Option<Error>]) -> Vec<Option<Error>> {
    let root = metadata.root_element();
    // A record numbers its type from 1, and its place in the blocks of that type from 0.
    let rich_type = elements(root, "metadataTypes")
        .flat_map(|types| elements(types, "metadataType"))
        .position(|kind| kind.attribute("name") == Some(RICH_VALUE_TYPE))
        .map(|position| position + 1);
    let values: Vec<Option<usize>> = elements(root, "futureMetadata")
        .filter(|future| future.attribute("name") == Some(RICH_VALUE_TYPE))
        .flat_map(|future| elements(future, "bk"))
        .map(|block| {
            let value = block.descendants().find(|node| node.has_tag_name("rvb"))?;
            number(value, "i")
        })
        .collect();
    elements(root, "valueMetadata")
        .flat_map(|list| elements(list, "bk"))
        .map(|block| {
            let record = elements(block, "rc")
                .find(|record| rich_type.is_some() && number(*record, "t") == rich_type)?;
            let value = (*values.get(number(record, "v")?)?)?;
            errors.get(value)?.clone()
        })
        .collect()
}

// The errors the value metadata of the workbook stands for. None when it has no rich values.
// One that cannot be followed stands for none, so its cells count as holding a value the
// engine does not know.
pub(crate) fn rich_errors<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    entries: &mut PartEntries,
    meter: &CompressedMeter,
    budgets: &Budgets,
) -> Result<Option<RichErrors>, ReadError> {
    let mut text = |archive: &mut zip::ZipArchive<R>, part: &str| -> Result<String, ReadError> {
        let name = entries.entry_name(archive, part)?;
        let entry = archive.by_name(&name).map_err(unreadable)?;
        let bytes = read_part_to_peek(entry, meter, &name, budgets)?;
        budgets.check_tree(&name, bytes.len() as u64)?;
        String::from_utf8(bytes).map_err(unreadable)
    };
    let rels = text(archive, WORKBOOK_RELS_PART)?;
    let [metadata, values, structures] = {
        let rels = Document::parse(&rels).map_err(unreadable)?;
        ["/sheetMetadata", "/rdRichValue", "/rdRichValueStructure"].map(|kind| {
            let relationship = elements(rels.root_element(), "Relationship").find(|node| {
                node.attribute("Type")
                    .is_some_and(|found| found.ends_with(kind))
            })?;
            Some(relationship.attribute("Target").and_then(|target| {
                relationship_part_name(WORKBOOK_PART, target, relationship.attribute("TargetMode"))
            }))
        })
    };
    let (Some(metadata), Some(values), Some(structures)) = (metadata, values, structures) else {
        return Ok(None);
    };
    let (Some(metadata), Some(values), Some(structures)) = (metadata, values, structures) else {
        return Ok(Some(RichErrors::default()));
    };
    // One tree at a time.
    let mut read = || -> Result<RichErrors, ReadError> {
        let keys = {
            let structures = text(archive, &structures)?;
            error_keys(&Document::parse(&structures).map_err(unreadable)?)
        };
        let errors = {
            let values = text(archive, &values)?;
            errors_of_values(&Document::parse(&values).map_err(unreadable)?, &keys)
        };
        let metadata = text(archive, &metadata)?;
        let metadata = Document::parse(&metadata).map_err(unreadable)?;
        Ok(RichErrors::new(by_index(&metadata, &errors)))
    };
    match read() {
        Ok(errors) => Ok(Some(errors)),
        Err(error) => {
            tracing::warn!(%error, "the rich values of the workbook cannot be read");
            Ok(Some(RichErrors::default()))
        }
    }
}

fn unreadable(error: impl ToString) -> ReadError {
    ReadError::Unreadable(error.to_string())
}

pub fn importer_rich_errors(bytes: &[u8]) -> Result<Option<RichErrors>, ReadError> {
    let meter = CompressedMeter::new();
    let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes))).map_err(unreadable)?;
    rich_errors(
        &mut archive,
        &mut PartEntries::default(),
        &meter,
        &Budgets::production(),
    )
}
