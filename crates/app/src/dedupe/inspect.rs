use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_types::{CellPos, ColIdx, Range, SheetId};

use super::headers::{HeaderCell, guess_headers};
use super::state::{Prepared, clip_header};
use super::target::{Refusal, Target, target};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Inspected {
    Refused(Refusal),
    Ready(Prepared),
    Adjacent {
        selected: Prepared,
        expanded: Result<Prepared, Refusal>,
    },
}

// One header-guess class and one clipped text per cell of a row of `range`; each cell is read
// and cut on its own, so no row of long strings is held whole.
fn read_row(
    workbook: &Workbook,
    sheet: SheetId,
    range: Range,
    offset: i64,
) -> Vec<(HeaderCell, String)> {
    let row = range.start.row.offset(offset);
    (range.start.col.get()..=range.end.col.get())
        .map(|col| {
            let view = workbook.cell(sheet, CellPos::new(row, ColIdx::clamped(i64::from(col))));
            (HeaderCell::of(&view), clip_header(&view.text))
        })
        .collect()
}

fn prepare(workbook: &Workbook, sheet: SheetId, range: Range) -> Prepared {
    let first = read_row(workbook, sheet, range, 0);
    let second = if range.rows() > 1 {
        read_row(workbook, sheet, range, 1)
    } else {
        Vec::new()
    };
    let classes = |cells: &[(HeaderCell, String)]| -> Vec<HeaderCell> {
        cells.iter().map(|(class, _)| *class).collect()
    };
    let guess = guess_headers(&classes(&first), &classes(&second));
    Prepared::new(range, first.into_iter().map(|(_, text)| text), guess)
}

// Everything the dialog needs from the sheet, read once so opening it touches no cell.
pub(crate) fn inspect(
    workbook: &Workbook,
    sheet: SheetId,
    selection: Range,
    active: CellPos,
) -> Result<Inspected, EngineError> {
    let contents = workbook.contents(sheet)?;
    let merged = workbook.merged(sheet);
    let found = target(
        selection,
        active,
        workbook.used_end(sheet),
        &merged,
        |pos| contents(pos).is_filled(),
        |range| !workbook.filled_cells_within(sheet, range, 1).is_empty(),
    );
    Ok(match found {
        Target::Refused(refusal) => Inspected::Refused(refusal),
        Target::Ready(range) => Inspected::Ready(prepare(workbook, sheet, range)),
        Target::Adjacent { selected, expanded } => Inspected::Adjacent {
            selected: prepare(workbook, sheet, selected),
            expanded: expanded.map(|range| prepare(workbook, sheet, range)),
        },
    })
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{Engine, HeaderRow, Workbook};
    use zenkai_types::{CellPos, Range, SheetId};

    use super::{Inspected, inspect};
    use crate::dedupe::state::DialogState;
    use crate::dedupe::target::Refusal;

    fn book(rows: &[&[&str]]) -> Workbook {
        let mut workbook = Workbook::new_empty().unwrap();
        let inputs: Vec<Vec<String>> = rows
            .iter()
            .map(|row| row.iter().map(|cell| cell.to_string()).collect())
            .collect();
        workbook
            .set_inputs(SheetId(0), CellPos::default(), &inputs)
            .unwrap();
        workbook
    }

    fn look(workbook: &Workbook, selection: &str, active: &str) -> Inspected {
        inspect(
            workbook,
            SheetId(0),
            Range::parse_a1(selection).unwrap(),
            CellPos::parse_a1(active).unwrap(),
        )
        .unwrap()
    }

    const CUSTOMERS: [&[&str]; 4] = [
        &["Name", "Qty"],
        &["Ana", "3"],
        &["Bob", "4"],
        &["Ana", "3"],
    ];

    #[test]
    fn one_cell_in_a_table_opens_its_region_with_the_header_guessed_and_named() {
        let Inspected::Ready(prepared) = look(&book(&CUSTOMERS), "B3", "B3") else {
            panic!("the table is ready");
        };
        assert_eq!(prepared.range, Range::parse_a1("A1:B4").unwrap());
        assert_eq!(prepared.guess, HeaderRow::Present);
        let state = DialogState::new(prepared);
        assert_eq!(state.label(0).text, "Name");
        assert_eq!(state.label(1).accessible, "Qty (column B)");
    }

    #[test]
    fn a_table_of_text_only_is_not_guessed_to_have_a_header() {
        let words: [&[&str]; 2] = [&["a", "b"], &["c", "d"]];
        let Inspected::Ready(prepared) = look(&book(&words), "A1", "A1") else {
            panic!("the table is ready");
        };
        assert_eq!(prepared.guess, HeaderRow::Absent);
    }

    #[test]
    fn an_empty_sheet_has_nothing_to_work_on() {
        let empty = Workbook::new_empty().unwrap();
        assert_eq!(look(&empty, "B2", "B2"), Inspected::Refused(Refusal::Empty));
    }

    #[test]
    fn data_next_to_a_selection_comes_with_both_ranges_ready() {
        let Inspected::Adjacent { selected, expanded } = look(&book(&CUSTOMERS), "B1:B4", "B1")
        else {
            panic!("the neighbour column asks first");
        };
        assert_eq!(selected.range, Range::parse_a1("B1:B4").unwrap());
        let expanded = expanded.unwrap();
        assert_eq!(expanded.range, Range::parse_a1("A1:B4").unwrap());
        assert_eq!(expanded.guess, HeaderRow::Present);
    }
}
