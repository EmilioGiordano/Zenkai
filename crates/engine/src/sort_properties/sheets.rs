// Random sheets to sort: a table with values, formulas, formats, notes and links, part of which
// is the range of the sort.

mod beside;
mod building;
mod variants;

pub(super) use self::building::OTHER;

use std::ops::RangeInclusive;

use proptest::prelude::*;
use rust_xlsxwriter::{Color, Format, FormatBorder};
use zenkai_types::{CellPos, MAX_ROWS, Range};

use self::beside::{OnTheRows, OverTheCells, on_the_rows, over_the_cells};
use super::formulas::{FormulaCase, formula};
use super::{DATA, pos};
use crate::error::EngineError;
use crate::workbook::{Engine, Workbook, col_i32, row_i32};

pub(super) const COLUMNS: u16 = 8;
const TEXTS: [&str; 8] = ["pear", "Pear", "apple", "fig", "10", "", "ñandú", "Zoe"];

#[derive(Clone, Copy, Debug)]
enum Place {
    Top,
    // After this many rows, so that the table is where a block of the cell store ends.
    After(u32),
    Bottom,
}

// Where the range asked for ends, with nothing but formats, notes and sizes of rows below the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reach {
    Table,
    Past(u32),
    LastRow,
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

#[derive(Clone, Copy, Debug)]
pub(super) enum Width {
    AsGiven,
    WholeRows,
}

#[derive(Clone, Debug)]
pub(super) struct Case {
    place: Place,
    rows: Vec<RowCase>,
    above: u32,
    below: u32,
    reach: Reach,
    // The last rows of the table, without contents.
    blank: u32,
    first: u16,
    last: u16,
    pub(super) key: u16,
    pub(super) descending: bool,
    pub(super) header: Header,
    // The column and the shown text that is filtered out.
    filter: Option<(u16, Option<&'static str>)>,
    pub(super) command: Command,
    column_format: Option<(u16, usize)>,
    on_the_rows: Vec<OnTheRows>,
    over_the_cells: Vec<OverTheCells>,
    reopened: bool,
}

fn content(column: u16) -> BoxedStrategy<Content> {
    let value = prop_oneof![
        3 => Just(Content::Blank),
        6 => prop::sample::select(vec![-3.0, -0.0, 0.0, 1.0, 1.5, 2.0, 10.0]).prop_map(Content::Number),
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

fn reach() -> impl Strategy<Value = Reach> {
    prop_oneof![
        2 => (1..1500u32).prop_map(Reach::Past),
        1 => Just(Reach::LastRow),
    ]
}

// Sorted over a range that ends past the table.
pub(super) fn case_past_the_table() -> impl Strategy<Value = Case> {
    (case(), reach(), 0..4u32).prop_map(|(case, reach, blank)| {
        Case {
            reach,
            blank,
            below: 0,
            ..case
        }
        .with_few_long_filters()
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
    let reach = prop_oneof![
        6 => (Just(Reach::Table), Just(0), 0..3u32),
        4 => (reach(), 0..4u32, Just(0)),
    ];
    let layout = (
        place,
        0..3u32,
        reach,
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
    let around = (on_the_rows(), over_the_cells());
    (prop::collection::vec(row(), 8..32), layout, asked, around).prop_map(
        |(rows, layout, (descending, header, command, reopened), around)| {
            let (place, above, reach, (first, last, key), filter, column_format) = layout;
            let (reach, blank, below) = reach;
            let (on_the_rows, mut over_the_cells) = around;
            if matches!(place, Place::Bottom) {
                // Seconds for each sheet, as they are read down to its last row.
                over_the_cells.retain(|over| *over != OverTheCells::WholeColumns);
            }
            let filter = filter.map(|(column, out)| (first + column % (last - first + 1), out));
            Case {
                place,
                rows,
                above,
                below,
                reach,
                blank,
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
                on_the_rows,
                over_the_cells,
                reopened,
            }
            .with_few_long_filters()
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
    // A filter down to the last row is read row by row, which takes seconds.
    fn with_few_long_filters(mut self) -> Case {
        let long = self.filter.is_some() && self.reach == Reach::LastRow;
        if long && !matches!(self.place, Place::Top) {
            self.reach = Reach::Past(1_500);
        }
        self
    }

    fn first_row(&self) -> u32 {
        match self.place {
            Place::Top => 0,
            Place::After(rows) => rows,
            Place::Bottom => MAX_ROWS - u32::try_from(self.rows.len()).unwrap(),
        }
    }

    // Of the cells that a sort may move.
    pub(super) fn range(&self) -> Range {
        let first = self.first_row();
        let last = first + u32::try_from(self.rows.len()).unwrap() - 1;
        Range::new(
            pos(first + self.above, self.first),
            pos(last - self.below, self.last),
        )
    }

    // Given to the sort and to the filter.
    pub(super) fn asked(&self) -> Range {
        let Range { start, end } = self.range();
        let last = match self.reach {
            Reach::Table => end.row.get(),
            Reach::Past(rows) => (end.row.get() + rows).min(MAX_ROWS - 1),
            Reach::LastRow => MAX_ROWS - 1,
        };
        Range::new(start, pos(last, self.last))
    }

    // The same sort, over the range as someone would write it.
    pub(super) fn written_out(&self) -> Case {
        Case {
            reach: Reach::Table,
            ..self.clone()
        }
    }

    // The rows and columns of `range`, as the model numbers them.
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
        let content = if index + self.blank as usize >= self.rows.len() {
            Content::Blank
        } else {
            content
        };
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

    pub(super) fn holds_a_spill(&self) -> bool {
        self.on_the_rows.contains(&OnTheRows::Spill)
    }

    pub(super) fn label(row: u32) -> String {
        format!("row {row}")
    }

    // A link is written with the text it is on, so a cell without one has none.
    fn carried_by(&self, index: usize) -> Option<(u16, Carried)> {
        let (column, kind) = self.rows[index].carried.filter(|_| !self.holds_a_spill())?;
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

    pub(super) fn sort(&self, book: &mut Workbook) -> Result<(), EngineError> {
        let key = pos(0, self.key).col;
        match self.command {
            Command::Sort => book.sort(DATA, self.asked(), key, self.descending),
            Command::OfFilter => book.sort_filter(DATA, key, self.descending),
        }
    }
}
