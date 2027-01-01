// Random sheets to sort: a table with values, formulas, formats, notes and links, part of which
// is the range of the sort.

mod building;

use std::ops::RangeInclusive;

use proptest::prelude::*;
use rust_xlsxwriter::{Color, Format, FormatBorder};
use zenkai_types::{CellPos, MAX_ROWS, Range};

use super::formulas::{FormulaCase, formula};
use super::{DATA, pos};
use crate::error::EngineError;
use crate::workbook::{Engine, Workbook, col_i32, row_i32};

pub(super) const COLUMNS: u16 = 8;
const MANY_ROWS: usize = 2_500;
const TEXTS: [&str; 8] = ["pear", "Pear", "apple", "fig", "10", "", "ñandú", "Zoe"];

#[derive(Clone, Copy, Debug)]
enum Place {
    Top,
    // After this many rows, so that the table is where a block of the cell store ends.
    After(u32),
    Bottom,
}

#[derive(Clone, Debug)]
enum Content {
    Blank,
    Number(f64),
    Text(&'static str),
    WithFonts(&'static str),
    Bool(bool),
    // Typed, as a formula is.
    Error(&'static str),
    Formula(FormulaCase),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Note,
    Link,
}

enum Carried {
    Note,
    Link(&'static str),
}

#[derive(Clone, Debug)]
struct RowCase {
    // None for a row the sheet does not have.
    cells: Option<Vec<(Content, Option<usize>)>>,
    format: Option<usize>,
    height: Option<u8>,
    hidden: bool,
    carried: Option<(u16, Kind)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Sort,
    OfFilter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Header {
    Titles,
    Nothing,
}

#[derive(Clone, Debug)]
pub(super) struct Case {
    place: Place,
    rows: Vec<RowCase>,
    above: u32,
    below: u32,
    first: u16,
    last: u16,
    pub(super) key: u16,
    pub(super) descending: bool,
    pub(super) header: Header,
    // The column and the shown text that is filtered out.
    filter: Option<(u16, Option<&'static str>)>,
    pub(super) command: Command,
    column_format: Option<(u16, usize)>,
    reopened: bool,
}

fn content(column: u16) -> BoxedStrategy<Content> {
    let value = prop_oneof![
        3 => Just(Content::Blank),
        6 => prop::sample::select(vec![-3.0, 0.0, 1.0, 1.5, 2.0, 10.0]).prop_map(Content::Number),
        6 => prop::sample::select(TEXTS.to_vec()).prop_map(Content::Text),
        1 => Just(Content::WithFonts("two fonts")),
        1 => any::<bool>().prop_map(Content::Bool),
        1 => prop::sample::select(vec!["#N/A", "#DIV/0!"]).prop_map(Content::Error),
    ];
    if column == 0 {
        return value.boxed();
    }
    // More of them to the right, so that they have values to read.
    let formulas = if column < 3 { 2 } else { 20 };
    prop_oneof![18 => value, formulas => formula(column).prop_map(Content::Formula)].boxed()
}

fn row() -> impl Strategy<Value = RowCase> {
    let cells: Vec<_> = (0..COLUMNS)
        .map(|column| (content(column), prop::option::weighted(0.2, 0..FORMATS)))
        .collect();
    (
        prop::option::weighted(0.9, cells),
        prop::option::weighted(0.15, 0..ROW_FORMATS),
        prop::option::weighted(0.1, 20..60u8),
        prop::bool::weighted(0.1),
        prop::option::weighted(
            0.15,
            (
                0..COLUMNS,
                prop::sample::select(vec![Kind::Note, Kind::Link]),
            ),
        ),
    )
        .prop_map(|(cells, format, height, hidden, carried)| RowCase {
            cells,
            format,
            height,
            hidden,
            carried,
        })
}

pub(super) fn case() -> impl Strategy<Value = Case> {
    let place = prop_oneof![
        3 => Just(Place::Top),
        5 => (1004..1024u32).prop_map(Place::After),
        1 => Just(Place::Bottom),
    ];
    let some_columns = (0..3u16).prop_flat_map(|first| {
        (first + 1..COLUMNS).prop_flat_map(move |last| (Just(first), Just(last), first..=last))
    });
    let every_column = (0..COLUMNS).prop_map(|key| (0, COLUMNS - 1, key));
    let columns = prop_oneof![some_columns, every_column];
    let filter = (
        0..COLUMNS,
        prop_oneof![
            1 => Just(None),
            6 => prop::sample::select(vec!["pear", "fig", "1", "2", "0"]).prop_map(Some),
        ],
    );
    let layout = (
        place,
        0..3u32,
        0..3u32,
        columns,
        prop::option::weighted(0.4, filter),
        prop::option::weighted(0.2, (0..COLUMNS, 0..ROW_FORMATS)),
    );
    let asked = (
        any::<bool>(),
        prop::sample::select(vec![Header::Titles, Header::Nothing]),
        prop::sample::select(vec![Command::Sort, Command::Sort, Command::OfFilter]),
        any::<bool>(),
    );
    (prop::collection::vec(row(), 8..32), layout, asked).prop_map(
        |(rows, layout, (descending, header, command, reopened))| {
            let (place, above, below, (first, last, key), filter, column_format) = layout;
            let filter = filter.map(|(column, out)| (first + column % (last - first + 1), out));
            Case {
                place,
                rows,
                above,
                below,
                first,
                last,
                key,
                descending,
                header,
                command: if filter.is_some() {
                    command
                } else {
                    Command::Sort
                },
                filter,
                column_format,
                reopened,
            }
        },
    )
}

const FORMATS: usize = 5;
const ROW_FORMATS: usize = 2;

fn cell_format(index: usize) -> Format {
    let format = Format::new();
    match index {
        0 => format.set_bold(),
        1 => format.set_background_color(Color::RGB(0xFF_0000)),
        2 => format.set_num_format("0.00"),
        3 => format.set_border(FormatBorder::Thin),
        _ => format.set_num_format("@"),
    }
}

fn row_format(index: usize) -> Format {
    match index {
        0 => Format::new().set_background_color(Color::RGB(0xFF_FF00)),
        _ => Format::new().set_italic(),
    }
}

// Unlike that of any other cell, which makes the row a header whatever is below it.
fn title_format() -> Format {
    Format::new()
        .set_background_color(Color::RGB(0x12_3456))
        .set_font_color(Color::White)
}

impl Case {
    fn first_row(&self) -> u32 {
        match self.place {
            Place::Top => 0,
            Place::After(rows) => rows,
            Place::Bottom => MAX_ROWS - u32::try_from(self.rows.len()).unwrap(),
        }
    }

    // Of the sort; the filter has the same.
    pub(super) fn range(&self) -> Range {
        let first = self.first_row();
        let last = first + u32::try_from(self.rows.len()).unwrap() - 1;
        Range::new(
            pos(first + self.above, self.first),
            pos(last - self.below, self.last),
        )
    }

    // Its rows and columns, as the model numbers them.
    pub(super) fn lines(&self) -> (RangeInclusive<i32>, RangeInclusive<i32>) {
        let Range { start, end } = self.range();
        (
            row_i32(start.row)..=row_i32(end.row),
            col_i32(start.col)..=col_i32(end.col),
        )
    }

    // What the case asks for in a cell, with the titles of a header in the place of its own.
    fn content(&self, index: usize, column: u16) -> (Content, Option<Format>) {
        let (content, format) = match &self.rows[index].cells {
            Some(cells) => cells[usize::from(column)].clone(),
            None => (Content::Blank, None),
        };
        let format = format.map(cell_format);
        let in_range = (self.first..=self.last).contains(&column);
        if index != self.above as usize || !in_range {
            return (content, format);
        }
        match self.header {
            Header::Titles => (Content::Text("Title"), Some(title_format())),
            // One typed value is enough for the row not to be a header.
            Header::Nothing if column == self.first => (Content::Number(1.0), format),
            Header::Nothing => (content, format),
        }
    }

    pub(super) fn label(row: u32) -> String {
        format!("row {row}")
    }

    // A link is written with the text it is on, so a cell without one has none.
    fn carried_by(&self, index: usize) -> Option<(u16, Carried)> {
        let (column, kind) = self.rows[index].carried?;
        match (kind, self.content(index, column).0) {
            (Kind::Note, _) => Some((column, Carried::Note)),
            (Kind::Link, Content::Text(text)) if !text.is_empty() => {
                Some((column, Carried::Link(text)))
            }
            (Kind::Link, _) => None,
        }
    }

    pub(super) fn carried(&self) -> impl Iterator<Item = (Kind, CellPos)> + '_ {
        (0..self.rows.len()).filter_map(|index| {
            let row = self.first_row() + u32::try_from(index).unwrap();
            let (column, carried) = self.carried_by(index)?;
            let kind = match carried {
                Carried::Note => Kind::Note,
                Carried::Link(_) => Kind::Link,
            };
            Some((kind, pos(row, column)))
        })
    }

    // In the last column of the range, which is then no key and holds no title.
    pub(super) fn with_a_number_on_each_row(mut self) -> Case {
        for (index, row) in (0u32..).zip(&mut self.rows) {
            let cells = row
                .cells
                .get_or_insert_with(|| vec![(Content::Blank, None); usize::from(COLUMNS)]);
            cells[usize::from(self.last)] = (Content::Number(1000.0 + f64::from(index)), None);
        }
        self.key = self.key.min(self.last - 1);
        self.header = Header::Nothing;
        self
    }

    // The same rows over and over, for more than two blocks of the cell store. Few formulas, as
    // each is typed apart.
    pub(super) fn over_many_rows(mut self) -> Case {
        let rows = std::mem::take(&mut self.rows);
        self.rows = rows.iter().cloned().cycle().take(MANY_ROWS).collect();
        for row in &mut self.rows[rows.len()..] {
            for (content, _) in row.cells.iter_mut().flatten() {
                if matches!(content, Content::Formula(_) | Content::Error(_)) {
                    *content = Content::Number(1.5);
                }
            }
        }
        self.place = Place::Top;
        self
    }

    // Every row that can move does, and the two rows given are blank in the first column of the
    // range and in the one before it.
    pub(super) fn reversed_around_two_blank_rows(mut self) -> (Case, Range) {
        self.first = self.first.max(1);
        self.last = self.last.max(self.first + 1);
        self.filter = None;
        self.command = Command::Sort;
        let mut case = self.with_a_number_on_each_row();
        case.key = case.last;
        case.descending = true;
        let first = case.above as usize + 1;
        for row in &mut case.rows[first..first + 2] {
            row.carried = None;
            for cell in row
                .cells
                .iter_mut()
                .flatten()
                .take(usize::from(case.first) + 1)
            {
                *cell = (Content::Blank, None);
            }
        }
        let row = case.range().start.row.get() + 1;
        let over = Range::new(pos(row, case.first), pos(row + 1, case.first));
        (case, over)
    }

    pub(super) fn sort(&self, book: &mut Workbook) -> Result<(), EngineError> {
        let key = pos(0, self.key).col;
        match self.command {
            Command::Sort => book.sort(DATA, self.range(), key, self.descending),
            Command::OfFilter => book.sort_filter(DATA, key, self.descending),
        }
    }
}
