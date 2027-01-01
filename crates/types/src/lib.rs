#![forbid(unsafe_code)]

pub mod aside;
mod filter;
mod font;
mod go_to;
mod note_selection;
mod sheet_zoom;

pub use filter::{
    ColumnCriteria, FilterItem, FilterList, FilterView, MAX_FILTER_ITEMS, ShownValues,
};
pub use font::{FontName, FontSize, FontSummary, MAX_FONT_NAME_CHARS, Underline, Uniform};
pub use go_to::{DefinedName, GoToTarget, parse_go_to};
pub use note_selection::{selected_notes, selects_deletable_note};
pub use sheet_zoom::SheetZoom;

use std::fmt;
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const MAX_ROWS: u32 = 1_048_576;
pub const MAX_COLS: u16 = 16_384;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct SheetId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WorkbookId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct RowIdx(u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct ColIdx(u16);

impl RowIdx {
    pub const LAST: RowIdx = RowIdx(MAX_ROWS - 1);

    pub fn new(index: u32) -> Option<RowIdx> {
        (index < MAX_ROWS).then_some(RowIdx(index))
    }

    pub fn clamped(index: i64) -> RowIdx {
        RowIdx(index.clamp(0, i64::from(MAX_ROWS - 1)) as u32)
    }

    pub fn get(self) -> u32 {
        self.0
    }

    pub fn offset(self, delta: i64) -> RowIdx {
        RowIdx::clamped(i64::from(self.0) + delta)
    }
}

impl ColIdx {
    pub const LAST: ColIdx = ColIdx(MAX_COLS - 1);

    pub fn new(index: u16) -> Option<ColIdx> {
        (index < MAX_COLS).then_some(ColIdx(index))
    }

    pub fn clamped(index: i64) -> ColIdx {
        ColIdx(index.clamp(0, i64::from(MAX_COLS - 1)) as u16)
    }

    pub fn get(self) -> u16 {
        self.0
    }

    pub fn offset(self, delta: i64) -> ColIdx {
        ColIdx::clamped(i64::from(self.0) + delta)
    }

    pub fn letters(self) -> String {
        let mut n = u32::from(self.0) + 1;
        let mut out = Vec::new();
        while n > 0 {
            let rem = (n - 1) % 26;
            out.push(b'A' + rem as u8);
            n = (n - 1) / 26;
        }
        out.reverse();
        String::from_utf8_lossy(&out).into_owned()
    }
}

impl fmt::Display for RowIdx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0 + 1)
    }
}

impl fmt::Display for ColIdx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.letters())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct CellPos {
    pub row: RowIdx,
    pub col: ColIdx,
}

impl CellPos {
    pub fn new(row: RowIdx, col: ColIdx) -> CellPos {
        CellPos { row, col }
    }

    pub fn parse_a1(text: &str) -> Option<CellPos> {
        let text = text.trim().replace('$', "").to_ascii_uppercase();
        let split = text.find(|c: char| c.is_ascii_digit())?;
        let (letters, digits) = text.split_at(split);
        if letters.is_empty()
            || letters.len() > 3
            || !letters.bytes().all(|b| b.is_ascii_uppercase())
        {
            return None;
        }
        let col = letters
            .bytes()
            .fold(0u32, |acc, b| acc * 26 + u32::from(b - b'A' + 1));
        let row: u32 = digits.parse().ok()?;
        Some(CellPos {
            row: RowIdx::new(row.checked_sub(1)?)?,
            col: ColIdx::new(u16::try_from(col.checked_sub(1)?).ok()?)?,
        })
    }
}

impl fmt::Display for CellPos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.col, self.row)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellRef {
    pub sheet: SheetId,
    pub pos: CellPos,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Range {
    pub start: CellPos,
    pub end: CellPos,
}

impl Range {
    pub fn new(a: CellPos, b: CellPos) -> Range {
        Range {
            start: CellPos::new(a.row.min(b.row), a.col.min(b.col)),
            end: CellPos::new(a.row.max(b.row), a.col.max(b.col)),
        }
    }

    pub fn parse_a1(text: &str) -> Option<Range> {
        match text.split_once(':') {
            Some((a, b)) => Some(Range::new(CellPos::parse_a1(a)?, CellPos::parse_a1(b)?)),
            None => CellPos::parse_a1(text).map(Range::single),
        }
    }

    pub fn intersects(&self, other: &Range) -> bool {
        self.start.row <= other.end.row
            && other.start.row <= self.end.row
            && self.start.col <= other.end.col
            && other.start.col <= self.end.col
    }

    pub fn intersection(&self, other: &Range) -> Option<Range> {
        self.intersects(other).then(|| Range {
            start: CellPos::new(
                self.start.row.max(other.start.row),
                self.start.col.max(other.start.col),
            ),
            end: CellPos::new(
                self.end.row.min(other.end.row),
                self.end.col.min(other.end.col),
            ),
        })
    }

    // Clipping must not go through `new`: sorting the corners would mirror a range
    // that starts past `end` onto unrelated cells.
    pub fn clip_to(&self, end: CellPos) -> Option<Range> {
        if self.start.row > end.row || self.start.col > end.col {
            return None;
        }
        Some(Range {
            start: self.start,
            end: CellPos::new(self.end.row.min(end.row), self.end.col.min(end.col)),
        })
    }

    pub fn single(pos: CellPos) -> Range {
        Range {
            start: pos,
            end: pos,
        }
    }

    pub fn contains(&self, pos: CellPos) -> bool {
        (self.start.row..=self.end.row).contains(&pos.row)
            && (self.start.col..=self.end.col).contains(&pos.col)
    }

    pub fn rows(&self) -> u32 {
        self.end.row.get() - self.start.row.get() + 1
    }

    pub fn cols(&self) -> u16 {
        self.end.col.get() - self.start.col.get() + 1
    }

    pub fn cell_count(&self) -> u64 {
        u64::from(self.rows()) * u64::from(self.cols())
    }

    pub fn positions(&self) -> impl Iterator<Item = CellPos> + '_ {
        (self.start.row.get()..=self.end.row.get()).flat_map(move |r| {
            (self.start.col.get()..=self.end.col.get())
                .map(move |c| CellPos::new(RowIdx(r), ColIdx(c)))
        })
    }
}

impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.start == self.end {
            write!(f, "{}", self.start)
        } else {
            write!(f, "{}:{}", self.start, self.end)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgb(pub u32);

// Excel's default is bottom. Justify and Distributed only arrive from a file;
// the toolbar has no button for them and shows none pressed while they hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VAlign {
    Top,
    Center,
    #[default]
    Bottom,
    Justify,
    Distributed,
}

impl Rgb {
    pub fn parse_hex(text: &str) -> Option<Rgb> {
        let hex = text.trim_start_matches('#');
        if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(&hex[hex.len() - 6..], 16).ok().map(Rgb)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HAlign {
    #[default]
    General,
    Left,
    Center,
    Right,
    CenterContinuous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ValueKind {
    #[default]
    Empty,
    Number,
    Text,
    Bool,
    Error,
}

// How far cell text turns: flat, an Excel angle of -90 to 90 degrees, or one
// upright character per line. `Kept` is a file value outside the drawable range
// (181 to 254), drawn flat and kept byte-identical until the user changes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Rotation {
    #[default]
    Off,
    Degrees(i16),
    Stacked,
    Kept(u16),
}

// What a cell holds, without the formatting work of a full read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Contents {
    Empty,
    Number(f64),
    NonNumeric,
}

impl Contents {
    pub fn is_filled(self) -> bool {
        self != Contents::Empty
    }
}

// The alignment settings of a selection, for Format Cells to open with.
#[derive(Clone, Debug, PartialEq)]
pub struct AlignmentSummary {
    pub horizontal: Uniform<HAlign>,
    pub vertical: Uniform<VAlign>,
    pub wrap: Uniform<bool>,
    pub shrink: Uniform<bool>,
    pub rotation: Uniform<Rotation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct BorderColors {
    pub top: Option<Rgb>,
    pub left: Option<Rgb>,
    pub bottom: Option<Rgb>,
    pub right: Option<Rgb>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct CellStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: Underline,
    pub strike: bool,
    pub font_name: String,
    pub font_size: Option<f32>,
    pub font_color: Option<Rgb>,
    pub fill: Option<Rgb>,
    pub align: HAlign,
    pub valign: VAlign,
    pub wrap: bool,
    pub shrink: bool,
    pub rotation: Rotation,
    pub border_top: bool,
    pub border_left: bool,
    pub border_bottom: bool,
    pub border_right: bool,
    pub border_colors: BorderColors,
    pub num_fmt: String,
}

impl CellStyle {
    // Excel shows a number under Text as it does under General.
    pub fn shows_numbers_as_general(&self) -> bool {
        self.num_fmt == "general" || self.num_fmt == "@"
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct CellView {
    pub text: String,
    pub kind: ValueKind,
    pub number: Option<f64>,
    pub style: CellStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    Note,
    Threaded,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadComment {
    pub author: Option<Arc<str>>,
    pub text: Arc<str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellNote {
    pub at: CellPos,
    pub author: Option<Arc<str>>,
    pub text: Arc<str>,
    pub kind: NoteKind,
    pub styled: bool,
    // The comment and its replies in the order Excel shows them; empty but for a thread.
    pub thread: Arc<[ThreadComment]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteEdit {
    Unchanged,
    Written,
    Deleted,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotesDeleted {
    pub deleted: Vec<CellPos>,
    pub threads_kept: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SheetVisibility {
    #[default]
    Visible,
    Hidden,
    VeryHidden,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SheetInfo {
    pub id: SheetId,
    pub name: String,
    pub visibility: SheetVisibility,
    pub color: Option<Rgb>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineAxis {
    Row,
    Column,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineChange {
    Insert,
    Delete,
}

// Rows or columns inserted or deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineOp {
    pub axis: LineAxis,
    pub change: LineChange,
    pub at: u32,
    pub count: u32,
}

// A block of cells whose contents a command wrote or cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentSpan {
    pub row: u32,
    pub col: u32,
    pub rows: u32,
    pub cols: u32,
}

impl ContentSpan {
    pub fn of(range: Range) -> ContentSpan {
        ContentSpan {
            row: range.start.row.get(),
            col: u32::from(range.start.col.get()),
            rows: range.rows(),
            cols: u32::from(range.cols()),
        }
    }

    pub fn contains(self, row: u32, col: u32) -> bool {
        row >= self.row
            && col >= self.col
            && u64::from(row) < u64::from(self.row) + u64::from(self.rows)
            && u64::from(col) < u64::from(self.col) + u64::from(self.cols)
    }
}

// What a command did to a sheet that a file read from it could not know.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SheetChange {
    Lines(LineOp),
    Content(ContentSpan),
    // Something happened that the log cannot describe, to any sheet.
    Unknown,
}

// A change with the stable identity of its sheet, which the sheet's place in the workbook does
// not change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoggedChange {
    pub sheet: u32,
    pub change: SheetChange,
}

// Excel's quick border buttons; borders are thin and automatic colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderPreset {
    All,
    Outside,
    Bottom,
    None,
}

// `Underline(true)` sets a single underline, replacing any other kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StyleChange {
    Bold(bool),
    Italic(bool),
    Underline(bool),
    Strike(bool),
    FontName(FontName),
    FontSize(FontSize),
    Align(HAlign),
    VAlign(VAlign),
    NumberFormat(NumberFormat),
    FontColor(Option<Rgb>),
    Borders(BorderPreset),
    Wrap(bool),
    ShrinkToFit(bool),
    Rotation(Rotation),
    Fill(Option<Rgb>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberFormat {
    General,
    Number,
    Currency,
    Percent,
    Date,
    Time,
}

impl NumberFormat {
    pub fn code(self) -> &'static str {
        match self {
            NumberFormat::General => "general",
            NumberFormat::Number => "#,##0.00",
            NumberFormat::Currency => "$#,##0.00",
            NumberFormat::Percent => "0.00%",
            NumberFormat::Date => "dd/mm/yyyy",
            NumberFormat::Time => "h:mm",
        }
    }
}

pub const DEFAULT_COL_WIDTH: f32 = 64.0;
// Excel's tallest row, in points.
pub const MAX_ROW_POINTS: f64 = 409.5;
pub const DEFAULT_ROW_HEIGHT: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnSpan {
    pub first: ColIdx,
    pub last: ColIdx,
    pub width: f32,
}

// What a row or column measures and whether it has a size of its own, as opposed to
// taking the sheet's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineSize {
    pub pixels: f32,
    pub own: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct SheetSizes {
    pub columns: Vec<ColumnSpan>,
    pub rows: Vec<(RowIdx, f32)>,
    // What a column or row with no entry measures, when the sheet sets it.
    pub default_column_width: Option<f32>,
    pub default_row_height: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum Language {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "es")]
    Spanish,
}

impl Language {
    pub fn from_locale_tag(tag: &str) -> Language {
        let primary = tag.split(['-', '_']).next().unwrap_or_default();
        if primary.eq_ignore_ascii_case("es") {
            Language::Spanish
        } else {
            Language::English
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hex_color_is_six_ascii_digits_with_an_optional_alpha_and_never_panics() {
        assert_eq!(Rgb::parse_hex("#4472C4"), Some(Rgb(0x4472C4)));
        assert_eq!(Rgb::parse_hex("FF4472C4"), Some(Rgb(0x4472C4)));
        for hostile in [
            "#a\u{e9}aaaaa",
            "#\u{e9}\u{e9}\u{e9}\u{e9}",
            "\u{e9}aaaaaa",
            "#+12345",
            "#12345",
            "",
            "#",
        ] {
            assert_eq!(Rgb::parse_hex(hostile), None, "{hostile:?}");
        }
    }

    #[test]
    fn ranges_intersect_only_where_they_overlap() {
        let range = |text| Range::parse_a1(text).unwrap();
        assert_eq!(
            range("A1:C5000").intersection(&range("B2:J10")),
            Some(range("B2:C10"))
        );
        assert_eq!(range("A1:B2").intersection(&range("C3:D4")), None);
    }

    #[test]
    fn range_sizes_count_rows_columns_and_cells() {
        for (text, rows, cols, cells) in [
            ("B2", 1, 1, 1),
            ("B2:F2", 1, 5, 5),
            ("B2:B7", 6, 1, 6),
            ("B2:F7", 6, 5, 30),
            ("XFD1048576", 1, 1, 1),
            ("XFC1048575:XFD1048576", 2, 2, 4),
            ("A1048576:XFD1048576", 1, 16_384, 16_384),
            ("XFD1:XFD1048576", 1_048_576, 1, 1_048_576),
        ] {
            let range = Range::parse_a1(text).unwrap();
            assert_eq!(range.rows(), rows, "{text}");
            assert_eq!(range.cols(), cols, "{text}");
            assert_eq!(range.cell_count(), cells, "{text}");
        }
    }

    #[test]
    fn a_whole_sheet_counts_every_cell_without_overflowing() {
        let range = Range::parse_a1("A1:XFD1048576").unwrap();
        assert_eq!(range.rows(), 1_048_576);
        assert_eq!(range.cols(), 16_384);
        assert_eq!(range.cell_count(), 1_048_576_u64 * 16_384);
    }

    #[test]
    fn reversed_corners_give_the_same_size_as_ordered_corners() {
        let start = CellPos::parse_a1("B2").unwrap();
        let end = CellPos::parse_a1("F7").unwrap();
        let ordered = Range::new(start, end);
        for range in [
            Range::new(end, start),
            Range::new(
                CellPos::parse_a1("F2").unwrap(),
                CellPos::parse_a1("B7").unwrap(),
            ),
            Range::parse_a1("F7:B2").unwrap(),
        ] {
            assert_eq!(range, ordered);
            assert_eq!(range.rows(), 6);
            assert_eq!(range.cols(), 5);
            assert_eq!(range.cell_count(), 30);
        }
    }

    #[test]
    fn column_letters_round_trip() {
        for (index, letters) in [(0, "A"), (25, "Z"), (26, "AA"), (701, "ZZ"), (702, "AAA")] {
            let col = ColIdx::new(index).unwrap();
            assert_eq!(col.letters(), letters);
            let pos = CellPos::parse_a1(&format!("{letters}1")).unwrap();
            assert_eq!(pos.col, col);
        }
    }

    #[test]
    fn parse_a1_rejects_garbage() {
        for text in ["", "1", "A", "A0", "ZZZZ1", "A1048577", "a-1", "XFE1"] {
            assert_eq!(CellPos::parse_a1(text), None, "{text}");
        }
        assert_eq!(CellPos::parse_a1("$b$7").unwrap().to_string(), "B7");
        assert_eq!(Range::parse_a1("C3:A1").unwrap().to_string(), "A1:C3");
        assert_eq!(Range::parse_a1("A1:"), None);
        let used = CellPos::parse_a1("B2").unwrap();
        let past = Range::parse_a1("C1:F3").unwrap();
        assert_eq!(past.clip_to(used), None);
        let overlapping = Range::parse_a1("A2:F9").unwrap();
        assert_eq!(overlapping.clip_to(used).unwrap().to_string(), "A2:B2");
    }

    #[test]
    fn language_serializes_as_its_code() {
        assert_eq!(serde_json::to_string(&Language::English).unwrap(), "\"en\"");
        assert_eq!(serde_json::to_string(&Language::Spanish).unwrap(), "\"es\"");
        assert_eq!(
            serde_json::from_str::<Language>("\"es\"").unwrap(),
            Language::Spanish
        );
        assert!(serde_json::from_str::<Language>("\"fr\"").is_err());
        assert_eq!(Language::default(), Language::English);
    }

    #[test]
    fn language_follows_the_locale_tag() {
        assert_eq!(Language::from_locale_tag("es-AR"), Language::Spanish);
        assert_eq!(Language::from_locale_tag("es_MX"), Language::Spanish);
        assert_eq!(Language::from_locale_tag("ES"), Language::Spanish);
        assert_eq!(Language::from_locale_tag("en-US"), Language::English);
        assert_eq!(Language::from_locale_tag("fr-FR"), Language::English);
        assert_eq!(Language::from_locale_tag(""), Language::English);
    }
}
