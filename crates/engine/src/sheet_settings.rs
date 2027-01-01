// IronCalc 0.8.3 reads past a sheet's tab colour, view zoom, default sizes, print
// settings and outline, and never writes them. They are read from the original sheet
// parts on open and written back by `save_sheet` on save. Every element is rebuilt
// from validated values, never copied as text: the file is hostile input and IronCalc's
// output declares only the main and relationship namespaces. The elements written back
// only into the file they were read from are `sheet_elements`.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{self, Write};
use std::sync::Arc;

use ironcalc::base::types::{Color, DefaultSizes, Table, Workbook};
use ironcalc::base::{ColumnRenames, LostColumns};
use ironcalc::export::NumberText;
use roxmltree::Node;
use zenkai_types::{
    CellNote, CellPos, Language, LineAxis, LineOp, NoteEdit, NotesDeleted, Range, SheetZoom,
};
use zenkai_xlsx_reader::{DocumentDetails, ReadError, SheetRenames};

use crate::carried_moves::{
    DeletedSheetTables, LostKind, MoveTaken, Moves, Restored, Taken, drop_before,
};
use crate::column_units;
use crate::data_validations::{ChangedElement, SheetChange, SheetChangeHistory, SheetEdit};
use crate::error::EngineError;
use crate::external_links::CarriedLinks;
use crate::file::Unsupported;
use crate::kept_beside::Weight;
use crate::model::HistoryStep;
use crate::row_moves::RowMoves;
use crate::saved::Remains;
use crate::sheet_elements::{
    CopiedAround, ElementBudget, Elements, Followed, MAX_WORKBOOK_ELEMENT_BYTES, NotesState, Place,
    XML, holder_after_rules,
};
use crate::sheet_notes::weigh_shown;
use crate::sheet_zoom::zoom_of;
use crate::table_cells::{TablesAsCells, defined_tables};
use crate::table_columns::lost_columns;
use crate::table_header_names::with_columns_renamed;
use crate::table_shift::{
    CarriedTable, MoveOutcome, SheetTables, move_other_sheet, move_same_sheet,
};
use crate::text_runs::TextRuns;

const MAX_ROW: u32 = 1_048_576;
const MAX_COLUMN: u32 = 16_384;
const MAX_OUTLINE_LEVEL: u32 = 7;
// Excel allows 1026 manual page breaks in each direction.
const MAX_BREAKS: usize = 1_026;
// Excel caps each header and footer section at 255 characters.
const MAX_HEADER_CHARS: usize = 255;

#[derive(Clone, Copy)]
enum Value {
    Bool,
    Int(u32, u32),
    Real(f64, f64),
    Choice(&'static [&'static str]),
    Hex,
    Measure,
    Cell,
}

const TAB_COLOR: &[(&str, Value)] = &[
    ("auto", Value::Bool),
    ("indexed", Value::Int(0, 65)),
    ("rgb", Value::Hex),
    ("theme", Value::Int(0, 11)),
    ("tint", Value::Real(-1.0, 1.0)),
];
const OUTLINE_PROPERTIES: &[(&str, Value)] = &[
    ("applyStyles", Value::Bool),
    ("summaryBelow", Value::Bool),
    ("summaryRight", Value::Bool),
    ("showOutlineSymbols", Value::Bool),
];
const PAGE_SETUP_PROPERTIES: &[(&str, Value)] =
    &[("autoPageBreaks", Value::Bool), ("fitToPage", Value::Bool)];
// IronCalc writes workbookViewId, tabSelected, showGridLines and showRowColHeaders itself;
// repeating one would make the element malformed.
const SHEET_VIEW: &[(&str, Value)] = &[
    ("showFormulas", Value::Bool),
    ("showZeros", Value::Bool),
    ("rightToLeft", Value::Bool),
    ("showRuler", Value::Bool),
    ("showOutlineSymbols", Value::Bool),
    ("showWhiteSpace", Value::Bool),
    (
        "view",
        Value::Choice(&["normal", "pageBreakPreview", "pageLayout"]),
    ),
    ("zoomScale", Value::Int(10, 400)),
    ("zoomScaleNormal", Value::Int(10, 400)),
    ("zoomScaleSheetLayoutView", Value::Int(10, 400)),
    ("zoomScalePageLayoutView", Value::Int(10, 400)),
];
// A split may be anywhere in the window; its place is in twentieths of a point.
const PANE: &[(&str, Value)] = &[
    ("xSplit", Value::Real(0.0, MAX_SPLIT)),
    ("ySplit", Value::Real(0.0, MAX_SPLIT)),
    ("topLeftCell", Value::Cell),
    (
        "activePane",
        Value::Choice(&["bottomRight", "topRight", "bottomLeft", "topLeft"]),
    ),
    ("state", Value::Choice(&["split", "frozenSplit"])),
];
const MAX_SPLIT: f64 = 1_000_000.0;
const SHEET_FORMAT: &[(&str, Value)] = &[
    ("baseColWidth", Value::Int(0, 255)),
    (
        "defaultColWidth",
        Value::Real(0.0, column_units::MAX_STORED_WIDTH),
    ),
    (
        "defaultRowHeight",
        Value::Real(0.0, zenkai_types::MAX_ROW_POINTS),
    ),
    ("customHeight", Value::Bool),
    ("zeroHeight", Value::Bool),
    ("thickTop", Value::Bool),
    ("thickBottom", Value::Bool),
];
const PRINT_OPTIONS: &[(&str, Value)] = &[
    ("horizontalCentered", Value::Bool),
    ("verticalCentered", Value::Bool),
    ("headings", Value::Bool),
    ("gridLines", Value::Bool),
    ("gridLinesSet", Value::Bool),
];
const PAGE_MARGINS: &[(&str, Value)] = &[
    ("left", Value::Real(0.0, 100.0)),
    ("right", Value::Real(0.0, 100.0)),
    ("top", Value::Real(0.0, 100.0)),
    ("bottom", Value::Real(0.0, 100.0)),
    ("header", Value::Real(0.0, 100.0)),
    ("footer", Value::Real(0.0, 100.0)),
];
const PAGE_SETUP_START: &str = "<pageSetup";
// r:id is left out on purpose: only a save that keeps the printer settings it points at writes
// it (`write_trailing_elements`).
const PAGE_SETUP: &[(&str, Value)] = &[
    ("paperSize", Value::Int(1, 118)),
    ("paperHeight", Value::Measure),
    ("paperWidth", Value::Measure),
    ("scale", Value::Int(10, 400)),
    ("firstPageNumber", Value::Int(0, 32_767)),
    ("fitToWidth", Value::Int(0, 32_767)),
    ("fitToHeight", Value::Int(0, 32_767)),
    (
        "pageOrder",
        Value::Choice(&["downThenOver", "overThenDown"]),
    ),
    (
        "orientation",
        Value::Choice(&["default", "portrait", "landscape"]),
    ),
    ("usePrinterDefaults", Value::Bool),
    ("blackAndWhite", Value::Bool),
    ("draft", Value::Bool),
    (
        "cellComments",
        Value::Choice(&["none", "asDisplayed", "atEnd"]),
    ),
    ("useFirstPageNumber", Value::Bool),
    (
        "errors",
        Value::Choice(&["displayed", "blank", "dash", "NA"]),
    ),
    ("horizontalDpi", Value::Int(1, 65_535)),
    ("verticalDpi", Value::Int(1, 65_535)),
    ("copies", Value::Int(1, 32_767)),
];
const HEADER_FOOTER: &[(&str, Value)] = &[
    ("differentOddEven", Value::Bool),
    ("differentFirst", Value::Bool),
    ("scaleWithDoc", Value::Bool),
    ("alignWithMargins", Value::Bool),
];
const HEADER_FOOTER_TEXTS: [&str; 6] = [
    "oddHeader",
    "oddFooter",
    "evenHeader",
    "evenFooter",
    "firstHeader",
    "firstFooter",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Outline {
    pub level: u32,
    pub collapsed: bool,
}

impl Outline {
    pub fn attributes(self) -> String {
        let mut out = String::new();
        if self.level > 0 {
            out.push_str(&format!(" outlineLevel=\"{}\"", self.level));
        }
        if self.collapsed {
            out.push_str(" collapsed=\"1\"");
        }
        out
    }
}

// Settings that name rows or columns by index: they stay right only while no row or
// column is inserted or deleted before the last index they name.
#[derive(Clone, Debug, Default, PartialEq, Hash)]
pub struct Indexed {
    pub outline: BTreeMap<u32, Outline>,
    pub breaks: String,
    break_count: usize,
    reach: u32,
}

impl Indexed {
    fn weigh(&self, weight: &mut Weight) {
        // The nodes of a tree are at least half full.
        weight.allocation(2 * self.outline.len() * size_of::<(u32, Outline)>());
        weight.string(&self.breaks);
    }

    fn add_break(&mut self, element: String, index: u32) {
        self.breaks.push_str(&element);
        self.break_count += 1;
        self.reach = self.reach.max(index.saturating_add(1));
    }

    fn add_outline(&mut self, index: u32, outline: Outline) {
        if outline.level > 0 || outline.collapsed {
            self.outline.insert(index, outline);
            self.reach = self.reach.max(index);
        }
    }

    pub fn max_level(&self) -> u32 {
        self.outline.values().map(|o| o.level).max().unwrap_or(0)
    }

    pub fn breaks_element(&self, name: &str) -> String {
        if self.break_count == 0 {
            return String::new();
        }
        format!(
            "<{name} count=\"{0}\" manualBreakCount=\"{0}\">{1}</{name}>",
            self.break_count, self.breaks
        )
    }

    fn lost(&self) -> Vec<Unsupported> {
        let mut lost = Vec::new();
        if !self.outline.is_empty() {
            lost.push(Unsupported::Outline);
        }
        if self.break_count > 0 {
            lost.push(Unsupported::PageBreaks);
        }
        lost
    }

    // `from` is the 1-based first row or column that moved. Returns what the move took,
    // with the kinds of it a save reports as lost.
    fn moved_from(&mut self, from: u32) -> Option<(Vec<Unsupported>, Indexed)> {
        if from > self.reach {
            return None;
        }
        let lost = self.lost();
        Some((lost, std::mem::take(self)))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Hash)]
pub struct SheetSettings {
    pub properties: String,
    // The sheet's tab color as the model held it when the file was read, by `color_key`: a
    // save keeps the file's own tabColor element for as long as the model still says that.
    pub tab_color_read: String,
    pub view: String,
    // The attributes of a <pane> the model does not hold: any that is not "frozen".
    pub split: String,
    pub format: Option<String>,
    pub print: String,
    pub rows: Indexed,
    pub columns: Indexed,
    pub elements: Elements,
    // The part holds them inside a rule, so a save that keeps what is around the rows of the
    // sheet would keep them there.
    pub misplaced: bool,
}

impl SheetSettings {
    fn weigh(&self, weight: &mut Weight) {
        let texts = [
            &self.properties,
            &self.tab_color_read,
            &self.view,
            &self.split,
            &self.print,
        ];
        for text in texts.into_iter().chain(&self.format) {
            weight.string(text);
        }
        self.rows.weigh(weight);
        self.columns.weigh(weight);
        self.elements.weigh(weight);
    }

    pub fn is_empty(&self) -> bool {
        let mut written = SheetSettings {
            tab_color_read: String::new(),
            ..self.clone()
        };
        written.elements.clear_display_notes();
        written == SheetSettings::default()
    }

    // `color` is what the model holds now; a color that differs from what was read is
    // written from it, else the file's element stays.
    pub(crate) fn with_tab_color(mut self, color: &Color) -> SheetSettings {
        let element_missing = *color != Color::None && !self.properties.contains("<tabColor");
        if element_missing || color_key(color) != self.tab_color_read {
            self.properties = properties_with_tab_color(&self.properties, color);
        }
        self
    }

    // The width, as stored, that Excel gives a column with no <col>: defaultColWidth, else
    // what baseColWidth (8 characters unless the file says) comes to, 9.140625 for 8.
    pub fn default_column_width(&self) -> String {
        if let Some(width) = self.format_attribute("defaultColWidth") {
            return width.to_string();
        }
        let base: f64 = self
            .format_attribute("baseColWidth")
            .and_then(|base| base.parse().ok())
            .unwrap_or(column_units::DEFAULT_BASE_CHARACTERS);
        NumberText(column_units::default_stored_width(base)).to_string()
    }

    fn format_attribute(&self, name: &str) -> Option<&str> {
        let format = self.format.as_deref()?;
        let (_, rest) = format.split_once(&format!(" {name}=\""))?;
        rest.split_once('"').map(|(value, _)| value)
    }

    // Points; only a height the file marks as set by hand counts, as Excel's own default
    // follows the font.
    pub(crate) fn file_row_height(&self) -> Option<f64> {
        (self.format_attribute("customHeight") == Some("1"))
            .then(|| self.format_number("defaultRowHeight"))
            .flatten()
    }

    // The width as stored: defaultColWidth, else what baseColWidth comes to.
    pub(crate) fn file_column_width(&self) -> Option<f64> {
        self.format_number("defaultColWidth").or_else(|| {
            self.format_number("baseColWidth")
                .map(column_units::default_stored_width)
        })
    }

    fn format_number(&self, name: &str) -> Option<f64> {
        let number: f64 = self.format_attribute(name)?.parse().ok()?;
        (number.is_finite() && number > 0.0).then_some(number)
    }

    // The sizes set in the model win over the ones the file carried, and a row height
    // set by hand is marked as such.
    fn with_default_sizes(mut self, sizes: DefaultSizes) -> SheetSettings {
        if sizes == DefaultSizes::default() {
            return self;
        }
        let written = |name: &str, set: Option<f64>| match set {
            Some(value) => Some(NumberText(value).to_string()),
            None => self.format_attribute(name).map(str::to_string),
        };
        let custom_height = sizes
            .row_height
            .map(|_| "1".to_string())
            .or_else(|| self.format_attribute("customHeight").map(str::to_string));
        let values = SHEET_FORMAT.iter().filter_map(|(name, _)| {
            let value = match *name {
                "defaultColWidth" => written(name, sizes.column_width),
                "defaultRowHeight" => written(name, sizes.row_height),
                "customHeight" => custom_height.clone(),
                _ => self.format_attribute(name).map(str::to_string),
            }?;
            Some(format!(" {name}=\"{value}\""))
        });
        self.format = Some(values.collect());
        self
    }

    pub fn format_element(&self) -> String {
        let (rows, columns) = (self.rows.max_level(), self.columns.max_level());
        if self.format.is_none() && rows == 0 && columns == 0 {
            return String::new();
        }
        let mut attributes = self.format.clone().unwrap_or_default();
        if !attributes.contains(" defaultRowHeight=") {
            attributes.push_str(" defaultRowHeight=\"15\"");
        }
        if rows > 0 {
            attributes.push_str(&format!(" outlineLevelRow=\"{rows}\""));
        }
        if columns > 0 {
            attributes.push_str(&format!(" outlineLevelCol=\"{columns}\""));
        }
        format!("<sheetFormatPr{attributes}/>")
    }

    // Writes the elements after IronCalc's conditional formatting, in the order
    // CT_Worksheet requires.
    pub fn write_trailing_elements(&self, out: &mut impl Write) -> io::Result<()> {
        self.elements.write_at(out, Place::BeforePrint)?;
        let setup = self.elements.printer_settings_attribute();
        match setup.zip(self.print.split_once(PAGE_SETUP_START)) {
            Some((attribute, (before, after))) => {
                write!(out, "{before}{PAGE_SETUP_START}{attribute}{after}")?;
            }
            None => out.write_all(self.print.as_bytes())?,
        }
        out.write_all(self.rows.breaks_element("rowBreaks").as_bytes())?;
        out.write_all(self.columns.breaks_element("colBreaks").as_bytes())?;
        self.elements.write_at(out, Place::AfterBreaks)
    }

    // The kinds of elements the model holds that a save into a file holding `remains` of the
    // sheet cannot write, such as hyperlinks whose relationships part an earlier save left out.
    pub(crate) fn unwritable(&self, remains: Remains) -> BTreeSet<Unsupported> {
        let written = self.elements.left_in(remains).restored_kinds();
        self.elements
            .restored_kinds()
            .difference(&written)
            .copied()
            .collect()
    }

    // What a save writes into a file that holds `remains` of the sheet.
    pub(crate) fn left_in(&self, remains: Remains) -> SheetSettings {
        SheetSettings {
            properties: self.properties.clone(),
            tab_color_read: self.tab_color_read.clone(),
            view: self.view.clone(),
            split: self.split.clone(),
            format: self.format.clone(),
            print: self.print.clone(),
            rows: self.rows.clone(),
            columns: self.columns.clone(),
            elements: self.elements.left_in(remains),
            misplaced: self.misplaced,
        }
    }
}

// What a sheet writes for its tab color, with sheets that have no settings of their own
// getting some only when they have a color.
pub(crate) fn tab_colored(settings: Option<SheetSettings>, color: &Color) -> Option<SheetSettings> {
    let settings = settings.unwrap_or_default().with_tab_color(color);
    (!settings.is_empty()).then_some(settings)
}

pub(crate) fn color_key(color: &Color) -> String {
    match color {
        Color::None => String::new(),
        Color::Rgb(hex) => hex.to_ascii_uppercase(),
        Color::Theme(index, tint) => format!("theme:{index}:{tint}"),
    }
}

fn tab_color_element(color: &Color) -> String {
    match color {
        Color::None => String::new(),
        Color::Rgb(hex) => hex
            .strip_prefix('#')
            .filter(|digits| digits.len() == 6)
            .and_then(|digits| valid(Value::Hex, digits))
            .map(|digits| format!("<tabColor rgb=\"FF{}\"/>", digits.to_ascii_uppercase()))
            .unwrap_or_default(),
        Color::Theme(index, tint) => {
            let theme = u32::try_from(*index)
                .ok()
                .and_then(|index| valid(Value::Int(0, 11), &index.to_string()));
            let tint = valid(Value::Real(-1.0, 1.0), &tint.to_string());
            match (theme, tint) {
                (Some(theme), Some(tint)) => {
                    format!("<tabColor theme=\"{theme}\" tint=\"{tint}\"/>")
                }
                (Some(theme), None) => format!("<tabColor theme=\"{theme}\"/>"),
                (None, _) => String::new(),
            }
        }
    }
}

// `properties` is `<sheetPr>` with the elements `properties()` rebuilt, or empty; every
// one is self-closing and tabColor comes first, as CT_SheetPr orders them.
fn properties_with_tab_color(properties: &str, color: &Color) -> String {
    let inner = properties
        .strip_prefix("<sheetPr>")
        .and_then(|rest| rest.strip_suffix("</sheetPr>"))
        .unwrap_or_default();
    let others = match inner.find("<tabColor") {
        Some(start) => match inner[start..].find("/>") {
            Some(length) => format!("{}{}", &inner[..start], &inner[start + length + 2..]),
            None => inner[..start].to_string(),
        },
        None => inner.to_string(),
    };
    let element = tab_color_element(color);
    if element.is_empty() && others.is_empty() {
        return String::new();
    }
    format!("<sheetPr>{element}{others}</sheetPr>")
}

// A deleted sheet's settings, set aside because IronCalc gives its id to the next sheet
// added. `from` is the model's undo depth before the delete, so undoing down to it brings
// them back; each undo or redo exchanges `held` with what the id holds then. A copy of a
// sheet is undone and redone in the same way, and is no `deletion`.
#[derive(Clone, Debug)]
struct DeletedSheet {
    id: u32,
    deletion: Option<u64>,
    from: usize,
    held: Option<SheetSettings>,
    zoom: Option<SheetZoom>,
    source: Option<CopySource>,
}

// The sheet a copy was made from, which had `sheet_id` when `deletion` was the last one: a new
// sheet can take the id of a deleted one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CopySource {
    pub(crate) sheet_id: u32,
    deletion: u64,
    // The one that sheet was a copy of, which outlives it.
    before: Option<Arc<CopySource>>,
}

impl CopySource {
    // This one and those before it, the nearest first.
    pub(crate) fn chain(&self) -> impl Iterator<Item = &CopySource> {
        std::iter::successors(Some(self), |source| source.before.as_deref())
    }
}

// The settings carried for every sheet, by IronCalc's sheet id so they follow a sheet
// that is renamed or moved. Only live sheets have them; a deleted one's are set aside.
#[derive(Clone, Debug, Default)]
pub struct Carried {
    sheets: HashMap<u32, SheetSettings>,
    tables: HashMap<u32, SheetTables>,
    // The zoom of the sheets shown at another one than their settings hold.
    zooms: HashMap<u32, SheetZoom>,
    // The sheet each copy was made from.
    copy_sources: HashMap<u32, CopySource>,
    deleted: Vec<DeletedSheet>,
    undeleted: Vec<DeletedSheet>,
    deletions: u64,
    // The last deletion of each sheet id whose step the history dropped.
    dropped_deletions: HashMap<u32, u64>,
    changes: SheetChangeHistory,
    taken: Moves,
    deleted_tables_done: Vec<DeletedSheetTables>,
    deleted_tables_undone: Vec<DeletedSheetTables>,
    restored: Restored,
    // Each kind lost by an edit, with the count of losses when it last was. A sheet that
    // lost one is always written again, so a file written after the loss lacks it too.
    dropped: BTreeMap<Unsupported, u64>,
    losses: u64,
    moves: HashMap<u32, u64>,
    links: CarriedLinks,
    // For a save that copies no part, even when the file they came from is gone.
    details: Arc<DocumentDetails>,
    text_runs: TextRuns,
}

// A row or column edit of one sheet, for the tables of all of them.
struct LineMove<'a> {
    sheet_id: u32,
    sheet: &'a str,
    op: LineOp,
    language: Language,
    lost: LostColumns,
    all_sheets: &'a [String],
}

impl Carried {
    pub(crate) fn with_text_runs(self, text_runs: TextRuns) -> Carried {
        Carried { text_runs, ..self }
    }

    pub(crate) fn text_runs(&self) -> &TextRuns {
        &self.text_runs
    }

    pub(crate) fn with_links(self, links: CarriedLinks) -> Carried {
        Carried { links, ..self }
    }

    pub(crate) fn read_links_of(&mut self, file: Option<&std::path::Path>) {
        self.links.read_from(file);
    }

    pub(crate) fn links(&self) -> &CarriedLinks {
        &self.links
    }

    pub(crate) fn with_details(self, details: DocumentDetails) -> Carried {
        Carried {
            details: Arc::new(details),
            ..self
        }
    }

    pub(crate) fn details(&self) -> &DocumentDetails {
        &self.details
    }

    #[cfg(test)]
    pub fn new(sheets: HashMap<u32, SheetSettings>) -> Carried {
        Carried::with_tables(sheets, HashMap::new())
    }

    pub(crate) fn with_tables(
        sheets: HashMap<u32, SheetSettings>,
        tables: HashMap<u32, SheetTables>,
    ) -> Carried {
        Carried {
            sheets,
            tables,
            zooms: HashMap::new(),
            copy_sources: HashMap::new(),
            deleted: Vec::new(),
            undeleted: Vec::new(),
            deletions: 0,
            dropped_deletions: HashMap::new(),
            changes: SheetChangeHistory::default(),
            taken: Moves::default(),
            deleted_tables_done: Vec::new(),
            deleted_tables_undone: Vec::new(),
            restored: Restored::default(),
            dropped: BTreeMap::new(),
            losses: 0,
            moves: HashMap::new(),
            links: CarriedLinks::default(),
            details: Arc::default(),
            text_runs: TextRuns::default(),
        }
    }

    pub(crate) fn sheet_tables(&self, sheet_id: u32) -> Option<&SheetTables> {
        self.tables.get(&sheet_id)
    }

    pub(crate) fn table_digests(&self) -> HashMap<String, u64> {
        let mut digests = HashMap::new();
        for tables in self.tables.values() {
            if let SheetTables::Tracked(list) = tables {
                for table in list {
                    digests.insert(table.part.clone(), table.digest);
                }
            }
        }
        digests
    }

    // A sheet whose tables could not be read may still hold some.
    pub(crate) fn holds_tables(&self) -> bool {
        self.tables.values().any(|tables| match tables {
            SheetTables::Tracked(list) => !list.is_empty(),
            SheetTables::Unmanaged { .. } => true,
        })
    }

    fn has_surviving_tables(&self, sheet_id: u32) -> bool {
        matches!(
            self.tables.get(&sheet_id),
            Some(SheetTables::Tracked(list)) if !list.is_empty()
        )
    }

    // How many times the sheet's rows or columns may have moved; it only grows.
    pub(crate) fn moves(&self, sheet_id: u32) -> u64 {
        self.moves.get(&sheet_id).copied().unwrap_or(0)
    }

    fn count_move(&mut self, sheet_id: u32) {
        let moves = self.moves.entry(sheet_id).or_default();
        *moves = moves.wrapping_add(1);
    }

    // The sheets a replayed undo or redo step moved rows or columns on.
    pub(crate) fn history_replayed(&mut self, sheet_ids: impl IntoIterator<Item = u32>) {
        for sheet_id in sheet_ids {
            self.count_move(sheet_id);
        }
    }

    pub fn get(&self, sheet_id: u32) -> Option<&SheetSettings> {
        self.sheets.get(&sheet_id)
    }

    pub(crate) fn cell_notes(&self, sheet_id: u32) -> Arc<[CellNote]> {
        match self.get(sheet_id) {
            Some(settings) => settings.elements.cell_notes(),
            None => crate::sheet_notes::empty_notes(),
        }
    }

    fn file_zoom(&self, sheet_id: u32) -> SheetZoom {
        self.get(sheet_id)
            .map_or_else(SheetZoom::default, |settings| zoom_of(&settings.view))
    }

    pub(crate) fn copy_sources(&self) -> &HashMap<u32, CopySource> {
        &self.copy_sources
    }

    pub(crate) fn zoom(&self, sheet_id: u32) -> SheetZoom {
        self.zooms
            .get(&sheet_id)
            .copied()
            .unwrap_or_else(|| self.file_zoom(sheet_id))
    }

    pub(crate) fn set_zoom(&mut self, sheet_id: u32, zoom: SheetZoom) {
        if zoom == self.file_zoom(sheet_id) {
            self.zooms.remove(&sheet_id);
        } else {
            self.zooms.insert(sheet_id, zoom);
        }
    }

    pub(crate) fn set_number_text_ignores(&mut self, sheet_id: u32, sqref: Option<&str>) {
        self.sheets
            .entry(sheet_id)
            .or_default()
            .elements
            .set_number_text_ignores(sqref);
    }

    // What a save writes for the sheet; empty settings write nothing. The sizes the sheet
    // sets in the model are part of it.
    pub(crate) fn written(
        &self,
        sheet: &ironcalc::base::types::Worksheet,
    ) -> Option<Cow<'_, SheetSettings>> {
        let sizes = sheet.default_sizes;
        let settings = match self.get(sheet.sheet_id) {
            Some(settings) if sizes == DefaultSizes::default() => Cow::Borrowed(settings),
            carried => Cow::Owned(
                carried
                    .cloned()
                    .unwrap_or_default()
                    .with_default_sizes(sizes),
            ),
        };
        (!settings.is_empty()).then_some(settings)
    }

    // The kinds a save that writes every part writes for the sheet.
    pub(crate) fn kinds_written_whole(&self, sheet_id: u32) -> BTreeSet<Unsupported> {
        self.get(sheet_id)
            .map(|settings| settings.elements.left_in(Remains::Nothing).kinds())
            .unwrap_or_default()
    }

    pub(crate) fn validations_lost(&self, sheet_id: u32) -> bool {
        self.get(sheet_id)
            .is_some_and(|settings| settings.elements.validations_lost())
    }

    // Whether some sheet accounts for the validations its file held, kept or not.
    pub(crate) fn knows_validations(&self) -> bool {
        self.sheets.values().any(|settings| {
            settings.elements.holds_validations() || settings.elements.validations_lost()
        })
    }

    // What the move of the lines does to the tables of each sheet.
    fn move_tables(&mut self, moved: &LineMove<'_>, book: &Workbook) -> HashMap<u32, MoveOutcome> {
        let LineMove {
            sheet_id,
            sheet: moved_name,
            op,
            language,
            lost,
            all_sheets,
        } = moved;
        let mut outcomes = HashMap::new();
        for sheet in &book.worksheets {
            let id = sheet.sheet_id;
            let outcome = match self.tables.get_mut(&id) {
                Some(tables) if id == *sheet_id => {
                    move_same_sheet(tables, *op, *language, lost, sheet, book, all_sheets)
                }
                Some(tables) => {
                    move_other_sheet(tables, *op, lost, &sheet.name, moved_name, all_sheets)
                }
                None if id == *sheet_id && !book.tables.is_empty() => {
                    let dropped = SheetTables::Unmanaged {
                        dropped_by_move: true,
                    };
                    self.tables.insert(id, dropped);
                    MoveOutcome {
                        changed: true,
                        dropped_any: true,
                        managed: false,
                    }
                }
                None => continue,
            };
            outcomes.insert(id, outcome);
        }
        outcomes
    }

    // The tables of the workbook as formulas read them now.
    pub(crate) fn defined_tables(&self, book: &Workbook) -> HashMap<String, Table> {
        defined_tables(book, &self.tables)
    }

    // The elements a move drops are reported by the save that writes the sheet without
    // them, against what the file it copies from holds (`Held`).
    pub(crate) fn lines_moved(
        &mut self,
        sheet_id: u32,
        op: LineOp,
        language: Language,
        book: &Workbook,
        model_depth: usize,
    ) {
        self.count_move(sheet_id);
        self.deleted_tables_undone.clear();
        // 1-based, the first row or column that moved.
        let from = op.at.saturating_add(1);
        let all_sheets: Vec<String> = book.worksheets.iter().map(|ws| ws.name.clone()).collect();
        let moved_name = book
            .worksheets
            .iter()
            .find(|ws| ws.sheet_id == sheet_id)
            .map(|ws| ws.name.as_str())
            .unwrap_or_default();
        let mut lost: Vec<Unsupported> = Vec::new();
        let line_move = LineMove {
            sheet_id,
            sheet: moved_name,
            op,
            language,
            lost: lost_columns(self.tables.get(&sheet_id), op),
            all_sheets: &all_sheets,
        };
        let before = self.tables.clone();
        let mut moved = self.move_tables(&line_move, book);
        let mut gone = BTreeSet::new();
        let mut reading_cells = BTreeSet::new();
        // The tables that read one the edit drops read its cells from before it, which then
        // move as any others. That may drop one more.
        while moved.values().any(|outcome| outcome.dropped_any) {
            let known = defined_tables(book, &before);
            let left = self.defined_tables(book);
            let found = gone.len();
            gone.extend(known.keys().filter(|key| !left.contains_key(*key)).cloned());
            if gone.len() == found {
                break;
            }
            let mut cells = TablesAsCells::new(book, known, &gone);
            let mut tables = before.clone();
            reading_cells = book
                .worksheets
                .iter()
                .filter(|sheet| {
                    tables
                        .get_mut(&sheet.sheet_id)
                        .is_some_and(|tables| tables.read_cells(&mut cells, &sheet.name))
                })
                .map(|sheet| sheet.sheet_id)
                .collect();
            if reading_cells.is_empty() {
                break;
            }
            self.tables = tables;
            moved = self.move_tables(&line_move, book);
        }
        if moved
            .values()
            .any(|outcome| outcome.managed && outcome.dropped_any)
        {
            lost.push(Unsupported::Tables);
        }
        let taken_tables: Vec<(u32, Option<SheetTables>)> = book
            .worksheets
            .iter()
            .map(|sheet| sheet.sheet_id)
            .filter(|id| {
                let changed = moved.get(id).is_some_and(|outcome| outcome.changed);
                (changed || reading_cells.contains(id)) && !self.taken.step_holds_tables_of(*id)
            })
            .map(|id| (id, before.get(&id).cloned()))
            .collect();
        let mut taken = Vec::new();
        for (id, settings) in &mut self.sheets {
            let mut gone = Taken::default();
            let (managed, dropped_any) = moved.get(id).map_or((false, false), |outcome| {
                (outcome.managed, outcome.dropped_any)
            });
            let rel_ids: Vec<String> = match self.tables.get(id) {
                Some(SheetTables::Tracked(list)) => {
                    list.iter().map(|table| table.rel_id.clone()).collect()
                }
                _ => Vec::new(),
            };
            if *id != sheet_id {
                gone.elements = if managed {
                    settings.elements.moved_elsewhere_with_tables(
                        moved_name,
                        !dropped_any,
                        &rel_ids,
                    )
                } else {
                    settings.elements.moved_elsewhere(moved_name)
                };
            } else {
                let indexed = match op.axis {
                    LineAxis::Row => &mut settings.rows,
                    LineAxis::Column => &mut settings.columns,
                };
                if let Some((kinds, old)) = indexed.moved_from(from) {
                    for kind in kinds {
                        if !lost.contains(&kind) {
                            lost.push(kind);
                        }
                    }
                    match op.axis {
                        LineAxis::Row => gone.rows = Some(old),
                        LineAxis::Column => gone.columns = Some(old),
                    }
                }
                gone.elements = if managed {
                    settings.elements.moved_keeping_tables(op, &rel_ids)
                } else {
                    settings.elements.moved(op)
                };
                gone.display_notes = settings.elements.shift_display_notes(op);
            }
            if !gone.is_empty() {
                taken.push((*id, gone));
            }
        }
        let kinds = lost
            .iter()
            .map(|kind| LostKind {
                kind: *kind,
                before: self.dropped.get(kind).copied(),
            })
            .collect();
        self.taken.push(MoveTaken {
            from: model_depth,
            sheets: taken,
            tables: taken_tables,
            kinds,
        });
        self.record(lost);
    }

    // Removes carried tables for a deleted sheet so a future sheet reusing its id or name
    // does not inherit them, while keeping them for undo of the delete.
    pub(crate) fn delete_sheet(&mut self, sheet_id: u32, model_depth: usize) {
        self.deleted_tables_undone.clear();
        let Some(tables) = self.tables.remove(&sheet_id) else {
            return;
        };
        self.deleted_tables_done.push(DeletedSheetTables {
            id: sheet_id,
            from: model_depth,
            tables: Some(tables),
        });
    }

    fn pop_deleted_tables(
        &mut self,
        step: HistoryStep,
        model_depth: usize,
    ) -> Option<DeletedSheetTables> {
        match step {
            HistoryStep::Undo => self
                .deleted_tables_done
                .pop_if(|entry| entry.from >= model_depth),
            HistoryStep::Redo => self
                .deleted_tables_undone
                .pop_if(|entry| entry.from < model_depth),
        }
    }

    pub(crate) fn sheet_delete_replayed(&mut self, step: HistoryStep, model_depth: usize) {
        while let Some(mut entry) = self.pop_deleted_tables(step, model_depth) {
            entry.tables = match entry.tables {
                Some(tables) => self.tables.insert(entry.id, tables),
                None => self.tables.remove(&entry.id),
            };
            if matches!(step, HistoryStep::Undo) && self.has_surviving_tables(entry.id) {
                self.restored
                    .add(entry.id, BTreeSet::from([Unsupported::Tables]));
            }
            match step {
                HistoryStep::Undo => self.deleted_tables_undone.push(entry),
                HistoryStep::Redo => self.deleted_tables_done.push(entry),
            }
        }
    }

    pub(crate) fn sheet_delete_replay_failed(&mut self, step: HistoryStep, model_depth: usize) {
        while self.pop_deleted_tables(step, model_depth).is_some() {}
    }

    // The model replayed a step that undid or redid a row or column move; gives back or
    // takes again what that move took. Deliberately restores the lost-kind counts too, so
    // a save after an undo does not warn about what the undo brought back.
    pub(crate) fn move_replayed(&mut self, step: HistoryStep) {
        let Some(replayed) = self.taken.pop(step) else {
            tracing::warn!(?step, "a replayed move has no entry of what it took");
            return;
        };
        let now = replayed
            .kinds
            .iter()
            .map(|lost| LostKind {
                kind: lost.kind,
                before: self.dropped.get(&lost.kind).copied(),
            })
            .collect();
        let sheets = replayed
            .sheets
            .into_iter()
            .filter_map(|(id, taken)| match self.sheets.get_mut(&id) {
                Some(settings) => {
                    let put_back = taken.elements.is_some();
                    let inverse = taken.exchange(settings);
                    if put_back {
                        self.restored.add(id, settings.elements.restored_kinds());
                    }
                    Some((id, inverse))
                }
                None => {
                    tracing::warn!(sheet_id = id, "a move took settings of a missing sheet");
                    None
                }
            })
            .collect();
        let tables = replayed
            .tables
            .into_iter()
            .map(|(id, saved)| {
                let previous = match saved {
                    Some(restored_tables) => {
                        let has_tracked = matches!(
                            &restored_tables,
                            SheetTables::Tracked(list) if !list.is_empty()
                        );
                        let old = self.tables.insert(id, restored_tables);
                        if has_tracked {
                            self.restored.add(id, BTreeSet::from([Unsupported::Tables]));
                        }
                        old
                    }
                    None => self.tables.remove(&id),
                };
                (id, previous)
            })
            .collect();
        match step {
            HistoryStep::Undo => {
                for lost in &replayed.kinds {
                    match lost.before {
                        Some(count) => self.dropped.insert(lost.kind, count),
                        None => self.dropped.remove(&lost.kind),
                    };
                }
            }
            HistoryStep::Redo => self.record(replayed.kinds.iter().map(|lost| lost.kind).collect()),
        }
        self.taken.push_inverse(
            step,
            MoveTaken {
                from: replayed.from,
                sheets,
                tables,
                kinds: now,
            },
        );
    }

    // The model moved a move's history entry between its stacks and then failed to replay
    // it. Every check of a row or column move runs before it changes anything, so the
    // settings still match the model: the entry is replaced by an empty one on the other
    // stack, so a later replay of it restores nothing the failed step never dropped.
    pub(crate) fn move_replay_failed(&mut self, step: HistoryStep) {
        self.taken.forgo(step);
    }

    pub(crate) fn restored(&self) -> &Restored {
        &self.restored
    }

    pub(crate) fn unwritable_restored(
        &self,
        sheet: &ironcalc::base::types::Worksheet,
        remains: Remains,
    ) -> BTreeSet<Unsupported> {
        let pending = self.restored.of(sheet.sheet_id);
        let mut lost: BTreeSet<Unsupported> = match self.written(sheet) {
            Some(settings) => settings
                .unwritable(remains)
                .intersection(&pending)
                .copied()
                .collect(),
            None => BTreeSet::new(),
        };
        if pending.contains(&Unsupported::Tables)
            && self.has_surviving_tables(sheet.sheet_id)
            && !remains.links_tables()
        {
            lost.insert(Unsupported::Tables);
        }
        lost
    }

    // The model's history has nothing to redo, so the moves and deletes kept for redoing
    // are stale.
    pub(crate) fn redo_emptied(&mut self) {
        self.taken.redo_emptied();
        self.deleted_tables_undone.clear();
        self.undeleted.clear();
        self.changes.redo_emptied();
    }

    // Whether the sheet keeps something on its cells that goes with them.
    pub(crate) fn may_follow_rows(&self, sheet_id: u32) -> bool {
        self.get(sheet_id)
            .is_some_and(|settings| settings.elements.may_follow_rows())
    }

    pub(crate) fn following_rows(
        &self,
        sheet_id: u32,
        moves: &RowMoves,
        copied: CopiedAround,
    ) -> Result<Option<Followed>, EngineError> {
        match self.get(sheet_id) {
            Some(settings) => settings.elements.following_rows(moves, copied),
            None => Ok(None),
        }
    }

    // The rows moved, in the step after the depth `model_depth`.
    pub(crate) fn follow_rows(&mut self, sheet_id: u32, followed: Followed, model_depth: usize) {
        let Some(settings) = self.sheets.get_mut(&sheet_id) else {
            return;
        };
        let (elements, display_notes) = settings.elements.follow_rows(followed);
        let before = Taken {
            elements,
            display_notes,
            ..Taken::default()
        };
        self.taken.push(MoveTaken {
            from: model_depth,
            sheets: vec![(sheet_id, before)],
            ..MoveTaken::default()
        });
    }

    pub(crate) fn saves_notes(&self, sheet_id: u32) -> bool {
        self.sheets
            .get(&sheet_id)
            .is_some_and(|settings| settings.elements.saves_notes())
    }

    pub(crate) fn notes_state(&self, sheet_id: u32) -> NotesState {
        self.get(sheet_id)
            .map_or(NotesState::None, |settings| settings.elements.notes_state())
    }

    pub(crate) fn delete_notes(
        &mut self,
        sheet_id: u32,
        areas: &[Range],
        merges: &[Range],
        skipped: Option<&HashSet<u32>>,
    ) -> Result<(NotesDeleted, Option<Taken>), EngineError> {
        let Some(settings) = self.sheets.get_mut(&sheet_id) else {
            return Ok((NotesDeleted::default(), None));
        };
        let (outcome, elements, display_notes) =
            settings.elements.delete_notes(areas, merges, skipped)?;
        let taken = Taken {
            elements,
            display_notes,
            ..Taken::default()
        };
        Ok((outcome, (!taken.is_empty()).then_some(taken)))
    }

    pub(crate) fn set_note_text(
        &mut self,
        sheet_id: u32,
        at: CellPos,
        text: &str,
    ) -> Result<(NoteEdit, Option<Taken>), EngineError> {
        let Some(settings) = self.sheets.get_mut(&sheet_id) else {
            return Err(EngineError::NoteGone);
        };
        let (edit, elements) = settings.elements.set_note_text(at, text)?;
        let taken = Taken {
            elements,
            ..Taken::default()
        };
        Ok((edit, (!taken.is_empty()).then_some(taken)))
    }

    pub(crate) fn takes_new_notes(&self, sheet_id: u32) -> Result<(), EngineError> {
        self.sheets
            .get(&sheet_id)
            .map_or(Ok(()), |settings| settings.elements.takes_new_notes())
    }

    pub(crate) fn add_note(
        &mut self,
        sheet_id: u32,
        at: CellPos,
        author: Option<&str>,
        text: &str,
    ) -> Result<Taken, EngineError> {
        let had = self.sheets.contains_key(&sheet_id);
        let settings = self.sheets.entry(sheet_id).or_default();
        let before = match settings.elements.add_note(at, author, text) {
            Ok(before) => before,
            Err(error) => {
                if !had {
                    self.sheets.remove(&sheet_id);
                }
                return Err(error);
            }
        };
        Ok(Taken {
            elements: Some(before),
            ..Taken::default()
        })
    }

    pub(crate) fn record_notes_change(&mut self, sheet_id: u32, taken: Taken, model_depth: usize) {
        self.taken.push(MoveTaken {
            from: model_depth,
            sheets: vec![(sheet_id, taken)],
            ..MoveTaken::default()
        });
    }

    // Whether the step replayed to the depth `model_depth` moved what follows the rows.
    pub(crate) fn rows_followed_by(&self, step: HistoryStep, model_depth: usize) -> bool {
        let from = match step {
            HistoryStep::Undo => Some(model_depth),
            HistoryStep::Redo => model_depth.checked_sub(1),
        };
        from.is_some_and(|from| self.taken.of_step(step, from).is_some())
    }

    fn element_bytes_left(&self) -> usize {
        let held: usize = self.sheets.values().map(|held| held.elements.bytes()).sum();
        MAX_WORKBOOK_ELEMENT_BYTES.saturating_sub(held)
    }

    // The step after `model_depth` renamed, deleted or moved a sheet, which the elements and the
    // tables of the sheets that are left follow.
    pub(crate) fn sheet_changed(&mut self, change: SheetEdit<'_>, model_depth: usize) {
        let mut left = self.element_bytes_left();
        let mut ids: Vec<u32> = self.sheets.keys().copied().collect();
        ids.sort_unstable();
        let mut elements = Vec::new();
        for id in ids {
            let Some(settings) = self.sheets.get_mut(&id) else {
                continue;
            };
            let before = settings.elements.bytes();
            let changed = settings.elements.sheet_changed(change, left);
            left = (left + before).saturating_sub(settings.elements.bytes());
            elements.extend(changed.into_iter().map(|(name, held)| ChangedElement {
                sheet_id: id,
                name,
                held: Some(held),
            }));
        }
        let tables = match change {
            SheetEdit::Renamed { old, new } => {
                let renames = SheetRenames::new([(old, new)]);
                self.change_tables(|tables| tables.rename_sheets(&renames))
            }
            SheetEdit::Taken { sheet, tables } => {
                let mut lost = LostColumns::default();
                for table in tables {
                    lost.insert_table(table);
                }
                self.change_tables(|tables| tables.follow_sheet(sheet, &lost))
            }
        };
        self.changes.push(SheetChange {
            from: model_depth,
            elements,
            tables,
        });
    }

    // The tables with cells of their header row in `range`. None that names two columns alike,
    // which Excel never writes.
    pub(crate) fn tables_with_header_in(
        &self,
        sheet_id: u32,
        range: Range,
    ) -> impl Iterator<Item = &CarriedTable> {
        let tables = self
            .sheet_tables(sheet_id)
            .map_or(&[][..], SheetTables::list);
        tables.iter().filter(move |table| {
            let header = Range::new(
                table.range.start,
                CellPos::new(table.range.start.row, table.range.end.col),
            );
            let alike = || {
                let names = table.columns.iter().map(|name| name.to_lowercase());
                names.collect::<HashSet<String>>().len() < table.columns.len()
            };
            table.header_rows == 1 && header.intersects(&range) && !alike()
        })
    }

    // Whether the part of the table can hold the new names.
    pub(crate) fn can_rename_columns(&self, renames: &ColumnRenames) -> bool {
        self.tables
            .values()
            .flat_map(SheetTables::list)
            .find(|table| renames.is_of(&table.name))
            .is_some_and(|table| with_columns_renamed(table, renames).is_some())
    }

    // The step after `model_depth` gave columns of a table new names.
    pub(crate) fn columns_renamed(&mut self, renames: &ColumnRenames, model_depth: usize) {
        let tables = self.change_tables(|tables| tables.rename_columns(renames));
        self.changes.push(SheetChange {
            from: model_depth,
            elements: Vec::new(),
            tables,
        });
    }

    // The tables `change` changes, by their sheet, as it returns them.
    fn change_tables(
        &mut self,
        change: impl Fn(&mut SheetTables) -> Option<SheetTables>,
    ) -> Vec<(u32, SheetTables)> {
        self.tables
            .iter_mut()
            .filter_map(|(id, tables)| Some((*id, change(tables)?)))
            .collect()
    }

    // After `deletes_replayed`, which gives a deleted sheet its settings back.
    pub(crate) fn sheet_changes_replayed(
        &mut self,
        step: HistoryStep,
        model_depth: usize,
        replayed: bool,
    ) {
        while let Some(mut changed) = self.changes.pop(step, model_depth) {
            if !replayed {
                continue;
            }
            self.exchange(&mut changed);
            self.changes.push_inverse(step, changed);
        }
    }

    // The model took back an open step, which leaves it at `model_depth` with nothing to redo
    // of it.
    pub(crate) fn sheet_changes_taken_back(&mut self, model_depth: usize) {
        while let Some(mut changed) = self.changes.pop(HistoryStep::Undo, model_depth) {
            self.exchange(&mut changed);
        }
    }

    fn exchange(&mut self, changed: &mut SheetChange) {
        for ChangedElement {
            sheet_id,
            name,
            held,
        } in &mut changed.elements
        {
            match self.sheets.get_mut(sheet_id) {
                Some(settings) => *held = settings.elements.exchange(name, held.take()),
                None => {
                    tracing::warn!(sheet_id = *sheet_id, "elements of a missing sheet changed");
                }
            }
        }
        for (id, held) in &mut changed.tables {
            match self.tables.get_mut(id) {
                Some(tables) => std::mem::swap(tables, held),
                None => tracing::warn!(sheet_id = *id, "tables of a missing sheet changed"),
            }
        }
    }

    // The step after `model_depth` added the sheet `id` as a copy of `source`, which `edit`
    // renames to it. The elements a save writes only into the file they were read from stay
    // with the source, and so do the ignored errors.
    pub(crate) fn sheet_copied(
        &mut self,
        source: u32,
        id: u32,
        edit: SheetEdit<'_>,
        model_depth: usize,
    ) {
        self.undeleted.clear();
        let left = self.element_bytes_left();
        let copy = self.sheets.get(&source).map(|settings| SheetSettings {
            elements: settings.elements.copied(edit, left),
            ..settings.clone()
        });
        let held = match copy {
            Some(copy) => self.sheets.insert(id, copy),
            None => self.sheets.remove(&id),
        };
        let source = CopySource {
            sheet_id: source,
            deletion: self.deletion(),
            before: self.copy_sources.get(&source).cloned().map(Arc::new),
        };
        self.deleted.push(DeletedSheet {
            id,
            deletion: None,
            from: model_depth,
            held,
            zoom: self.zooms.remove(&id),
            source: self.copy_sources.insert(id, source),
        });
    }

    // What the step after the depth `from` left here, for its undo or for its redo.
    pub(crate) fn weigh_step(&self, step: HistoryStep, from: usize, weight: &mut Weight) {
        if let Some(moved) = self.taken.of_step(step, from) {
            self.weigh_move(moved, weight);
        }
        let (sheets, tables) = match step {
            HistoryStep::Undo => (&self.deleted, &self.deleted_tables_done),
            HistoryStep::Redo => (&self.undeleted, &self.deleted_tables_undone),
        };
        for sheet in sheets.iter().rev().take_while(|sheet| sheet.from == from) {
            if let Some(held) = &sheet.held {
                self.texts_still_held(sheet.id, weight);
                held.weigh(weight);
            }
        }
        for changed in self.changes.of_step(step, from) {
            weight.list(&changed.elements);
            for element in &changed.elements {
                if let Some(held) = &element.held {
                    self.texts_still_held(element.sheet_id, weight);
                    held.weigh(weight);
                }
            }
            weight.list(&changed.tables);
            for (id, tables) in &changed.tables {
                self.texts_still_held(*id, weight);
                tables.weigh(weight);
            }
        }
        for entry in tables.iter().rev().take_while(|entry| entry.from == from) {
            if let Some(held) = &entry.tables {
                self.texts_still_held(entry.id, weight);
                held.weigh(weight);
            }
        }
    }

    fn weigh_move(&self, moved: &MoveTaken, weight: &mut Weight) {
        let MoveTaken {
            from: _,
            sheets,
            tables,
            kinds,
        } = moved;
        let ids = sheets.iter().map(|(id, _)| id);
        for id in ids.chain(tables.iter().map(|(id, _)| id)) {
            self.texts_still_held(*id, weight);
        }
        weight.list(sheets);
        for (_, taken) in sheets {
            for lines in taken.rows.iter().chain(&taken.columns) {
                lines.weigh(weight);
            }
            if let Some(elements) = &taken.elements {
                elements.weigh(weight);
            }
            if let Some(Some(shown)) = &taken.display_notes {
                weigh_shown(shown, weight);
            }
        }
        weight.list(tables);
        for held in tables.iter().filter_map(|(_, tables)| tables.as_ref()) {
            held.weigh(weight);
        }
        weight.list(kinds);
    }

    fn texts_still_held(&self, sheet_id: u32, weight: &mut Weight) {
        if let Some(settings) = self.sheets.get(&sheet_id) {
            settings.elements.still_held(weight);
        }
        if let Some(tables) = self.tables.get(&sheet_id) {
            weight.still_held(tables.texts());
        }
    }

    // The model dropped the steps before `bottom`, so no undo asks for what they took.
    pub(crate) fn steps_dropped(&mut self, bottom: usize) {
        self.taken.drop_before(bottom);
        self.changes.steps_dropped(bottom);
        let dropped = self.deleted.iter().take_while(|sheet| sheet.from < bottom);
        self.dropped_deletions
            .extend(dropped.filter_map(|sheet| Some((sheet.id, sheet.deletion?))));
        drop_before(&mut self.deleted, bottom, |sheet| sheet.from);
        drop_before(&mut self.deleted_tables_done, bottom, |entry| entry.from);
    }

    // The step after `model_depth` deleted the sheet `id`.
    pub(crate) fn sheet_deleted(&mut self, id: u32, model_depth: usize) {
        self.undeleted.clear();
        self.deletions += 1;
        self.deleted.push(DeletedSheet {
            id,
            deletion: Some(self.deletions),
            from: model_depth,
            held: self.sheets.remove(&id),
            zoom: self.zooms.remove(&id),
            source: self.copy_sources.remove(&id),
        });
    }

    // Whether the sheet a file held when `deletion` was the last one is gone, also once a new
    // sheet took its id.
    pub(crate) fn deleted_since(&self, id: u32, deletion: u64) -> bool {
        self.deleted
            .iter()
            .any(|sheet| sheet.id == id && sheet.deletion > Some(deletion))
            || self.dropped_deletions.get(&id) > Some(&deletion)
    }

    // Whether a copy was made from the sheet a file held under that id when `deletion` was the
    // last one, and not from a later sheet that took the id.
    pub(crate) fn copied_from_file(&self, source: &CopySource, deletion: u64) -> bool {
        let between = |at: u64| deletion < at && at <= source.deletion;
        let in_history = self
            .deleted
            .iter()
            .any(|sheet| sheet.id == source.sheet_id && sheet.deletion.is_some_and(between));
        let dropped = self.dropped_deletions.get(&source.sheet_id).copied();
        !in_history && !dropped.is_some_and(between)
    }

    // The ids of the sheets deleted after `deletion` was the last one. Nothing once that one was
    // undone, or when the history does not tell.
    pub(crate) fn deleted_after(&self, deletion: u64) -> Option<HashSet<u32>> {
        let in_history = self
            .deleted
            .iter()
            .filter_map(|sheet| Some((sheet.id, sheet.deletion?)));
        let dropped = self.dropped_deletions.iter().map(|(id, at)| (*id, *at));
        let known: Vec<(u32, u64)> = in_history.chain(dropped).collect();
        if deletion != 0 && !known.iter().any(|(_, at)| *at == deletion) {
            return None;
        }
        let after = known.into_iter().filter(|(_, at)| *at > deletion);
        Some(after.map(|(id, _)| id).collect())
    }

    // Tells apart the workbooks before and after a sheet is deleted, also once another one
    // took its name, its place and its identity. Undoing the deletion gives the number back.
    pub(crate) fn deletion(&self) -> u64 {
        let last = self.deleted.iter().rev().find_map(|sheet| sheet.deletion);
        last.or_else(|| self.dropped_deletions.values().copied().max())
            .unwrap_or(0)
    }

    // The model replayed a step, or failed to, and is now at `model_depth`. A failed
    // replay drops the deletes it passed, as the ignored errors do.
    pub(crate) fn deletes_replayed(
        &mut self,
        step: HistoryStep,
        model_depth: usize,
        replayed: bool,
    ) {
        loop {
            let next = match step {
                HistoryStep::Undo => self.deleted.pop_if(|sheet| sheet.from >= model_depth),
                HistoryStep::Redo => self.undeleted.pop_if(|sheet| sheet.from < model_depth),
            };
            let Some(mut sheet) = next else {
                return;
            };
            if !replayed {
                continue;
            }
            sheet.held = match sheet.held.take() {
                Some(settings) => self.sheets.insert(sheet.id, settings),
                None => self.sheets.remove(&sheet.id),
            };
            sheet.zoom = match sheet.zoom.take() {
                Some(zoom) => self.zooms.insert(sheet.id, zoom),
                None => self.zooms.remove(&sheet.id),
            };
            sheet.source = match sheet.source.take() {
                Some(source) => self.copy_sources.insert(sheet.id, source),
                None => self.copy_sources.remove(&sheet.id),
            };
            if let (HistoryStep::Undo, Some(settings)) = (step, self.sheets.get(&sheet.id)) {
                self.restored
                    .add(sheet.id, settings.elements.restored_kinds());
            }
            match step {
                HistoryStep::Undo => self.undeleted.push(sheet),
                HistoryStep::Redo => self.deleted.push(sheet),
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn moves_taken(&self) -> usize {
        self.taken.count()
    }

    // Every move until `close_move_step` is one step of the model, so its undo gives back
    // what the first of them found.
    pub(crate) fn open_move_step(&mut self) {
        self.taken.open_step();
    }

    pub(crate) fn close_move_step(&mut self) {
        self.taken.close_step();
    }

    pub(crate) fn abandon_move_step(&mut self) {
        let Some(taken) = self.taken.abandon_step() else {
            return;
        };
        for (id, gone) in taken.sheets {
            if let Some(settings) = self.sheets.get_mut(&id) {
                drop(gone.exchange(settings));
            }
        }
        for (id, saved) in taken.tables {
            match saved {
                Some(tables) => {
                    self.tables.insert(id, tables);
                }
                None => {
                    self.tables.remove(&id);
                }
            }
        }
        for lost in taken.kinds {
            match lost.before {
                Some(count) => {
                    self.dropped.insert(lost.kind, count);
                }
                None => {
                    self.dropped.remove(&lost.kind);
                }
            }
        }
    }

    fn record(&mut self, lost: Vec<Unsupported>) {
        for kind in lost {
            self.losses += 1;
            self.dropped.insert(kind, self.losses);
        }
    }

    pub(crate) fn losses(&self) -> u64 {
        self.losses
    }

    // The kinds lost since the file that counted `through` losses was written.
    pub(crate) fn dropped_after(&self, through: u64) -> impl Iterator<Item = Unsupported> + '_ {
        self.dropped
            .iter()
            .filter(move |(_, last)| **last > through)
            .map(|(kind, _)| *kind)
    }
}

fn valid(kind: Value, raw: &str) -> Option<String> {
    let raw = raw.trim();
    match kind {
        Value::Bool => match raw {
            "1" | "true" => Some("1".to_string()),
            "0" | "false" => Some("0".to_string()),
            _ => None,
        },
        Value::Int(min, max) => raw
            .parse::<u32>()
            .ok()
            .filter(|n| (min..=max).contains(n))
            .map(|n| n.to_string()),
        Value::Real(min, max) => raw
            .parse::<f64>()
            .ok()
            .filter(|n| (min..=max).contains(n))
            .map(|n| n.to_string()),
        Value::Choice(options) => options
            .iter()
            .find(|option| **option == raw)
            .map(ToString::to_string),
        Value::Hex => (matches!(raw.len(), 6 | 8) && raw.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| raw.to_string()),
        Value::Measure => is_measure(raw).then(|| raw.to_string()),
        Value::Cell => CellPos::parse_a1(raw).map(|cell| cell.to_string()),
    }
}

// ST_PositiveUniversalMeasure, such as "297mm" or "8.5in".
fn is_measure(raw: &str) -> bool {
    let Some(number) = ["mm", "cm", "in", "pt", "pc", "pi"]
        .iter()
        .find_map(|unit| raw.strip_suffix(unit))
    else {
        return false;
    };
    let mut parts = number.splitn(2, '.');
    let whole = parts.next().unwrap_or_default();
    let fraction = parts.next().unwrap_or("0");
    number.len() <= 16
        && !whole.is_empty()
        && !fraction.is_empty()
        && whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
}

fn attributes(node: Node, spec: &[(&str, Value)]) -> String {
    spec.iter()
        .filter_map(|(name, kind)| {
            let value = valid(*kind, node.attribute(*name)?)?;
            Some(format!(" {name}=\"{value}\""))
        })
        .collect()
}

fn element(node: Node, name: &str, spec: &[(&str, Value)]) -> String {
    format!("<{name}{}/>", attributes(node, spec))
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}

pub(crate) fn page_setup<'a, 'input>(after_rules: Node<'a, 'input>) -> Option<Node<'a, 'input>> {
    child(after_rules, "pageSetup")
}

fn escape_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

// Without its cells a sheet is not the text the reader checked, so it is checked again.
pub(crate) fn check_without_cells(head: &str, tail: &str) -> Result<(), ReadError> {
    zenkai_xlsx_reader::check_joined_nesting("with a worksheet's settings", &[head, tail])
}

pub(crate) fn read_checked(
    part: &str,
    budget: &mut ElementBudget,
) -> Result<SheetSettings, ReadError> {
    let (head, _, tail) = split_at_cell_data(part);
    check_without_cells(head, tail)?;
    Ok(read(part, budget))
}

// `budget` is what the workbook has left for the elements `sheet_elements` keeps. A part
// that comes from a file goes through `read_checked`.
pub fn read(part: &str, budget: &mut ElementBudget) -> SheetSettings {
    let part = part.strip_prefix('\u{feff}').unwrap_or(part);
    let (head, data, tail) = split_at_cell_data(part);
    let outside = format!("{head}{tail}");
    let document = match roxmltree::Document::parse(&outside) {
        Ok(document) => document,
        Err(error) => {
            tracing::debug!(%error, "sheet settings not readable; the engine reads cells only");
            return unread(part);
        }
    };
    let sheet = document.root_element();
    if sheet.tag_name().name() != "worksheet" {
        return unread(part);
    }
    let view = child(sheet, "sheetViews").and_then(main_view);
    let after_rules = holder_after_rules(sheet);
    let mut settings = SheetSettings {
        properties: properties(sheet),
        view: view
            .map(|view| attributes(view, SHEET_VIEW))
            .unwrap_or_default(),
        split: view
            .and_then(|view| child(view, "pane"))
            .filter(|pane| pane.attribute("state") != Some("frozen"))
            .map(|pane| attributes(pane, PANE))
            .unwrap_or_default(),
        format: child(sheet, "sheetFormatPr").map(|format| attributes(format, SHEET_FORMAT)),
        print: print(after_rules),
        elements: Elements::read(sheet, after_rules, budget),
        misplaced: after_rules != sheet,
        ..SheetSettings::default()
    };
    read_column_outline(sheet, &mut settings.columns);
    read_breaks(after_rules, "rowBreaks", MAX_ROW, &mut settings.rows);
    read_breaks(after_rules, "colBreaks", MAX_COLUMN, &mut settings.columns);
    if data.contains("outlineLevel") || data.contains("collapsed") {
        read_row_outline(data, &mut settings.rows);
    }
    settings
}

fn unread(part: &str) -> SheetSettings {
    SheetSettings {
        elements: Elements::unread(part),
        ..SheetSettings::default()
    }
}

// The view of the first workbook window, else the first view: the one IronCalc keeps.
fn main_view<'a, 'input>(views: Node<'a, 'input>) -> Option<Node<'a, 'input>> {
    let all = || {
        views
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "sheetView")
    };
    all()
        .find(|view| view.attribute("workbookViewId").map(str::trim) == Some("0"))
        .or_else(|| all().next())
}

fn properties(sheet: Node) -> String {
    let Some(properties) = child(sheet, "sheetPr") else {
        return String::new();
    };
    let children = [
        ("tabColor", TAB_COLOR),
        ("outlinePr", OUTLINE_PROPERTIES),
        ("pageSetUpPr", PAGE_SETUP_PROPERTIES),
    ];
    let inner: String = children
        .iter()
        .filter_map(|(name, spec)| Some(element(child(properties, name)?, name, spec)))
        .collect();
    if inner.is_empty() {
        return String::new();
    }
    format!("<sheetPr>{inner}</sheetPr>")
}

fn print(sheet: Node) -> String {
    let mut out = String::new();
    if let Some(options) = child(sheet, "printOptions") {
        out.push_str(&element(options, "printOptions", PRINT_OPTIONS));
    }
    if let Some(margins) = child(sheet, "pageMargins") {
        let attributes = attributes(margins, PAGE_MARGINS);
        // All six margins are required; a partial set would make the file invalid.
        if attributes.matches('=').count() == PAGE_MARGINS.len() {
            out.push_str(&format!("<pageMargins{attributes}/>"));
        } else {
            tracing::warn!("page margins with missing or invalid values are not kept");
        }
    }
    if let Some(setup) = page_setup(sheet) {
        out.push_str(&element(setup, "pageSetup", PAGE_SETUP));
    }
    if let Some(header_footer) = child(sheet, "headerFooter") {
        out.push_str(&header_footer_element(header_footer));
    }
    out
}

fn header_footer_element(node: Node) -> String {
    let mut out = format!("<headerFooter{}>", attributes(node, HEADER_FOOTER));
    for name in HEADER_FOOTER_TEXTS {
        let Some((section, text)) = child(node, name).and_then(|n| Some((n, n.text()?))) else {
            continue;
        };
        if text.chars().count() > MAX_HEADER_CHARS {
            tracing::warn!(
                section = name,
                "header or footer longer than Excel allows is not kept"
            );
            continue;
        }
        // Without the attribute the file had, Excel trims the white space at the ends.
        let space = match section.attribute((XML, "space")) {
            Some("preserve") => " xml:space=\"preserve\"",
            _ => "",
        };
        out.push_str(&format!("<{name}{space}>{}</{name}>", escape_text(text)));
    }
    out.push_str("</headerFooter>");
    out
}

fn read_breaks(sheet: Node, name: &str, last: u32, indexed: &mut Indexed) {
    let Some(breaks) = child(sheet, name) else {
        return;
    };
    let spec = [
        ("id", Value::Int(0, last)),
        ("min", Value::Int(0, MAX_ROW)),
        ("max", Value::Int(0, MAX_ROW)),
        ("man", Value::Bool),
        ("pt", Value::Bool),
    ];
    for brk in breaks
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "brk")
        .take(MAX_BREAKS)
    {
        let id = brk
            .attribute("id")
            .and_then(|raw| raw.trim().parse::<u32>().ok())
            .filter(|id| *id <= last);
        if let Some(id) = id {
            indexed.add_break(element(brk, "brk", &spec), id);
        }
    }
}

fn outline_of(level: Option<&str>, collapsed: Option<&str>) -> Outline {
    Outline {
        level: level
            .and_then(|raw| valid(Value::Int(0, MAX_OUTLINE_LEVEL), raw))
            .and_then(|level| level.parse().ok())
            .unwrap_or(0),
        collapsed: collapsed.and_then(|raw| valid(Value::Bool, raw)).as_deref() == Some("1"),
    }
}

// IronCalc reads columns only when the sheet has exactly one <cols>; outline levels are
// kept on the same terms, so each one lands on a column IronCalc writes back.
fn read_column_outline(sheet: Node, columns: &mut Indexed) {
    let lists: Vec<Node> = sheet
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "cols")
        .collect();
    let [list] = lists.as_slice() else {
        return;
    };
    let mut ranges = BTreeMap::new();
    for col in list.children().filter(Node::is_element) {
        let bound = |name: &str| {
            col.attribute(name)
                .and_then(|raw| raw.parse::<i32>().ok())
                .map(i64::from)
        };
        let (Some(min), Some(max)) = (bound("min"), bound("max")) else {
            continue;
        };
        // IronCalc cuts each range to the sheet and drops it when min > max the same way;
        // assign_range relies on first <= last to keep the ranges disjoint.
        let first = u32::try_from(min.max(1));
        let last = u32::try_from(max.min(i64::from(MAX_COLUMN)));
        let (Ok(first), Ok(last)) = (first, last) else {
            continue;
        };
        if first > last {
            continue;
        }
        let outline = outline_of(col.attribute("outlineLevel"), col.attribute("collapsed"));
        let outlined = outline.level > 0 || outline.collapsed;
        assign_range(&mut ranges, first, last, outlined.then_some(outline));
    }
    for (first, (last, outline)) in ranges {
        for index in first..=last {
            columns.add_outline(index, outline);
        }
    }
}

// Disjoint ranges keyed by first column. A later <col> replaces what an earlier one set on
// the columns it covers, as in Excel, so the work per element does not grow with its width.
fn assign_range(
    ranges: &mut BTreeMap<u32, (u32, Outline)>,
    first: u32,
    last: u32,
    outline: Option<Outline>,
) {
    let covered: Vec<u32> = ranges
        .range(..=last)
        .rev()
        .take_while(|(_, (end, _))| *end >= first)
        .map(|(start, _)| *start)
        .collect();
    for start in covered {
        let Some((end, kept)) = ranges.remove(&start) else {
            continue;
        };
        if start < first {
            ranges.insert(start, (first - 1, kept));
        }
        if end > last {
            ranges.insert(last + 1, (end, kept));
        }
    }
    if let Some(outline) = outline {
        ranges.insert(first, (last, outline));
    }
}

// The cell data can be most of a large file, so it is never parsed as a tree: only the
// row start tags are read, and only when the sheet mentions an outline at all.
fn read_row_outline(data: &str, rows: &mut Indexed) {
    let mut unnumbered: Option<Outline> = None;
    let mut rest = data;
    while let Some(at) = rest.find('<') {
        if let Some(skipped) = skipped_markup(&rest[at..]) {
            rest = &rest[at + skipped..];
            continue;
        }
        rest = &rest[at + 1..];
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..end];
        rest = &rest[end..];
        let name_end = tag
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(tag.len());
        let name = tag[..name_end].rsplit(':').next().unwrap_or_default();
        let attributes = &tag[name_end..];
        match name {
            "row" => {
                let outline = outline_of(
                    attribute(attributes, "outlineLevel"),
                    attribute(attributes, "collapsed"),
                );
                // A row without r takes its number from its first cell, as in IronCalc.
                unnumbered = None;
                match attribute(attributes, "r").and_then(|r| r.parse::<u32>().ok()) {
                    Some(row) if (1..=MAX_ROW).contains(&row) => rows.add_outline(row, outline),
                    Some(_) => {}
                    None => unnumbered = Some(outline),
                }
            }
            "c" => {
                if let Some(outline) = unnumbered.take()
                    && let Some(row) = attribute(attributes, "r").and_then(cell_row)
                {
                    rows.add_outline(row, outline);
                }
            }
            _ => {}
        }
    }
}

fn cell_row(reference: &str) -> Option<u32> {
    let digits = reference.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    digits
        .parse::<u32>()
        .ok()
        .filter(|row| (1..=MAX_ROW).contains(row))
}

// The value of an unprefixed attribute inside a start tag's text.
pub fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    for (at, _) in tag.match_indices(name) {
        if !tag[..at].ends_with(|c: char| c.is_ascii_whitespace()) {
            continue;
        }
        let rest = tag[at + name.len()..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            continue;
        };
        let value = &rest[1..];
        return value.find(quote).map(|end| &value[..end]);
    }
    None
}

// Splits a sheet part into what comes before <sheetData>, the cell data, and what comes
// after it. A part without cell data is all head.
pub(crate) fn split_at_cell_data(part: &str) -> (&str, &str, &str) {
    let Some((start, open_end)) = cell_data_start(part) else {
        return (part, "", "");
    };
    if part[..open_end].ends_with("/>") {
        return (&part[..start], "", &part[open_end..]);
    }
    let Some((close, close_end)) = cell_data_end(part, open_end) else {
        return (part, "", "");
    };
    (&part[..start], &part[open_end..close], &part[close_end..])
}

// How much of `rest` is the comment, CDATA section or processing instruction it starts with, where
// a `<` opens nothing. One that never closes takes all of it.
fn skipped_markup(rest: &str) -> Option<usize> {
    let (open, close) = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")]
        .into_iter()
        .find(|(open, _)| rest.starts_with(open))?;
    let end = rest[open.len()..].find(close);
    Some(end.map_or(rest.len(), |end| open.len() + end + close.len()))
}

fn cell_data_start(part: &str) -> Option<(usize, usize)> {
    let mut offset = 0;
    while let Some(at) = part[offset..].find('<') {
        let start = offset + at;
        if let Some(skipped) = skipped_markup(&part[start..]) {
            offset = start + skipped;
            continue;
        }
        let end = start + part[start..].find('>')? + 1;
        let tag = &part[start + 1..end - 1];
        let name = tag
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .next()
            .unwrap_or_default();
        if name.rsplit(':').next() == Some("sheetData") && !name.starts_with('/') {
            return Some((start, end));
        }
        offset = end;
    }
    None
}

// The last </sheetData> from `from` on. It is looked for from the end, since what follows
// the cell data is short; only a part whose end holds a comment, a CDATA section or a
// processing instruction, which could hide a lookalike, is read through from `from`.
fn cell_data_end(part: &str, from: usize) -> Option<(usize, usize)> {
    let at = part[from..].rfind("sheetData>")? + from;
    let after = &part[at..];
    let hidden = ["-->", "]]>", "?>"].iter().any(|end| after.contains(end));
    match end_tag_at(part, from, at) {
        Some(close) if !hidden => Some((close, at + "sheetData>".len())),
        _ => last_cell_data_end_tag(part, from),
    }
}

// Where the end tag whose `sheetData>` is at `at` starts, if that is one.
fn end_tag_at(part: &str, from: usize, at: usize) -> Option<usize> {
    let before = &part[from..at];
    if before.ends_with("</") {
        return Some(at - 2);
    }
    let prefix_start = before.rfind("</")?;
    let prefix = &before[prefix_start + 2..];
    let valid_prefix = prefix.len() > 1
        && prefix.ends_with(':')
        && !prefix.contains(|c: char| c.is_ascii_whitespace() || c == '<' || c == '>');
    valid_prefix.then_some(from + prefix_start)
}

// Read the way an XML reader reads it: `<` only ever opens markup, and comments, CDATA
// sections and processing instructions are skipped whole. No search goes past the next `<`, or a
// part full of tags that never close would take a search to its end for each.
fn last_cell_data_end_tag(part: &str, from: usize) -> Option<(usize, usize)> {
    let mut found = None;
    let mut offset = from;
    while let Some(at) = part[offset..].find('<') {
        let start = offset + at;
        let rest = &part[start..];
        if let Some(skipped) = skipped_markup(rest) {
            offset = start + skipped;
            continue;
        }
        offset = start + 1;
        let Some(tag) = rest.strip_prefix("</") else {
            continue;
        };
        let name_end = tag
            .find(|c: char| c.is_ascii_whitespace() || matches!(c, '<' | '>'))
            .unwrap_or(tag.len());
        let (prefix, local) = tag[..name_end]
            .rsplit_once(':')
            .unwrap_or(("_", &tag[..name_end]));
        if local != "sheetData" || prefix.is_empty() {
            continue;
        }
        let after_name = tag[name_end..].trim_start_matches(|c: char| c.is_ascii_whitespace());
        if after_name.starts_with('>') {
            found = Some((start, start + 2 + tag.len() - after_name.len() + 1));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

    fn sheet(inner: &str) -> String {
        format!(
            r#"<?xml version="1.0"?><worksheet xmlns="{MAIN}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{inner}</worksheet>"#
        )
    }

    #[test]
    fn default_column_width_follows_the_sheet_format() {
        let width = |format: Option<&str>| {
            SheetSettings {
                format: format.map(str::to_string),
                ..SheetSettings::default()
            }
            .default_column_width()
        };
        assert_eq!(width(None), "9.140625");
        assert_eq!(width(Some(r#" baseColWidth="8""#)), "9.140625");
        assert_eq!(width(Some(r#" baseColWidth="10""#)), "11.42578125");
        assert_eq!(
            width(Some(r#" baseColWidth="10" defaultColWidth="12.5""#)),
            "12.5"
        );
    }

    fn validated(padding: usize) -> SheetSettings {
        let rule = format!(
            r#"<dataValidation prompt="{}" sqref="A1"><formula1>A!A1</formula1></dataValidation>"#,
            "x".repeat(padding)
        );
        let part = sheet(&format!(
            r#"<sheetData/><dataValidations count="1">{rule}</dataValidations>"#
        ));
        read(&part, &mut ElementBudget::workbook())
    }

    #[test]
    fn a_rename_past_the_cap_of_a_sheet_is_told_and_undone() {
        let frame = validated(0).elements.bytes();
        let full = validated(crate::sheet_elements::MAX_ELEMENT_BYTES - frame);
        let mut carried = Carried::new(HashMap::from([(1, full.clone()), (2, validated(0))]));
        let edit = SheetEdit::Renamed {
            old: "A",
            new: "Longer",
        };
        carried.sheet_changed(edit, 0);
        assert!(carried.validations_lost(1) && !carried.validations_lost(2));
        assert!(carried.kinds_written_whole(1).is_empty());
        assert_eq!(carried.kinds_written_whole(2).len(), 1);
        carried.sheet_changes_replayed(HistoryStep::Undo, 0, true);
        assert_eq!(carried.get(1), Some(&full));
        carried.sheet_changes_replayed(HistoryStep::Redo, 1, true);
        assert!(carried.validations_lost(1) && !carried.validations_lost(2));
    }

    #[test]
    fn a_copy_past_the_cap_of_the_workbook_is_told_and_undone() {
        let frame = validated(0).elements.bytes();
        let full = validated(crate::sheet_elements::MAX_ELEMENT_BYTES - frame);
        let sheets = (1..=4).map(|id| (id, full.clone()));
        let mut carried = Carried::new(sheets.collect());
        let edit = SheetEdit::Renamed {
            old: "Data",
            new: "Data (1)",
        };
        carried.sheet_copied(1, 5, edit, 0);
        assert!(carried.validations_lost(5) && !carried.validations_lost(1));
        assert_eq!(carried.deletion(), 0);
        carried.deletes_replayed(HistoryStep::Undo, 0, true);
        assert_eq!(carried.get(5), None);
        carried.deletes_replayed(HistoryStep::Redo, 1, true);
        assert!(carried.validations_lost(5));
    }

    #[test]
    fn a_deletion_whose_step_was_dropped_is_still_told() {
        let mut carried = Carried::new(HashMap::from([(1, validated(0)), (2, validated(0))]));
        carried.sheet_deleted(2, 0);
        carried.sheet_deleted(1, 1);
        assert_eq!(carried.deletion(), 2);
        for bottom in [1, 2] {
            carried.steps_dropped(bottom);
            assert_eq!(carried.deletion(), 2);
            assert!(carried.deleted_since(2, 0) && !carried.deleted_since(2, 1));
            assert!(carried.deleted_since(1, 1) && !carried.deleted_since(1, 2));
        }
        assert!(!carried.deleted_since(3, 0));
        carried.sheet_deleted(3, 2);
        assert_eq!(carried.deletion(), 3);
        assert_eq!(carried.deleted_after(0), Some(HashSet::from([1, 2, 3])));
        assert_eq!(carried.deleted_after(2), Some(HashSet::from([3])));
        assert_eq!(carried.deleted_after(4), None);
        carried.deletes_replayed(HistoryStep::Undo, 2, true);
        assert_eq!(carried.deletion(), 2);
    }

    #[test]
    fn the_validations_of_dropped_steps_are_let_go() {
        let mut carried = Carried::new(HashMap::from([(1, validated(0))]));
        for (step, (old, new)) in [("A", "B"), ("B", "C"), ("C", "D")].into_iter().enumerate() {
            carried.sheet_changed(SheetEdit::Renamed { old, new }, step);
        }
        carried.steps_dropped(2);
        let mut kept = Vec::new();
        while let Some(changed) = carried.changes.pop(HistoryStep::Undo, 0) {
            kept.push(changed.from);
        }
        assert_eq!(kept, [2]);
    }

    #[test]
    fn a_part_that_cannot_be_read_tells_whether_it_named_validations() {
        let lost = |part: &str| {
            let settings = read(part, &mut ElementBudget::workbook());
            settings.elements.validations_lost()
        };
        for (open, close) in [("<worksheet><unclosed>", "</worksheet>"), ("<a>", "</a>")] {
            assert!(lost(&format!("{open}<dataValidations/>{close}")), "{open}");
            assert!(!lost(&format!("{open}<sheetData/>{close}")), "{open}");
        }
    }

    #[test]
    fn page_setup_is_written_with_the_id_of_printer_settings_the_file_holds() {
        let part = sheet(
            r#"<sheetData/><pageSetup paperSize="9" r:id="a&amp;b"/><headerFooter><oddHeader>&lt;pageSetup</oddHeader></headerFooter>"#,
        );
        let written = |ids: &[&str]| {
            let mut settings = read(&part, &mut ElementBudget::workbook());
            let ids = ids.iter().map(ToString::to_string).collect();
            settings.elements.printer_settings_read(&ids);
            let mut out = Vec::new();
            settings.write_trailing_elements(&mut out).unwrap();
            String::from_utf8(out).unwrap()
        };
        let text = "<headerFooter><oddHeader>&lt;pageSetup</oddHeader></headerFooter>";
        for ids in [&[][..], &["a", "a&amp;b"]] {
            assert_eq!(written(ids), format!(r#"<pageSetup paperSize="9"/>{text}"#));
        }
        assert_eq!(
            written(&["a", "a&b"]),
            format!(r#"<pageSetup r:id="a&amp;b" paperSize="9"/>{text}"#)
        );
    }

    #[test]
    fn page_setup_drops_the_printer_settings_link_and_bad_values() {
        let part = sheet(
            r#"<sheetData/><pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/><pageSetup paperSize="9" orientation="landscape" scale="5000" r:id="rId1"/>"#,
        );
        let settings = read(&part, &mut ElementBudget::workbook());
        assert_eq!(
            settings.print,
            r#"<pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/><pageSetup paperSize="9" orientation="landscape"/>"#
        );
    }

    #[test]
    fn prefixed_parts_are_rebuilt_without_the_prefix() {
        let part = format!(
            r#"<x:worksheet xmlns:x="{MAIN}"><x:sheetPr><x:tabColor rgb="FFFF0000"/></x:sheetPr><x:sheetData><x:row r="2" outlineLevel="1"><x:c r="A2"/></x:row></x:sheetData><x:headerFooter><x:oddHeader>&amp;CA &lt; B</x:oddHeader></x:headerFooter></x:worksheet>"#
        );
        let settings = read(&part, &mut ElementBudget::workbook());
        assert_eq!(
            settings.properties,
            r#"<sheetPr><tabColor rgb="FFFF0000"/></sheetPr>"#
        );
        assert_eq!(
            settings.print,
            "<headerFooter><oddHeader>&amp;CA &lt; B</oddHeader></headerFooter>"
        );
        assert_eq!(settings.rows.outline.get(&2).map(|o| o.level), Some(1));
    }

    #[test]
    fn row_outline_reads_numbered_and_unnumbered_rows() {
        let data = r#"<row r="3" spans="1:2" outlineLevel="2" collapsed="true"/><row outlineLevel="1"><c r="B7"/></row><row r="9" outlineLevel="99"/>"#;
        let mut rows = Indexed::default();
        read_row_outline(data, &mut rows);
        let levels: Vec<_> = rows
            .outline
            .iter()
            .map(|(r, o)| (*r, o.level, o.collapsed))
            .collect();
        assert_eq!(levels, [(3, 2, true), (7, 1, false)]);
        assert_eq!(rows.reach, 7);
    }

    fn column_levels(cols: &str) -> Vec<(u32, u32)> {
        let settings = read(
            &sheet(&format!("<cols>{cols}</cols><sheetData/>")),
            &mut ElementBudget::workbook(),
        );
        settings
            .columns
            .outline
            .iter()
            .map(|(column, outline)| (*column, outline.level))
            .collect()
    }

    #[test]
    fn column_outline_keeps_each_range_of_a_normal_file() {
        let levels = column_levels(
            r#"<col min="2" max="3" width="9" outlineLevel="1"/><col min="5" max="5" width="9"/><col min="7" max="8" width="9" outlineLevel="2"/>"#,
        );
        assert_eq!(levels, [(2, 1), (3, 1), (7, 2), (8, 2)]);
    }

    // Excel lets a later <col> replace the columns an earlier one covered.
    #[test]
    fn a_later_column_range_replaces_the_outline_of_an_earlier_one() {
        let levels = column_levels(
            r#"<col min="1" max="10" width="9" outlineLevel="3"/><col min="4" max="6" width="9"/><col min="9" max="12" width="9" outlineLevel="1"/>"#,
        );
        let expected: Vec<(u32, u32)> = [(1, 3), (2, 3), (3, 3), (7, 3), (8, 3)]
            .into_iter()
            .chain((9..=12).map(|column| (column, 1)))
            .collect();
        assert_eq!(levels, expected);
    }

    #[test]
    fn a_reversed_column_range_is_dropped_and_cuts_nothing() {
        let levels = column_levels(
            r#"<col min="1" max="4" width="9" outlineLevel="2"/><col min="3" max="2" width="9"/><col min="9" max="0" width="9" outlineLevel="1"/>"#,
        );
        assert_eq!(levels, [(1, 2), (2, 2), (3, 2), (4, 2)]);
    }

    #[test]
    fn reversed_column_ranges_cost_work_per_element_not_per_column() {
        let mut cols = r#"<col min="1" max="16384" width="9" outlineLevel="1"/>"#.to_string();
        for offset in 1..16_000 {
            cols.push_str(&format!(
                r#"<col min="{}" max="{offset}" width="9" outlineLevel="1"/>"#,
                16_384 - offset
            ));
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(column_levels(&cols).len());
        });
        let columns = receiver
            .recv_timeout(std::time::Duration::from_secs(20))
            .unwrap();
        assert_eq!(columns, 16_384);
    }

    #[test]
    fn repeated_full_width_columns_cost_work_per_element_not_per_column() {
        let repeated = r#"<col min="1" max="16384" width="9" outlineLevel="1"/>"#.repeat(200_000);
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(column_levels(&repeated).len());
        });
        // Billions of inserts would take minutes; the bound is generous for a debug build.
        let columns = receiver
            .recv_timeout(std::time::Duration::from_secs(20))
            .unwrap();
        assert_eq!(columns, 16_384);
    }

    // `from` is the 1-based first row or column that moves.
    fn inserted(axis: LineAxis, from: u32) -> LineOp {
        LineOp {
            axis,
            change: zenkai_types::LineChange::Insert,
            at: from - 1,
            count: 1,
        }
    }

    #[test]
    fn moving_rows_before_the_outline_drops_it_and_reports_it() {
        let mut settings = SheetSettings::default();
        settings.rows.add_outline(
            5,
            Outline {
                level: 1,
                collapsed: false,
            },
        );
        let model = ironcalc::base::Model::new_empty("outline", "en", "UTC", "en").unwrap();
        let book = &model.workbook;
        let mut carried = Carried::new(HashMap::from([(1, settings)]));
        let dropped =
            |carried: &Carried, through| carried.dropped_after(through).collect::<Vec<_>>();
        carried.lines_moved(1, inserted(LineAxis::Row, 6), Language::English, book, 0);
        assert!(dropped(&carried, 0).is_empty());
        carried.lines_moved(1, inserted(LineAxis::Column, 1), Language::English, book, 0);
        assert!(dropped(&carried, 0).is_empty());
        carried.lines_moved(1, inserted(LineAxis::Row, 5), Language::English, book, 0);
        assert_eq!(dropped(&carried, 0), [Unsupported::Outline]);
        assert!(dropped(&carried, carried.losses()).is_empty());
        assert!(carried.get(1).is_some_and(|s| s.rows.outline.is_empty()));
    }

    #[test]
    fn moves_are_counted_per_sheet_and_for_the_sheets_of_a_replayed_step() {
        let model = ironcalc::base::Model::new_empty("moves", "en", "UTC", "en").unwrap();
        let book = &model.workbook;
        let mut carried = Carried::default();
        carried.lines_moved(1, inserted(LineAxis::Row, 3), Language::English, book, 0);
        carried.lines_moved(1, inserted(LineAxis::Column, 2), Language::English, book, 0);
        assert_eq!((carried.moves(1), carried.moves(2)), (2, 0));
        carried.history_replayed([1, 2]);
        assert_eq!((carried.moves(1), carried.moves(2)), (3, 1));
    }

    #[test]
    fn cell_data_ends_at_its_own_end_tag_and_never_at_one_inside_markup() {
        let data = r#"<row r="1"><c r="A1"><v>1</v></c></row>"#;
        for tail in [
            "<!-- </sheetData> --><autoFilter ref=\"A1:B2\"/>",
            "<autoFilter ref=\"A1:B2\"/><!-- </sheetData> -->",
            "<autoFilter ref=\"A1:B2\"/><?pi </sheetData> ?>",
            "<autoFilter ref=\"A1:B2\"/><!-- <![CDATA[ --><!-- ]]> </x:sheetData > -->",
            "<headerFooter><oddHeader>sheetData></oddHeader></headerFooter>",
        ] {
            let part = sheet(&format!("<sheetData>{data}</sheetData>{tail}"));
            let (_, cells, after) = split_at_cell_data(&part);
            assert_eq!(cells, data, "{part}");
            assert!(after.starts_with(tail), "{after}");
        }
        let prefixed = format!("<x:sheetData>{data}</x:sheetData ><!-- </x:sheetData> -->");
        let (_, cells, after) = split_at_cell_data(&prefixed);
        assert_eq!(cells, data);
        assert_eq!(after, "<!-- </x:sheetData> -->");
        let commented = format!("<sheetData>{data}<!-- </sheetData> -->");
        assert_eq!(split_at_cell_data(&commented), (commented.as_str(), "", ""));
    }

    #[test]
    fn end_tags_that_never_close_take_one_pass() {
        for unclosed in ["</sheetData ", "</x:sheetData", "</"] {
            let many = unclosed.repeat(2_000_000 / unclosed.len());
            let part = sheet(&format!("<sheetData>1</sheetData>{many}/><!-- -->"));
            let started = std::time::Instant::now();
            let (_, cells, after) = split_at_cell_data(&part);
            assert_eq!(cells, "1", "{unclosed}");
            assert!(after.starts_with(unclosed), "{unclosed}");
            let limit = std::time::Duration::from_secs(10);
            assert!(started.elapsed() < limit, "{unclosed}");
        }
    }

    // Each holds a whole tag before the lookalike, so the `>` of that tag does not end the markup.
    const HIDDEN: [&str; 3] = [
        "<!-- <a> LOOKALIKE -->",
        "<?pi <a> LOOKALIKE ?>",
        "<sheetPr><![CDATA[<a> LOOKALIKE]]></sheetPr>",
    ];

    #[test]
    fn cell_data_starts_at_its_own_start_tag_and_never_at_one_inside_markup() {
        let data = r#"<row r="1"><c r="A1"><v>1</v></c></row>"#;
        for lookalike in ["<sheetData>", "<sheetData/>", "<x:sheetData>"] {
            for hidden in HIDDEN {
                let hidden = hidden.replace("LOOKALIKE", lookalike);
                let part = sheet(&format!("{hidden}<sheetData>{data}</sheetData><a/>"));
                let (head, cells, tail) = split_at_cell_data(&part);
                assert!(head.ends_with(&hidden), "{head}");
                assert_eq!(cells, data, "{hidden}");
                assert_eq!(tail, "<a/></worksheet>", "{hidden}");
            }
        }
        for unclosed in [
            "<!-- <a> <sheetData></sheetData>",
            "<![CDATA[<a> <sheetData></sheetData>",
            "<?pi <a> <sheetData></sheetData>",
        ] {
            assert_eq!(split_at_cell_data(unclosed), (unclosed, "", ""));
        }
    }

    #[test]
    fn a_sheet_without_its_cells_is_checked_before_it_is_parsed() {
        let nested = |levels: usize| {
            let inner = levels - 1;
            let part = format!(
                r#"<worksheet><sheetData><row r="1"/></sheetData>{}{}</worksheet>"#,
                "<x>".repeat(inner),
                "</x>".repeat(inner)
            );
            read_checked(&part, &mut ElementBudget::workbook())
        };
        assert!(nested(256).is_ok());
        assert!(matches!(nested(257), Err(ReadError::Unsafe(_))));
    }

    #[test]
    fn a_sheet_tag_inside_a_comment_loses_no_settings() {
        let settings = r#"<sheetPr><tabColor rgb="FFFF0000"/></sheetPr><cols><col min="2" max="3" width="9" outlineLevel="1"/></cols>"#;
        let rest =
            r#"<sheetData><row r="2" outlineLevel="1"/></sheetData><printOptions gridLines="1"/>"#;
        let plain = sheet(&format!("{settings}{rest}"));
        let commented = sheet(&format!("<!-- <a> <sheetData> -->{settings}{rest}"));
        let read = |part: &str| read(part, &mut ElementBudget::workbook());
        assert!(!read(&plain).properties.is_empty() && !read(&plain).print.is_empty());
        assert_eq!(read(&commented), read(&plain));
    }

    #[test]
    fn a_row_inside_markup_groups_nothing() {
        for hidden in HIDDEN {
            let hidden = hidden.replace("LOOKALIKE", r#"<row r="5" outlineLevel="3"/>"#);
            let mut rows = Indexed::default();
            read_row_outline(
                &format!(r#"{hidden}<row r="9" outlineLevel="1"/>"#),
                &mut rows,
            );
            let levels: Vec<_> = rows.outline.iter().map(|(r, o)| (*r, o.level)).collect();
            assert_eq!(levels, [(9, 1)], "{hidden}");
        }
    }

    #[test]
    fn cell_data_split_survives_lookalike_text() {
        let part = sheet(
            r#"<sheetPr codeName="sheetData"/><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>sheetData&gt;</t></is></c></row></sheetData><headerFooter><oddHeader>sheetData&gt;</oddHeader></headerFooter>"#,
        );
        let (head, data, tail) = split_at_cell_data(&part);
        assert!(
            head.ends_with(r#"<sheetPr codeName="sheetData"/>"#),
            "{head}"
        );
        assert!(
            data.starts_with("<row") && data.ends_with("</row>"),
            "{data}"
        );
        assert!(tail.starts_with("<headerFooter>"), "{tail}");
    }

    #[test]
    fn measures_and_hex_colours_are_validated() {
        assert!(is_measure("297mm") && is_measure("8.5in"));
        assert!(!is_measure("mm") && !is_measure("1.mm") && !is_measure("-3mm"));
        assert_eq!(valid(Value::Hex, "FF00FF00"), Some("FF00FF00".to_string()));
        assert_eq!(valid(Value::Hex, "\"/><x"), None);
        assert_eq!(valid(Value::Real(0.0, 1.0), "NaN"), None);
    }

    #[test]
    fn attribute_matches_whole_names_only() {
        let tag = r#" spans="1:2" xr="9" r='4' customHeight = "1""#;
        assert_eq!(attribute(tag, "r"), Some("4"));
        assert_eq!(attribute(tag, "customHeight"), Some("1"));
        assert_eq!(attribute(tag, "Height"), None);
    }

    #[test]
    fn with_tab_color_keeps_the_file_element_when_the_color_matches_what_was_read() {
        let themed = SheetSettings {
            properties: r#"<sheetPr><tabColor theme="4" tint="0.4"/></sheetPr>"#.to_string(),
            tab_color_read: color_key(&Color::Theme(4, 0.4)),
            ..SheetSettings::default()
        };
        assert_eq!(
            themed
                .clone()
                .with_tab_color(&Color::Theme(4, 0.4))
                .properties,
            r#"<sheetPr><tabColor theme="4" tint="0.4"/></sheetPr>"#
        );
        assert_eq!(
            themed
                .clone()
                .with_tab_color(&Color::Rgb("#00B050".to_string()))
                .properties,
            r#"<sheetPr><tabColor rgb="FF00B050"/></sheetPr>"#
        );
        assert_eq!(themed.with_tab_color(&Color::None).properties, "");
    }

    #[test]
    fn with_tab_color_keeps_an_unmodeled_color_until_a_color_is_chosen() {
        let auto = SheetSettings {
            properties: r#"<sheetPr><tabColor auto="1"/></sheetPr>"#.to_string(),
            ..SheetSettings::default()
        };
        assert_eq!(
            auto.clone().with_tab_color(&Color::None).properties,
            r#"<sheetPr><tabColor auto="1"/></sheetPr>"#
        );
        assert_eq!(
            auto.with_tab_color(&Color::Rgb("#00B050".to_string()))
                .properties,
            r#"<sheetPr><tabColor rgb="FF00B050"/></sheetPr>"#
        );
    }

    #[test]
    fn a_colour_whose_element_was_not_carried_is_written_from_the_model() {
        let unread = SheetSettings {
            tab_color_read: color_key(&Color::Rgb("#00B050".to_string())),
            ..SheetSettings::default()
        };
        assert_eq!(
            unread
                .clone()
                .with_tab_color(&Color::Rgb("#00B050".to_string()))
                .properties,
            r#"<sheetPr><tabColor rgb="FF00B050"/></sheetPr>"#
        );
        assert_eq!(unread.with_tab_color(&Color::None).properties, "");
    }

    fn with_format(format: &str) -> SheetSettings {
        SheetSettings {
            format: Some(format.to_string()),
            ..SheetSettings::default()
        }
    }

    const SET_BY_HAND: DefaultSizes = DefaultSizes {
        row_height: Some(22.5),
        column_width: Some(20.0),
    };

    #[test]
    fn the_sizes_of_the_model_replace_the_attributes_of_the_file_and_keep_the_others() {
        let file = with_format(r#" baseColWidth="8" defaultRowHeight="15" thickTop="1""#);
        let sized = file.with_default_sizes(SET_BY_HAND);
        assert_eq!(
            sized.format.as_deref(),
            Some(
                r#" baseColWidth="8" defaultColWidth="20" defaultRowHeight="22.5" customHeight="1" thickTop="1""#
            )
        );
        assert_eq!(sized.file_row_height(), Some(22.5));
        assert_eq!(sized.file_column_width(), Some(20.0));
    }

    #[test]
    fn a_sheet_that_carried_no_format_gets_one_with_the_sizes() {
        let sized = SheetSettings::default().with_default_sizes(DefaultSizes {
            row_height: None,
            column_width: Some(12.5),
        });
        assert_eq!(sized.format.as_deref(), Some(r#" defaultColWidth="12.5""#));
        assert!(sized.format_element().contains(r#" defaultRowHeight="15""#));
        assert_eq!(sized.file_row_height(), None);
    }

    #[test]
    fn without_sizes_in_the_model_the_settings_are_as_the_file_had_them() {
        let file = with_format(r#" defaultRowHeight="18" customHeight="1""#);
        assert_eq!(
            file.clone().with_default_sizes(DefaultSizes::default()),
            file
        );
        assert_eq!(file.file_row_height(), Some(18.0));
    }

    #[test]
    fn the_widest_default_column_survives_a_read() {
        let part = sheet(
            r#"<sheetFormatPr defaultColWidth="255.7109375" defaultRowHeight="15"/><sheetData/>"#,
        );
        let settings = read(&part, &mut ElementBudget::workbook());
        assert_eq!(settings.file_column_width(), Some(255.710_937_5));
        let past =
            sheet(r#"<sheetFormatPr defaultColWidth="255.72" defaultRowHeight="15"/><sheetData/>"#);
        assert_eq!(
            read(&past, &mut ElementBudget::workbook()).file_column_width(),
            None
        );
    }

    #[test]
    fn a_base_column_width_alone_sets_the_default_column() {
        assert_eq!(
            with_format(r#" baseColWidth="10""#).file_column_width(),
            Some(11.425_781_25)
        );
        assert_eq!(
            with_format(r#" baseColWidth="8" defaultColWidth="20.7109375""#).file_column_width(),
            Some(20.710_937_5)
        );
        assert_eq!(
            with_format(r#" defaultRowHeight="15""#).file_column_width(),
            None
        );
    }

    #[test]
    fn only_a_row_height_the_file_marks_as_custom_counts() {
        assert_eq!(
            with_format(r#" defaultRowHeight="18""#).file_row_height(),
            None
        );
        assert_eq!(
            with_format(r#" defaultRowHeight="18" customHeight="0""#).file_row_height(),
            None
        );
        assert_eq!(
            with_format(r#" defaultRowHeight="0" customHeight="1""#).file_row_height(),
            None
        );
        assert_eq!(
            with_format(r#" defaultColWidth="0""#).file_column_width(),
            None
        );
    }

    #[test]
    fn the_settings_a_sheet_writes_include_the_sizes_of_the_model() {
        let mut model = ironcalc::base::Model::new_empty("b", "en", "UTC", "en").unwrap();
        let carried = Carried::default();
        assert!(carried.written(&model.workbook.worksheets[0]).is_none());
        model.workbook.worksheets[0].default_sizes = SET_BY_HAND;
        let written = carried.written(&model.workbook.worksheets[0]).unwrap();
        assert_eq!(written.file_row_height(), Some(22.5));
        assert_eq!(written.file_column_width(), Some(20.0));
    }
}
