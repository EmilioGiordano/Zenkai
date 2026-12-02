use std::collections::HashMap;

use zenkai_grid::GridCell;
use zenkai_types::{CellPos, CellStyle};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StylePreview {
    pub cells: Vec<(CellPos, CellStyle)>,
}

impl StylePreview {
    pub fn apply(&self, cells: &mut HashMap<CellPos, GridCell>) {
        for (pos, style) in &self.cells {
            if let Some(cell) = cells.get_mut(pos) {
                cell.style = *style;
            }
        }
    }

    pub fn contains(&self, pos: CellPos) -> bool {
        self.cells.iter().any(|(at, _)| *at == pos)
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
        }
    }

    #[test]
    fn the_preview_restyles_only_the_cells_it_names() {
        let a1 = CellPos::parse_a1("A1").unwrap();
        let b2 = CellPos::parse_a1("B2").unwrap();
        let mut cells = HashMap::from([(a1, cell()), (b2, cell())]);
        let mut styled = CellStyle::default();
        styled.border_top = true;
        StylePreview {
            cells: vec![(a1, styled)],
        }
        .apply(&mut cells);
        assert!(cells[&a1].style.border_top);
        assert!(!cells[&b2].style.border_top);
    }

    #[test]
    fn cells_outside_the_cache_are_ignored() {
        let a1 = CellPos::parse_a1("A1").unwrap();
        let z9 = CellPos::parse_a1("Z9").unwrap();
        let mut cells = HashMap::from([(a1, cell())]);
        let mut styled = CellStyle::default();
        styled.border_top = true;
        StylePreview {
            cells: vec![(z9, styled)],
        }
        .apply(&mut cells);
        assert!(!cells[&a1].style.border_top);
    }
}
