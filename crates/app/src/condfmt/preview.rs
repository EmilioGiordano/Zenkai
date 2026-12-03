use std::collections::HashMap;

use zenkai_grid::GridCell;
use zenkai_types::{CellPos, CellStyle, ValueKind};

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
    use zenkai_types::ValueKind;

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
}
