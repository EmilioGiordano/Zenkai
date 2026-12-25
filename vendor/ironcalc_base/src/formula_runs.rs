use crate::{
    cell_areas::{CellArea, MIN_AREA_CELLS},
    dependency_index::{
        precedent_rects, precedents_by_offset, CellKey, OffsetPrecedent, PrecedentRect,
    },
    expressions::parser::Node,
    line_edit::{Axis, LineEdit},
    name_dependencies::{Names, NAMES_SHEET},
};

/// One formula that every cell of an area holds, as a fill leaves it, with what it reads. The
/// dependency index keeps it once instead of once per cell.
#[derive(Clone)]
pub(crate) struct FormulaRun {
    pub(crate) area: CellArea,
    // The cell the precedents are given for, which moving rows or columns can leave outside
    // the area.
    anchor: (i32, i32),
    precedents: Vec<OffsetPrecedent>,
}

/// What an edit of rows or columns leaves of a run.
pub(crate) struct ShiftedRun {
    pub(crate) runs: Vec<FormulaRun>,
    // Each place read by a formula that no longer moves in step with the others.
    pub(crate) apart: Vec<(PrecedentRect, CellKey)>,
}

fn line_of((row, column): (i32, i32), axis: Axis) -> i32 {
    match axis {
        Axis::Row => row,
        Axis::Column => column,
    }
}

fn with_line((row, column): (i32, i32), axis: Axis, line: i32) -> (i32, i32) {
    match axis {
        Axis::Row => (line, column),
        Axis::Column => (row, line),
    }
}

// Where `rect` lands, `None` when nothing of it is left.
fn landed_rect(edit: &LineEdit, rect: PrecedentRect) -> Option<PrecedentRect> {
    let (sheet, row1, column1, row2, column2) = rect;
    if sheet != edit.sheet {
        return Some(rect);
    }
    Some(match edit.axis {
        Axis::Row => {
            let (row1, row2) = edit.span(row1, row2)?;
            (sheet, row1, column1, row2, column2)
        }
        Axis::Column => {
            let (column1, column2) = edit.span(column1, column2)?;
            (sheet, row1, column1, row2, column2)
        }
    })
}

fn landed_cell(edit: &LineEdit, cell: CellKey) -> Option<CellKey> {
    let (sheet, row, column) = cell;
    if sheet != edit.sheet {
        return Some(cell);
    }
    edit.cell(row, column)
        .map(|(row, column)| (sheet, row, column))
}

// How a group of lines that `edit` may move lands.
enum Landing {
    // All of them by the same distance.
    Together(i32),
    Gone,
    Apart,
}

fn landing(edit: &LineEdit, first: i32, last: i32) -> Landing {
    match (edit.line(first), edit.line(last)) {
        // No two lines trade places, so what is between lands between.
        (Some(one), Some(other)) if one - first == other - last => Landing::Together(one - first),
        (None, None) if edit.span(first, last).is_none() => Landing::Gone,
        _ => Landing::Apart,
    }
}

impl FormulaRun {
    /// `None` when the cells of `area` are not worth keeping as one, or what `node` reads at
    /// each of them does not follow from what it reads at the first.
    pub(crate) fn new(area: CellArea, node: &Node, names: Names) -> Option<FormulaRun> {
        if area.count() < MIN_AREA_CELLS {
            return None;
        }
        let key = |(row, column): (i32, i32)| (area.sheet, row, column);
        let run = FormulaRun {
            area,
            anchor: area.first,
            precedents: precedents_by_offset(node, key(area.first), names)?,
        };
        // A relative reference of a name goes on from the first line past the last one, so it
        // parts from the others in some of the cells, and then in the last one.
        let last = precedent_rects(node, key(area.last), key(area.last), names)?;
        run.places_in(CellArea::of_cell(key(area.last)))
            .map(|(rect, _)| rect)
            .eq(last)
            .then_some(run)
    }

    /// The places of the names its formula reads.
    pub(crate) fn names_read(&self) -> impl Iterator<Item = i32> + '_ {
        self.precedents.iter().filter_map(|precedent| {
            let (sheet, _, place, _, _) = precedent.at((0, 0));
            (sheet == NAMES_SHEET).then_some(place)
        })
    }

    /// The cells of the run that read a cell of `read`, once per reference to it.
    pub(crate) fn readers_of<'a>(
        &'a self,
        read: &'a CellArea,
    ) -> impl Iterator<Item = CellArea> + 'a {
        self.precedents.iter().filter_map(move |precedent| {
            let (first_row, first_column, last_row, last_column) =
                precedent.readers_of_area(read, self.anchor)?;
            self.area.common(&CellArea {
                sheet: self.area.sheet,
                first: (first_row, first_column),
                last: (last_row, last_column),
            })
        })
    }

    /// Each place a formula of the run reads, with the formula.
    pub(crate) fn places(&self) -> impl Iterator<Item = (PrecedentRect, CellKey)> + '_ {
        self.places_in(self.area)
    }

    fn places_in(&self, part: CellArea) -> impl Iterator<Item = (PrecedentRect, CellKey)> + '_ {
        part.cells().flat_map(move |cell| {
            let (_, row, column) = cell;
            let from_anchor = (row - self.anchor.0, column - self.anchor.1);
            self.precedents
                .iter()
                .map(move |precedent| (precedent.at(from_anchor), cell))
        })
    }

    /// The run after an edit that shifts rows or columns. The lines of the area part where the
    /// edit reaches the formulas or what they read; a part whose formulas and what they read
    /// each land together stays a run.
    pub(crate) fn shifted(&self, edit: &LineEdit) -> ShiftedRun {
        let axis = edit.axis;
        let (first, last) = (
            line_of(self.area.first, axis),
            line_of(self.area.last, axis),
        );
        let edges = edit.edges();
        let mut cuts = Vec::new();
        if self.area.sheet == edit.sheet {
            cuts.extend_from_slice(&edges);
        }
        let anchor = line_of(self.anchor, axis);
        for precedent in &self.precedents {
            let (sheet, row1, column1, row2, column2) = precedent.at((0, 0));
            if sheet == edit.sheet && precedent.moves_along(axis) {
                for place in [
                    line_of((row1, column1), axis),
                    line_of((row2, column2), axis),
                ] {
                    // The formula at `anchor + n` reads `place + n`.
                    cuts.extend(edges.iter().map(|edge| edge - place + anchor));
                }
            }
        }
        cuts.retain(|cut| (first + 1..=last).contains(cut));
        cuts.push(first);
        cuts.sort_unstable();
        cuts.dedup();

        let mut shifted = ShiftedRun {
            runs: Vec::new(),
            apart: Vec::new(),
        };
        let ends = cuts.iter().skip(1).map(|cut| cut - 1).chain([last]);
        for (&start, end) in cuts.iter().zip(ends) {
            let part = CellArea {
                sheet: self.area.sheet,
                first: with_line(self.area.first, axis, start),
                last: with_line(self.area.last, axis, end),
            };
            self.shift_part(edit, part, &mut shifted);
        }
        shifted
    }

    fn shift_part(&self, edit: &LineEdit, part: CellArea, shifted: &mut ShiftedRun) {
        let axis = edit.axis;
        let (start, end) = (line_of(part.first, axis), line_of(part.last, axis));
        let formulas = if part.sheet == edit.sheet {
            landing(edit, start, end)
        } else {
            Landing::Together(0)
        };
        let moved = match formulas {
            Landing::Gone => return,
            Landing::Together(distance) if part.count() >= MIN_AREA_CELLS => {
                self.precedents_after(edit, start, end).map(|precedents| {
                    let by = |cell| with_line(cell, axis, line_of(cell, axis) + distance);
                    FormulaRun {
                        area: CellArea {
                            sheet: part.sheet,
                            first: by(part.first),
                            last: by(part.last),
                        },
                        anchor: by(self.anchor),
                        precedents,
                    }
                })
            }
            _ => None,
        };
        match moved {
            Some(run) => shifted.runs.push(run),
            None => shifted
                .apart
                .extend(self.places_in(part).filter_map(|(rect, formula)| {
                    Some((landed_rect(edit, rect)?, landed_cell(edit, formula)?))
                })),
        }
    }

    // What the formulas of the lines `start` to `end` read after the edit, without the places
    // that are gone, or `None` when it does not land together.
    fn precedents_after(
        &self,
        edit: &LineEdit,
        start: i32,
        end: i32,
    ) -> Option<Vec<OffsetPrecedent>> {
        let axis = edit.axis;
        let anchor = line_of(self.anchor, axis);
        let mut after = Vec::with_capacity(self.precedents.len());
        for precedent in &self.precedents {
            let rect @ (sheet, row1, column1, row2, column2) = precedent.at((0, 0));
            if sheet != edit.sheet {
                after.push(precedent.clone());
                continue;
            }
            if !precedent.moves_along(axis) {
                after.extend(landed_rect(edit, rect).map(|rect| precedent.with_rect(rect)));
                continue;
            }
            let read_first = line_of((row1, column1), axis) + start - anchor;
            let read_last = line_of((row2, column2), axis) + end - anchor;
            match landing(edit, read_first, read_last) {
                Landing::Gone => {}
                Landing::Apart => return None,
                Landing::Together(distance) => after.push(precedent.with_rect(match axis {
                    Axis::Row => (sheet, row1 + distance, column1, row2 + distance, column2),
                    Axis::Column => (sheet, row1, column1 + distance, row2, column2 + distance),
                })),
            }
        }
        Some(after)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::expressions::parser::new_parser_english;
    use crate::expressions::types::CellReferenceRC;

    fn parsed(formula: &str, first: (i32, i32)) -> Node {
        let sheets = vec!["Sheet1".to_string(), "Sheet2".to_string()];
        let mut parser = new_parser_english(sheets, Vec::new(), Default::default());
        parser.parse(
            formula,
            &CellReferenceRC {
                sheet: "Sheet1".to_string(),
                row: first.0,
                column: first.1,
            },
        )
    }

    fn run(formula: &str, first: (i32, i32), last: (i32, i32)) -> Option<FormulaRun> {
        let area = CellArea {
            sheet: 0,
            first,
            last,
        };
        FormulaRun::new(area, &parsed(formula, first), Names::untold())
    }

    const FORMULAS: [&str; 11] = [
        "D10*2",
        "G9+1",
        "SUM(D8:E12)",
        "$D$14+D$3",
        "SUM($A$12:$B$16)",
        "SUM(A:A)+Sheet2!D10",
        "H10+Sheet2!$A$12",
        "7",
        "SUM(D$3:INDEX(D:D,ROW()))",
        "SUM(D10:INDEX(D8:D14,A10))",
        "SUM(INDEX($D$14:$E$20,1,1):INDEX($A$12:$B$16,H9,1))",
    ];

    // Each cell reads the ranges in the shape of the largest, which past row 60 is another one.
    const GROWING_CONDITIONS: [&str; 10] = [
        "COUNTIF($A$1:$A$60,\">\"&SUM($D$1:$D10))",
        "COUNTIF($A$1:$A$60,\">\"&SUM($D10:$D$90))",
        "COUNTIFS($A$1:$A$60,\">\"&SUM($D$1:$D10))",
        "SUMIF($A$1:$A$60,\">\"&SUM($D$1:$D10))",
        "SUMIF($A$1:$A$60,\">\"&SUM($D$1:$D10),$B$1:$B$60)",
        "SUMIFS($B$1:$B$60,$A$1:$A$60,\">\"&SUM($D$1:$D10))",
        "AVERAGEIF($A$1:$A$60,\">\"&SUM($D$1:$D10))",
        "AVERAGEIFS($B$1:$B$60,$A$1:$A$60,\">\"&SUM($D$1:$D10))",
        "MINIFS($B$1:$B$60,$A$1:$A$60,\">\"&SUM($D$1:$D10))",
        "MAXIFS($B$1:$B$60,$A$1:$A$60,\">\"&SUM($D$1:$D10))",
    ];

    #[test]
    fn a_run_reads_what_each_of_its_formulas_does() {
        let (first, last) = ((10, 7), (129, 8));
        let others = [
            "COUNTIF($A$1:$A$60,D10)",
            "COUNTIF(A1:A9,\">\"&SUM(D10:D18))",
            "SUMIF($A$1:$A$60,D10,$B$1:$B$60)",
            "SUMIF($A$1:$A$60,D10,$B$1)",
            "SUMIF($A$1:$A$60,D10,INDEX($B$1:$C$9,1,1))",
            "SUM(D$1:D10)",
            "SUM(D$40:D10)",
            "SUM(D$40:INDEX(D10:D109,3))",
            "SUM(D10:INDEX($D$1:$D$60,3))",
            "LET(x,D$1:D10,COUNTIF($A$1:$A$60,SUM(x)))",
        ];
        for formula in FORMULAS.iter().chain(&GROWING_CONDITIONS).chain(&others) {
            let Some(run) = run(formula, first, last) else {
                continue;
            };
            let node = parsed(formula, first);
            let mut places: Vec<_> = run.places().collect();
            let mut expected: Vec<_> = run
                .area
                .cells()
                .flat_map(|cell| {
                    let rects = precedent_rects(&node, cell, cell, Names::untold()).unwrap();
                    rects.into_iter().map(move |rect| (rect, cell))
                })
                .collect();
            places.sort_unstable();
            expected.sort_unstable();
            assert_eq!(places, expected, "{formula}");
        }
    }

    #[test]
    fn the_readers_of_an_area_are_the_cells_whose_places_meet_it() {
        for formula in FORMULAS {
            let run = run(formula, (10, 7), (29, 8)).unwrap();
            for (first, last) in [((9, 4), (9, 4)), ((3, 1), (12, 4)), ((14, 4), (25, 7))] {
                let read = CellArea {
                    sheet: 0,
                    first,
                    last,
                };
                let mut readers: Vec<CellKey> = run
                    .readers_of(&read)
                    .flat_map(|area| area.cells())
                    .collect();
                readers.sort_unstable();
                readers.dedup();
                let meets = |(sheet, row1, column1, row2, column2): PrecedentRect| {
                    let place = CellArea {
                        sheet,
                        first: (row1, column1),
                        last: (row2, column2),
                    };
                    place.common(&read).is_some()
                };
                let mut expected: Vec<CellKey> = run
                    .places()
                    .filter(|(place, _)| meets(*place))
                    .map(|(_, formula)| formula)
                    .collect();
                expected.sort_unstable();
                expected.dedup();
                assert_eq!(readers, expected, "{formula} reading {read:?}");
            }
        }
    }

    #[test]
    fn a_shifted_run_reads_what_each_of_its_cells_does_after_the_edit() {
        for formula in FORMULAS {
            let run = run(formula, (10, 7), (29, 8)).unwrap();
            for sheet in 0..2 {
                for at in 1..=32 {
                    for edit in [
                        LineEdit::insert(sheet, Axis::Row, at, 1),
                        LineEdit::insert(sheet, Axis::Row, at, 3),
                        LineEdit::delete(sheet, Axis::Row, at, 1),
                        LineEdit::delete(sheet, Axis::Row, at, 6),
                        LineEdit::insert(sheet, Axis::Column, at, 2),
                        LineEdit::delete(sheet, Axis::Column, at, 1),
                    ] {
                        let ShiftedRun { runs, apart } = run.shifted(&edit);
                        let mut places: Vec<_> = runs
                            .iter()
                            .flat_map(FormulaRun::places)
                            .chain(apart)
                            .collect();
                        let mut expected: Vec<_> = run
                            .places()
                            .filter_map(|(rect, formula)| {
                                Some((landed_rect(&edit, rect)?, landed_cell(&edit, formula)?))
                            })
                            .collect();
                        places.sort_unstable();
                        expected.sort_unstable();
                        assert_eq!(places, expected, "{formula}, edited at {at}");
                    }
                }
            }
        }
    }

    // Two lines of formulas read across the place the row goes in; the rest stay two runs.
    #[test]
    fn only_the_formulas_an_insert_parts_from_what_they_read_leave_the_run() {
        let run = run("SUM(D8:E10)", (10, 7), (40, 7)).unwrap();
        let shifted = run.shifted(&LineEdit::insert(0, Axis::Row, 20, 1));
        let areas: Vec<_> = shifted.runs.iter().map(|run| run.area).collect();
        let rows = |first, last| CellArea {
            sheet: 0,
            first: (first, 7),
            last: (last, 7),
        };
        assert_eq!(areas, [rows(10, 19), rows(23, 41)]);
        assert_eq!(
            shifted.apart,
            [
                ((0, 18, 4, 21, 5), (0, 21, 7)),
                ((0, 19, 4, 22, 5), (0, 22, 7))
            ]
        );
    }

    #[test]
    fn a_formula_that_does_not_tell_what_it_reads_makes_no_run() {
        for formula in [
            "NOW()",
            "OFFSET(A1,1,0)",
            "SUM($A$1:A10)",
            "SUM($A$40:INDEX(A10:A109,3))",
            "SUM(A10:INDEX($A$1:$A$1000,3))",
            "SUM(A10:OFFSET(A10,1,0))",
            "SUM(A10:INDEX(INDIRECT(\"A1:A9\"),1))",
            "SUM(Sheet2!A10:INDEX(A10:A12,1))",
            "SUBTOTAL(9,A1:A3)",
        ] {
            assert!(run(formula, (10, 7), (29, 7)).is_none(), "{formula}");
        }
        for formula in [
            "COUNTIF($A$1:$A$60,\">\"&D10)",
            "SUMIF(A:A,D10,B:B)",
            "SUMIFS($B$1:$B$60,$A$1:$A$60,D10)",
            "SUM(A$1:INDEX(A:A,ROW()))",
        ] {
            assert!(run(formula, (10, 7), (29, 7)).is_some(), "{formula}");
        }
        assert!(run("A1", (10, 7), (12, 7)).is_none());
        assert!(run("A1", (10, 7), (13, 7)).is_some());
    }
}
