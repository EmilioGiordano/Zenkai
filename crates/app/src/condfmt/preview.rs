use std::collections::HashMap;

use zenkai_engine::{HighlightRule, MAX_PREVIEW_CELLS, Preset, RulePreview, Workbook};
use zenkai_grid::GridCell;
use zenkai_types::{CellPos, CellStyle, Range, SheetId, ValueKind};

#[derive(Debug, PartialEq)]
pub enum Computed {
    Cells(Vec<(CellPos, CellStyle)>),
    TooMany,
    Unavailable,
    // The values are not a rule yet (empty, half-typed formula): the last preview stays.
    Unchanged,
}

const MAX_PREVIEW_RANGES: usize = 8;

// One engine call per cached range, never one over their bounding box, which with frozen panes
// or hidden rows would span far more cells than the grid shows.
pub fn compute(
    workbook: &mut Workbook,
    sheet: SheetId,
    selection: &[Range],
    rule: &HighlightRule,
    preset: Preset,
    shown: &[Range],
) -> Computed {
    match workbook.highlight_rule_refusal(sheet, selection, rule) {
        Ok(None) => {}
        Ok(Some(_)) => return Computed::Unchanged,
        Err(error) => {
            tracing::debug!(%error, "no live preview for the rule");
            return Computed::Unavailable;
        }
    }
    // Each call re-reads the selection and re-evaluates the rule, so many ranges, or ranges that
    // add up to more than one screen of cells, get no preview rather than a stalled UI thread.
    let total: u64 = shown.iter().map(Range::cell_count).sum();
    if shown.len() > MAX_PREVIEW_RANGES || total > MAX_PREVIEW_CELLS {
        return Computed::Unavailable;
    }
    let mut cells = Vec::new();
    for range in shown {
        match workbook.preview_highlight_rule(sheet, selection, rule, preset, *range) {
            Ok(RulePreview::Cells(found)) => cells.extend(found),
            Ok(RulePreview::TooManyCells) => return Computed::TooMany,
            Err(error) => {
                tracing::debug!(%error, "no live preview for the rule");
                return Computed::Unavailable;
            }
        }
    }
    Computed::Cells(cells)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StylePreview {
    pub cells: Vec<(CellPos, CellStyle)>,
}

impl StylePreview {
    // A blank cell the rule matches is not in the map, so it is added: Less Than on a
    // whole column highlights every empty cell down it.
    pub fn apply(&self, cells: &mut HashMap<CellPos, GridCell>) {
        for (pos, style) in &self.cells {
            cells
                .entry(*pos)
                .or_insert_with(|| GridCell {
                    text: "".into(),
                    kind: ValueKind::Empty,
                    style: CellStyle::default(),
                    number_as_text: false,
                })
                .style = style.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenkai_engine::{Engine, MAX_DUPLICATE_PREVIEW_CELLS, Repeats};

    fn cell() -> GridCell {
        GridCell {
            text: "1".to_string().into(),
            kind: ValueKind::Number,
            style: CellStyle::default(),
            number_as_text: false,
        }
    }

    #[test]
    fn the_preview_restyles_only_the_cells_it_names() {
        let a1 = CellPos::parse_a1("A1").unwrap();
        let b2 = CellPos::parse_a1("B2").unwrap();
        let mut cells = HashMap::from([(a1, cell()), (b2, cell())]);
        let styled = CellStyle {
            border_top: true,
            ..CellStyle::default()
        };
        StylePreview {
            cells: vec![(a1, styled)],
        }
        .apply(&mut cells);
        assert!(cells[&a1].style.border_top);
        assert!(!cells[&b2].style.border_top);
    }

    #[test]
    fn a_blank_cell_the_rule_matches_is_added_with_its_style() {
        let a1 = CellPos::parse_a1("A1").unwrap();
        let z9 = CellPos::parse_a1("Z9").unwrap();
        let mut cells = HashMap::from([(a1, cell())]);
        let styled = CellStyle {
            border_top: true,
            ..CellStyle::default()
        };
        StylePreview {
            cells: vec![(z9, styled)],
        }
        .apply(&mut cells);
        assert!(!cells[&a1].style.border_top);
        assert!(cells[&z9].style.border_top);
        assert!(cells[&z9].text.is_empty());
    }

    fn at(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn book(values: &[(&str, &str)]) -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        for (cell, text) in values {
            book.set_input(SheetId(0), at(cell), text).unwrap();
        }
        book
    }

    fn selection() -> [Range; 1] {
        [Range::parse_a1("A1:A1048576").unwrap()]
    }

    fn greater_than(value: &str) -> HighlightRule {
        HighlightRule::GreaterThan(value.to_string())
    }

    fn shown(ranges: &[&str]) -> Vec<Range> {
        ranges
            .iter()
            .map(|range| Range::parse_a1(range).unwrap())
            .collect()
    }

    #[test]
    fn each_range_is_read_alone_so_far_apart_ranges_never_make_one_huge_box() {
        let mut book = book(&[("A1", "20"), ("A1000000", "30")]);
        let apart = shown(&["A1:A2", "A999999:A1000001"]);
        let Computed::Cells(cells) = compute(
            &mut book,
            SheetId(0),
            &selection(),
            &greater_than("10"),
            Preset::LightRedFill,
            &apart,
        ) else {
            panic!("a preview over two small ranges must exist");
        };
        let named: Vec<CellPos> = cells.iter().map(|(pos, _)| *pos).collect();
        assert_eq!(named, [at("A1"), at("A1000000")]);
    }

    #[test]
    fn a_value_that_is_not_a_rule_yet_leaves_the_last_preview() {
        let mut book = book(&[("A1", "20")]);
        let computed = compute(
            &mut book,
            SheetId(0),
            &selection(),
            &greater_than(""),
            Preset::LightRedFill,
            &shown(&["A1:A2"]),
        );
        assert_eq!(computed, Computed::Unchanged);
    }

    #[test]
    fn a_vanished_sheet_has_no_preview() {
        let mut book = book(&[("A1", "20")]);
        let computed = compute(
            &mut book,
            SheetId(9),
            &selection(),
            &greater_than("10"),
            Preset::LightRedFill,
            &shown(&["A1:A2"]),
        );
        assert_eq!(computed, Computed::Unavailable);
    }

    #[test]
    fn a_range_past_the_engine_limit_has_no_preview() {
        let mut book = book(&[("A1", "20")]);
        let computed = compute(
            &mut book,
            SheetId(0),
            &selection(),
            &greater_than("10"),
            Preset::LightRedFill,
            &shown(&["A1:Z1000000"]),
        );
        assert_eq!(computed, Computed::Unavailable);
    }

    #[test]
    fn more_ranges_than_the_cap_have_no_preview() {
        let mut book = book(&[("A1", "20")]);
        let many: Vec<Range> = (0..=MAX_PREVIEW_RANGES)
            .map(|index| Range::parse_a1(&format!("A{row}:A{row}", row = 1 + 40 * index)).unwrap())
            .collect();
        assert_eq!(many.len(), MAX_PREVIEW_RANGES + 1);
        let computed = compute(
            &mut book,
            SheetId(0),
            &selection(),
            &greater_than("10"),
            Preset::LightRedFill,
            &many,
        );
        assert_eq!(computed, Computed::Unavailable);
        assert!(matches!(
            compute(
                &mut book,
                SheetId(0),
                &selection(),
                &greater_than("10"),
                Preset::LightRedFill,
                &many[..MAX_PREVIEW_RANGES],
            ),
            Computed::Cells(_)
        ));
    }

    #[test]
    fn ranges_that_add_up_past_the_cell_cap_have_no_preview() {
        let mut book = book(&[("A1", "20")]);
        let halves = shown(&["A1:Z6000", "A7001:Z13000"]);
        assert!(
            halves
                .iter()
                .all(|range| range.cell_count() <= MAX_PREVIEW_CELLS)
        );
        assert!(halves.iter().map(Range::cell_count).sum::<u64>() > MAX_PREVIEW_CELLS);
        let computed = compute(
            &mut book,
            SheetId(0),
            &selection(),
            &greater_than("10"),
            Preset::LightRedFill,
            &halves,
        );
        assert_eq!(computed, Computed::Unavailable);
    }

    #[test]
    fn duplicate_values_over_too_many_cells_report_too_many() {
        let mut book = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = (0..MAX_DUPLICATE_PREVIEW_CELLS + 1)
            .map(|row| vec![row.to_string()])
            .collect();
        book.set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        let computed = compute(
            &mut book,
            SheetId(0),
            &selection(),
            &HighlightRule::Duplicates(Repeats::Duplicate),
            Preset::LightRedFill,
            &shown(&["A1:A2"]),
        );
        assert_eq!(computed, Computed::TooMany);
    }
}
