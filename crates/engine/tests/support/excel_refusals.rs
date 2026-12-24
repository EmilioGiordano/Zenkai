// What a saved file holds that Excel is known to refuse: a shared formula that names a sheet
// or holds what no shared formula may, an error code Excel does not have, a number longer than
// Excel writes, a formula that names a link to another workbook the file does not have, and a
// date that says nothing.
use std::io::Read;
use std::path::Path;

const EXCEL_ERRORS: [&str; 7] = [
    "#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A",
];
// Seventeen digits, the sign, the point and an exponent of three digits.
const LONGEST_NUMBER: usize = "-1.2345678901234567E-308".len();

fn archive(file: &Path) -> zip::ZipArchive<std::fs::File> {
    zip::ZipArchive::new(std::fs::File::open(file).unwrap()).unwrap()
}

fn part_in(archive: &mut zip::ZipArchive<std::fs::File>, name: &str) -> String {
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

pub fn part(file: &Path, name: &str) -> String {
    part_in(&mut archive(file), name)
}

fn worksheet_parts(file: &Path) -> Vec<String> {
    archive(file)
        .file_names()
        .filter(|name| name.starts_with("xl/worksheets/sheet"))
        .map(str::to_string)
        .collect()
}

// The formula without its texts, with each quoted sheet name as one letter.
fn bare(formula: &str) -> String {
    let mut out = String::new();
    let mut quote = None;
    for c in formula.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                out.push('x');
            }
            None => out.push(c),
        }
    }
    EXCEL_ERRORS
        .iter()
        .fold(out, |text, error| text.replace(error, "0"))
}

fn refused_shared(formula: &str) -> bool {
    let bare = bare(formula);
    bare.contains(['!', '{', '[']) || bare.contains("):") || bare.contains("LAMBDA(")
}

// The links to other workbooks in the order formulas name them, each with its relationships.
pub fn external_links(file: &Path) -> Vec<(String, String)> {
    let mut package = archive(file);
    let workbook = part_in(&mut package, "xl/workbook.xml");
    let workbook = roxmltree::Document::parse(&workbook).unwrap();
    let rels = part_in(&mut package, "xl/_rels/workbook.xml.rels");
    let rels = roxmltree::Document::parse(&rels).unwrap();
    let types = part_in(&mut package, "[Content_Types].xml");
    workbook
        .descendants()
        .filter(|node| node.has_tag_name("externalReference"))
        .map(|node| {
            let id = node
                .attributes()
                .find(|a| a.name() == "id")
                .unwrap()
                .value();
            let target = rels
                .descendants()
                .find(|node| node.attribute("Id") == Some(id))
                .and_then(|node| node.attribute("Target"))
                .unwrap();
            let name = target.rsplit('/').next().unwrap();
            assert!(types.contains(&format!("/xl/externalLinks/{name}\"")));
            (
                part_in(&mut package, &format!("xl/externalLinks/{name}")),
                part_in(&mut package, &format!("xl/externalLinks/_rels/{name}.rels")),
            )
        })
        .collect()
}

// The `[n]` of each reference to another workbook in a formula.
fn link_numbers(formula: &str) -> Vec<usize> {
    let mut numbers = Vec::new();
    for (index, outside) in formula.split('"').enumerate() {
        if index % 2 == 1 {
            continue;
        }
        for (at, _) in outside.match_indices('[') {
            let of_a_table = outside[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || "_.[],".contains(c));
            let number = outside[at + 1..]
                .split_once(']')
                .and_then(|(number, _)| number.parse().ok());
            if let (false, Some(number)) = (of_a_table, number) {
                numbers.push(number);
            }
        }
    }
    numbers
}

fn package_refusals(file: &Path) -> Vec<String> {
    let links = external_links(file).len();
    let mut found = Vec::new();
    let parts = worksheet_parts(file)
        .into_iter()
        .map(|name| (name, "f"))
        .chain([("xl/workbook.xml".to_string(), "definedName")]);
    for (name, tag) in parts {
        let xml = part(file, &name);
        let document = roxmltree::Document::parse(&xml).unwrap();
        for node in document.descendants().filter(|n| n.has_tag_name(tag)) {
            let formula = node.text().unwrap_or_default();
            if link_numbers(formula)
                .iter()
                .any(|n| !(1..=links).contains(n))
            {
                found.push(format!("{name}: {formula} with {links} links"));
            }
        }
    }
    let core = part(file, "docProps/core.xml");
    match roxmltree::Document::parse(&core) {
        Ok(document) => found.extend(
            document
                .descendants()
                .filter(|n| ["created", "modified"].contains(&n.tag_name().name()))
                .filter(|n| n.text().is_none_or(|text| text.trim().is_empty()))
                .map(|n| format!("docProps/core.xml: empty {}", n.tag_name().name())),
        ),
        Err(error) => found.push(format!("docProps/core.xml: {error}")),
    }
    found
}

pub fn refusals(file: &Path) -> Vec<String> {
    let mut found = package_refusals(file);
    for name in worksheet_parts(file) {
        let xml = part(file, &name);
        let document = roxmltree::Document::parse(&xml).unwrap();
        for cell in document.descendants().filter(|n| n.has_tag_name("c")) {
            let at = cell.attribute("r").unwrap_or_default();
            let child = |tag: &str| cell.children().find(|n| n.has_tag_name(tag));
            if let Some(formula) = child("f").filter(|f| f.attribute("t") == Some("shared"))
                && let Some(text) = formula.text().filter(|text| refused_shared(text))
            {
                found.push(format!("{name} {at}: shared formula {text}"));
            }
            let Some(value) = child("v").map(|v| v.text().unwrap_or_default()) else {
                continue;
            };
            match cell.attribute("t").unwrap_or("n") {
                "e" if !EXCEL_ERRORS.contains(&value) => {
                    found.push(format!("{name} {at}: error {value}"));
                }
                "n" if value.len() > LONGEST_NUMBER
                    || !value.parse::<f64>().is_ok_and(f64::is_finite) =>
                {
                    found.push(format!("{name} {at}: number {value}"));
                }
                _ => {}
            }
        }
    }
    found
}
