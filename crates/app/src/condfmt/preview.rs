use std::collections::HashMap;

use zenkai_engine::{HighlightRule, Preset, RulePreview, Workbook};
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
    use zenkai_engine::Engine;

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
}
