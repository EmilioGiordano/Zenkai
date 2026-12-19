use std::ops::RangeInclusive;

use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_grid::{Direction, step};
use zenkai_types::{CellPos, ColIdx, MAX_COLS, MAX_ROWS, Range, RowIdx, SheetId};

pub const MAX_TOTALS: usize = 20_000;
// Cells the planning may read on the UI thread, counted before the first read of the scan.
pub const MAX_READS: u64 = 5_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aggregate {
    Sum,
    Average,
    CountNumbers,
    Max,
    Min,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterState {
    Unfiltered,
    Filtered,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Proposal {
    pub text: String,
    pub caret: usize,
}

impl Aggregate {
    // The engine stores formulas with the English names whatever the interface language.
    pub fn function(self) -> &'static str {
        match self {
            Aggregate::Sum => "SUM",
            Aggregate::Average => "AVERAGE",
            Aggregate::CountNumbers => "COUNT",
            Aggregate::Max => "MAX",
            Aggregate::Min => "MIN",
        }
    }

    pub fn subtotal_code(self) -> u8 {
        match self {
            Aggregate::Sum => 109,
            Aggregate::Average => 101,
            Aggregate::CountNumbers => 102,
            Aggregate::Max => 104,
            Aggregate::Min => 105,
        }
    }

    pub fn formula(self, source: Range, filter: FilterState) -> String {
        match filter {
            FilterState::Unfiltered => format!("={}({source})", self.function()),
            FilterState::Filtered => format!("=SUBTOTAL({},{source})", self.subtotal_code()),
        }
    }

    pub fn empty_formula(self, filter: FilterState) -> String {
        match filter {
            FilterState::Unfiltered => format!("={}()", self.function()),
            FilterState::Filtered => format!("=SUBTOTAL({},)", self.subtotal_code()),
        }
    }

    // Without a range the caret waits before the closing parenthesis, as in Excel.
    pub fn proposal(self, source: Option<Range>, filter: FilterState) -> Proposal {
        match source {
            Some(range) => {
                let text = self.formula(range, filter);
                Proposal {
                    caret: text.len(),
                    text,
                }
            }
            None => {
                let text = self.empty_formula(filter);
                Proposal {
                    caret: text.len() - ")".len(),
                    text,
                }
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Total {
    pub target: CellPos,
    pub source: Range,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TooLarge;

struct Columns {
    cols: RangeInclusive<u16>,
    target_row: u32,
    source_rows: RangeInclusive<u32>,
}

struct Rows {
    rows: RangeInclusive<u32>,
    target_col: u16,
    source_cols: RangeInclusive<u16>,
}

struct Plan {
    columns: Option<Columns>,
    rows: Option<Rows>,
    grand: Option<Total>,
}

fn at(row: u32, col: u16) -> CellPos {
    CellPos::new(
        RowIdx::clamped(i64::from(row)),
        ColIdx::clamped(i64::from(col)),
    )
}

fn span(top: u32, left: u16, bottom: u32, right: u16) -> Range {
    Range::new(at(top, left), at(bottom, right))
}

impl Plan {
    fn none() -> Plan {
        Plan {
            columns: None,
            rows: None,
            grand: None,
        }
    }

    fn of_columns(columns: Option<Columns>) -> Plan {
        Plan {
            columns,
            ..Plan::none()
        }
    }

    fn of_rows(rows: Option<Rows>) -> Plan {
        Plan {
            rows,
            ..Plan::none()
        }
    }

    fn count(&self) -> usize {
        let columns = self.columns.as_ref().map_or(0, |plan| {
            usize::from(plan.cols.end() - plan.cols.start()) + 1
        });
        let rows = self.rows.as_ref().map_or(0, |plan| {
            usize::try_from(plan.rows.end() - plan.rows.start()).map_or(usize::MAX, |n| n + 1)
        });
        columns.saturating_add(rows) + usize::from(self.grand.is_some())
    }

    // The cells the number scan reads: the box the sources cover, inside the used range.
    fn scan_box(&self, (top, left): (u32, u16), used_end: CellPos) -> Option<(u32, u16)> {
        let (reach_row, reach_col) = self.reach()?;
        let bottom = reach_row.min(used_end.row.get());
        let right = reach_col.min(used_end.col.get());
        (bottom >= top && right >= left).then_some((bottom, right))
    }

    fn reach(&self) -> Option<(u32, u16)> {
        let columns = self
            .columns
            .as_ref()
            .map(|plan| (*plan.source_rows.end(), *plan.cols.end()));
        let rows = self
            .rows
            .as_ref()
            .map(|plan| (*plan.rows.end(), *plan.source_cols.end()));
        let grand = self
            .grand
            .as_ref()
            .map(|total| (total.source.end.row.get(), total.source.end.col.get()));
        [columns, rows, grand]
            .into_iter()
            .flatten()
            .reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)))
    }

    // Column totals left to right, then row totals top to bottom, then the grand total;
    // a total whose source holds no number is left out.
    fn candidates(self, numbers: &Numbers) -> Vec<Total> {
        let columns = self.columns.into_iter().flat_map(|plan| {
            let last = *plan.source_rows.end();
            plan.cols
                .filter(move |col| numbers.column_holds(*col, last))
                .map(move |col| Total {
                    target: at(plan.target_row, col),
                    source: span(*plan.source_rows.start(), col, last, col),
                })
        });
        let rows = self.rows.into_iter().flat_map(|plan| {
            let last = *plan.source_cols.end();
            plan.rows
                .filter(move |row| numbers.row_holds(*row, last))
                .map(move |row| Total {
                    target: at(row, plan.target_col),
                    source: span(row, *plan.source_cols.start(), row, last),
                })
        });
        let grand = self.grand.filter(|total| {
            numbers.block_holds(total.source.end.row.get(), total.source.end.col.get())
        });
        columns.chain(rows).chain(grand).collect()
    }
}

// Where the first number of each column (its row) and of each row (its column) is, found in
// one pass over the cells the sources cover. Every source then answers in constant time.
struct Numbers {
    top: u32,
    left: u16,
    columns: Vec<Option<u32>>,
    rows: Vec<Option<u16>>,
}

impl Numbers {
    fn scan(
        plan: &Plan,
        (top, left): (u32, u16),
        used_end: CellPos,
        is_number: &dyn Fn(CellPos) -> bool,
    ) -> Numbers {
        let mut numbers = Numbers {
            top,
            left,
            columns: Vec::new(),
            rows: Vec::new(),
        };
        let Some((bottom, right)) = plan.scan_box((top, left), used_end) else {
            return numbers;
        };
        let want_rows = plan.rows.is_some();
        let want_columns = plan.columns.is_some() || plan.grand.is_some();
        numbers.columns = vec![None; usize::from(right - left) + 1];
        if want_rows {
            numbers.rows = vec![None; usize::try_from(bottom - top).map_or(usize::MAX, |n| n + 1)];
        }
        let mut pending: Vec<u16> = if want_columns {
            (left..=right).collect()
        } else {
            Vec::new()
        };
        for row in top..=bottom {
            let mut read_to = left;
            if want_rows {
                for col in left..=right {
                    read_to = col + 1;
                    if is_number(at(row, col)) {
                        numbers.note(row, col);
                        break;
                    }
                }
            }
            pending.retain(|&col| {
                if numbers.column_first(col).is_some() {
                    return false;
                }
                if col >= read_to && is_number(at(row, col)) {
                    numbers.note(row, col);
                    return false;
                }
                true
            });
            if !want_rows && pending.is_empty() {
                break;
            }
        }
        numbers
    }

    fn note(&mut self, row: u32, col: u16) {
        if let Some(first) = self.columns.get_mut(usize::from(col - self.left)) {
            first.get_or_insert(row);
        }
        let index = usize::try_from(row - self.top).unwrap_or(usize::MAX);
        if let Some(first) = self.rows.get_mut(index) {
            first.get_or_insert(col);
        }
    }

    fn column_first(&self, col: u16) -> Option<u32> {
        self.columns
            .get(usize::from(col - self.left))
            .copied()
            .flatten()
    }

    fn column_holds(&self, col: u16, up_to_row: u32) -> bool {
        self.column_first(col).is_some_and(|row| row <= up_to_row)
    }

    fn row_holds(&self, row: u32, up_to_col: u16) -> bool {
        let index = usize::try_from(row - self.top).unwrap_or(usize::MAX);
        self.rows
            .get(index)
            .copied()
            .flatten()
            .is_some_and(|col| col <= up_to_col)
    }

    fn block_holds(&self, up_to_row: u32, up_to_col: u16) -> bool {
        let width = usize::from(up_to_col.saturating_sub(self.left)) + 1;
        self.columns
            .iter()
            .take(width)
            .flatten()
            .any(|&row| row <= up_to_row)
    }
}

// A cell outside the used range is empty by definition, so it is never read.
fn holds(range: Range, used_end: CellPos, test: &dyn Fn(CellPos) -> bool) -> bool {
    range
        .clip_to(used_end)
        .is_some_and(|inside| inside.positions().any(test))
}

// Selecting whole rows or columns means "the data there", not the million empty cells.
fn clip_to_used(selection: Range, used_end: CellPos) -> Range {
    let mut end = selection.end;
    if selection.rows() == MAX_ROWS {
        end.row = used_end.row.max(selection.start.row);
    }
    if selection.cols() == MAX_COLS {
        end.col = used_end.col.max(selection.start.col);
    }
    Range::new(selection.start, end)
}

fn plan_of_row(selection: Range, last_filled: bool) -> Plan {
    let row = selection.start.row.get();
    let (left, right) = (selection.start.col.get(), selection.end.col.get());
    let rows = if last_filled {
        (right < ColIdx::LAST.get()).then(|| Rows {
            rows: row..=row,
            target_col: right + 1,
            source_cols: left..=right,
        })
    } else {
        Some(Rows {
            rows: row..=row,
            target_col: right,
            source_cols: left..=right - 1,
        })
    };
    Plan::of_rows(rows)
}

fn plan_of(selection: Range, any_filled: impl Fn(Range) -> bool) -> Plan {
    let (top, bottom) = (selection.start.row.get(), selection.end.row.get());
    let (left, right) = (selection.start.col.get(), selection.end.col.get());
    if top == bottom {
        return plan_of_row(selection, any_filled(Range::single(selection.end)));
    }
    let bottom_empty = !any_filled(span(bottom, left, bottom, right));
    let right_empty = right > left && !any_filled(span(top, right, bottom, right));
    match (bottom_empty, right_empty) {
        (true, true) => Plan {
            columns: Some(Columns {
                cols: left..=right - 1,
                target_row: bottom,
                source_rows: top..=bottom - 1,
            }),
            rows: Some(Rows {
                rows: top..=bottom - 1,
                target_col: right,
                source_cols: left..=right - 1,
            }),
            grand: Some(Total {
                target: selection.end,
                source: span(top, left, bottom - 1, right - 1),
            }),
        },
        (false, true) => Plan::of_rows(Some(Rows {
            rows: top..=bottom,
            target_col: right,
            source_cols: left..=right - 1,
        })),
        (true, false) => Plan::of_columns(Some(Columns {
            cols: left..=right,
            target_row: bottom,
            source_rows: top..=bottom - 1,
        })),
        (false, false) => Plan::of_columns((bottom < RowIdx::LAST.get()).then(|| Columns {
            cols: left..=right,
            target_row: bottom + 1,
            source_rows: top..=bottom,
        })),
    }
}

// The totals AutoSum writes for a selection of several cells. `filled` decides where the
// totals go, `is_number` whether a total has anything to aggregate; neither is called
// outside the selection or the used range.
pub fn totals(
    selection: Range,
    used_end: CellPos,
    filled: impl Fn(CellPos) -> bool,
    is_number: impl Fn(CellPos) -> bool,
) -> Result<Vec<Total>, TooLarge> {
    let selection = clip_to_used(selection, used_end);
    if selection.start == selection.end {
        return Ok(Vec::new());
    }
    let plan = plan_of(selection, |range| holds(range, used_end, &filled));
    if plan.count() > MAX_TOTALS {
        return Err(TooLarge);
    }
    let corner = (selection.start.row.get(), selection.start.col.get());
    if reads_of(&plan, selection, corner, used_end) > MAX_READS {
        return Err(TooLarge);
    }
    let numbers = Numbers::scan(&plan, corner, used_end, &is_number);
    Ok(plan.candidates(&numbers))
}

// The scan box plus the most the last-row and last-column emptiness tests could have read.
fn reads_of(plan: &Plan, selection: Range, corner: (u32, u16), used_end: CellPos) -> u64 {
    let scanned = plan
        .scan_box(corner, used_end)
        .map_or(0, |(bottom, right)| {
            u64::from(bottom - corner.0 + 1) * u64::from(right - corner.1 + 1)
        });
    let tested = selection.clip_to(used_end).map_or(0, |inside| {
        u64::from(inside.rows()) + u64::from(inside.cols())
    });
    scanned + tested
}

pub fn write_totals(
    workbook: &mut Workbook,
    sheet: SheetId,
    aggregate: Aggregate,
    filter: FilterState,
    totals: &[Total],
) -> Result<(), EngineError> {
    workbook.as_one_undo_step(|workbook| {
        for total in totals {
            workbook.set_input(
                sheet,
                total.target,
                &aggregate.formula(total.source, filter),
            )?;
        }
        Ok(())
    })
}

pub fn inferred_source(
    active: CellPos,
    is_number: impl Fn(CellPos) -> bool,
    limit: usize,
) -> Option<Range> {
    let run = |direction: Direction| {
        let mut first = None;
        let mut pos = active;
        for _ in 0..limit {
            let next = step(pos, direction, 1);
            if next == pos || !is_number(next) {
                break;
            }
            pos = next;
            first = Some(pos);
        }
        first.map(|start| Range::new(start, step(active, direction, 1)))
    };
    run(Direction::Up).or_else(|| run(Direction::Left))
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;

    use proptest::prelude::*;
    use zenkai_types::Contents;

    use super::*;

    fn pos(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn range(a1: &str) -> Range {
        Range::parse_a1(a1).unwrap()
    }

    fn cells(block: &str) -> HashSet<CellPos> {
        range(block).positions().collect()
    }

    fn total(target: &str, source: &str) -> Total {
        Total {
            target: pos(target),
            source: range(source),
        }
    }

    fn everything_used() -> CellPos {
        CellPos::new(RowIdx::LAST, ColIdx::LAST)
    }

    fn run(
        selection: &str,
        filled: &HashSet<CellPos>,
        numbers: &HashSet<CellPos>,
    ) -> Result<Vec<Total>, TooLarge> {
        totals(
            range(selection),
            everything_used(),
            |p| filled.contains(&p),
            |p| numbers.contains(&p),
        )
    }

    fn block() -> HashSet<CellPos> {
        cells("B2:D5")
    }

    fn all_five() -> [Aggregate; 5] {
        [
            Aggregate::Sum,
            Aggregate::Average,
            Aggregate::CountNumbers,
            Aggregate::Max,
            Aggregate::Min,
        ]
    }

    #[test]
    fn every_function_builds_its_english_formula() {
        let names = ["SUM", "AVERAGE", "COUNT", "MAX", "MIN"];
        let codes = [109, 101, 102, 104, 105];
        for ((aggregate, name), code) in all_five().into_iter().zip(names).zip(codes) {
            assert_eq!(aggregate.function(), name);
            assert_eq!(aggregate.subtotal_code(), code);
            assert_eq!(
                aggregate.formula(range("B2:B5"), FilterState::Unfiltered),
                format!("={name}(B2:B5)")
            );
            assert_eq!(
                aggregate.formula(range("B2:D5"), FilterState::Unfiltered),
                format!("={name}(B2:D5)")
            );
            assert_eq!(
                aggregate.formula(range("B2"), FilterState::Unfiltered),
                format!("={name}(B2)")
            );
            assert_eq!(
                aggregate.empty_formula(FilterState::Unfiltered),
                format!("={name}()")
            );
            assert_eq!(
                aggregate.formula(range("B2:B5"), FilterState::Filtered),
                format!("=SUBTOTAL({code},B2:B5)")
            );
            assert_eq!(
                aggregate.formula(range("B2:D5"), FilterState::Filtered),
                format!("=SUBTOTAL({code},B2:D5)")
            );
            assert_eq!(
                aggregate.formula(range("B2"), FilterState::Filtered),
                format!("=SUBTOTAL({code},B2)")
            );
            assert_eq!(
                aggregate.empty_formula(FilterState::Filtered),
                format!("=SUBTOTAL({code},)")
            );
        }
        assert_eq!(
            Aggregate::Average.formula(range("B2:B5"), FilterState::Unfiltered),
            "=AVERAGE(B2:B5)"
        );
        assert_eq!(
            Aggregate::Max.formula(range("B2:D5"), FilterState::Unfiltered),
            "=MAX(B2:D5)"
        );
        assert_eq!(
            Aggregate::Min.empty_formula(FilterState::Unfiltered),
            "=MIN()"
        );
    }

    #[test]
    fn a_proposal_with_a_range_leaves_the_caret_at_the_end() {
        let proposal = Aggregate::Average.proposal(Some(range("B2:B5")), FilterState::Unfiltered);
        assert_eq!(proposal.text, "=AVERAGE(B2:B5)");
        assert_eq!(proposal.caret, proposal.text.len());

        let filtered = Aggregate::Average.proposal(Some(range("B2:B5")), FilterState::Filtered);
        assert_eq!(filtered.text, "=SUBTOTAL(101,B2:B5)");
        assert_eq!(filtered.caret, filtered.text.len());
    }

    #[test]
    fn a_proposal_without_a_range_leaves_the_caret_between_the_parentheses() {
        let proposal = Aggregate::Average.proposal(None, FilterState::Unfiltered);
        assert_eq!(proposal.text, "=AVERAGE()");
        assert_eq!(&proposal.text[..proposal.caret], "=AVERAGE(");
        assert_eq!(&proposal.text[proposal.caret..], ")");

        let filtered = Aggregate::Average.proposal(None, FilterState::Filtered);
        assert_eq!(filtered.text, "=SUBTOTAL(101,)");
        assert_eq!(&filtered.text[..filtered.caret], "=SUBTOTAL(101,");
        assert_eq!(&filtered.text[filtered.caret..], ")");
    }

    #[test]
    fn a_block_with_empty_last_row_and_column_gets_every_total_and_the_grand_total() {
        let data = block();
        assert_eq!(
            run("B2:E6", &data, &data),
            Ok(vec![
                total("B6", "B2:B5"),
                total("C6", "C2:C5"),
                total("D6", "D2:D5"),
                total("E2", "B2:D2"),
                total("E3", "B3:D3"),
                total("E4", "B4:D4"),
                total("E5", "B5:D5"),
                total("E6", "B2:D5"),
            ])
        );
    }

    #[test]
    fn the_smallest_block_totals_its_one_filled_cell_three_times() {
        let data = cells("B2:B2");
        assert_eq!(
            run("B2:C3", &data, &data),
            Ok(vec![
                total("B3", "B2"),
                total("C2", "B2"),
                total("C3", "B2"),
            ])
        );
    }

    #[test]
    fn an_empty_right_column_with_data_in_the_last_row_gets_row_totals_only() {
        let data = block();
        assert_eq!(
            run("B2:E5", &data, &data),
            Ok(vec![
                total("E2", "B2:D2"),
                total("E3", "B3:D3"),
                total("E4", "B4:D4"),
                total("E5", "B5:D5"),
            ])
        );
    }

    #[test]
    fn an_empty_last_row_with_data_in_the_last_column_gets_column_totals_in_it() {
        let data = block();
        assert_eq!(
            run("B2:D6", &data, &data),
            Ok(vec![
                total("B6", "B2:B5"),
                total("C6", "C2:C5"),
                total("D6", "D2:D5"),
            ])
        );
    }

    #[test]
    fn a_full_block_gets_column_totals_just_below() {
        let data = block();
        assert_eq!(
            run("B2:D5", &data, &data),
            Ok(vec![
                total("B6", "B2:B5"),
                total("C6", "C2:C5"),
                total("D6", "D2:D5"),
            ])
        );
    }

    #[test]
    fn totals_that_fall_off_the_sheet_are_not_written() {
        let last = MAX_ROWS - 1;
        let selection = Range::new(at(last - 2, 0), at(last, 1));
        assert_eq!(
            totals(selection, everything_used(), |_| true, |_| true),
            Ok(vec![])
        );
        let result = totals(
            selection,
            everything_used(),
            |p| p.row.get() != last,
            |_| true,
        )
        .unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].target, at(last, 0));

        let edge = MAX_COLS - 1;
        let row = Range::new(at(0, edge - 1), at(0, edge));
        assert_eq!(
            totals(row, everything_used(), |_| true, |_| true),
            Ok(vec![])
        );
    }

    #[test]
    fn a_single_cell_has_no_totals() {
        let data = block();
        assert_eq!(run("B2", &data, &data), Ok(vec![]));
    }

    #[test]
    fn a_row_totals_after_its_last_filled_cell_or_into_its_empty_one() {
        let data = cells("B2:D2");
        assert_eq!(run("B2:D2", &data, &data), Ok(vec![total("E2", "B2:D2")]));
        let short = cells("B2:C2");
        assert_eq!(run("B2:D2", &short, &short), Ok(vec![total("D2", "B2:C2")]));
    }

    #[test]
    fn a_column_totals_below_its_last_filled_cell_or_into_its_empty_one() {
        let data = cells("B2:B5");
        assert_eq!(run("B2:B5", &data, &data), Ok(vec![total("B6", "B2:B5")]));
        assert_eq!(run("B2:B6", &data, &data), Ok(vec![total("B6", "B2:B5")]));
    }

    #[test]
    fn one_filled_cell_in_the_last_row_makes_it_a_row_with_data() {
        let mut data = block();
        data.insert(pos("C6"));
        assert_eq!(
            run("B2:E6", &data, &data),
            Ok(vec![
                total("E2", "B2:D2"),
                total("E3", "B3:D3"),
                total("E4", "B4:D4"),
                total("E5", "B5:D5"),
                total("E6", "B6:D6"),
            ])
        );
    }

    #[test]
    fn one_filled_cell_in_the_last_column_makes_it_a_column_with_data() {
        let mut data = block();
        data.insert(pos("E3"));
        assert_eq!(
            run("B2:E6", &data, &data),
            Ok(vec![
                total("B6", "B2:B5"),
                total("C6", "C2:C5"),
                total("D6", "D2:D5"),
                total("E6", "E2:E5"),
            ])
        );
    }

    fn with_names() -> (HashSet<CellPos>, HashSet<CellPos>) {
        let numbers = block();
        let mut filled = numbers.clone();
        filled.extend(cells("A2:A5"));
        (filled, numbers)
    }

    #[test]
    fn a_column_of_names_gets_no_total_but_the_rest_does() {
        let (filled, numbers) = with_names();
        assert_eq!(
            run("A2:E6", &filled, &numbers),
            Ok(vec![
                total("B6", "B2:B5"),
                total("C6", "C2:C5"),
                total("D6", "D2:D5"),
                total("E2", "A2:D2"),
                total("E3", "A3:D3"),
                total("E4", "A4:D4"),
                total("E5", "A5:D5"),
                total("E6", "A2:D5"),
            ])
        );
    }

    #[test]
    fn a_row_of_text_gets_no_row_total() {
        let numbers: HashSet<CellPos> = cells("B2:D2").into_iter().chain(cells("B4:D4")).collect();
        let filled: HashSet<CellPos> = numbers.iter().copied().chain(cells("B3:D3")).collect();
        assert_eq!(
            run("B2:E4", &filled, &numbers),
            Ok(vec![total("E2", "B2:D2"), total("E4", "B4:D4")])
        );
    }

    #[test]
    fn a_block_without_numbers_gets_nothing() {
        let empty = HashSet::new();
        assert_eq!(run("B2:E6", &empty, &empty), Ok(vec![]));
        let text = block();
        assert_eq!(run("B2:E6", &text, &empty), Ok(vec![]));
    }

    #[test]
    fn a_single_row_or_column_of_text_gets_nothing() {
        let text = cells("B2:D2");
        let none: HashSet<CellPos> = HashSet::new();
        assert_eq!(run("B2:D2", &text, &none), Ok(vec![]));
        let column = cells("B2:B5");
        assert_eq!(run("B2:B5", &column, &none), Ok(vec![]));
    }

    #[test]
    fn text_makes_the_edges_filled_but_gives_a_total_nothing_to_aggregate() {
        let numbers = block();
        let mut filled = numbers.clone();
        filled.insert(pos("E6"));
        assert_eq!(
            run("B2:E6", &filled, &numbers),
            Ok(vec![
                total("B7", "B2:B6"),
                total("C7", "C2:C6"),
                total("D7", "D2:D6"),
            ])
        );
    }

    #[test]
    fn the_cap_counts_candidates_on_the_whole_selection() {
        let nothing = |_: CellPos| false;
        let every = |_: CellPos| true;
        let block_of = |rows: u32, cols: u16| Range::new(at(0, 0), at(rows - 1, cols - 1));

        let at_cap = totals(
            block_of(u32::try_from(MAX_TOTALS).unwrap(), 2),
            everything_used(),
            |p| p.col.get() == 0,
            every,
        );
        assert_eq!(at_cap.map(|found| found.len()), Ok(MAX_TOTALS));
        assert_eq!(
            totals(block_of(10_001, 10_001), everything_used(), nothing, every),
            Err(TooLarge)
        );
        assert_eq!(
            totals(
                block_of(10_001, 10_001),
                everything_used(),
                nothing,
                nothing
            ),
            Err(TooLarge)
        );
    }

    fn filled_block(
        rows: u32,
        cols: u16,
        is_number: impl Fn(CellPos) -> bool,
    ) -> Result<usize, TooLarge> {
        let selection = Range::new(at(0, 0), at(rows - 1, cols - 1));
        totals(selection, everything_used(), |_| true, is_number).map(|found| found.len())
    }

    #[test]
    fn a_block_whose_planning_reads_exactly_the_budget_is_totalled() {
        let reads = Cell::new(0u64);
        let found = filled_block(35_460, 140, |_| {
            reads.set(reads.get() + 1);
            true
        });
        assert_eq!(found, Ok(140));
        assert!(reads.get() <= MAX_READS);
    }

    #[test]
    fn a_block_one_cell_over_the_budget_is_refused_before_any_number_is_read() {
        let found = filled_block(18_796, 265, |_| panic!("read past the budget"));
        assert_eq!(found, Err(TooLarge));
    }

    #[test]
    fn row_totals_over_too_many_rows_are_refused() {
        let last_row = u32::try_from(MAX_TOTALS).unwrap();
        let selection = Range::new(at(0, 0), at(last_row, 1));
        assert_eq!(
            totals(selection, everything_used(), |p| p.col.get() == 0, |_| true),
            Err(TooLarge)
        );
    }

    #[test]
    fn selecting_the_whole_sheet_totals_only_the_used_range() {
        let whole = Range::new(at(0, 0), at(MAX_ROWS - 1, MAX_COLS - 1));
        let nothing = |_: CellPos| false;
        assert_eq!(totals(whole, pos("A1"), nothing, |_| true), Ok(vec![]));
        assert_eq!(
            totals(whole, at(10_000, 10_000), nothing, |_| true),
            Err(TooLarge)
        );
        assert_eq!(
            totals(whole, at(100, 100), nothing, |_| true).map(|found| found.len()),
            Ok(201)
        );
    }

    #[test]
    fn a_whole_column_with_an_empty_last_row_is_one_total() {
        let selection = Range::new(at(0, 1), at(MAX_ROWS - 1, 1));
        let found = totals(selection, everything_used(), |p| p.row.get() == 0, |_| true);
        assert_eq!(
            found,
            Ok(vec![Total {
                target: at(MAX_ROWS - 1, 1),
                source: Range::new(at(0, 1), at(MAX_ROWS - 2, 1)),
            }])
        );
    }

    #[test]
    fn a_selection_of_every_column_with_an_empty_last_row_is_one_total_per_column() {
        let selection = Range::new(at(0, 0), at(1, MAX_COLS - 1));
        let found = totals(selection, everything_used(), |p| p.row.get() == 0, |_| true);
        assert_eq!(found.map(|found| found.len()), Ok(usize::from(MAX_COLS)));
    }

    #[test]
    fn whole_columns_total_only_up_to_the_used_end() {
        let selection = Range::new(at(0, 1), at(MAX_ROWS - 1, 4));
        let data = cells("B1:E5");
        let found = totals(
            selection,
            pos("E5"),
            |p| data.contains(&p),
            |p| data.contains(&p),
        );
        assert_eq!(
            found,
            Ok(vec![
                total("B6", "B1:B5"),
                total("C6", "C1:C5"),
                total("D6", "D1:D5"),
                total("E6", "E1:E5"),
            ])
        );
    }

    #[test]
    fn no_cell_outside_the_selection_or_the_used_range_is_read() {
        let data = block();
        let used_end = pos("E6");
        let selection = Range::new(at(0, 1), at(MAX_ROWS - 1, 4));
        let read = RefCell::new(Vec::new());
        let note = |p: CellPos| read.borrow_mut().push(p);
        let found = totals(
            selection,
            used_end,
            |p| {
                note(p);
                data.contains(&p)
            },
            |p| {
                note(p);
                data.contains(&p)
            },
        );
        assert_eq!(found.map(|found| found.len()), Ok(8));
        let read = read.into_inner();
        assert!(!read.is_empty());
        assert!(
            read.iter()
                .all(|p| p.row <= used_end.row && p.col <= used_end.col)
        );
        assert!(read.iter().all(|p| selection.contains(*p)));
    }

    fn square(side: u16) -> Range {
        Range::new(at(0, 0), at(u32::from(side) - 1, side - 1))
    }

    #[test]
    fn a_sparse_block_is_scanned_once_whatever_the_number_of_totals() {
        let side = 2_000u16;
        let number_row = u32::from(side) - 2;
        let reads = Cell::new(0usize);
        let found = totals(
            square(side),
            everything_used(),
            |_| false,
            |p| {
                reads.set(reads.get() + 1);
                p.row.get() == number_row && p.col.get() < side - 1
            },
        )
        .unwrap();
        let row_totals = found
            .iter()
            .filter(|total| total.target.col.get() == side - 1 && total.target.row.get() < 1_999)
            .count();
        assert_eq!(row_totals, 1);
        assert_eq!(found.len(), usize::from(side - 1) + 1 + 1);
        assert!(reads.get() <= usize::from(side) * usize::from(side));
    }

    #[test]
    fn a_block_without_numbers_is_scanned_once_and_totals_nothing() {
        let side = 2_000u16;
        let reads = Cell::new(0usize);
        let found = totals(
            square(side),
            everything_used(),
            |_| false,
            |_| {
                reads.set(reads.get() + 1);
                false
            },
        );
        assert_eq!(found, Ok(vec![]));
        assert!(reads.get() <= usize::from(side) * usize::from(side));
    }

    #[test]
    fn a_block_full_of_numbers_is_answered_after_a_few_reads() {
        let side = 2_000u16;
        let reads = Cell::new(0usize);
        let found = totals(
            square(side),
            everything_used(),
            |_| false,
            |_| {
                reads.set(reads.get() + 1);
                true
            },
        )
        .unwrap();
        assert_eq!(found.len(), usize::from(side) * 2 - 1);
        assert!(reads.get() < 10_000);
    }

    #[test]
    fn the_scan_never_reads_more_than_the_clipped_selection() {
        let used_end = at(99, 49);
        let whole = Range::new(at(0, 0), at(MAX_ROWS - 1, MAX_COLS - 1));
        let reads = Cell::new(0usize);
        let found = totals(
            whole,
            used_end,
            |_| false,
            |_| {
                reads.set(reads.get() + 1);
                false
            },
        );
        assert_eq!(found, Ok(vec![]));
        assert!(reads.get() <= 100 * 50);
    }

    #[test]
    fn a_selection_past_the_used_range_reads_nothing() {
        let selection = range("H10:K20");
        let found = totals(
            selection,
            pos("E6"),
            |_| panic!("read outside the used range"),
            |_| panic!("read outside the used range"),
        );
        assert_eq!(found, Ok(vec![]));
    }

    #[test]
    fn the_run_of_numbers_above_is_the_source() {
        let data = cells("B2:B5");
        assert_eq!(
            inferred_source(pos("B6"), |p| data.contains(&p), 10),
            Some(range("B2:B5"))
        );
    }

    #[test]
    fn text_above_stops_the_run() {
        let data = cells("B3:B5");
        assert_eq!(
            inferred_source(pos("B6"), |p| data.contains(&p), 10),
            Some(range("B3:B5"))
        );
    }

    #[test]
    fn a_gap_stops_the_run() {
        let data: HashSet<CellPos> = cells("B2:B2").into_iter().chain(cells("B4:B5")).collect();
        assert_eq!(
            inferred_source(pos("B6"), |p| data.contains(&p), 10),
            Some(range("B4:B5"))
        );
    }

    #[test]
    fn with_nothing_above_the_run_to_the_left_is_used() {
        let data = cells("B2:C2");
        assert_eq!(
            inferred_source(pos("D2"), |p| data.contains(&p), 10),
            Some(range("B2:C2"))
        );
    }

    #[test]
    fn the_numbers_above_win_over_the_numbers_to_the_left() {
        let data: HashSet<CellPos> = cells("D1:D1").into_iter().chain(cells("B2:C2")).collect();
        assert_eq!(
            inferred_source(pos("D2"), |p| data.contains(&p), 10),
            Some(range("D1"))
        );
    }

    #[test]
    fn nothing_above_or_to_the_left_is_no_source() {
        let none: HashSet<CellPos> = HashSet::new();
        assert_eq!(inferred_source(pos("D6"), |p| none.contains(&p), 10), None);
    }

    #[test]
    fn the_limit_stops_the_scan() {
        let data = cells("B1:B20");
        assert_eq!(
            inferred_source(pos("B21"), |p| data.contains(&p), 5),
            Some(range("B16:B20"))
        );
    }

    #[test]
    fn the_sheet_edges_give_no_source() {
        assert_eq!(inferred_source(pos("A1"), |_| true, 10), None);
        assert_eq!(
            inferred_source(pos("B1"), |p| p == pos("A1"), 10),
            Some(range("A1"))
        );
    }

    const ROWS: u32 = 12;
    const COLS: u16 = 10;

    fn kind_at(kinds: &[u8], p: CellPos) -> u8 {
        let index = p.row.get() * u32::from(COLS) + u32::from(p.col.get());
        usize::try_from(index)
            .ok()
            .and_then(|index| kinds.get(index))
            .copied()
            .unwrap_or(0)
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 2_000, ..ProptestConfig::default() })]

        #[test]
        fn every_total_is_well_formed(
            kinds in prop::collection::vec(0u8..3, (ROWS * u32::from(COLS)) as usize),
            corner in (0..ROWS, 0..COLS, 0..ROWS, 0..COLS),
            used in (0..ROWS + 2, 0..COLS + 2),
        ) {
            let selection = Range::new(at(corner.0, corner.1), at(corner.2, corner.3));
            let used_end = at(used.0, used.1);
            let filled = |p: CellPos| kind_at(&kinds, p) != 0;
            let is_number = |p: CellPos| kind_at(&kinds, p) == 2;
            let found = totals(selection, used_end, filled, is_number).unwrap();

            let targets: HashSet<CellPos> = found.iter().map(|t| t.target).collect();
            prop_assert_eq!(targets.len(), found.len());
            let formula_bound = (selection.rows() + u32::from(selection.cols())) as usize - 1;
            prop_assert!(found.len() <= formula_bound);
            for total in &found {
                prop_assert!(!total.source.contains(total.target));
                prop_assert!(selection.contains(total.source.start));
                prop_assert!(selection.contains(total.source.end));
                let holds_number = total.source.positions().any(|p| {
                    p.row <= used_end.row && p.col <= used_end.col && is_number(p)
                });
                prop_assert!(holds_number);
            }
        }
    }

    fn undone_and_redone(aggregate: Aggregate, with_names: bool) {
        let mut workbook = Workbook::new_empty().unwrap();
        let sheet = workbook.sheets().remove(0).id;
        let data = [
            ("B2", 120.0),
            ("C2", 110.0),
            ("D2", 130.0),
            ("B3", 95.0),
            ("C3", 105.0),
            ("D3", 100.0),
            ("B4", 80.0),
            ("C4", 90.0),
            ("D4", 85.0),
            ("B5", 140.0),
            ("C5", 130.0),
            ("D5", 150.0),
        ];
        for (a1, value) in data {
            workbook
                .set_input(sheet, pos(a1), &value.to_string())
                .unwrap();
        }
        if with_names {
            for a1 in ["A2", "A3", "A4", "A5"] {
                workbook.set_input(sheet, pos(a1), "North").unwrap();
            }
        }
        let selection = range(if with_names { "A2:E6" } else { "B2:E6" });
        let found = {
            let contents = workbook.contents(sheet).unwrap();
            totals(
                selection,
                workbook.used_end(sheet),
                |p| contents(p).is_filled(),
                |p| matches!(contents(p), Contents::Number(_)),
            )
            .unwrap()
        };
        write_totals(
            &mut workbook,
            sheet,
            aggregate,
            FilterState::Unfiltered,
            &found,
        )
        .unwrap();
        let value = |workbook: &Workbook, a1: &str| workbook.cell(sheet, pos(a1)).number;
        let expected: &[(&str, f64)] = match aggregate {
            Aggregate::Sum => &[
                ("B6", 435.0),
                ("C6", 435.0),
                ("D6", 465.0),
                ("E2", 360.0),
                ("E3", 300.0),
                ("E4", 255.0),
                ("E5", 420.0),
                ("E6", 1335.0),
            ],
            Aggregate::Average => &[
                ("B6", 108.75),
                ("C6", 108.75),
                ("D6", 116.25),
                ("E2", 120.0),
                ("E3", 100.0),
                ("E4", 85.0),
                ("E5", 140.0),
                ("E6", 111.25),
            ],
            Aggregate::CountNumbers => &[
                ("B6", 4.0),
                ("C6", 4.0),
                ("D6", 4.0),
                ("E2", 3.0),
                ("E3", 3.0),
                ("E4", 3.0),
                ("E5", 3.0),
                ("E6", 12.0),
            ],
            Aggregate::Max => &[
                ("B6", 140.0),
                ("C6", 130.0),
                ("D6", 150.0),
                ("E2", 130.0),
                ("E3", 105.0),
                ("E4", 90.0),
                ("E5", 150.0),
                ("E6", 150.0),
            ],
            Aggregate::Min => &[
                ("B6", 80.0),
                ("C6", 90.0),
                ("D6", 85.0),
                ("E2", 110.0),
                ("E3", 95.0),
                ("E4", 80.0),
                ("E5", 130.0),
                ("E6", 80.0),
            ],
        };
        for (a1, want) in expected {
            let got = value(&workbook, a1).unwrap_or(f64::NAN);
            assert!(
                (got - want).abs() < 1e-9,
                "{aggregate:?} {a1}: {got} != {want}"
            );
        }
        assert_eq!(workbook.input(sheet, pos("A6")), "");

        workbook.undo().unwrap();
        for total in &found {
            assert_eq!(workbook.input(sheet, total.target), "");
        }
        workbook.redo().unwrap();
        for total in &found {
            assert_eq!(
                workbook.input(sheet, total.target),
                aggregate.formula(total.source, FilterState::Unfiltered)
            );
        }
    }

    #[test]
    fn every_function_writes_its_values_in_one_undo_step() {
        for aggregate in all_five() {
            undone_and_redone(aggregate, false);
        }
    }

    #[test]
    fn a_column_of_names_stays_empty_under_every_function() {
        for aggregate in all_five() {
            undone_and_redone(aggregate, true);
        }
    }

    #[test]
    fn every_function_totals_only_visible_rows_when_filtered() {
        for (aggregate, code, want) in [
            (Aggregate::Sum, 109, 30.0),
            (Aggregate::Average, 101, 15.0),
            (Aggregate::CountNumbers, 102, 2.0),
            (Aggregate::Max, 104, 20.0),
            (Aggregate::Min, 105, 10.0),
        ] {
            let mut workbook = Workbook::new_empty().unwrap();
            let sheet = workbook.sheets().remove(0).id;
            let rows = vec![
                vec!["Group".to_string(), "Amount".to_string()],
                vec!["keep".to_string(), "10".to_string()],
                vec!["drop".to_string(), "100".to_string()],
                vec!["keep".to_string(), "20".to_string()],
                vec!["drop".to_string(), "200".to_string()],
            ];
            workbook.set_inputs(sheet, pos("A1"), &rows).unwrap();
            workbook.toggle_auto_filter(sheet, range("A1:B5")).unwrap();
            workbook
                .set_column_filter(
                    sheet,
                    ColIdx::clamped(0),
                    Some(zenkai_types::ShownValues {
                        values: vec!["keep".to_string()],
                        blanks: false,
                    }),
                )
                .unwrap();

            let found = {
                let contents = workbook.contents(sheet).unwrap();
                totals(
                    range("B2:B5"),
                    workbook.used_end(sheet),
                    |p| contents(p).is_filled(),
                    |p| matches!(contents(p), Contents::Number(_)),
                )
                .unwrap()
            };
            write_totals(
                &mut workbook,
                sheet,
                aggregate,
                FilterState::Filtered,
                &found,
            )
            .unwrap();
            assert_eq!(
                workbook.input(sheet, pos("B6")),
                format!("=SUBTOTAL({code},B2:B5)")
            );
            let got = workbook.cell(sheet, pos("B6")).number.unwrap_or(f64::NAN);
            assert!((got - want).abs() < 1e-9, "{aggregate:?}: {got} != {want}");

            workbook.undo().unwrap();
            assert_eq!(workbook.input(sheet, pos("B6")), "");
            workbook.redo().unwrap();
            assert_eq!(
                workbook.input(sheet, pos("B6")),
                format!("=SUBTOTAL({code},B2:B5)")
            );
        }
    }
}
