use zenkai_engine::{GoalCell, GoalSeek};
use zenkai_types::{CellPos, DefinedName, SheetId, SheetInfo};

use crate::go_to;
use crate::line_size::Separator;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Set,
    To,
    By,
}

// The first thing wrong with what was typed, in the order of the fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    SetShape,
    SetSheet,
    SetNoFormula(CellPos),
    ToNumber,
    ByShape,
    BySheet,
    ByFormula(CellPos),
    ByNumber(CellPos),
    SameCell,
    ArrayOrMerged,
}

impl Refusal {
    pub fn field(self) -> Field {
        match self {
            Refusal::SetShape
            | Refusal::SetSheet
            | Refusal::SetNoFormula(_)
            | Refusal::ArrayOrMerged => Field::Set,
            Refusal::ToNumber => Field::To,
            Refusal::ByShape
            | Refusal::BySheet
            | Refusal::ByFormula(_)
            | Refusal::ByNumber(_)
            | Refusal::SameCell => Field::By,
        }
    }
}

pub struct Fields<'a> {
    pub set: &'a str,
    pub to: &'a str,
    pub by: &'a str,
}

// Where the dialog was opened: the sheet its references are read on.
pub struct Place<'a> {
    pub sheet: SheetId,
    pub sheets: &'a [SheetInfo],
    pub names: &'a [DefinedName],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Checked {
    pub request: GoalSeek,
    pub target_text: String,
}

enum Reference {
    Shape,
    Sheet,
}

fn single_cell(text: &str, place: &Place) -> Result<CellPos, Reference> {
    let (sheet, range) = go_to::resolve(text, place.sheet, place.sheets, place.names)
        .map_err(|_| Reference::Shape)?;
    if range.start != range.end {
        return Err(Reference::Shape);
    }
    if sheet != place.sheet {
        return Err(Reference::Sheet);
    }
    Ok(range.start)
}

// A decimal mark of the other language would turn 1.000 into one or a thousand by guess.
pub(crate) fn number_of(text: &str, separator: Separator) -> Option<f64> {
    let native = separator.symbol();
    let foreign = if native == '.' { ',' } else { '.' };
    let text = text.trim();
    if text.contains(foreign) {
        return None;
    }
    text.replace(native, ".")
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

pub fn check(
    fields: Fields,
    place: Place,
    separator: Separator,
    kind_of: impl Fn(CellPos) -> GoalCell,
) -> Result<Checked, Refusal> {
    let set = single_cell(fields.set, &place).map_err(|bad| match bad {
        Reference::Shape => Refusal::SetShape,
        Reference::Sheet => Refusal::SetSheet,
    })?;
    let set_kind = kind_of(set);
    if matches!(set_kind, GoalCell::Number | GoalCell::Other) {
        return Err(Refusal::SetNoFormula(set));
    }
    let target = number_of(fields.to, separator).ok_or(Refusal::ToNumber)?;
    let change = single_cell(fields.by, &place).map_err(|bad| match bad {
        Reference::Shape => Refusal::ByShape,
        Reference::Sheet => Refusal::BySheet,
    })?;
    let change_kind = kind_of(change);
    match change_kind {
        GoalCell::Formula => return Err(Refusal::ByFormula(change)),
        GoalCell::Other => return Err(Refusal::ByNumber(change)),
        GoalCell::Number | GoalCell::InArray | GoalCell::Merged => {}
    }
    if set == change {
        return Err(Refusal::SameCell);
    }
    let fixed = |kind| matches!(kind, GoalCell::InArray | GoalCell::Merged);
    if fixed(set_kind) || fixed(change_kind) {
        return Err(Refusal::ArrayOrMerged);
    }
    Ok(Checked {
        request: GoalSeek {
            sheet: place.sheet,
            set,
            target,
            change,
        },
        target_text: fields.to.trim().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use zenkai_types::SheetVisibility;

    use super::*;

    fn at(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn sheets() -> Vec<SheetInfo> {
        ["Sheet1", "Other"]
            .into_iter()
            .zip(0..)
            .map(|(name, id)| SheetInfo {
                id: SheetId(id),
                name: name.to_string(),
                visibility: SheetVisibility::Visible,
                color: None,
            })
            .collect()
    }

    // B4 holds the formula, B1 and B2 numbers, A1 text, C1 a spill and D1 is merged.
    fn kind_of(pos: CellPos) -> GoalCell {
        match pos.to_string().as_str() {
            "B4" | "B5" => GoalCell::Formula,
            "B1" | "B2" => GoalCell::Number,
            "C1" => GoalCell::InArray,
            "D1" => GoalCell::Merged,
            _ => GoalCell::Other,
        }
    }

    fn run(set: &str, to: &str, by: &str) -> Result<Checked, Refusal> {
        let sheets = sheets();
        check(
            Fields { set, to, by },
            Place {
                sheet: SheetId(0),
                sheets: &sheets,
                names: &[],
            },
            Separator::Dot,
            kind_of,
        )
    }

    #[test]
    fn a_complete_form_becomes_a_request() {
        let checked = run(" b4 ", " -400 ", "$B$1").unwrap();
        assert_eq!(
            checked.request,
            GoalSeek {
                sheet: SheetId(0),
                set: at("B4"),
                target: -400.0,
                change: at("B1"),
            }
        );
        assert_eq!(checked.target_text, "-400");
    }

    #[test]
    fn the_sheet_may_be_named_when_it_is_the_active_one() {
        assert!(run("Sheet1!B4", "1", "sheet1!B1").is_ok());
    }

    #[test]
    fn the_set_cell_is_checked_first_and_must_be_one_cell_on_this_sheet() {
        assert_eq!(run("", "1", "B1"), Err(Refusal::SetShape));
        assert_eq!(run("B4:B5", "1", "B1"), Err(Refusal::SetShape));
        assert_eq!(run("nonsense", "1", "B1"), Err(Refusal::SetShape));
        assert_eq!(run("Missing!B4", "1", "B1"), Err(Refusal::SetShape));
        assert_eq!(run("Other!B4", "1", "B1"), Err(Refusal::SetSheet));
        assert_eq!(run("", "", ""), Err(Refusal::SetShape));
    }

    #[test]
    fn a_set_cell_without_a_formula_names_the_cell() {
        assert_eq!(run("B2", "1", "B1"), Err(Refusal::SetNoFormula(at("B2"))));
        assert_eq!(run("A1", "1", "B1"), Err(Refusal::SetNoFormula(at("A1"))));
        assert_eq!(run("Z9", "1", "B1"), Err(Refusal::SetNoFormula(at("Z9"))));
    }

    #[test]
    fn the_value_must_be_a_number_before_the_changing_cell_is_read() {
        assert_eq!(run("B4", "", ""), Err(Refusal::ToNumber));
        assert_eq!(run("B4", "abc", ""), Err(Refusal::ToNumber));
        assert_eq!(run("B4", "inf", ""), Err(Refusal::ToNumber));
        assert_eq!(run("B4", "NaN", ""), Err(Refusal::ToNumber));
        assert_eq!(run("B4", "1,5", ""), Err(Refusal::ToNumber));
    }

    #[test]
    fn the_changing_cell_must_be_one_constant_number_on_this_sheet() {
        assert_eq!(run("B4", "1", ""), Err(Refusal::ByShape));
        assert_eq!(run("B4", "1", "B1:B2"), Err(Refusal::ByShape));
        assert_eq!(run("B4", "1", "Other!B1"), Err(Refusal::BySheet));
        assert_eq!(run("B4", "1", "B4"), Err(Refusal::ByFormula(at("B4"))));
        assert_eq!(run("B4", "1", "B5"), Err(Refusal::ByFormula(at("B5"))));
        assert_eq!(run("B4", "1", "A1"), Err(Refusal::ByNumber(at("A1"))));
        assert_eq!(run("B4", "1", "Z9"), Err(Refusal::ByNumber(at("Z9"))));
    }

    #[test]
    fn cells_inside_an_array_or_a_merged_range_are_refused() {
        assert_eq!(run("C1", "1", "B1"), Err(Refusal::ArrayOrMerged));
        assert_eq!(run("B4", "1", "D1"), Err(Refusal::ArrayOrMerged));
        assert_eq!(run("D1", "1", "C1"), Err(Refusal::ArrayOrMerged));
        assert_eq!(run("C1", "1", "C1"), Err(Refusal::SameCell));
    }

    #[test]
    fn each_refusal_sends_focus_to_its_field() {
        assert_eq!(Refusal::SetShape.field(), Field::Set);
        assert_eq!(Refusal::SetNoFormula(at("A1")).field(), Field::Set);
        assert_eq!(Refusal::ArrayOrMerged.field(), Field::Set);
        assert_eq!(Refusal::ToNumber.field(), Field::To);
        assert_eq!(Refusal::ByFormula(at("B4")).field(), Field::By);
        assert_eq!(Refusal::SameCell.field(), Field::By);
    }

    #[test]
    fn the_decimal_mark_follows_the_language_and_the_other_one_is_refused() {
        assert_eq!(number_of("1.5", Separator::Dot), Some(1.5));
        assert_eq!(number_of("1,5", Separator::Dot), None);
        assert_eq!(number_of("1,5", Separator::Comma), Some(1.5));
        assert_eq!(number_of("1.000", Separator::Comma), None);
        assert_eq!(number_of("-0.25", Separator::Dot), Some(-0.25));
        assert_eq!(number_of("1e3", Separator::Dot), Some(1000.0));
    }
}
