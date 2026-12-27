// Spec: any sequence of edits followed by as many undos leaves the workbook as it started,
// and as many redos brings back the edited state.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};

use proptest::prelude::*;
use zenkai_engine::find::{Case, Extent, Matcher, Scope, replace_all};
use zenkai_engine::{
    Consecutive, DateUnit, Delimiter, Engine, FillMode, FilledDown, HeaderRow, HighlightRule,
    Preset, Qualifier, Repeats, RuleAdded, SeriesIn, SeriesRequest, SeriesType, Split,
    TextToColumns, Workbook, YearlessDates,
};
use zenkai_types::{
    BorderPreset, CellPos, ColIdx, FontName, FontSize, Language, Range, RowIdx, SheetId,
    StyleChange,
};

const SIDE: i64 = 5;
const SHEET: SheetId = SheetId(0);
const IN_2026: YearlessDates = YearlessDates {
    language: Language::English,
    this_year: 2026,
};
const NUMBER_FORMATS: [&str; 3] = ["@", "# ?/?", "dd/mm/yyyy"];
const FONT_NAMES: [&str; 3] = ["Arial", "Times New Roman", "A & <B>"];

#[derive(Clone, Copy, Debug)]
enum LineFormat {
    Bold,
    Plain,
    Borders,
    Clear,
}

#[derive(Clone, Debug)]
enum Op {
    Set(i64, i64, String),
    // What typing into a cell writes under an interface language, which reads dates in its
    // order and fractions in a fraction cell.
    Type(i64, i64, String, Language),
    // Ctrl+Enter: what typing writes, in every cell of a range.
    FillTyped(i64, i64, i64, i64, String, Language),
    Block(i64, i64, Vec<Vec<String>>),
    // Replace All over the sheet: the text to find and the replacement.
    Replace(&'static str, &'static str, Language),
    Clear(i64, i64, i64, i64),
    Fill(i64, i64, i64, i64, bool),
    FillWith(i64, i64, i64, i64, String),
    // The last but one field picks down, right, up or left.
    Extend(i64, i64, i64, i64, u8, i64, FillMode),
    Series(i64, i64, i64, i64, bool, usize, i64, Option<i64>),
    FillDownToData(i64, i64, i64, i64, FillMode),
    Bold(i64, i64, i64, i64, bool),
    // What one OK of Format Cells' Font tab writes: a name, a size in half points and an
    // underline, as one step.
    Font(i64, i64, i64, i64, usize, u16, bool),
    NumberFormat(i64, i64, i64, i64, usize),
    // Whole columns, or whole rows when the last field is set, between two lines.
    FormatLines(LineFormat, i64, i64, bool),
    Width(i64, f32),
    HideColumn(i64, bool),
    Height(i64, f32),
    HideRow(i64, bool),
    RemoveDuplicates(i64, i64, i64, i64, i64, bool),
    // Range corners, the key column's offset in it and whether the order is descending.
    Sort(i64, i64, i64, i64, i64, bool),
    // Column, first and last row, and whether the pieces go to the next column instead of
    // replacing the source.
    TextToColumns(i64, i64, i64, bool),
    AddHighlightRule(i64, i64, i64, i64, usize, usize),
    ClearRules(i64, i64, i64, i64),
    // Range corners and how many cancel checks pass before Esc arrives.
    ClearRulesCancelled(i64, i64, i64, i64, usize),
}

fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

fn range(a: i64, b: i64, c: i64, d: i64) -> Range {
    Range::new(pos(a, b), pos(c, d))
}

fn value() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(String::new()),
        (-50i32..50).prop_map(|n| n.to_string()),
        // Inputs that also set a number format on the cell.
        prop::sample::select(vec!["5%", "2024-01-15", "$5"]).prop_map(str::to_string),
        // Days and months that typing and Text to Columns turn into dates.
        prop::sample::select(vec!["1-2", "MAR1", "1-2,MAR1", "x,3/4"]).prop_map(str::to_string),
        // Dates with a year, read day first under Spanish, and a fraction.
        prop::sample::select(vec!["1/2/2026", "1/13/2026", "1-feb-2026", "1/2"])
            .prop_map(str::to_string),
        // Times, which typing turns into numbers with a time format.
        prop::sample::select(vec!["10:30", "10 PM", "25:30", "1/2/2026 10:30"])
            .prop_map(str::to_string),
        "[a-z]{1,4}",
        (0..SIDE, 0..SIDE).prop_map(|(r, c)| format!("=A1+{}", cell_name(r, c))),
        Just("=SUM(A1:C3)".to_string()),
        Just("=1/0".to_string()),
        Just("=--(A1>1)".to_string()),
        Just("=SUMPRODUCT(--ISNUMBER(A1:C3))".to_string()),
        // Typing cuts these to 15 digits.
        prop::sample::select(vec!["1.004999999999999", "=A1*1.004999999999999"])
            .prop_map(str::to_string),
        Just("=SEQUENCE(MAX(1,MIN(4,A1)))".to_string()),
    ]
}

const SERIES_TYPES: [SeriesType; 7] = [
    SeriesType::Linear,
    SeriesType::Growth,
    SeriesType::Date(DateUnit::Day),
    SeriesType::Date(DateUnit::Weekday),
    SeriesType::Date(DateUnit::Month),
    SeriesType::Date(DateUnit::Year),
    SeriesType::AutoFill,
];

fn language() -> impl Strategy<Value = Language> {
    prop::sample::select(vec![Language::English, Language::Spanish])
}

fn typed_in(language: Language) -> YearlessDates {
    YearlessDates {
        language,
        ..IN_2026
    }
}

fn fill_mode() -> impl Strategy<Value = FillMode> {
    prop::sample::select(vec![FillMode::Auto, FillMode::Copy, FillMode::Series])
}

fn cell_name(row: i64, col: i64) -> String {
    let letter = char::from(b'A' + u8::try_from(col).unwrap());
    format!("{letter}{}", row + 1)
}

fn op() -> impl Strategy<Value = Op> {
    let at = 0..SIDE;
    let style = prop_oneof![
        (
            at.clone(),
            at.clone(),
            at.clone(),
            at.clone(),
            any::<bool>()
        )
            .prop_map(|(a, b, c, d, on)| Op::Bold(a, b, c, d, on)),
        (
            (at.clone(), at.clone(), at.clone(), at.clone()),
            0..FONT_NAMES.len(),
            2u16..=818,
            any::<bool>()
        )
            .prop_map(|((a, b, c, d), name, half_points, underline)| {
                Op::Font(a, b, c, d, name, half_points, underline)
            }),
        (
            (at.clone(), at.clone(), at.clone(), at.clone()),
            0..NUMBER_FORMATS.len()
        )
            .prop_map(|((a, b, c, d), code)| Op::NumberFormat(a, b, c, d, code)),
        (
            prop::sample::select(vec![
                LineFormat::Bold,
                LineFormat::Plain,
                LineFormat::Borders,
                LineFormat::Clear
            ]),
            at.clone(),
            at.clone(),
            any::<bool>()
        )
            .prop_map(|(format, a, b, rows)| Op::FormatLines(format, a, b, rows)),
    ];
    let lines = prop_oneof![
        (
            0..SIDE,
            prop::sample::select(vec![0.0f32, 30.0, 64.0, 75.0, 140.0])
        )
            .prop_map(|(c, pixels)| Op::Width(c, pixels)),
        (0..SIDE, any::<bool>()).prop_map(|(c, hidden)| Op::HideColumn(c, hidden)),
        (
            0..SIDE,
            prop::sample::select(vec![0.0f32, 20.0, 40.0, 100.0])
        )
            .prop_map(|(r, pixels)| Op::Height(r, pixels)),
        (0..SIDE, any::<bool>()).prop_map(|(r, hidden)| Op::HideRow(r, hidden)),
    ];
    prop_oneof![
        (at.clone(), at.clone(), value()).prop_map(|(r, c, v)| Op::Set(r, c, v)),
        (at.clone(), at.clone(), value(), language())
            .prop_map(|(r, c, v, language)| Op::Type(r, c, v, language)),
        (
            (at.clone(), at.clone(), at.clone(), at.clone()),
            value(),
            language()
        )
            .prop_map(|((a, b, c, d), v, language)| Op::FillTyped(a, b, c, d, v, language)),
        (
            at.clone(),
            at.clone(),
            prop::collection::vec(prop::collection::vec(value(), 1..3), 1..3)
        )
            .prop_map(|(r, c, rows)| Op::Block(r, c, rows)),
        (
            prop::sample::select(vec!["1", "2", "a", "=A1", "2026", "%", "SUM("]),
            prop::sample::select(vec!["", "7", "b\nc", "=B2*3", "2025", "+"]),
            language()
        )
            .prop_map(|(find, with, language)| Op::Replace(find, with, language)),
        (at.clone(), at.clone(), at.clone(), at.clone())
            .prop_map(|(a, b, c, d)| Op::Clear(a, b, c, d)),
        // Starting below row 1 and right of column A, so there is always a source line
        // (filling from nothing is a no-op that adds no undo step, as in Excel).
        (1..SIDE, 1..SIDE, 1..SIDE, 1..SIDE, any::<bool>())
            .prop_map(|(a, b, c, d, down)| Op::Fill(a, b, c, d, down)),
        (at.clone(), at.clone(), at.clone(), at.clone(), value())
            .prop_map(|(a, b, c, d, v)| Op::FillWith(a, b, c, d, v)),
        (
            at.clone(),
            at.clone(),
            at.clone(),
            at.clone(),
            0..4u8,
            1..3i64,
            fill_mode()
        )
            .prop_map(|(a, b, c, d, side, extra, mode)| Op::Extend(a, b, c, d, side, extra, mode)),
        (
            (at.clone(), at.clone(), at.clone(), at),
            any::<bool>(),
            0..SERIES_TYPES.len(),
            -2..3i64,
            prop::option::of(-5..8i64)
        )
            .prop_map(|((a, b, c, d), rows, kind, step, stop)| {
                Op::Series(a, b, c, d, rows, kind, step, stop)
            }),
        (0..SIDE, 1..SIDE, 0..SIDE, 1..SIDE, fill_mode())
            .prop_map(|(a, b, c, d, mode)| Op::FillDownToData(a, b, c, d, mode)),
        style,
        lines,
        ((0..SIDE, 0..SIDE, 0..SIDE, 0..SIDE), 0..SIDE, any::<bool>()).prop_map(
            |((a, b, c, d), key, headers)| Op::RemoveDuplicates(a, b, c, d, key, headers)
        ),
        ((0..SIDE, 0..SIDE, 0..SIDE, 0..SIDE), 0..SIDE, any::<bool>())
            .prop_map(|((a, b, c, d), key, descending)| Op::Sort(a, b, c, d, key, descending)),
        (0..SIDE, 0..SIDE, 0..SIDE, any::<bool>())
            .prop_map(|(c, a, b, beside)| Op::TextToColumns(c, a, b, beside)),
        (
            (0..SIDE, 0..SIDE, 0..SIDE, 0..SIDE),
            0..HIGHLIGHT_RULES,
            0..Preset::ALL.len()
        )
            .prop_map(|((a, b, c, d), rule, preset)| Op::AddHighlightRule(
                a, b, c, d, rule, preset
            )),
        (0..SIDE, 0..SIDE, 0..SIDE, 0..SIDE).prop_map(|(a, b, c, d)| Op::ClearRules(a, b, c, d)),
        ((0..SIDE, 0..SIDE, 0..SIDE, 0..SIDE), 0usize..12)
            .prop_map(|((a, b, c, d), stop_at)| Op::ClearRulesCancelled(a, b, c, d, stop_at)),
    ]
}

const HIGHLIGHT_RULES: usize = 7;

fn highlight_rule(kind: usize) -> HighlightRule {
    let value = |text: &str| text.to_string();
    match kind {
        0 => HighlightRule::GreaterThan(value("2")),
        1 => HighlightRule::LessThan(value("2")),
        2 => HighlightRule::Between(value("=$A$1"), value("10")),
        3 => HighlightRule::EqualTo(value("x")),
        4 => HighlightRule::TextContains(value("1")),
        5 => HighlightRule::Duplicates(Repeats::Duplicate),
        _ => HighlightRule::Duplicates(Repeats::Unique),
    }
}

fn apply(book: &mut Workbook, op: &Op) -> bool {
    let result = match op {
        Op::Set(r, c, v) => book.set_input(SHEET, pos(*r, *c), v),
        Op::Type(r, c, v, language) => book.enter_typed(SHEET, pos(*r, *c), v, typed_in(*language)),
        Op::FillTyped(a, b, c, d, text, language) => {
            let target = range(*a, *b, *c, *d);
            book.fill_typed(SHEET, target.start, text, target, typed_in(*language))
        }
        Op::Block(r, c, rows) => book.set_inputs(SHEET, pos(*r, *c), rows),
        // A replace that changes no cell records no undo step.
        Op::Replace(find, with, language) => {
            let depth = book.undo_depth();
            let (_, result) = replace_all(
                book,
                &Matcher::new(find, Case::Ignore, Extent::Part).unwrap(),
                with,
                &Scope::Sheets(vec![SHEET]),
                typed_in(*language),
                &AtomicBool::new(false),
            );
            return result.is_ok() && book.undo_depth() > depth;
        }
        // A clear over cells without contents records no undo step, as in Excel. Counted by
        // depth: an emptied quote-prefixed cell holds no contents but keeps its style.
        Op::Clear(a, b, c, d) => {
            let depth = book.undo_depth();
            return book.clear(SHEET, range(*a, *b, *c, *d)).is_ok() && book.undo_depth() > depth;
        }
        Op::Fill(a, b, c, d, down) => book.fill(SHEET, range(*a, *b, *c, *d), *down),
        Op::FillWith(a, b, c, d, text) => {
            let target = range(*a, *b, *c, *d);
            book.fill_with(SHEET, target.start, text, target)
        }
        Op::Extend(a, b, c, d, side, extra, mode) => {
            let source = range(*a, *b, *c, *d);
            let (start, end) = (source.start, source.end);
            let target = match side {
                0 => Range::new(start, CellPos::new(end.row.offset(*extra), end.col)),
                1 => Range::new(start, CellPos::new(end.row, end.col.offset(*extra))),
                2 => Range::new(CellPos::new(start.row.offset(-extra), start.col), end),
                _ => Range::new(CellPos::new(start.row, start.col.offset(-extra)), end),
            };
            // A drag that cannot grow past the first row or column fills nothing.
            if target == source {
                return false;
            }
            book.extend(SHEET, source, target, *mode)
        }
        // A refusal or a series that writes nothing records no undo step.
        Op::Series(a, b, c, d, rows, kind, step, stop) => {
            let request = SeriesRequest {
                range: range(*a, *b, *c, *d),
                series_in: if *rows {
                    SeriesIn::Rows
                } else {
                    SeriesIn::Columns
                },
                kind: SERIES_TYPES[*kind],
                step: *step as f64,
                stop: stop.map(|stop| stop as f64),
            };
            return book
                .fill_series(SHEET, request, &AtomicBool::new(false), &AtomicU64::new(0))
                .is_ok_and(|plan| plan.cells() > 0);
        }
        // Nothing to fill records no undo step, as in Excel.
        Op::FillDownToData(a, b, c, d, mode) => {
            let source = range(*a, *b, *c, *d);
            return book
                .fill_down_to_data(SHEET, source, *mode)
                .is_ok_and(|filled| filled != FilledDown::Nothing);
        }
        Op::Bold(a, b, c, d, on) => {
            book.apply_style(SHEET, range(*a, *b, *c, *d), StyleChange::Bold(*on))
        }
        Op::Font(a, b, c, d, name, half_points, underline) => {
            let target = range(*a, *b, *c, *d);
            let name = FontName::new(FONT_NAMES[*name]).unwrap();
            let size = FontSize::from_points(f64::from(*half_points) / 2.0).unwrap();
            book.as_one_undo_step(|book| {
                book.apply_style(SHEET, target, StyleChange::FontName(name))?;
                book.apply_style(SHEET, target, StyleChange::FontSize(size))?;
                book.apply_style(SHEET, target, StyleChange::Underline(*underline))
            })
        }
        Op::NumberFormat(a, b, c, d, code) => {
            book.set_number_format(SHEET, range(*a, *b, *c, *d), NUMBER_FORMATS[*code])
        }
        Op::FormatLines(format, a, b, rows) => {
            let target = if *rows {
                Range::new(pos(*a, 0), CellPos::new(RowIdx::clamped(*b), ColIdx::LAST))
            } else {
                Range::new(pos(0, *a), CellPos::new(RowIdx::LAST, ColIdx::clamped(*b)))
            };
            match format {
                LineFormat::Bold => book.apply_style(SHEET, target, StyleChange::Bold(true)),
                LineFormat::Plain => book.apply_style(SHEET, target, StyleChange::Bold(false)),
                LineFormat::Borders => {
                    book.apply_style(SHEET, target, StyleChange::Borders(BorderPreset::All))
                }
                LineFormat::Clear => book.clear_formats(SHEET, target),
            }
        }
        Op::Width(c, pixels) => book.set_column_width(SHEET, ColIdx::clamped(*c), *pixels),
        Op::HideColumn(c, hidden) => book.set_columns_hidden(SHEET, range(0, *c, 0, *c), *hidden),
        Op::Height(r, pixels) => book.set_row_height(SHEET, RowIdx::clamped(*r), *pixels),
        Op::HideRow(r, hidden) => book.set_rows_hidden(SHEET, range(*r, 0, *r, 0), *hidden),
        Op::RemoveDuplicates(a, b, c, d, key, headers) => {
            let target = range(*a, *b, *c, *d);
            let key = target.start.col.offset(key % i64::from(target.cols()));
            let headers = if *headers {
                HeaderRow::Present
            } else {
                HeaderRow::Absent
            };
            // Finding no duplicate records no undo step, as in Excel; a refusal changes nothing.
            return book
                .remove_duplicate_rows(SHEET, target, headers, &[key])
                .is_ok_and(|rows| rows.removed > 0);
        }
        // Rows already in order record no undo step, as in Excel; a refusal changes nothing.
        Op::Sort(a, b, c, d, key, descending) => {
            let target = range(*a, *b, *c, *d);
            let key = target.start.col.offset(key % i64::from(target.cols()));
            let depth = book.undo_depth();
            return book.sort(SHEET, target, key, *descending).is_ok() && book.undo_depth() > depth;
        }
        // A refusal, such as a column with nothing to convert, changes nothing.
        Op::TextToColumns(c, a, b, beside) => {
            let mut job = TextToColumns::new(range(*a, *c, *b, *c), IN_2026);
            job.split = Split::Delimited {
                delimiters: vec![Delimiter::Comma],
                consecutive: Consecutive::EachSplits,
                qualifier: Qualifier::DoubleQuote,
            };
            if *beside {
                job.destination =
                    CellPos::new(job.source.start.row, job.source.start.col.offset(1));
            }
            return book
                .text_to_columns(SHEET, &job, &AtomicBool::new(false), &AtomicU32::new(0))
                .is_ok();
        }
        // A rule already on the sheet is not added again, and records no undo step.
        Op::AddHighlightRule(a, b, c, d, rule, preset) => {
            return book
                .add_highlight_rule(
                    SHEET,
                    &[range(*a, *b, *c, *d)],
                    &highlight_rule(*rule),
                    Preset::ALL[*preset],
                    || false,
                )
                .is_ok_and(|added| added == RuleAdded::Added);
        }
        // Clearing where no rule reaches records no undo step.
        Op::ClearRules(a, b, c, d) => {
            return book
                .clear_rules(SHEET, &[range(*a, *b, *c, *d)], || false)
                .is_ok_and(|cleared| cleared.removed + cleared.trimmed > 0);
        }
        // A cancelled clear takes back what it changed and records no undo step.
        Op::ClearRulesCancelled(a, b, c, d, stop_at) => {
            let checks = std::cell::Cell::new(0);
            let cancelled = || {
                checks.set(checks.get() + 1);
                checks.get() > *stop_at
            };
            return book
                .clear_rules(SHEET, &[range(*a, *b, *c, *d)], cancelled)
                .is_ok_and(|cleared| cleared.removed + cleared.trimmed > 0);
        }
    };
    result.is_ok()
}

fn snapshot(book: &Workbook) -> Vec<String> {
    let mut sizes = book.sizes(SHEET);
    // Undo can re-add a row entry out of order; the order carries no meaning.
    sizes.rows.sort_by_key(|(row, _)| *row);
    let mut cells = vec![format!("{:?}", sizes)];
    for row in 0..SIDE + 2 {
        for col in 0..SIDE + 2 {
            let at = pos(row, col);
            cells.push(format!(
                "{}|{:?}|{:?}",
                book.input(SHEET, at),
                book.cell(SHEET, at),
                book.shown_style(SHEET, at).unwrap()
            ));
        }
    }
    cells
}

fn seeded() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let col_d = Range::new(pos(0, 3), CellPos::new(RowIdx::LAST, ColIdx::clamped(3)));
    book.set_number_format(SHEET, col_d, "@").unwrap();
    let rows = vec![
        vec![
            "1".to_string(),
            "x".to_string(),
            "=A1*2".to_string(),
            "00123".to_string(),
        ],
        vec![
            "3".to_string(),
            String::new(),
            "=SUM(A1:A2)".to_string(),
            "=1+1".to_string(),
        ],
    ];
    book.set_inputs(SHEET, pos(0, 0), &rows).unwrap();
    book
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn undo_all_restores_start_and_redo_all_restores_end(ops in prop::collection::vec(op(), 1..12)) {
        let mut book = seeded();
        let start = snapshot(&book);
        let applied = ops.iter().filter(|op| apply(&mut book, op)).count();
        let end = snapshot(&book);
        for _ in 0..applied {
            book.undo().unwrap();
        }
        prop_assert_eq!(snapshot(&book), start);
        for _ in 0..applied {
            book.redo().unwrap();
        }
        prop_assert_eq!(snapshot(&book), end);
    }

    // The app takes a refused edit that left neither as one that wrote nothing.
    #[test]
    fn an_edit_without_an_undo_step_or_a_logged_change_writes_nothing(ops in prop::collection::vec(op(), 1..12)) {
        let mut book = seeded();
        for op in &ops {
            let (before, depth, edits) = (snapshot(&book), book.undo_depth(), book.format_edits());
            apply(&mut book, op);
            if book.undo_depth() == depth && book.format_edits() == edits {
                prop_assert_eq!(snapshot(&book), before, "{:?}", op);
            }
        }
    }
}

#[test]
fn an_extend_then_an_empty_fill_and_a_clear_undo_back_to_the_start() {
    let mut book = seeded();
    let start = snapshot(&book);
    let ops = [
        Op::Extend(0, 4, 1, 3, 3, 2, FillMode::Auto),
        Op::FillWith(0, 0, 1, 1, String::new()),
        Op::Clear(0, 0, 0, 1),
    ];
    let applied = ops.iter().filter(|op| apply(&mut book, op)).count();
    for _ in 0..applied {
        book.undo().unwrap();
    }
    assert_eq!(snapshot(&book), start);
}

fn every_cell(book: &Workbook) -> Vec<(CellPos, String)> {
    let mut cells: Vec<(CellPos, String)> = book
        .filled_cells(SHEET)
        .into_iter()
        .map(|at| {
            let view = format!("{}|{:?}", book.input(SHEET, at), book.cell(SHEET, at));
            (at, view)
        })
        .collect();
    cells.sort_by_key(|(at, _)| (at.row, at.col));
    cells
}

fn far_value() -> impl Strategy<Value = String> {
    prop_oneof![
        (-50i32..50).prop_map(|n| n.to_string()),
        "[a-z]{1,4}",
        Just("=A1+1".to_string()),
        Just("=SUM(A:A)".to_string()),
        Just("=SEQUENCE(2,2)".to_string()),
    ]
}

// Cells spread over the whole sheet, so the box around them is far past a million cells,
// next to a dense block.
fn scattered() -> impl Strategy<Value = Vec<(u32, u16, String)>> {
    prop::collection::vec((0u32..1_048_576, 0u16..40, far_value()), 1..25)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, ..ProptestConfig::default() })]

    #[test]
    fn one_undo_restores_every_cleared_cell(
        far in scattered(),
        block_rows in 1u32..60,
        (top, left, bottom, right) in (0u32..1_048_576, 0u16..40, 0u32..1_048_576, 0u16..40),
        whole_sheet in any::<bool>(),
    ) {
        let mut book = seeded();
        let block: Vec<Vec<String>> = (0..block_rows)
            .map(|row| (0..6).map(|col| format!("{}", row * 6 + col)).collect())
            .collect();
        book.set_inputs(SHEET, pos(10, 0), &block).unwrap();
        for (row, col, text) in &far {
            let at = CellPos::new(RowIdx::new(*row).unwrap(), ColIdx::new(*col).unwrap());
            book.set_input(SHEET, at, text).unwrap();
        }
        let target = if whole_sheet {
            Range::new(CellPos::default(), CellPos::new(RowIdx::LAST, ColIdx::LAST))
        } else {
            Range::new(
                CellPos::new(RowIdx::new(top).unwrap(), ColIdx::new(left).unwrap()),
                CellPos::new(RowIdx::new(bottom).unwrap(), ColIdx::new(right).unwrap()),
            )
        };
        let before = every_cell(&book);
        if !before.iter().any(|(at, _)| target.contains(*at)) {
            // Nothing to clear records no undo step, as in Excel.
            book.clear(SHEET, target).unwrap();
            prop_assert_eq!(every_cell(&book), before);
            return Ok(());
        }
        if book.clear(SHEET, target).is_err() {
            // Only an array formula reaching out of the selection refuses, changing nothing.
            prop_assert_eq!(every_cell(&book), before);
            return Ok(());
        }
        let cleared = every_cell(&book);
        // Values spilled by a formula outside the selection are recomputed and stay as they were.
        prop_assert!(cleared
            .iter()
            .all(|entry| !target.contains(entry.0) || before.contains(entry)));
        book.undo().unwrap();
        prop_assert_eq!(every_cell(&book), before.clone());
        book.redo().unwrap();
        prop_assert_eq!(every_cell(&book), cleared);
    }
}
