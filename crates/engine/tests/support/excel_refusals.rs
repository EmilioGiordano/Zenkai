// What a saved file holds that Excel is known to refuse: a shared formula that names a sheet
// or holds what no shared formula may, an error code Excel does not have, and a number longer
// than Excel writes.
use std::io::Read;
use std::path::Path;

const EXCEL_ERRORS: [&str; 7] = [
    "#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A",
];
// Seventeen digits, the sign, the point and an exponent of three digits.
const LONGEST_NUMBER: usize = "-1.2345678901234567E-308".len();

pub fn part(file: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(file).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn worksheet_parts(file: &Path) -> Vec<String> {
    let archive = zip::ZipArchive::new(std::fs::File::open(file).unwrap()).unwrap();
    archive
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

pub fn refusals(file: &Path) -> Vec<String> {
    let mut found = Vec::new();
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
