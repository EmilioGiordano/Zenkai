// IronCalc reads past a sheet's validation, protection and hyperlinks, and past
// the elements that point into its relationships part (drawings, comments, tables), and
// never writes them. A save that rewrites a sheet into the file it was read from writes
// them back, and keeps the relationships part beside it. Each element is rebuilt from
// the parsed original, never copied as text: the file is hostile input, and IronCalc's
// root declares only the main and relationship namespaces, so attributes of any other
// namespace (such as xr:uid) and extension lists, but for validations, are left out.

use std::collections::{BTreeSet, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Write};
use std::sync::Arc;

use roxmltree::Node;
use zenkai_types::{
    CellNote, CellPos, GoToTarget, LineAxis, LineOp, NoteEdit, NoteKind, NotesDeleted, Range,
    parse_go_to,
};
use zenkai_xlsx_reader::{
    BesideNotes, NoteParts, SheetLink, SheetLinks, SheetNotes, with_sheets_renamed_in_xml,
};

use crate::data_validations::{self, SheetEdit, VALIDATIONS};
use crate::error::EngineError;
use crate::file::Unsupported;
use crate::kept_beside::Weight;
use crate::preflight::element_kind;
use crate::row_moves::{Landing, RowMoves};
use crate::saved::Remains;
use crate::sheet_notes::{
    Notes, delete_shown, edit_shown, empty_notes, ref_value, reorder_shown, shift_shown, spliced,
    still_held_shown, weigh_shown,
};
use crate::sheet_settings;

pub(crate) const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
pub(crate) const RELATIONSHIPS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
// Bound to the xml prefix in every document, so xml:space needs no declaration.
pub(crate) const XML: &str = "http://www.w3.org/XML/1998/namespace";
const MAX_ROW: u32 = 1_048_576;
const MAX_COLUMN: u32 = 16_384;
// Excel allows 65,530 hyperlinks on a sheet; at about 250 bytes each they are the largest
// element a sheet carries. A sheet whose elements are larger keeps none of them.
pub const MAX_ELEMENT_BYTES: usize = 16 * 1024 * 1024;
// Four sheets at the cap above. The workbook holds these bytes while it is open and copies
// them into each save, so they stay bounded whatever the sheet count.
pub const MAX_WORKBOOK_ELEMENT_BYTES: usize = 4 * MAX_ELEMENT_BYTES;

// Where an element goes among those IronCalc writes after the cell data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    // Right after </sheetData>, before the <autoFilter> IronCalc writes.
    AfterCellData,
    // After the <autoFilter> IronCalc writes, before <mergeCells>.
    AfterFilter,
    // After <conditionalFormatting>, before the print settings.
    BeforePrint,
    // After the page breaks, before <extLst>.
    AfterBreaks,
}

// The children of CT_Worksheet carried, in the order the schema requires.
const CARRIED: [(&str, Place); 15] = [
    ("sheetCalcPr", Place::AfterCellData),
    ("sheetProtection", Place::AfterCellData),
    ("protectedRanges", Place::AfterCellData),
    ("sortState", Place::AfterFilter),
    (VALIDATIONS, Place::BeforePrint),
    (HYPERLINKS, Place::BeforePrint),
    ("ignoredErrors", Place::AfterBreaks),
    ("drawing", Place::AfterBreaks),
    ("legacyDrawing", Place::AfterBreaks),
    (HEADER_DRAWING, Place::AfterBreaks),
    ("drawingHF", Place::AfterBreaks),
    ("picture", Place::AfterBreaks),
    ("oleObjects", Place::AfterBreaks),
    ("controls", Place::AfterBreaks),
    ("tableParts", Place::AfterBreaks),
];

const HYPERLINKS: &str = "hyperlinks";
const TABLE_PARTS: &str = "tableParts";
const LEGACY_DRAWING: &str = "legacyDrawing";
const HEADER_DRAWING: &str = "legacyDrawingHF";

// The children of CT_Worksheet written after the rules that `sheet_settings` holds.
const PRINT_SETTINGS: [&str; 6] = [
    "printOptions",
    "pageMargins",
    "pageSetup",
    "headerFooter",
    "rowBreaks",
    "colBreaks",
];

// Those a renamed sheet is named in, besides the validations.
const LOCATED: [&str; 3] = [HYPERLINKS, "oleObjects", "controls"];

// What a save that writes every part writes of these: they need no other part of the file.
const WRITTEN_WHOLE: [&str; 2] = [VALIDATIONS, "ignoredErrors"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    Rows,
    Columns,
}

// What a move on the sheet does with its notes and the relationships they need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NotesOnMove {
    // Nothing else the relationships point at is left wrong by the move.
    Shift,
    Drop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotesState {
    None,
    Unreadable,
    Readable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relationships {
    Kept,
    // Those of the tables that are left.
    TablesOnly,
    // Those of the notes, with no table left beside them.
    NotesOnly,
    NotesAndTables,
    Dropped,
}

// Which inserted or deleted rows and columns leave an element right; Zenkai cannot shift
// the ranges it names, as Excel would, except the numbers stored as text that
// ignoredErrors holds, which are written again after each move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Reach {
    // The last row and column its ranges name.
    Cells { rows: u32, columns: u32 },
    // Its formulas or link locations may name cells on other sheets.
    Workbook,
}

impl Reach {
    const NONE: Reach = Reach::Cells {
        rows: 0,
        columns: 0,
    };
    const SHEET: Reach = Reach::Cells {
        rows: u32::MAX,
        columns: u32::MAX,
    };

    fn and(self, other: Reach) -> Reach {
        match (self, other) {
            (
                Reach::Cells { rows, columns },
                Reach::Cells {
                    rows: other_rows,
                    columns: other_columns,
                },
            ) => Reach::Cells {
                rows: rows.max(other_rows),
                columns: columns.max(other_columns),
            },
            _ => Reach::Workbook,
        }
    }

    // A reference that is not a plain cell, such as a whole column, reaches the whole sheet.
    fn including(self, ranges: &str) -> Reach {
        ranges
            .split_ascii_whitespace()
            .flat_map(|range| range.split(':'))
            .map(|cell| match cell_position(cell) {
                Some((rows, columns)) => Reach::Cells { rows, columns },
                None => Reach::SHEET,
            })
            .fold(self, Reach::and)
    }

    // `from` is the 1-based first row or column that moved on the element's sheet.
    fn survives(self, axis: Axis, from: u32) -> bool {
        match (self, axis) {
            (Reach::Workbook, _) => false,
            (Reach::Cells { rows, .. }, Axis::Rows) => from > rows,
            (Reach::Cells { columns, .. }, Axis::Columns) => from > columns,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Element {
    // Position in CARRIED, which is the schema order.
    order: usize,
    name: &'static str,
    place: Place,
    // Shared, so a save takes the elements without copying their text.
    xml: Arc<str>,
    // Of `xml`, taken once when read, and kept while only the names of sheets change in it:
    // a save gives them to the file's own copy, so they are no reason to write the sheet again.
    digest: u64,
    reach: Reach,
}

impl Element {
    pub(crate) fn bytes(&self) -> usize {
        self.xml.len()
    }

    pub(crate) fn weigh(&self, weight: &mut Weight) {
        weight.texts(std::iter::once(&self.xml));
    }

    // Whether rows or columns inserted or deleted on `moved`, another sheet, leave it right.
    fn survives_move_on(&self, moved: &str) -> bool {
        self.reach != Reach::Workbook || names_no_cell_of(&self.xml, moved)
    }
}

// Every save and open hashes a sheet's elements into its print; the text, up to the byte
// cap, is hashed once when read, and its digest stands for it.
impl Hash for Element {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.order, self.place, self.digest, self.reach).hash(state);
    }
}

fn digest(xml: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    xml.hash(&mut hasher);
    hasher.finish()
}

// What the parts the relationships point at may name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Pointed {
    // Cells on any sheet, as far as is known: chart series, pivot sources, or parts never read.
    AnySheet,
    // Only cells of this sheet, plus tables whose formulas the carried layer can shift.
    OwnSheetAndTables,
    // Only cells of this sheet, by anchor or position: drawings and pictures whose shapes
    // name no cell, notes and links out of the workbook.
    OwnSheet,
}

// Where the page setup points into the relationships.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
enum PrinterLink {
    #[default]
    Nowhere,
    // At this id, not known to lead to printer settings, so a save leaves it out: Excel repairs
    // a file whose id leads nowhere.
    Unchecked(Arc<str>),
    // At printer settings of the file, by this attribute as a save writes it.
    PrinterSettings {
        attribute: Arc<str>,
    },
}

impl PrinterLink {
    // `after_rules` is the `holder_after_rules` of the sheet.
    fn read(after_rules: Node) -> PrinterLink {
        sheet_settings::page_setup(after_rules)
            .and_then(|setup| setup.attribute((RELATIONSHIPS, "id")))
            .map_or(PrinterLink::Nowhere, |id| PrinterLink::Unchecked(id.into()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
enum Linked {
    // The relationships part goes with the rewritten sheet, and these elements point
    // into it.
    Kept {
        elements: Vec<Element>,
        pointed: Pointed,
        // What a save without the part loses and no element names: charts, images, pivot
        // tables and comments.
        kinds: BTreeSet<Unsupported>,
        printer: PrinterLink,
    },
    // Only <tableParts> stays linked; the relationships part is rewritten to keep its tables.
    TablesOnly {
        table_parts: Element,
    },
    // A table beside the notes was dropped: the relationships part is rewritten to keep the
    // notes and the tables that are left.
    WithNotes {
        // The legacyDrawing, and the tableParts while there is a table.
        elements: Vec<Element>,
        // As in `Kept`.
        kinds: BTreeSet<Unsupported>,
    },
    // The part and every element pointing into it are left out; the parts it pointed at
    // stay in the file, unreferenced.
    #[default]
    Dropped,
}

impl Linked {
    // Whether rows or columns inserted or deleted on another sheet leave it right.
    fn survives_move_on(&self, moved: &str) -> bool {
        match self {
            Linked::Kept {
                elements,
                pointed: Pointed::OwnSheet,
                ..
            } => elements.iter().all(|e| e.survives_move_on(moved)),
            Linked::Kept {
                pointed: Pointed::OwnSheetAndTables | Pointed::AnySheet,
                ..
            }
            | Linked::TablesOnly { .. } => false,
            Linked::WithNotes { elements, .. } => elements.iter().all(|e| e.name != TABLE_PARTS),
            Linked::Dropped => true,
        }
    }

    // Whether it points at printer settings, which name no cell, and at nothing else but the
    // tables the sheet lists.
    fn is_printer_settings_beside_tables(&self) -> bool {
        let Linked::Kept {
            elements,
            pointed,
            kinds,
            printer: PrinterLink::PrinterSettings { .. },
        } = self
        else {
            return false;
        };
        let only_known = match pointed {
            Pointed::OwnSheet => elements.is_empty(),
            Pointed::OwnSheetAndTables => {
                !elements.is_empty() && elements.iter().all(|e| e.name == TABLE_PARTS)
            }
            Pointed::AnySheet => false,
        };
        only_known && kinds.is_empty()
    }
}

// Printer settings name no cell at all.
fn names_own_sheet_only(link: SheetLink) -> bool {
    match link {
        SheetLink::Drawing
        | SheetLink::Image
        | SheetLink::Comments
        | SheetLink::Hyperlink
        | SheetLink::PrinterSettings => true,
        SheetLink::Chart | SheetLink::PivotTable | SheetLink::Table | SheetLink::CellReference => {
            false
        }
    }
}

// The notes only shown, as they were before a move. None when the move left them alone.
pub(crate) type ShownBefore = Option<Option<Arc<[CellNote]>>>;

pub(crate) enum NotesShown<'a> {
    NoNotes,
    // Every note of the sheet is a plain one Zenkai shows.
    Plain { drawing: Option<&'a str> },
    NotAll,
}

// What of a sheet's elements a sort or Remove Duplicates takes along, already moved.
#[derive(Clone, Debug)]
pub(crate) struct Followed {
    notes: Option<Notes>,
    display_notes: Option<Arc<[CellNote]>>,
    links: Option<Element>,
}

// What the workbook's file still has of a sheet as it was read, which a save that writes only
// some of its rows, or none, copies.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CopiedAround {
    pub(crate) notes: bool,
    pub(crate) links: bool,
}

// What is left of the element bytes a workbook may hold, spent sheet by sheet as they are
// read.
pub struct ElementBudget {
    left: usize,
}

impl ElementBudget {
    pub fn workbook() -> ElementBudget {
        ElementBudget {
            left: MAX_WORKBOOK_ELEMENT_BYTES,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Elements {
    linked: Linked,
    standalone: Vec<Element>,
    // The notes the relationships point at, which a sort takes to their new cells, and an
    // inserted or deleted row too while they are `movable_notes`. Only while `linked` is
    // `Kept` or `WithNotes`.
    notes: Option<Notes>,
    // Notes kept for display alone when saves write whole: never written, hashed, reported
    // as lost, or cleared when relationships drop.
    display_notes: Option<Arc<[CellNote]>>,
    // The sheet was read with notes that are not held above. Only the file has them, and a save
    // that writes the whole sheet leaves them there while `linked` is `Kept`.
    notes_unread: bool,
    // The sheet was read with links that are not among the elements above. Only the file has
    // them.
    links_unread: bool,
    // The sheet had validations that are not among the elements above any more, or never were.
    validations_lost: bool,
}

// What was not read is no part of what a save writes, so it never makes one write the sheet.
impl Hash for Elements {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let Elements {
            linked,
            standalone,
            notes,
            display_notes: _,
            notes_unread: _,
            links_unread: _,
            validations_lost,
        } = self;
        (linked, standalone, notes, validations_lost).hash(state);
    }
}

impl Elements {
    // `sheet` is the root of the sheet part as `sheet_settings::read` parsed it, and
    // `after_rules` its `holder_after_rules`.
    pub fn read(sheet: Node, after_rules: Node, budget: &mut ElementBudget) -> Elements {
        let mut read = Elements::read_kept(sheet, after_rules, budget);
        let (mut validations, mut links) = (false, false);
        // By name alone, as the scan that reports what a file holds.
        for node in sheet.descendants().filter(Node::is_element) {
            match node.tag_name().name() {
                VALIDATIONS => validations = true,
                HYPERLINKS => links = true,
                _ => {}
            }
        }
        read.validations_lost = validations && !read.holds_validations();
        read.links_unread = links && read.links().is_none();
        read
    }

    // Of a sheet part that cannot be parsed: any mention counts, so no loss goes untold.
    pub(crate) fn unread(part: &str) -> Elements {
        Elements {
            validations_lost: part.contains(VALIDATIONS),
            links_unread: part.contains(HYPERLINKS),
            ..Elements::default()
        }
    }

    fn read_kept(sheet: Node, after_rules: Node, budget: &mut ElementBudget) -> Elements {
        if sheet.tag_name().namespace() != Some(MAIN) {
            return Elements::default();
        }
        let cap = MAX_ELEMENT_BYTES.min(budget.left);
        let mut linked = Some(Vec::new());
        let mut standalone = Vec::new();
        let mut bytes = 0;
        let extended = extended_names(sheet);
        let extended_validations = data_validations::extension_lists(sheet);
        for (order, (name, place)) in CARRIED.into_iter().enumerate() {
            let holder = match place {
                Place::AfterCellData | Place::AfterFilter => sheet,
                Place::BeforePrint | Place::AfterBreaks => after_rules,
            };
            let own = holder
                .children()
                .find(|n| n.is_element() && n.tag_name().name() == name && in_main(*n));
            let lists = match name {
                VALIDATIONS => extended_validations.as_slice(),
                _ => &[],
            };
            let Some(node) = own.or(lists.first().copied()) else {
                continue;
            };
            // The rebuilt text is never built for an element whose text in the file is
            // already past the cap.
            let in_file = own.iter().chain(lists).map(|n| n.range().len());
            if bytes + in_file.sum::<usize>() > cap {
                return Elements::over(budget);
            }
            let points = points_into_relationships(node);
            // No schema gives these a relationship. Zenkai writes them on their own, so one tied
            // to the relationships part would be written beside it.
            if points && WRITTEN_WHOLE.contains(&name) {
                tracing::warn!(element = name, "an element with a relationship is not kept");
                continue;
            }
            // Excel writes part of some elements into the sheet's extension list, which is not
            // kept but for the validations: keeping the rest would hide the loss.
            let rebuilt = match extended.iter().filter(|held| **held == name).count() {
                0 => rebuild(node, cap - bytes),
                held if held == lists.len() => data_validations::merged(own, lists, cap - bytes),
                _ => Err(Unbuildable::Foreign),
            };
            let rebuilt = match rebuilt {
                Ok(xml) => Some(xml),
                Err(Unbuildable::Foreign) => None,
                Err(Unbuildable::TooLarge) => return Elements::over(budget),
            };
            let Some(xml) = rebuilt else {
                tracing::debug!(
                    element = name,
                    "a sheet element that cannot be rebuilt is not kept"
                );
                // Every element pointing into the part is written back, or none is.
                if points {
                    linked = None;
                }
                continue;
            };
            bytes += xml.len();
            let element = Element {
                order,
                name,
                place,
                digest: digest(&xml),
                reach: match name {
                    "ignoredErrors" => ignored_errors_reach(&xml),
                    // A formula the file cuts with a comment is whole only once rebuilt.
                    VALIDATIONS => written_reach(&xml),
                    _ => reach(node),
                },
                xml: xml.into(),
            };
            match (&mut linked, points) {
                (Some(linked), true) => linked.push(element),
                (None, true) => {}
                (_, false) => standalone.push(element),
            }
        }
        budget.left -= bytes;
        Elements {
            linked: linked.map_or(Linked::Dropped, |elements| Linked::Kept {
                kinds: drawn_kinds(&elements),
                elements,
                pointed: Pointed::AnySheet,
                printer: PrinterLink::read(after_rules),
            }),
            standalone,
            notes: None,
            display_notes: None,
            notes_unread: false,
            links_unread: false,
            validations_lost: false,
        }
    }

    // A sheet past its own cap keeps none of its elements; one past what the workbook has
    // left also leaves nothing for the sheets read after it.
    fn over(budget: &mut ElementBudget) -> Elements {
        tracing::warn!("sheet elements larger than supported are not kept");
        if budget.left < MAX_ELEMENT_BYTES {
            budget.left = 0;
        }
        Elements::default()
    }

    fn all(&self) -> impl Iterator<Item = &Element> {
        let linked = match &self.linked {
            Linked::Kept { elements, .. } | Linked::WithNotes { elements, .. } => {
                elements.as_slice()
            }
            Linked::TablesOnly { table_parts } => std::slice::from_ref(table_parts),
            Linked::Dropped => &[],
        };
        linked.iter().chain(&self.standalone)
    }

    pub(crate) fn texts(&self) -> impl Iterator<Item = &Arc<str>> {
        let notes = self.notes.iter().flat_map(Notes::texts);
        let printer = match &self.linked {
            Linked::Kept {
                printer:
                    PrinterLink::Unchecked(text) | PrinterLink::PrinterSettings { attribute: text },
                ..
            } => Some(text),
            _ => None,
        };
        self.all()
            .map(|element| &element.xml)
            .chain(printer)
            .chain(notes)
    }

    pub(crate) fn still_held(&self, weight: &mut Weight) {
        weight.still_held(self.texts());
        if let Some(notes) = &self.notes {
            notes.still_held(weight);
        }
        if let Some(shown) = &self.display_notes {
            still_held_shown(shown, weight);
        }
    }

    pub(crate) fn weigh(&self, weight: &mut Weight) {
        weight.texts(self.texts());
        if let Linked::Kept { elements, .. } | Linked::WithNotes { elements, .. } = &self.linked {
            weight.list(elements);
        }
        weight.list(&self.standalone);
        if let Some(notes) = &self.notes {
            notes.weigh(weight);
        }
        if let Some(shown) = &self.display_notes {
            weigh_shown(shown, weight);
        }
    }

    // Writes the elements that go at `place`, in schema order.
    pub fn write_at(&self, out: &mut impl Write, place: Place) -> io::Result<()> {
        let mut placed: Vec<&Element> = self.all().filter(|e| e.place == place).collect();
        placed.sort_by_key(|e| e.order);
        placed
            .iter()
            .try_for_each(|e| out.write_all(e.xml.as_bytes()))
    }

    pub fn kinds(&self) -> BTreeSet<Unsupported> {
        let printer = self.printer_settings_attribute();
        self.all()
            .filter_map(|e| element_kind(e.name))
            .chain(printer.map(|_| Unsupported::PrinterSettings))
            .collect()
    }

    // What the page setup is written with while the relationships that hold it are kept.
    pub(crate) fn printer_settings_attribute(&self) -> Option<&str> {
        match &self.linked {
            Linked::Kept {
                printer: PrinterLink::PrinterSettings { attribute },
                ..
            } => Some(attribute),
            _ => None,
        }
    }

    // Whether the page setup was read and points at no printer settings a save could lose.
    pub(crate) fn points_at_no_printer_settings(&self) -> bool {
        matches!(
            &self.linked,
            Linked::Kept {
                printer: PrinterLink::Nowhere,
                ..
            }
        )
    }

    // What an undo that brings these elements back must report when a save cannot write
    // them: the kinds, and what the relationships point at, which no element names a kind for.
    pub(crate) fn restored_kinds(&self) -> BTreeSet<Unsupported> {
        let mut kinds = self.kinds();
        if self
            .notes
            .as_ref()
            .is_some_and(|notes| !notes.is_new() || !notes.is_empty())
        {
            kinds.insert(Unsupported::Comments);
        }
        if let Linked::Kept { kinds: linked, .. } | Linked::WithNotes { kinds: linked, .. } =
            &self.linked
        {
            let drawn_by_notes = self.notes.as_ref().is_some_and(Notes::own_the_only_drawing);
            kinds.extend(
                linked
                    .iter()
                    .filter(|kind| !(drawn_by_notes && **kind == Unsupported::Images)),
            );
        }
        kinds
    }

    pub fn relationships(&self) -> Relationships {
        match &self.linked {
            Linked::Kept { .. } => Relationships::Kept,
            Linked::TablesOnly { .. } => Relationships::TablesOnly,
            Linked::WithNotes { elements, .. } => {
                match elements.iter().any(|e| e.name == TABLE_PARTS) {
                    true => Relationships::NotesAndTables,
                    false => Relationships::NotesOnly,
                }
            }
            Linked::Dropped => Relationships::Dropped,
        }
    }

    // Moves dropped every table the relationships pointed at, and the save leaves them out.
    pub(crate) fn left_every_table_out(&self) -> bool {
        matches!(
            self.relationships(),
            Relationships::NotesOnly | Relationships::Dropped
        )
    }

    pub(crate) fn table_part_rel_ids(&self) -> Vec<String> {
        let Some(element) = self.all().find(|element| element.name == TABLE_PARTS) else {
            return Vec::new();
        };
        let declared = format!(
            r#"<worksheet xmlns="{MAIN}" xmlns:r="{RELATIONSHIPS}">{}</worksheet>"#,
            element.xml
        );
        let Ok(document) = roxmltree::Document::parse(&declared) else {
            return Vec::new();
        };
        let Some(parts) = document.root_element().children().find(Node::is_element) else {
            return Vec::new();
        };
        parts
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "tablePart")
            .filter_map(|node| node.attribute((RELATIONSHIPS, "id")).map(str::to_string))
            .collect()
    }

    // The sqref lists of the sheet's numberStoredAsText entries, and the kept text of
    // every other ignored-error rule; entries of other rules stay byte-identical.
    // A rule that mixes numberStoredAsText with other flags keeps those flags: only
    // the number part moves into the numbers entry.
    pub(crate) fn ignored_error_parts(&self) -> (Vec<String>, Vec<String>) {
        let Some(element) = self.all().find(|element| element.name == "ignoredErrors") else {
            return (Vec::new(), Vec::new());
        };
        // The kept text was rebuilt without namespace declarations; without them `rebuild`
        // takes every rule for a foreign element and drops it.
        let declared = format!(
            r#"<worksheet xmlns="{MAIN}" xmlns:r="{RELATIONSHIPS}">{}</worksheet>"#,
            element.xml
        );
        let Ok(document) = roxmltree::Document::parse(&declared) else {
            return (Vec::new(), Vec::new());
        };
        let Some(ignored) = document.root_element().children().find(Node::is_element) else {
            return (Vec::new(), Vec::new());
        };
        let mut numbers = Vec::new();
        let mut others = Vec::new();
        for child in ignored.children().filter(|node| node.is_element()) {
            if child.attribute("numberStoredAsText") == Some("1") {
                if let Some(sqref) = child.attribute("sqref") {
                    numbers.push(sqref.to_string());
                }
                if let Some(xml) = without_number_flag(child) {
                    others.push(xml);
                }
                continue;
            }
            match rebuild(child, MAX_ELEMENT_BYTES) {
                Ok(xml) => others.push(xml),
                Err(_) => {
                    tracing::warn!("an ignored-error rule that cannot be rebuilt is not kept");
                }
            }
        }
        (numbers, others)
    }

    // Replaces the sheet's numberStoredAsText entry with `sqref`, keeping the other
    // rules; without it and without other rules the element goes.
    pub(crate) fn set_number_text_ignores(&mut self, sqref: Option<&str>) {
        let (_, others) = self.ignored_error_parts();
        let mut body = String::new();
        if let Some(sqref) = sqref.filter(|sqref| !sqref.is_empty()) {
            let mut entry = String::from("<ignoredError sqref=\"");
            match push_escaped(&mut entry, sqref, attribute_entity, MAX_ELEMENT_BYTES) {
                Ok(()) => {
                    entry.push_str("\" numberStoredAsText=\"1\"/>");
                    body.push_str(&entry);
                }
                Err(_) => tracing::warn!("ignored numbers too large to write are not kept"),
            }
        }
        for other in &others {
            body.push_str(other);
        }
        self.standalone
            .retain(|element| element.name != "ignoredErrors");
        let Some(xml) =
            (!body.is_empty()).then(|| format!("<ignoredErrors>{body}</ignoredErrors>"))
        else {
            return;
        };
        let order = CARRIED
            .iter()
            .position(|(name, _)| *name == "ignoredErrors")
            .unwrap_or(0);
        self.standalone.push(Element {
            order,
            name: "ignoredErrors",
            place: Place::AfterBreaks,
            digest: digest(&xml),
            reach: ignored_errors_reach(&xml),
            xml: xml.into(),
        });
    }

    pub(crate) fn holds_validations(&self) -> bool {
        self.standalone.iter().any(|e| e.name == VALIDATIONS)
    }

    pub(crate) fn validations_lost(&self) -> bool {
        self.validations_lost
    }

    fn keep_standalone(&mut self, stays: impl Fn(&Element) -> bool) {
        let held = self.holds_validations();
        self.standalone.retain(stays);
        self.validations_lost |= held && !self.holds_validations();
    }

    fn standalone_lost_to_move_on(&self, moved: &str) -> Vec<&'static str> {
        self.standalone
            .iter()
            .filter(|element| !element.survives_move_on(moved))
            .map(|element| element.name)
            .collect()
    }

    pub(crate) fn bytes(&self) -> usize {
        self.all().map(Element::bytes).sum()
    }

    // A sheet the elements may name was renamed, deleted or moved. Returns those that change as they
    // were. Longer names can take them past the caps, whose rest for the workbook is `left`;
    // they go then, and the next save says so.
    pub(crate) fn sheet_changed(
        &mut self,
        change: SheetEdit<'_>,
        mut left: usize,
    ) -> Vec<(&'static str, Element)> {
        let mut changed = Vec::new();
        let before = self.bytes();
        if let Some(validations) = self.validations_changed(change, left) {
            changed.push((VALIDATIONS, validations));
            left = (left + before).saturating_sub(self.bytes());
        }
        let Some(renames) = change.renames() else {
            return changed;
        };
        for name in LOCATED {
            let room = left.min(MAX_ELEMENT_BYTES.saturating_sub(self.bytes()));
            let Some(element) = self.all_mut().find(|e| e.name == name) else {
                continue;
            };
            let renamed = match with_sheets_renamed_in_xml(&element.xml, &renames) {
                Ok(Some(renamed)) => renamed,
                Ok(None) => continue,
                Err(error) => {
                    // It names no sheet a reader finds, and a save into its file refuses to.
                    tracing::debug!(%error, element = name, "a renamed sheet is not followed");
                    continue;
                }
            };
            let grown = renamed.len().saturating_sub(element.xml.len());
            let previous = element.clone();
            if grown > room {
                tracing::warn!(
                    element = name,
                    "too large with the new sheet name, not kept"
                );
                self.lose(name);
            } else {
                element.xml = renamed.into();
                left -= grown;
            }
            changed.push((name, previous));
        }
        changed
    }

    fn all_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        let linked = match &mut self.linked {
            Linked::Kept { elements, .. } | Linked::WithNotes { elements, .. } => {
                elements.as_mut_slice()
            }
            Linked::TablesOnly { table_parts } => std::slice::from_mut(table_parts),
            Linked::Dropped => &mut [],
        };
        linked.iter_mut().chain(&mut self.standalone)
    }

    // With an element that points into the relationships part go all that do.
    fn lose(&mut self, name: &str) {
        let standalone = self.standalone.len();
        self.standalone.retain(|element| element.name != name);
        if self.standalone.len() == standalone {
            self.link(Linked::Dropped);
        }
    }

    fn validations_changed(&mut self, change: SheetEdit<'_>, left: usize) -> Option<Element> {
        let at = self
            .standalone
            .iter()
            .position(|e| e.name == VALIDATIONS && e.reach == Reach::Workbook)?;
        let own = self.standalone[at].xml.clone();
        let room = left.min(MAX_ELEMENT_BYTES.saturating_sub(self.bytes()));
        match data_validations::following(&own, change, own.len() + room) {
            Ok(None) => None,
            Ok(Some(xml)) => {
                let element = &mut self.standalone[at];
                let changed = Element {
                    digest: match change {
                        SheetEdit::Renamed { .. } => element.digest,
                        SheetEdit::Taken { .. } => digest(&xml),
                    },
                    xml: xml.into(),
                    ..element.clone()
                };
                Some(std::mem::replace(element, changed))
            }
            Err(_) => {
                tracing::warn!("validations too large with the new sheet name are not kept");
                self.validations_lost = true;
                Some(self.standalone.remove(at))
            }
        }
    }

    // What a copy of the sheet starts with, where `edit` renames the sheet to the copy: a
    // reference to the sheet itself reads the copy. `left` is as in `sheet_changed`.
    pub(crate) fn copied(&self, edit: SheetEdit<'_>, left: usize) -> Elements {
        let mut copy = Elements {
            standalone: self.standalone.clone(),
            validations_lost: self.validations_lost,
            ..Elements::default()
        };
        copy.standalone.retain(|e| e.name == VALIDATIONS);
        match left.checked_sub(copy.bytes()) {
            Some(left) => {
                copy.sheet_changed(edit, left);
            }
            None => {
                tracing::warn!("validations too large for a second sheet are not copied");
                copy.keep_standalone(|_| false);
            }
        }
        copy
    }

    // Only for a sheet that has the element: `None` stands for a lost one. One that was lost
    // since does not come back, but for the validations.
    pub(crate) fn exchange(&mut self, name: &str, held: Option<Element>) -> Option<Element> {
        if name == VALIDATIONS {
            return self.exchange_validations(held);
        }
        let now = self.all_mut().find(|element| element.name == name)?;
        match held {
            Some(held) => Some(std::mem::replace(now, held)),
            None => {
                self.lose(name);
                None
            }
        }
    }

    fn exchange_validations(&mut self, held: Option<Element>) -> Option<Element> {
        self.validations_lost = held.is_none();
        let at = self.standalone.iter().position(|e| e.name == VALIDATIONS);
        let now = at.map(|at| self.standalone.remove(at));
        if let Some(held) = held {
            let after = self.standalone.iter().position(|e| e.order > held.order);
            let at = after.unwrap_or(self.standalone.len());
            self.standalone.insert(at, held);
        }
        now
    }

    // What stays linked once only the tables of `rel_ids` do: them, and the notes beside them.
    fn linked_to(&self, rel_ids: &[String]) -> Linked {
        let table_parts = table_parts_element(rel_ids);
        match (&self.linked, self.movable_notes()) {
            (
                Linked::Kept {
                    elements, kinds, ..
                }
                | Linked::WithNotes { elements, kinds },
                Some(_),
            ) => Linked::WithNotes {
                elements: elements
                    .iter()
                    .filter(|element| element.name == LEGACY_DRAWING)
                    .cloned()
                    .chain(table_parts)
                    .collect(),
                kinds: kinds.clone(),
            },
            _ => table_parts.map_or(Linked::Dropped, |table_parts| Linked::TablesOnly {
                table_parts,
            }),
        }
    }

    fn relinked(&self, linked: Linked) -> Elements {
        let mut relinked = self.clone();
        relinked.link(linked);
        relinked
    }

    // `linked` is of `linked_to`, which leaves out notes beside anything but tables.
    fn link(&mut self, linked: Linked) {
        // The save after this writes the whole sheet, without what was not read of it. With
        // nothing linked before nothing changes, and a save may still copy it from the file.
        if self.linked != Linked::Dropped {
            self.notes_unread = false;
            self.links_unread = false;
        }
        if !matches!(linked, Linked::WithNotes { .. })
            && !self.notes.as_ref().is_some_and(Notes::is_new)
        {
            self.notes = None;
        }
        self.linked = linked;
    }

    fn snapshot_without_display(&self) -> Elements {
        let mut snapshot = self.clone();
        snapshot.display_notes = None;
        snapshot
    }

    pub(crate) fn clear_display_notes(&mut self) {
        self.display_notes = None;
    }

    pub(crate) fn take_display_notes(&mut self) -> Option<Arc<[CellNote]>> {
        self.display_notes.take()
    }

    pub(crate) fn set_display_notes(&mut self, notes: Option<Arc<[CellNote]>>) {
        self.display_notes = notes;
    }

    pub(crate) fn replace_display_notes(
        &mut self,
        notes: Option<Arc<[CellNote]>>,
    ) -> Option<Arc<[CellNote]>> {
        std::mem::replace(&mut self.display_notes, notes)
    }

    // What a save may write into a file that holds `remains` of the sheet.
    pub(crate) fn left_in(&self, remains: Remains) -> Elements {
        let new_notes = || {
            self.notes
                .as_ref()
                .filter(|notes| notes.is_new() && !notes.is_empty())
                .cloned()
        };
        let whole_notes = || {
            self.notes
                .as_ref()
                .filter(|notes| notes.can_write_whole() && !notes.is_empty())
                .cloned()
        };
        match remains {
            Remains::All => self.snapshot_without_display(),
            Remains::TablesOnly => Elements {
                linked: match &self.linked {
                    Linked::TablesOnly { table_parts } => Linked::TablesOnly {
                        table_parts: table_parts.clone(),
                    },
                    Linked::Kept { elements, .. } | Linked::WithNotes { elements, .. } => elements
                        .iter()
                        .find(|element| element.name == TABLE_PARTS)
                        .cloned()
                        .map_or(Linked::Dropped, |table_parts| Linked::TablesOnly {
                            table_parts,
                        }),
                    Linked::Dropped => Linked::Dropped,
                },
                standalone: self.standalone.clone(),
                notes: new_notes(),
                display_notes: None,
                notes_unread: false,
                links_unread: false,
                validations_lost: self.validations_lost,
            },
            Remains::Relinked => Elements {
                notes: whole_notes(),
                ..self.left_in(Remains::TablesOnly)
            },
            Remains::NotesOnly => {
                let mut kept = self.relinked(self.linked_to(&[]));
                kept.display_notes = None;
                kept
            }
            Remains::NotesAndTables => {
                let mut kept = self.relinked(self.linked_to(&self.table_part_rel_ids()));
                kept.display_notes = None;
                kept
            }
            // The notes an undo brought back go into parts of their own.
            Remains::Unlinked | Remains::Unmatched => Elements {
                linked: Linked::Dropped,
                standalone: self.standalone.clone(),
                notes: whole_notes(),
                display_notes: None,
                notes_unread: false,
                links_unread: false,
                validations_lost: self.validations_lost,
            },
            // Zenkai keeps these in step with the model, so a whole save writes them too.
            Remains::Nothing => Elements {
                linked: Linked::Dropped,
                standalone: self
                    .standalone
                    .iter()
                    .filter(|element| WRITTEN_WHOLE.contains(&element.name))
                    .cloned()
                    .collect(),
                notes: whole_notes(),
                display_notes: None,
                notes_unread: false,
                links_unread: false,
                validations_lost: self.validations_lost,
            },
            Remains::TablesAlone => Elements {
                linked: self.left_in(Remains::TablesOnly).linked,
                ..self.left_in(Remains::Nothing)
            },
        }
    }

    // Restricts the <tableParts> of a pruned relationships part to the IDs still present on disk.
    pub(crate) fn with_allowed_table_rels(&self, allowed: &BTreeSet<String>) -> (Elements, bool) {
        match &self.linked {
            Linked::TablesOnly { .. } | Linked::WithNotes { .. } => {}
            Linked::Kept { .. } | Linked::Dropped => return (self.clone(), false),
        }
        let existing = self.table_part_rel_ids();
        let kept: Vec<String> = existing
            .iter()
            .filter(|id| allowed.contains(*id))
            .cloned()
            .collect();
        if kept.len() == existing.len() {
            return (self.clone(), false);
        }
        let mut left = self.relinked(self.linked_to(&kept));
        // Notes that are not linked beside the tables are written on their own.
        if matches!(self.linked, Linked::TablesOnly { .. }) {
            left.notes = self.notes.clone();
        }
        (left, true)
    }

    // The file's relationships for this sheet point at `links`, as the package was read.
    pub fn links_read(&mut self, links: &SheetLinks) {
        let (
            Linked::Kept {
                elements, pointed, ..
            },
            SheetLinks::Known(links),
        ) = (&mut self.linked, links)
        else {
            return;
        };
        // An element pointing into relationships that hold nothing points into a part
        // other than the one read.
        if links.is_empty() && !elements.is_empty() {
            return;
        }
        if links.iter().all(|link| names_own_sheet_only(*link)) {
            *pointed = Pointed::OwnSheet;
        } else if links
            .iter()
            .all(|link| names_own_sheet_only(*link) || *link == SheetLink::Table)
        {
            *pointed = Pointed::OwnSheetAndTables;
        }
    }

    // `ids` are those that lead to printer settings the file holds.
    pub(crate) fn printer_settings_read(&mut self, ids: &BTreeSet<String>) {
        let Linked::Kept { printer, .. } = &mut self.linked else {
            return;
        };
        let PrinterLink::Unchecked(id) = printer else {
            return;
        };
        if !ids.contains(&**id) {
            tracing::debug!("a page setup points at no printer settings of the file");
            return;
        }
        let mut attribute = String::from(" r:id=\"");
        if push_escaped(&mut attribute, id, attribute_entity, MAX_ELEMENT_BYTES).is_ok() {
            attribute.push('"');
            *printer = PrinterLink::PrinterSettings {
                attribute: attribute.into(),
            };
        }
    }

    // What the relationships may point at, as the first save that leaves them out tells it.
    // `Carried` follows the tables on their own, and the page setup tells its printer settings.
    pub(crate) fn linked_kinds_read(&mut self, held: &BTreeSet<Unsupported>) {
        if let Linked::Kept { kinds, .. } = &mut self.linked {
            kinds.extend(held.iter().copied().filter(|kind| {
                !matches!(kind, Unsupported::Tables | Unsupported::PrinterSettings)
            }));
        }
    }

    fn linked_has_comments(&self) -> bool {
        match &self.linked {
            Linked::Kept { kinds, .. } | Linked::WithNotes { kinds, .. } => {
                kinds.contains(&Unsupported::Comments)
            }
            Linked::TablesOnly { .. } | Linked::Dropped => false,
        }
    }

    // The note parts the relationships point at, as the package was read.
    pub fn notes_read(&mut self, notes: &SheetNotes) {
        self.notes = match notes {
            SheetNotes::Read(parts) => self.shown_notes(parts),
            SheetNotes::Absent | SheetNotes::Unread => None,
        };
        self.notes_unread =
            self.notes.is_none() && (*notes != SheetNotes::Absent || self.linked_has_comments());
    }

    // For workbooks whose saves write whole: shows readable notes without refusing sorts.
    pub(crate) fn notes_read_if_understood(&mut self, notes: &SheetNotes) {
        match notes {
            SheetNotes::Read(parts) => match self.shown_notes(parts) {
                Some(read) => {
                    let shown = read.shown();
                    self.display_notes = (!shown.is_empty()).then_some(shown);
                    self.notes_unread = false;
                }
                None => {
                    self.display_notes = None;
                    self.notes_unread = true;
                }
            },
            SheetNotes::Absent => {
                self.display_notes = None;
                self.notes_unread = false;
            }
            SheetNotes::Unread => {
                self.display_notes = None;
                self.notes_unread = true;
            }
        }
    }

    pub(crate) fn mark_notes_unread(&mut self) {
        self.notes_unread = true;
    }

    pub(crate) fn notes_state(&self) -> NotesState {
        if self.notes_unread {
            NotesState::Unreadable
        } else if self.notes.as_ref().is_some_and(|notes| !notes.is_empty())
            || self
                .display_notes
                .as_deref()
                .is_some_and(|shown| !shown.is_empty())
        {
            NotesState::Readable
        } else {
            NotesState::None
        }
    }

    // Returns the elements or display notes as they were before the deletion, only when at
    // least one note was deleted.
    pub(crate) fn delete_notes(
        &mut self,
        areas: &[Range],
        merges: &[Range],
        skipped: Option<&HashSet<u32>>,
    ) -> Result<(NotesDeleted, Option<Elements>, ShownBefore), EngineError> {
        if self.notes_unread {
            return Err(EngineError::NotesUnreadable);
        }
        if let Some(notes) = &self.notes {
            let (outcome, next) = delete_shown(notes.shown_slice(), areas, merges, skipped);
            let Some(next) = next else {
                return Ok((outcome, None, None));
            };
            let before = self.snapshot_without_display();
            if let Some(notes) = &mut self.notes {
                notes.apply_deleted(&outcome.deleted, next);
            }
            return Ok((outcome, Some(before), None));
        }
        if let Some(shown) = self.display_notes.as_deref() {
            let (outcome, next) = delete_shown(shown, areas, merges, skipped);
            let taken = next.map(|next| {
                let replacement = (!next.is_empty()).then_some(next);
                std::mem::replace(&mut self.display_notes, replacement)
            });
            return Ok((outcome, None, taken));
        }
        Ok((NotesDeleted::default(), None, None))
    }

    pub(crate) fn saves_notes(&self) -> bool {
        self.notes.is_some()
    }

    pub(crate) fn set_note_text(
        &mut self,
        at: CellPos,
        text: &str,
    ) -> Result<(NoteEdit, Option<Elements>), EngineError> {
        if self.notes_unread {
            return Err(EngineError::NotesUnreadable);
        }
        let Some(notes) = &self.notes else {
            return Err(EngineError::NotesNotSaved);
        };
        let author_utf16 = notes.author_utf16_at(at);
        let (edit, next) = edit_shown(notes.shown_slice(), at, text, author_utf16)?;
        let Some(next) = next else {
            return Ok((edit, None));
        };
        let before = self.snapshot_without_display();
        if let Some(notes) = &mut self.notes {
            notes.apply_edited(at, next);
        }
        Ok((edit, Some(before)))
    }

    pub(crate) fn takes_new_notes(&self) -> Result<(), EngineError> {
        if self.notes_unread {
            return Err(EngineError::NotesUnreadable);
        }
        if self.display_notes.is_some() {
            return Err(EngineError::NotesNotSaved);
        }
        if self.notes.is_none() && self.has_legacy_drawing() {
            return Err(EngineError::NotesBesideControls);
        }
        Ok(())
    }

    pub(crate) fn add_note(
        &mut self,
        at: CellPos,
        author: Option<&str>,
        text: &str,
    ) -> Result<Elements, EngineError> {
        self.takes_new_notes()?;
        if let Some(notes) = &self.notes
            && notes.has_note_at(at)
        {
            return Err(EngineError::NoteExists);
        }
        if text.is_empty() {
            return Err(EngineError::Rejected("a note cannot be empty".to_string()));
        }
        let before = self.snapshot_without_display();
        self.notes
            .get_or_insert_with(Notes::new_empty)
            .add(at, author, text)?;
        Ok(before)
    }

    pub(crate) fn with_legacy_drawing(&mut self, rel_id: &str) {
        if self.has_legacy_drawing() {
            return;
        }
        let Some(order) = CARRIED.iter().position(|(name, _)| *name == LEGACY_DRAWING) else {
            return;
        };
        let mut xml = String::from("<legacyDrawing r:id=\"");
        if push_escaped(&mut xml, rel_id, attribute_entity, MAX_ELEMENT_BYTES).is_err() {
            return;
        }
        xml.push_str("\"/>");
        self.standalone.push(Element {
            order,
            name: LEGACY_DRAWING,
            place: Place::AfterBreaks,
            digest: digest(&xml),
            reach: Reach::SHEET,
            xml: xml.into(),
        });
    }

    pub(crate) fn has_legacy_drawing(&self) -> bool {
        self.all().any(|element| element.name == LEGACY_DRAWING)
    }

    pub(crate) fn cell_notes(&self) -> Arc<[CellNote]> {
        if let Some(notes) = &self.notes {
            notes.shown()
        } else if let Some(shown) = &self.display_notes {
            Arc::clone(shown)
        } else {
            empty_notes()
        }
    }

    pub(crate) fn shift_display_notes(&mut self, op: LineOp) -> ShownBefore {
        let shifted = shift_shown(self.display_notes.as_deref()?, op)?;
        let next = (!shifted.is_empty()).then_some(shifted);
        Some(std::mem::replace(&mut self.display_notes, next))
    }

    // None unless the sheet's legacyDrawing shows them and its tableParts lists the tables
    // beside them: a table the relationships hold is loaded too, and only listed tables shift
    // with a move.
    fn shown_notes(&self, parts: &NoteParts) -> Option<Notes> {
        let Linked::Kept { elements, .. } = &self.linked else {
            return None;
        };
        let named_by = |name: &str| {
            let element = elements.iter().find(|e| e.name == name)?;
            relationship_id(&element.xml)
        };
        let shown_by = named_by(LEGACY_DRAWING)?;
        let (drawing, other) = match &parts.other_drawing {
            Some(other) if other.id == shown_by => (other, Some(&parts.drawing)),
            other => (&parts.drawing, other.as_ref()),
        };
        // A second one that is not the page header's may show the notes too.
        let other_is_known =
            other.is_none_or(|other| named_by(HEADER_DRAWING).as_ref() == Some(&other.id));
        if drawing.id != shown_by
            || !other_is_known
            || !same_ids(&self.table_part_rel_ids(), &parts.table_ids)
        {
            return None;
        }
        let alone = elements
            .iter()
            .all(|e| [LEGACY_DRAWING, TABLE_PARTS].contains(&e.name));
        let mut notes = Notes::read(parts, &drawing.part)?;
        if !alone {
            notes.beside = BesideNotes::Others;
        }
        Some(notes)
    }

    pub(crate) fn notes(&self) -> Option<&Notes> {
        self.notes.as_ref()
    }

    pub(crate) fn notes_shown(&self) -> NotesShown<'_> {
        if self.notes_unread {
            return NotesShown::NotAll;
        }
        let shown = self.cell_notes();
        if shown.iter().any(|note| note.kind != NoteKind::Note) {
            return NotesShown::NotAll;
        }
        match &self.notes {
            Some(notes) if notes.is_new() && notes.is_empty() => NotesShown::NoNotes,
            Some(notes) => NotesShown::Plain {
                drawing: notes.drawing_of_notes_alone(),
            },
            None if shown.is_empty() => NotesShown::NoNotes,
            // Read from a file whose notes a save drops.
            None => NotesShown::NotAll,
        }
    }

    // Those an inserted or deleted row or column takes along: anything but tables beside them
    // would be left wrong, so its relationships go, and the notes with them.
    fn movable_notes(&self) -> Option<&Notes> {
        self.notes
            .as_ref()
            .filter(|notes| !notes.is_new() && notes.beside == BesideNotes::AtMostTables)
    }

    // Whether a move on the sheet leaves right all the relationships point at, once the notes
    // and the tables went with their cells.
    fn linked_follows_a_move(&self) -> bool {
        self.movable_notes().is_some() || self.linked.is_printer_settings_beside_tables()
    }

    fn links(&self) -> Option<&Element> {
        self.all()
            .find(|element| element.name == HYPERLINKS && !element.xml.is_empty())
    }

    pub(crate) fn links_unread(&self) -> bool {
        self.links_unread
    }

    // Whether the sheet has anything on its cells that goes with them.
    pub(crate) fn may_follow_rows(&self) -> bool {
        self.notes.is_some()
            || self.display_notes.is_some()
            || self.notes_unread
            || self.links_unread
            || self.links().is_some()
    }

    // What follows `moves`; None when nothing here is on a row that moves. Refused while
    // something would be left beside another row, which may be anything not read: nothing tells
    // which cells that is on.
    pub(crate) fn following_rows(
        &self,
        moves: &RowMoves,
        copied: CopiedAround,
    ) -> Result<Option<Followed>, EngineError> {
        if moves.is_empty() {
            return Ok(None);
        }
        if self.notes_unread && copied.notes {
            return Err(EngineError::NotesCannotMove);
        }
        if self.links_unread && copied.links {
            return Err(EngineError::LinksCannotMove);
        }
        let followed = Followed {
            notes: self
                .notes
                .as_ref()
                .and_then(|notes| notes.with_rows_moved(moves)),
            display_notes: self
                .display_notes
                .as_deref()
                .and_then(|shown| reorder_shown(shown, moves)),
            links: match self.links() {
                Some(links) => links_moved(links, moves)?,
                None => None,
            },
        };
        let moved = followed.notes.is_some()
            || followed.display_notes.is_some()
            || followed.links.is_some();
        Ok(moved.then_some(followed))
    }

    // Returns the elements and display notes as they were, each only when it changed.
    pub(crate) fn follow_rows(&mut self, followed: Followed) -> (Option<Elements>, ShownBefore) {
        let elements = (followed.notes.is_some() || followed.links.is_some())
            .then(|| self.snapshot_without_display());
        if let Some(notes) = followed.notes {
            self.notes = Some(notes);
        }
        if let Some(links) = followed.links
            && let Some(own) = self.all_mut().find(|element| element.name == HYPERLINKS)
        {
            *own = links;
        }
        let display_notes = followed.display_notes.map(|shown| {
            let next = (!shown.is_empty()).then_some(shown);
            std::mem::replace(&mut self.display_notes, next)
        });
        (elements, display_notes)
    }

    // Rows or columns were inserted or deleted on this sheet. The parts the relationships
    // point at (drawing anchors, table ranges, pivot locations) name rows and columns Zenkai
    // cannot shift, so they all go, unless they are notes alone, which move with their
    // cells. The ignored numbers go too, out of what an undo brings back: `IgnoredNumbers`
    // moves them, both ways, and the caller writes them again.
    pub fn moved(&mut self, op: LineOp) -> Option<Elements> {
        let notes = match self.all().any(|element| element.name == TABLE_PARTS) {
            true => NotesOnMove::Drop,
            false => NotesOnMove::Shift,
        };
        self.moved_carrying_notes(op, notes)
    }

    fn moved_carrying_notes(&mut self, op: LineOp, notes: NotesOnMove) -> Option<Elements> {
        let axis = match op.axis {
            LineAxis::Row => Axis::Rows,
            LineAxis::Column => Axis::Columns,
        };
        // 1-based, the first row or column that moved.
        let from = op.at.saturating_add(1);
        self.set_number_text_ignores(None);
        let mut changed = self.linked != Linked::Dropped
            || self
                .standalone
                .iter()
                .any(|e| !e.reach.survives(axis, from));
        let needs_snapshot = changed || self.notes.as_ref().is_some_and(Notes::is_new);
        let before = needs_snapshot.then(|| self.snapshot_without_display());
        if self.linked_follows_a_move() && notes == NotesOnMove::Shift {
            if let Some(notes) = &mut self.notes {
                notes.shift(op);
            }
        } else {
            self.link(Linked::Dropped);
            if let Some(new_notes) = self.notes.as_mut().filter(|notes| notes.is_new()) {
                changed |= new_notes.shift(op);
            }
        }
        self.keep_standalone(|e| e.reach.survives(axis, from));
        changed.then_some(before).flatten()
    }

    // Same as `moved`, except that the tables named by `rel_ids` shifted cleanly and stay
    // linked while every other linked element on the sheet is dropped, but for notes beside
    // the tables, which move with their cells. They and printer settings keep the
    // relationships whole while every table the sheet points at shifted.
    pub(crate) fn moved_keeping_tables(
        &mut self,
        op: LineOp,
        rel_ids: &[String],
    ) -> Option<Elements> {
        if self.linked_follows_a_move() && same_ids(rel_ids, &self.table_part_rel_ids()) {
            return self.moved_carrying_notes(op, NotesOnMove::Shift);
        }
        let next_linked = self.linked_to(rel_ids);
        if next_linked == Linked::Dropped || self.linked == Linked::Dropped {
            return self.moved(op);
        }
        let axis = match op.axis {
            LineAxis::Row => Axis::Rows,
            LineAxis::Column => Axis::Columns,
        };
        // 1-based, the first row or column that moved.
        let from = op.at.saturating_add(1);
        self.set_number_text_ignores(None);
        let mut changed = self.linked != next_linked
            || self
                .standalone
                .iter()
                .any(|e| !e.reach.survives(axis, from));
        let needs_snapshot = changed || self.notes.is_some();
        let before = needs_snapshot.then(|| self.snapshot_without_display());
        self.link(next_linked);
        if let Some(notes) = &mut self.notes {
            changed |= notes.shift(op);
        }
        self.keep_standalone(|e| e.reach.survives(axis, from));
        changed.then_some(before).flatten()
    }

    // Rows or columns were inserted or deleted on `moved`, another sheet. Unless the parts the
    // relationships point at are known to name only this sheet's cells, they may name
    // cells there (chart series, table formulas, pivot tables), so they all go.
    pub fn moved_elsewhere(&mut self, moved: &str) -> Option<Elements> {
        let linked_stays = self.linked.survives_move_on(moved);
        let lost = self.standalone_lost_to_move_on(moved);
        let changed = !linked_stays || !lost.is_empty();
        let before = changed.then(|| self.snapshot_without_display());
        if !linked_stays {
            self.link(Linked::Dropped);
        }
        self.keep_standalone(|e| !lost.contains(&e.name));
        before
    }

    // Same as `moved_elsewhere`, when this sheet's tables were updated by the carried layer.
    pub(crate) fn moved_elsewhere_with_tables(
        &mut self,
        moved: &str,
        all_survived: bool,
        rel_ids: &[String],
    ) -> Option<Elements> {
        if self.linked == Linked::Dropped || (rel_ids.is_empty() && self.movable_notes().is_none())
        {
            return self.moved_elsewhere(moved);
        }
        let linked_stays = all_survived
            && match &self.linked {
                Linked::Kept {
                    elements, pointed, ..
                } => {
                    *pointed != Pointed::AnySheet
                        && elements.iter().all(|e| e.survives_move_on(moved))
                }
                Linked::TablesOnly { .. } | Linked::WithNotes { .. } | Linked::Dropped => true,
            };
        let next_linked = (!linked_stays).then(|| self.linked_to(rel_ids));
        let lost = self.standalone_lost_to_move_on(moved);
        let changed = next_linked.is_some() || !lost.is_empty();
        let before = changed.then(|| self.snapshot_without_display());
        if let Some(next_linked) = next_linked {
            self.link(next_linked);
        }
        self.keep_standalone(|e| !lost.contains(&e.name));
        before
    }
}

// The links on the cells they moved to; None when none moved.
fn links_moved(links: &Element, moves: &RowMoves) -> Result<Option<Element>, EngineError> {
    let head = format!(r#"<worksheet xmlns="{MAIN}" xmlns:r="{RELATIONSHIPS}">"#);
    let tail = "</worksheet>";
    let declared = format!("{head}{}{tail}", links.xml);
    let document =
        roxmltree::Document::parse(&declared).map_err(|_| EngineError::LinksCannotMove)?;
    let list = document
        .root_element()
        .children()
        .find(Node::is_element)
        .ok_or(EngineError::LinksCannotMove)?;
    let mut edits = Vec::new();
    let mut left = 0usize;
    for link in list.children().filter(Node::is_element) {
        let range = link
            .attribute("ref")
            .and_then(Range::parse_a1)
            .ok_or(EngineError::LinksCannotMove)?;
        match moves.range(range) {
            Landing::Split => return Err(EngineError::LinkWouldSplit(range)),
            Landing::Removed => edits.push((link.range(), String::new())),
            Landing::On(landed) => {
                left += 1;
                if landed != range {
                    let place = ref_value(&declared, link).ok_or(EngineError::LinksCannotMove)?;
                    edits.push((place, landed.to_string()));
                }
            }
        }
    }
    if edits.is_empty() {
        return Ok(None);
    }
    // With its last link the element would be invalid. It stays without text, as a sheet that
    // lost the element itself would be reported to have lost its links.
    let xml = match left {
        0 => String::new(),
        _ => {
            let moved = spliced(&declared, edits);
            moved[head.len()..moved.len() - tail.len()].to_string()
        }
    };
    Ok(Some(Element {
        digest: digest(&xml),
        reach: match left {
            0 => Reach::NONE,
            _ => written_reach(&xml),
        },
        xml: xml.into(),
        ..links.clone()
    }))
}

// Until `linked_kinds_read` tells what the relationships point at, these elements alone do.
fn drawn_kinds(linked: &[Element]) -> BTreeSet<Unsupported> {
    linked
        .iter()
        .filter(|element| matches!(element.name, "drawing" | "drawingHF" | "picture"))
        .map(|_| Unsupported::Images)
        .collect()
}

fn same_ids(some: &[String], others: &[String]) -> bool {
    some.iter().collect::<BTreeSet<_>>() == others.iter().collect::<BTreeSet<_>>()
}

fn table_parts_element(rel_ids: &[String]) -> Option<Element> {
    if rel_ids.is_empty() {
        return None;
    }
    let mut xml = format!("<tableParts count=\"{}\">", rel_ids.len());
    for id in rel_ids {
        xml.push_str("<tablePart r:id=\"");
        push_escaped(&mut xml, id, attribute_entity, MAX_ELEMENT_BYTES).ok()?;
        xml.push_str("\"/>");
    }
    xml.push_str("</tableParts>");
    let order = CARRIED.iter().position(|(name, _)| *name == TABLE_PARTS)?;
    Some(Element {
        order,
        name: TABLE_PARTS,
        place: Place::AfterBreaks,
        digest: digest(&xml),
        reach: Reach::SHEET,
        xml: xml.into(),
    })
}

// The element holding what goes after the rules: the sheet, except in a part that Zenkai 0.1.4
// or older saved, which wrote it all inside the rule of the first data bar.
pub(crate) fn holder_after_rules<'a, 'input>(sheet: Node<'a, 'input>) -> Node<'a, 'input> {
    let goes_after_rules = |name: &str| {
        PRINT_SETTINGS.contains(&name)
            || CARRIED.iter().any(|(carried, place)| {
                *carried == name && matches!(place, Place::BeforePrint | Place::AfterBreaks)
            })
    };
    let holds_some = |node: &Node| {
        node.children()
            .any(|n| n.is_element() && in_main(n) && goes_after_rules(n.tag_name().name()))
    };
    if holds_some(&sheet) {
        return sheet;
    }
    sheet
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "conditionalFormatting")
        .flat_map(|formatting| formatting.children())
        .find(holds_some)
        .unwrap_or(sheet)
}

pub(crate) fn in_main(node: Node) -> bool {
    node.tag_name().namespace() == Some(MAIN)
}

// The relationship id an element rebuilt by `rebuild` points at.
fn relationship_id(xml: &str) -> Option<String> {
    let declared =
        format!(r#"<worksheet xmlns="{MAIN}" xmlns:r="{RELATIONSHIPS}">{xml}</worksheet>"#);
    let document = roxmltree::Document::parse(&declared).ok()?;
    let element = document.root_element().children().find(Node::is_element)?;
    element.attribute((RELATIONSHIPS, "id")).map(str::to_string)
}

fn ignored_errors_reach(xml: &str) -> Reach {
    let mut reach = Reach::NONE;
    let Ok(document) = roxmltree::Document::parse(xml) else {
        return Reach::SHEET;
    };
    for child in document
        .root_element()
        .children()
        .filter(|node| node.is_element() && !is_number_rule(*node))
    {
        if let Some(sqref) = child.attribute("sqref") {
            reach = reach.including(sqref);
        }
    }
    reach
}

fn is_number_rule(rule: Node) -> bool {
    rule.attribute("numberStoredAsText") == Some("1")
        && !has_content(rule)
        && rule.attributes().all(|held| {
            held.namespace().is_none() && matches!(held.name(), "sqref" | "numberStoredAsText")
        })
}

// The names of the elements in the sheet's own extension list.
fn extended_names<'a>(sheet: Node<'a, '_>) -> Vec<&'a str> {
    sheet
        .children()
        .filter(|n| n.is_element() && in_main(*n) && n.tag_name().name() == "extLst")
        .flat_map(|list| list.descendants())
        .filter(Node::is_element)
        .map(|n| n.tag_name().name())
        .collect()
}

pub(crate) fn points_into_relationships(node: Node) -> bool {
    node.descendants().any(|n| {
        n.attributes().any(|a| {
            a.namespace()
                .is_some_and(|ns| ns.ends_with("/relationships"))
        })
    })
}

fn written_reach(xml: &str) -> Reach {
    let declared =
        format!(r#"<worksheet xmlns="{MAIN}" xmlns:r="{RELATIONSHIPS}">{xml}</worksheet>"#);
    match roxmltree::Document::parse(&declared) {
        Ok(document) => reach(document.root_element()),
        Err(_) => Reach::Workbook,
    }
}

fn reach(node: Node) -> Reach {
    let mut reach = Reach::NONE;
    for n in node.descendants().filter(|n| n.is_element() && in_main(*n)) {
        if let Some(named) = named_cells(n) {
            reach = reach.and(match is_plain_range(named) {
                true => Reach::SHEET,
                false => Reach::Workbook,
            });
        }
        for ranges in ["ref", "sqref"].into_iter().filter_map(|a| n.attribute(a)) {
            reach = reach.including(ranges);
        }
    }
    reach
}

// The formula or link location of an element, unless it names no cell.
fn named_cells<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    match node.tag_name().name() {
        "formula" | "formula1" | "formula2" => {
            Some(node.text().unwrap_or_default()).filter(|text| !is_literal(text))
        }
        "hyperlink" => node
            .attribute("location")
            .filter(|location| !location.is_empty()),
        _ => None,
    }
}

// Whether each formula and link location of an element names cells of its own sheet or of one
// that is not `sheet`.
fn names_no_cell_of(xml: &str, sheet: &str) -> bool {
    let declared =
        format!(r#"<worksheet xmlns="{MAIN}" xmlns:r="{RELATIONSHIPS}">{xml}</worksheet>"#);
    let Ok(document) = roxmltree::Document::parse(&declared) else {
        return false;
    };
    let own_or_other = |named: &str| {
        is_plain_range(named)
            || sheet_named(named).is_some_and(|name| name.to_uppercase() != sheet.to_uppercase())
    };
    document
        .descendants()
        .filter(|n| n.is_element() && in_main(*n))
        .filter_map(named_cells)
        .all(own_or_other)
}

// The sheet of a reference such as `Lists!$A$1:$A$5`. None for anything else, such as a formula
// that starts with a name, another workbook or a range of sheets.
fn sheet_named(text: &str) -> Option<String> {
    let text = text.trim_ascii();
    let text = text.strip_prefix('=').unwrap_or(text);
    // The rename of a sheet does not reach a name after such a space.
    if text.starts_with(char::is_whitespace) {
        return None;
    }
    let GoToTarget::Cells {
        sheet: Some(sheet), ..
    } = parse_go_to(text)?
    else {
        return None;
    };
    let is_one = match text.starts_with('\'') {
        true => !sheet.contains([':', '[', ']']),
        false => sheet
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.')),
    };
    is_one.then_some(sheet)
}

// Only a plain cell or range is known to name cells of its own sheet alone; a defined
// name, a table column or a function may name cells on any sheet.
fn is_plain_range(text: &str) -> bool {
    let text = text.trim();
    let range = text.strip_prefix('=').unwrap_or(text);
    range.split(':').count() <= 2 && range.split(':').all(|cell| cell_position(cell).is_some())
}

// A number or a quoted text names no cell.
fn is_literal(formula: &str) -> bool {
    let formula = formula.trim();
    if formula.parse::<f64>().is_ok_and(f64::is_finite) {
        return true;
    }
    formula.len() >= 2
        && formula.starts_with('"')
        && formula.ends_with('"')
        && !formula[1..formula.len() - 1]
            .replace("\"\"", "")
            .contains('"')
}

// The 1-based row and column of a cell reference such as "B7" or "$B$7".
pub(crate) fn cell_position(reference: &str) -> Option<(u32, u32)> {
    let plain: String = reference.chars().filter(|c| *c != '$').collect();
    let split = plain.find(|c: char| !c.is_ascii_alphabetic())?;
    let (letters, digits) = plain.split_at(split);
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    let column = letters.bytes().fold(0u32, |column, letter| {
        column * 26 + u32::from(letter.to_ascii_uppercase() - b'A') + 1
    });
    let row = digits.parse::<u32>().ok()?;
    ((1..=MAX_ROW).contains(&row) && (1..=MAX_COLUMN).contains(&column)).then_some((row, column))
}

pub(crate) fn text_entity(c: char) -> Option<&'static str> {
    match c {
        '&' => Some("&amp;"),
        '<' => Some("&lt;"),
        '>' => Some("&gt;"),
        '\r' => Some("&#13;"),
        _ => None,
    }
}

pub(crate) fn attribute_entity(c: char) -> Option<&'static str> {
    match c {
        '"' => Some("&quot;"),
        '\t' => Some("&#9;"),
        '\n' => Some("&#10;"),
        c => text_entity(c),
    }
}

pub(crate) enum Unbuildable {
    // An element of another namespace outside an extension list, or a relationship
    // attribute of another namespace: written back, it would not mean the same.
    Foreign,
    // Rebuilt, it would pass the bytes the sheet has left.
    TooLarge,
}

// Checked per character: one character escapes to up to six bytes, so a check after the
// whole text could build six times the limit.
pub(crate) fn push_escaped(
    out: &mut String,
    text: &str,
    entity: fn(char) -> Option<&'static str>,
    limit: usize,
) -> Result<(), Unbuildable> {
    for c in text.chars() {
        match entity(c) {
            Some(escaped) => out.push_str(escaped),
            None => out.push(c),
        }
        if out.len() > limit {
            return Err(Unbuildable::TooLarge);
        }
    }
    Ok(())
}

fn has_content(node: Node) -> bool {
    node.children().any(|n| n.is_element() || n.is_text())
}

enum Visit<'a, 'input> {
    Open(Node<'a, 'input>),
    Close(Node<'a, 'input>),
}

// A mixed ignored-error rule with numberStoredAsText removed: a rule with no other
// flag says nothing, so it goes; anything rebuild cannot express stays whole.
fn without_number_flag(node: Node) -> Option<String> {
    if has_content(node) || node.attributes().any(|held| held.namespace().is_some()) {
        return rebuild(node, MAX_ELEMENT_BYTES).ok();
    }
    let mut xml = String::from("<ignoredError");
    let mut kept = false;
    for held in node.attributes() {
        if held.name() == "numberStoredAsText" {
            continue;
        }
        xml.push(' ');
        xml.push_str(held.name());
        xml.push_str("=\"");
        if push_escaped(&mut xml, held.value(), attribute_entity, MAX_ELEMENT_BYTES).is_err() {
            return None;
        }
        xml.push('"');
        kept = kept || held.name() != "sqref";
    }
    if !kept {
        return None;
    }
    xml.push_str("/>");
    Some(xml)
}

// Walks the tree with its own stack instead of recursion, however deep the file nests it,
// and stops once the text passes `limit`.
pub(crate) fn rebuild(node: Node, limit: usize) -> Result<String, Unbuildable> {
    let mut xml = String::new();
    let mut pending = vec![Visit::Open(node)];
    while let Some(visit) = pending.pop() {
        match visit {
            Visit::Open(n) if n.is_text() => {
                push_escaped(&mut xml, n.text().unwrap_or_default(), text_entity, limit)?;
            }
            Visit::Open(n) if n.is_element() => {
                if !in_main(n) {
                    return Err(Unbuildable::Foreign);
                }
                let name = n.tag_name().name();
                if name == "extLst" {
                    continue;
                }
                xml.push('<');
                xml.push_str(name);
                for attribute in n.attributes() {
                    let prefix = match attribute.namespace() {
                        None => "",
                        Some(RELATIONSHIPS) => "r:",
                        Some(XML) => "xml:",
                        Some(other) if other.ends_with("/relationships") => {
                            return Err(Unbuildable::Foreign);
                        }
                        Some(_) => continue,
                    };
                    xml.push(' ');
                    xml.push_str(prefix);
                    xml.push_str(attribute.name());
                    xml.push_str("=\"");
                    push_escaped(&mut xml, attribute.value(), attribute_entity, limit)?;
                    xml.push('"');
                }
                if has_content(n) {
                    xml.push('>');
                    pending.push(Visit::Close(n));
                    let mut child = n.last_child();
                    while let Some(next) = child {
                        pending.push(Visit::Open(next));
                        child = next.prev_sibling();
                    }
                } else {
                    xml.push_str("/>");
                }
            }
            Visit::Open(_) => {}
            Visit::Close(n) => {
                xml.push_str("</");
                xml.push_str(n.tag_name().name());
                xml.push('>');
            }
        }
        if xml.len() > limit {
            return Err(Unbuildable::TooLarge);
        }
    }
    Ok(xml)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::sync::Arc;

    use zenkai_types::{LineAxis, LineChange, LineOp, Range};
    use zenkai_xlsx_reader::{
        BesideNotes, NotePart, NoteParts, SheetLink, SheetLinks, SheetNotes, VmlDrawing,
    };

    use super::{
        CopiedAround, ElementBudget, Elements, MAX_ELEMENT_BYTES, MAX_WORKBOOK_ELEMENT_BYTES,
        Place, Relationships, Unbuildable, attribute_entity, cell_position, is_literal,
        push_escaped, sheet_named,
    };
    use crate::data_validations::{
        ChangedElement, SheetChange, SheetChangeHistory, SheetEdit, VALIDATIONS,
    };
    use crate::error::EngineError;
    use crate::file::Unsupported;
    use crate::model::HistoryStep;
    use crate::row_moves::RowMoves;
    use crate::saved::Remains;

    const ROOT: &str = concat!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" "#,
        r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
        r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" "#,
        r#"xmlns:xr="http://schemas.microsoft.com/office/spreadsheetml/2014/revision" "#,
        r#"mc:Ignorable="xr">"#
    );

    // `from` is the 1-based first row or column that moves.
    fn rows_from(from: u32) -> LineOp {
        LineOp {
            axis: LineAxis::Row,
            change: LineChange::Insert,
            at: from - 1,
            count: 1,
        }
    }

    fn columns_from(from: u32) -> LineOp {
        LineOp {
            axis: LineAxis::Column,
            ..rows_from(from)
        }
    }

    fn parsed(sheet: &str) -> Elements {
        let document = roxmltree::Document::parse(sheet).unwrap();
        let sheet = document.root_element();
        Elements::read(sheet, sheet, &mut ElementBudget::workbook())
    }

    fn elements(body: &str) -> Elements {
        parsed(&format!("{ROOT}{body}</worksheet>"))
    }

    fn elements_within(body: &str, budget: &mut ElementBudget) -> Elements {
        let sheet = format!("{ROOT}{body}</worksheet>");
        let document = roxmltree::Document::parse(&sheet).unwrap();
        let sheet = document.root_element();
        Elements::read(sheet, sheet, budget)
    }

    fn at(elements: &Elements, place: Place) -> String {
        let mut out = Vec::new();
        elements.write_at(&mut out, place).unwrap();
        String::from_utf8(out).unwrap()
    }

    fn written(elements: &Elements) -> String {
        [
            Place::AfterCellData,
            Place::AfterFilter,
            Place::BeforePrint,
            Place::AfterBreaks,
        ]
        .into_iter()
        .map(|place| at(elements, place))
        .collect()
    }

    #[test]
    fn foreign_attributes_and_extension_lists_are_left_out() {
        let validations = elements(concat!(
            r#"<dataValidations count="1" xr:uid="{0}"><dataValidation sqref="A1:C9" "#,
            r#"prompt="a&amp;b"/><extLst><ext uri="u">"#,
            r#"<x14:f xmlns:x14="urn:x14"/></ext></extLst></dataValidations>"#
        ));
        assert_eq!(
            at(&validations, Place::BeforePrint),
            concat!(
                r#"<dataValidations count="1"><dataValidation sqref="A1:C9" "#,
                r#"prompt="a&amp;b"/></dataValidations>"#
            )
        );
        assert_eq!(
            validations.kinds(),
            BTreeSet::from([Unsupported::DataValidation])
        );
    }

    #[test]
    fn an_element_excel_extends_in_the_extension_list_is_not_kept() {
        let ranges = elements(concat!(
            r#"<protectedRanges><protectedRange name="a" sqref="A1"/></protectedRanges>"#,
            r#"<sheetProtection sheet="1"/><extLst><ext uri="{FC87AEE6-9EDD-4A0A-B7FB-166176984837}" "#,
            r#"xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main">"#,
            r#"<x14:protectedRanges/></ext></extLst>"#
        ));
        assert_eq!(written(&ranges), r#"<sheetProtection sheet="1"/>"#);
    }

    const OWN_LIST: &str =
        r#"<dataValidations count="1"><dataValidation sqref="A1"/></dataValidations>"#;

    fn extended(own: &str, rules: &str) -> Elements {
        elements(&format!(
            concat!(
                r#"{}<extLst><ext uri="{{CCE6A557-97BC-4b89-ADB6-D9C93CAAB3DF}}" "#,
                r#"xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" "#,
                r#"xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main">"#,
                r#"<x14:dataValidations count="9">{}</x14:dataValidations></ext></extLst>"#
            ),
            own, rules
        ))
    }

    #[test]
    fn validations_of_the_extension_list_join_the_others() {
        let rule = concat!(
            r#"<x14:dataValidation type="whole" prompt="a&amp;b" xr:uid="{0}">"#,
            r#"<x14:formula1><xm:f>'R&amp;D'!$A$1</xm:f></x14:formula1>"#,
            r#"<x14:formula2><xm:f>Other!B2</xm:f></x14:formula2>"#,
            r#"<xm:sqref>B1:B4 D2</xm:sqref></x14:dataValidation>"#
        );
        let joined = concat!(
            r#"<dataValidation type="whole" prompt="a&amp;b" sqref="B1:B4 D2">"#,
            r#"<formula1>'R&amp;D'!$A$1</formula1><formula2>Other!B2</formula2></dataValidation>"#
        );
        let mut alone = extended("", rule);
        assert_eq!(
            written(&alone),
            format!(r#"<dataValidations count="1">{joined}</dataValidations>"#)
        );
        assert_eq!(
            written(&extended(OWN_LIST, rule)),
            format!(
                r#"<dataValidations count="2"><dataValidation sqref="A1"/>{joined}</dataValidations>"#
            )
        );
        alone.moved_elsewhere("Other");
        assert!(alone.kinds().is_empty());
    }

    #[test]
    fn an_extended_validation_that_cannot_be_read_leaves_none() {
        let formula = r#"<x14:formula1><xm:f>1</xm:f></x14:formula1>"#;
        let ranges = "<xm:sqref>B1</xm:sqref>";
        for inside in [
            formula.to_string(),
            format!("{formula}<xm:sqref> </xm:sqref>"),
            format!("<x14:formula1>1</x14:formula1>{ranges}"),
            format!("<x14:other/>{ranges}"),
        ] {
            let rule = format!("<x14:dataValidation>{inside}</x14:dataValidation>");
            assert_eq!(written(&extended(OWN_LIST, &rule)), "", "{inside}");
        }
        assert_eq!(written(&extended(OWN_LIST, "<x14:dataValidations/>")), "");
        assert_eq!(written(&extended("", "")), "");
    }

    #[test]
    fn validations_follow_a_renamed_sheet_and_are_exchanged_in_place() {
        let sheet = concat!(
            r#"<sheetProtection sheet="1"/><dataValidations count="1"><dataValidation sqref="A1">"#,
            r#"<formula1>Data!A1</formula1></dataValidation></dataValidations>"#,
            r#"<ignoredErrors><ignoredError sqref="A1" formula="1"/></ignoredErrors>"#
        );
        let read = elements(sheet);
        let renamed = SheetEdit::Renamed {
            old: "Data",
            new: "Sales",
        };
        let mut changed = read.clone();
        let (_, before) = changed.sheet_changed(renamed, 1).remove(0);
        let in_order = elements(&sheet.replace("Data!", "Sales!"));
        assert_eq!(written(&changed), written(&in_order));
        assert_eq!(hashed(&changed), hashed(&read));
        assert!(changed.sheet_changed(renamed, 1).is_empty());
        let after = changed.exchange(VALIDATIONS, Some(before));
        assert_eq!(changed, read);
        changed.exchange(VALIDATIONS, after);
        assert_eq!(written(&changed), written(&in_order));

        let mut full = read.clone();
        let before = full.sheet_changed(renamed, 0).pop().map(|(_, held)| held);
        assert!(!full.kinds().contains(&Unsupported::DataValidation));
        assert!(full.validations_lost());
        assert_eq!(full.exchange(VALIDATIONS, before), None);
        assert_eq!(full, read);
    }

    #[test]
    fn links_and_controls_follow_a_renamed_sheet_and_come_back() {
        let sheet = concat!(
            r#"<hyperlinks><hyperlink ref="A1" location="Data!A1" display="Data!A1"/>"#,
            r#"<hyperlink ref="A2" r:id="rId1" location="Data!A1"/></hyperlinks>"#,
            r#"<drawing r:id="rId2"/><controls><control shapeId="1" r:id="rId3">"#,
            r#"<controlPr linkedCell="Data!B1"/></control></controls>"#
        );
        let read = elements(sheet);
        let renamed = SheetEdit::Renamed {
            old: "Data",
            new: "Sales",
        };
        let mut changed = read.clone();
        let before = changed.sheet_changed(renamed, usize::MAX);
        let expected = sheet
            .replacen("location=\"Data", "location=\"Sales", 1)
            .replace("linkedCell=\"Data", "linkedCell=\"Sales");
        assert_eq!(written(&changed), written(&elements(&expected)));
        assert_eq!(hashed(&changed), hashed(&read));
        for (name, held) in before {
            assert!(changed.exchange(name, Some(held)).is_some());
        }
        assert_eq!(changed, read);

        let mut full = read.clone();
        assert_eq!(full.sheet_changed(renamed, 0).len(), 1);
        assert_eq!(full.relationships(), Relationships::Dropped);
        assert_eq!(full.exchange("hyperlinks", None), None);
    }

    #[test]
    fn the_history_forgets_the_oldest_validations_past_its_cap() {
        let mut sheet = elements(
            r#"<dataValidations count="1"><dataValidation sqref="A1"><formula1>Data_0!A1</formula1></dataValidation></dataValidations>"#,
        );
        let mut history = SheetChangeHistory::default();
        let mut one = 0;
        for step in 0..3 {
            let (old, new) = (format!("Data_{step}"), format!("Data_{}", step + 1));
            let edit = SheetEdit::Renamed {
                old: &old,
                new: &new,
            };
            let (name, before) = sheet.sheet_changed(edit, 0).remove(0);
            one = before.bytes();
            history.push(SheetChange {
                from: step,
                elements: vec![ChangedElement {
                    sheet_id: 1,
                    name,
                    held: Some(before),
                }],
                tables: Vec::new(),
            });
        }
        history.forget_past(3 * one);
        history.forget_past(2 * one);
        for (depth, kept) in [(2, true), (1, true), (0, false)] {
            let mut step = history.pop(HistoryStep::Undo, depth).unwrap();
            let before = step.elements.remove(0).held;
            assert_eq!(before.is_some(), kept, "{depth}");
            sheet.exchange(VALIDATIONS, before);
            assert_eq!(sheet.validations_lost(), !kept);
        }
    }

    #[test]
    fn a_sheet_knows_the_validations_it_lost() {
        let list = |formula: &str| {
            elements(&format!(
                r#"<dataValidations count="1"><dataValidation sqref="A1"><formula1>{formula}</formula1></dataValidation></dataValidations>"#
            ))
        };
        assert!(!elements("<sheetCalcPr/>").validations_lost());
        assert!(extended(OWN_LIST, "<x14:other/>").validations_lost());
        assert!(!list("Other!A1").validations_lost());
        let mut moved = list("Other!A1");
        let before = moved.moved_elsewhere("Other").unwrap();
        assert!(moved.validations_lost());
        assert!(!before.validations_lost());
        let mut moved = list("$A$1");
        moved.moved(rows_from(100));
        assert!(moved.validations_lost());
        let tied = elements(
            r#"<dataValidations count="1" r:id="rId1"><dataValidation sqref="A1"/></dataValidations>"#,
        );
        assert!(tied.kinds().is_empty() && tied.validations_lost());
    }

    #[test]
    fn extended_validations_past_the_cap_are_not_kept() {
        let text = "\"".repeat(MAX_ELEMENT_BYTES / 5);
        let rule = format!(
            r#"<x14:dataValidation prompt='{text}'><xm:sqref>B1</xm:sqref></x14:dataValidation>"#
        );
        assert_eq!(written(&extended(OWN_LIST, &rule)), "");
    }

    #[test]
    fn prefixes_in_the_file_are_written_as_the_root_declares_them() {
        let drawing = parsed(concat!(
            r#"<x:worksheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main" "#,
            r#"xmlns:rel="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
            r#"<x:drawing rel:id="rId1"/></x:worksheet>"#
        ));
        assert_eq!(
            at(&drawing, Place::AfterBreaks),
            r#"<drawing r:id="rId1"/>"#
        );
        assert_eq!(drawing.relationships(), Relationships::Kept);
    }

    #[test]
    fn an_element_holding_another_namespace_is_not_kept() {
        let links = elements(concat!(
            r#"<hyperlinks><hyperlink ref="A1" location="S!A1"/>"#,
            r#"<f:other xmlns:f="urn:f"/></hyperlinks>"#
        ));
        assert_eq!(written(&links), "");
        assert!(links.kinds().is_empty());
        let strict = parsed(concat!(
            r#"<worksheet xmlns="http://purl.oclc.org/ooxml/spreadsheetml/main">"#,
            r#"<sortState ref="A1:B2"/></worksheet>"#
        ));
        assert_eq!(strict, Elements::default());
    }

    #[test]
    fn every_element_pointing_into_the_relationships_is_kept_or_none_is() {
        let mixed = elements(concat!(
            r#"<sortState ref="A1:B2"/><drawing r:id="rId1"/>"#,
            r#"<legacyDrawing xmlns:s="http://purl.oclc.org/ooxml/officeDocument/relationships" "#,
            r#"s:id="rId2"/>"#
        ));
        assert_eq!(mixed.relationships(), Relationships::Dropped);
        assert_eq!(written(&mixed), r#"<sortState ref="A1:B2"/>"#);
        let links = elements(concat!(
            r#"<hyperlinks><hyperlink ref="A1" r:id="rId1"/></hyperlinks>"#,
            r#"<drawing r:id="rId2"/>"#
        ));
        assert_eq!(links.relationships(), Relationships::Kept);
        assert_eq!(links.left_in(Remains::Unlinked), Elements::default());
        assert_eq!(links.left_in(Remains::All), links);
        // A sheet keeps its relationships with no element pointing into them: pivot tables
        // and comments are reached through the part alone.
        let filter = elements(r#"<sortState ref="A1:B2"/>"#);
        assert_eq!(filter.relationships(), Relationships::Kept);
        let unlinked = filter.left_in(Remains::Unlinked);
        assert_eq!(unlinked.relationships(), Relationships::Dropped);
        assert_eq!(written(&unlinked), written(&filter));
        assert_eq!(filter.left_in(Remains::Nothing), Elements::default());
    }

    #[test]
    fn elements_come_back_in_schema_order_whatever_the_file_order() {
        let sheet = elements(concat!(
            r#"<tableParts count="1"><tablePart r:id="rId3"/></tableParts>"#,
            r#"<hyperlinks><hyperlink ref="B2" location="A1"/></hyperlinks>"#,
            r#"<sortState ref="A1:B2"/><sheetProtection sheet="1"/><drawing r:id="rId1"/>"#,
            r#"<dataValidations count="1"><dataValidation sqref="C3"/></dataValidations>"#
        ));
        assert_eq!(
            at(&sheet, Place::AfterCellData),
            r#"<sheetProtection sheet="1"/>"#
        );
        assert_eq!(
            at(&sheet, Place::AfterFilter),
            r#"<sortState ref="A1:B2"/>"#
        );
        assert_eq!(
            at(&sheet, Place::BeforePrint),
            concat!(
                r#"<dataValidations count="1"><dataValidation sqref="C3"/></dataValidations>"#,
                r#"<hyperlinks><hyperlink ref="B2" location="A1"/></hyperlinks>"#
            )
        );
        assert_eq!(
            at(&sheet, Place::AfterBreaks),
            r#"<drawing r:id="rId1"/><tableParts count="1"><tablePart r:id="rId3"/></tableParts>"#
        );
    }

    #[test]
    fn white_space_handling_is_kept() {
        let validation = concat!(
            r#"<dataValidations count="1"><dataValidation sqref="A1" xml:space="preserve">"#,
            r#"<formula1>" a "</formula1></dataValidation></dataValidations>"#
        );
        assert_eq!(at(&elements(validation), Place::BeforePrint), validation);
    }

    #[test]
    fn ignored_number_text_round_trips_with_other_rules_kept() {
        let mut kept = elements(concat!(
            r#"<ignoredErrors><ignoredError sqref="A1 A2" numberStoredAsText="1"/>"#,
            r#"<ignoredError sqref="B2" evaluatedFormula="1"/></ignoredErrors>"#
        ));
        let (numbers, _) = kept.ignored_error_parts();
        assert_eq!(numbers, vec!["A1 A2".to_string()]);
        kept.set_number_text_ignores(Some("A1 A3"));
        assert_eq!(
            at(&kept, Place::AfterBreaks),
            concat!(
                r#"<ignoredErrors>"#,
                r#"<ignoredError sqref="A1 A3" numberStoredAsText="1"/>"#,
                r#"<ignoredError sqref="B2" evaluatedFormula="1"/></ignoredErrors>"#
            )
        );
        kept.set_number_text_ignores(None);
        assert_eq!(
            at(&kept, Place::AfterBreaks),
            r#"<ignoredErrors><ignoredError sqref="B2" evaluatedFormula="1"/></ignoredErrors>"#
        );
    }

    #[test]
    fn a_combined_rule_keeps_its_other_attributes() {
        let mut kept = elements(concat!(
            r#"<ignoredErrors><ignoredError sqref="A1" numberStoredAsText="1" evaluatedFormula="1"/>"#,
            r#"</ignoredErrors>"#
        ));
        let (numbers, others) = kept.ignored_error_parts();
        assert_eq!(numbers, vec!["A1".to_string()]);
        assert_eq!(others.len(), 1);
        assert!(others[0].contains("evaluatedFormula=\"1\""));
        assert!(!others[0].contains("numberStoredAsText"));
        kept.set_number_text_ignores(Some("A1"));
        let xml = at(&kept, Place::AfterBreaks);
        assert!(
            xml.contains(r#"sqref="A1" numberStoredAsText="1""#),
            "{xml}"
        );
        assert!(xml.contains("evaluatedFormula=\"1\""), "{xml}");
        kept.set_number_text_ignores(None);
        assert_eq!(
            at(&kept, Place::AfterBreaks),
            format!("<ignoredErrors>{}</ignoredErrors>", others[0])
        );
    }

    #[test]
    fn an_emptied_ignored_errors_element_goes() {
        let mut kept = elements(
            r#"<ignoredErrors><ignoredError sqref="A1" numberStoredAsText="1"/></ignoredErrors>"#,
        );
        kept.set_number_text_ignores(None);
        assert_eq!(at(&kept, Place::AfterBreaks), "");
    }

    #[test]
    fn a_carried_sqref_is_escaped_when_written() {
        let mut kept = Elements::default();
        kept.set_number_text_ignores(Some("A1 \"/><x&"));
        assert_eq!(
            at(&kept, Place::AfterBreaks),
            concat!(
                r#"<ignoredErrors><ignoredError sqref="A1 &quot;/&gt;&lt;x&amp;" "#,
                r#"numberStoredAsText="1"/></ignoredErrors>"#
            )
        );
        let (numbers, _) = kept.ignored_error_parts();
        assert_eq!(numbers, vec!["A1 \"/><x&".to_string()]);
    }

    #[test]
    fn ignored_errors_with_a_relationship_are_written_once() {
        let drawing = r#"<drawing r:id="rId1"/>"#;
        let mut kept = elements(&format!(
            "{}{drawing}",
            r#"<ignoredErrors><ignoredError sqref="A1" numberStoredAsText="1" r:id="rId9"/></ignoredErrors>"#
        ));
        assert_eq!(at(&kept, Place::AfterBreaks), drawing);
        kept.set_number_text_ignores(Some("B2"));
        assert_eq!(
            at(&kept, Place::AfterBreaks),
            format!(
                r#"<ignoredErrors><ignoredError sqref="B2" numberStoredAsText="1"/></ignoredErrors>{drawing}"#
            )
        );
    }

    #[test]
    fn a_move_keeps_the_ignored_rules_it_leaves_right() {
        let mut kept = elements(concat!(
            r#"<ignoredErrors><ignoredError sqref="A9" numberStoredAsText="1"/>"#,
            r#"<ignoredError sqref="B2" evaluatedFormula="1"/></ignoredErrors>"#
        ));
        let rule =
            r#"<ignoredErrors><ignoredError sqref="B2" evaluatedFormula="1"/></ignoredErrors>"#;
        kept.moved(rows_from(3));
        assert_eq!(at(&kept, Place::AfterBreaks), rule);
        kept.set_number_text_ignores(Some("A9"));
        let before = kept.moved(rows_from(2)).unwrap();
        assert_eq!(at(&before, Place::AfterBreaks), rule);
        assert_eq!(at(&kept, Place::AfterBreaks), "");
    }

    #[test]
    fn a_whole_save_writes_only_the_validations_and_the_ignored_errors() {
        let ignored =
            r#"<ignoredErrors><ignoredError sqref="A1" numberStoredAsText="1"/></ignoredErrors>"#;
        let sheet = elements(&format!(r#"<sortState ref="A1:B2"/>{ignored}"#));
        assert_eq!(written(&sheet.left_in(Remains::Nothing)), ignored);
        let list = r#"<dataValidations count="1"><dataValidation sqref="A1"/></dataValidations>"#;
        let sheet = elements(&format!(r#"{list}<drawing r:id="rId1"/>{ignored}"#));
        let whole = sheet.left_in(Remains::Nothing);
        assert_eq!(written(&whole), format!("{list}{ignored}"));
        assert_eq!(whole.relationships(), Relationships::Dropped);
        let mut fresh = Elements::default();
        fresh.set_number_text_ignores(Some("B2"));
        assert_eq!(
            written(&fresh.left_in(Remains::Nothing)),
            r#"<ignoredErrors><ignoredError sqref="B2" numberStoredAsText="1"/></ignoredErrors>"#
        );
    }

    #[test]
    fn text_and_attributes_are_escaped_back() {
        let validation = concat!(
            r#"<dataValidations count="1"><dataValidation type="list" sqref="A1" "#,
            r#"prompt="say &quot;hi&quot;&#9;&#10;&lt;&amp;"><formula1>"a&lt;b&gt;&amp;"</formula1>"#,
            r#"</dataValidation></dataValidations>"#
        );
        assert_eq!(at(&elements(validation), Place::BeforePrint), validation);
    }

    #[test]
    fn a_move_keeps_only_the_elements_it_cannot_shift() {
        let mut ranged = elements(concat!(
            r#"<dataValidations count="1"><dataValidation sqref="A1:C10"/></dataValidations>"#,
            r#"<sheetProtection sheet="1"/>"#
        ));
        ranged.moved(rows_from(11));
        ranged.moved(columns_from(4));
        assert_eq!(ranged.kinds().len(), 2);
        ranged.moved(rows_from(10));
        assert_eq!(
            ranged.kinds(),
            BTreeSet::from([Unsupported::SheetProtection])
        );

        let mut drawing = elements(r#"<drawing r:id="rId1"/>"#);
        drawing.moved(rows_from(1_000_000));
        assert_eq!(drawing.relationships(), Relationships::Dropped);

        let validation = |formula: &str| {
            elements(&format!(
                r#"<dataValidations count="1"><dataValidation sqref="B2"><formula1>{formula}</formula1></dataValidation></dataValidations>"#
            ))
        };
        let mut literal = validation(r#""yes""#);
        literal.moved(rows_from(3));
        literal.moved_elsewhere("Moved");
        assert_eq!(
            literal.kinds(),
            BTreeSet::from([Unsupported::DataValidation])
        );
        let mut same_sheet = validation("$A$1:$A$5");
        same_sheet.moved_elsewhere("Moved");
        assert_eq!(same_sheet.kinds().len(), 1);
        same_sheet.moved(rows_from(1_000_000));
        assert!(same_sheet.kinds().is_empty());
        let mut other_sheet = validation("Lists!$A$1:$A$5");
        other_sheet.moved_elsewhere("Moved");
        assert_eq!(other_sheet.kinds().len(), 1);
        other_sheet.moved_elsewhere("Lists");
        assert!(other_sheet.kinds().is_empty());
    }

    #[test]
    fn a_reference_names_one_sheet_only_when_it_is_nothing_but_that() {
        for (text, sheet) in [
            ("Lists!$A$1:$A$5", Some("Lists")),
            ("=Lists!A1", Some("Lists")),
            ("Lists!$A:$A", Some("Lists")),
            ("'It''s here'!$A$1", Some("It's here")),
            ("Año_1.b!B2", Some("Año_1.b")),
            ("$A$1:$A$5", None),
            ("Options", None),
            ("Lists!Options", None),
            ("Table1[Name]", None),
            ("A1+Lists!B2", None),
            ("Lists!A1+B2", None),
            ("Lists!A1,Moved!A1", None),
            ("INDIRECT(\"Lists!A1\")", None),
            ("First:Last!A1", None),
            ("'First:Last'!A1", None),
            ("[1]Lists!A1", None),
            ("'[1]Lists'!A1", None),
            ("#REF!A1", None),
            ("\u{a0}Lists!A1", None),
            ("=\u{a0}Lists!A1", None),
        ] {
            assert_eq!(sheet_named(text).as_deref(), sheet, "{text}");
        }
    }

    #[test]
    fn one_reference_that_may_name_the_moved_sheet_is_enough() {
        let list = |first: &str, second: &str| {
            let rule = |formula: &str| {
                format!(
                    r#"<dataValidation sqref="B2"><formula1>{formula}</formula1></dataValidation>"#
                )
            };
            elements(&format!(
                r#"<dataValidations count="2">{}{}</dataValidations>"#,
                rule(first),
                rule(second)
            ))
        };
        for (second, kept) in [
            ("Other!$A$1", 1),
            ("$C$1:$C$3", 1),
            ("moved!$A$1", 0),
            ("'Moved'!$A$1", 0),
            ("Options", 0),
            ("OFFSET(Other!$A$1,1,0)", 0),
        ] {
            let mut sheet = list("Lists!$A$1:$A$5", second);
            sheet.moved_elsewhere("Moved");
            assert_eq!(sheet.kinds().len(), kept, "{second}");
        }
    }

    #[test]
    fn a_link_location_reaches_the_sheet_it_names() {
        let link = |location: &str| {
            elements(&format!(
                r#"<hyperlinks><hyperlink ref="B2" location="{location}"/></hyperlinks>"#
            ))
        };
        let mut other_sheet = link("Other!A5");
        other_sheet.moved_elsewhere("Moved");
        assert_eq!(other_sheet.kinds().len(), 1);
        other_sheet.moved_elsewhere("Other");
        assert!(other_sheet.kinds().is_empty());
        let mut same_sheet = link("A5");
        same_sheet.moved_elsewhere("Moved");
        assert_eq!(same_sheet.kinds().len(), 1);
        same_sheet.moved(rows_from(1_000_000));
        assert!(same_sheet.kinds().is_empty());
    }

    #[test]
    fn a_move_on_another_sheet_drops_the_relationships() {
        for linked in [
            r#"<drawing r:id="rId1"/>"#,
            r#"<hyperlinks><hyperlink ref="B2" r:id="rId1"/></hyperlinks>"#,
            r#"<tableParts count="1"><tablePart r:id="rId1"/></tableParts>"#,
        ] {
            let mut sheet = elements(&format!(r#"{linked}<sheetProtection sheet="1"/>"#));
            assert_eq!(sheet.relationships(), Relationships::Kept);
            sheet.moved_elsewhere("Moved");
            assert_eq!(sheet.relationships(), Relationships::Dropped, "{linked}");
            assert_eq!(
                sheet.kinds(),
                BTreeSet::from([Unsupported::SheetProtection]),
                "{linked}"
            );
        }
        // Pivot tables are reached through the relationships part alone.
        let mut unpointed = elements(r#"<sheetProtection sheet="1"/>"#);
        assert_eq!(unpointed.relationships(), Relationships::Kept);
        unpointed.moved_elsewhere("Moved");
        assert_eq!(unpointed.relationships(), Relationships::Dropped);
        assert_eq!(unpointed.kinds().len(), 1);
    }

    fn known(links: &[SheetLink]) -> SheetLinks {
        SheetLinks::Known(links.iter().copied().collect())
    }

    #[test]
    fn a_sheet_the_file_links_nothing_to_is_left_alone_by_a_move_elsewhere() {
        let mut sheet = elements(r#"<sheetProtection sheet="1"/>"#);
        sheet.links_read(&known(&[]));
        let before = sheet.clone();
        sheet.moved_elsewhere("Moved");
        assert_eq!(sheet, before);
        assert_eq!(sheet.relationships(), Relationships::Kept);
        sheet.moved(rows_from(1));
        assert_eq!(sheet.relationships(), Relationships::Dropped);
        // An element pointing into the relationships part means the sheet does link.
        let mut linked = elements(r#"<drawing r:id="rId1"/>"#);
        linked.links_read(&known(&[]));
        linked.moved_elsewhere("Moved");
        assert_eq!(linked.relationships(), Relationships::Dropped);
    }

    const NOTES_IMAGE_AND_LINK: &str = concat!(
        r#"<hyperlinks><hyperlink ref="A7" r:id="rId1"/></hyperlinks>"#,
        r#"<drawing r:id="rId2"/><legacyDrawing r:id="rId3"/>"#
    );
    const OWN_SHEET: [SheetLink; 4] = [
        SheetLink::Drawing,
        SheetLink::Image,
        SheetLink::Comments,
        SheetLink::Hyperlink,
    ];

    #[test]
    fn a_move_elsewhere_keeps_notes_images_and_links_out_of_the_workbook() {
        let mut sheet = elements(NOTES_IMAGE_AND_LINK);
        sheet.links_read(&known(&OWN_SHEET));
        let before = sheet.clone();
        assert_eq!(sheet.moved_elsewhere("Moved"), None);
        assert_eq!(sheet, before);
        assert_eq!(sheet.relationships(), Relationships::Kept);
        assert_eq!(sheet.kinds(), BTreeSet::from([Unsupported::Hyperlinks]));
        // Their anchors and cells are on this sheet, which a move here shifts.
        assert_eq!(sheet.moved(rows_from(1_000_000)), Some(before));
        assert_eq!(sheet.relationships(), Relationships::Dropped);
    }

    #[test]
    fn printer_settings_name_no_cell_a_move_elsewhere_shifts() {
        let mut sheet = elements(NOTES_IMAGE_AND_LINK);
        let mut links = OWN_SHEET.to_vec();
        links.push(SheetLink::PrinterSettings);
        sheet.links_read(&known(&links));
        assert_eq!(sheet.moved_elsewhere("Moved"), None);
        assert_eq!(sheet.relationships(), Relationships::Kept);
    }

    #[test]
    fn a_move_here_leaves_printer_settings_alone_or_beside_tables() {
        const SETUP: &str = r#"<pageSetup r:id="rId9"/>"#;
        const TABLES: &str = r#"<tableParts count="1"><tablePart r:id="rId1"/></tableParts>"#;
        let read = |body: &str, links: &[SheetLink], held: &[Unsupported]| {
            let mut sheet = elements(body);
            sheet.links_read(&known(links));
            sheet.linked_kinds_read(&held.iter().copied().collect());
            sheet.printer_settings_read(&BTreeSet::from(["rId9".to_string()]));
            sheet
        };
        let after = |mut sheet: Elements, tables: &[&str]| {
            sheet.moved_keeping_tables(rows_from(1), &table_ids(tables));
            (
                sheet.relationships(),
                sheet.printer_settings_attribute().is_some(),
            )
        };
        let kept = (Relationships::Kept, true);
        let dropped = (Relationships::Dropped, false);
        let printer = SheetLink::PrinterSettings;
        let tabled = format!("{SETUP}{TABLES}");

        assert_eq!(after(read(SETUP, &[printer], &[]), &[]), kept);
        let beside = read(&tabled, &[printer, SheetLink::Table], &[]);
        assert_eq!(after(beside.clone(), &["rId1"]), kept);
        assert_eq!(after(beside.clone(), &[]), dropped);
        let mut untracked = beside;
        untracked.moved(rows_from(1));
        assert_eq!(untracked.relationships(), Relationships::Dropped);

        // A table the sheet does not list stays where it was.
        let hidden = read(SETUP, &[printer, SheetLink::Table], &[]);
        assert_eq!(after(hidden, &[]), dropped);
        for (link, kind) in [
            (SheetLink::Hyperlink, Unsupported::Hyperlinks),
            (SheetLink::Drawing, Unsupported::Images),
            (SheetLink::PivotTable, Unsupported::PivotTables),
        ] {
            let sheet = read(SETUP, &[printer, link], &[kind]);
            assert_eq!(after(sheet, &[]), dropped, "{link:?}");
        }
        let mut unknown = elements(SETUP);
        unknown.links_read(&SheetLinks::Unknown);
        unknown.printer_settings_read(&BTreeSet::from(["rId9".to_string()]));
        assert_eq!(after(unknown, &[]), dropped);
    }

    #[test]
    fn a_move_elsewhere_drops_what_may_name_cells_on_other_sheets() {
        for named in [
            SheetLink::Chart,
            SheetLink::Table,
            SheetLink::PivotTable,
            SheetLink::CellReference,
        ] {
            let mut sheet = elements(NOTES_IMAGE_AND_LINK);
            sheet.links_read(&known(&[SheetLink::Drawing, SheetLink::Image, named]));
            let before = sheet.clone();
            assert_eq!(sheet.moved_elsewhere("Moved"), Some(before), "{named:?}");
            assert_eq!(sheet.relationships(), Relationships::Dropped, "{named:?}");
        }
        let mut unknown = elements(NOTES_IMAGE_AND_LINK);
        unknown.links_read(&SheetLinks::Unknown);
        unknown.moved_elsewhere("Moved");
        assert_eq!(unknown.relationships(), Relationships::Dropped);
        // Never told what the relationships point at, as the IronCalc reader leaves it.
        let mut unread = elements(NOTES_IMAGE_AND_LINK);
        unread.moved_elsewhere("Moved");
        assert_eq!(unread.relationships(), Relationships::Dropped);
    }

    #[test]
    fn a_linked_element_naming_the_moved_sheet_drops_every_linked_one() {
        let mut sheet = elements(concat!(
            r#"<hyperlinks><hyperlink ref="A7" r:id="rId1"/>"#,
            r#"<hyperlink ref="A8" location="Other!A5"/></hyperlinks><drawing r:id="rId2"/>"#,
            r#"<sheetProtection sheet="1"/>"#
        ));
        sheet.links_read(&known(&OWN_SHEET));
        assert_eq!(sheet.moved_elsewhere("Moved"), None);
        assert_eq!(sheet.relationships(), Relationships::Kept);
        sheet.moved_elsewhere("Other");
        assert_eq!(sheet.relationships(), Relationships::Dropped);
        assert_eq!(
            sheet.kinds(),
            BTreeSet::from([Unsupported::SheetProtection])
        );
    }

    #[test]
    fn only_a_plain_cell_or_range_reaches_its_own_sheet_alone() {
        let validation = |formula: &str| {
            elements(&format!(
                r#"<dataValidations count="1"><dataValidation sqref="B2"><formula1>{formula}</formula1></dataValidation></dataValidations>"#
            ))
        };
        for own in ["A5", "$A$1:$A$5", " =B2 "] {
            let mut kept = validation(own);
            kept.moved_elsewhere("Moved");
            assert_eq!(kept.kinds().len(), 1, "{own}");
        }
        for named in [
            "MyName",
            "Table1[Col]",
            "OFFSET(A1,0,0)",
            "A1,B2",
            "A1:B2:C3",
            "TRUE",
            "A:A",
            "",
        ] {
            let mut dropped = validation(named);
            dropped.moved_elsewhere("Moved");
            assert!(dropped.kinds().is_empty(), "{named}");
        }
        let mut named_link =
            elements(r#"<hyperlinks><hyperlink ref="B2" location="Target"/></hyperlinks>"#);
        named_link.moved_elsewhere("Moved");
        assert!(named_link.kinds().is_empty());
    }

    #[test]
    fn a_save_takes_the_elements_without_copying_their_text() {
        let sheet = elements(r#"<sortState ref="A1:B2"/><drawing r:id="rId1"/>"#);
        let taken = sheet.left_in(Remains::All);
        let pairs: Vec<_> = taken.all().zip(sheet.all()).collect();
        assert_eq!(pairs.len(), 2);
        assert!(pairs.iter().all(|(a, b)| Arc::ptr_eq(&a.xml, &b.xml)));
    }

    fn hashed(elements: &Elements) -> u64 {
        let mut hasher = DefaultHasher::new();
        elements.hash(&mut hasher);
        hasher.finish()
    }

    #[test]
    fn the_hash_follows_the_text_and_what_a_move_drops() {
        let filter = r#"<sortState ref="A1:B2"/>"#;
        assert_eq!(hashed(&elements(filter)), hashed(&elements(filter)));
        let other = r#"<sortState ref="A1:B3"/>"#;
        assert_ne!(hashed(&elements(filter)), hashed(&elements(other)));
        let mut moved = elements(filter);
        moved.moved(rows_from(1));
        assert_ne!(hashed(&moved), hashed(&elements(filter)));
    }

    #[test]
    fn whole_columns_reach_every_row() {
        let mut columns = elements(
            r#"<dataValidations count="1"><dataValidation sqref="A:C"/></dataValidations>"#,
        );
        columns.moved(rows_from(1_048_576));
        assert!(columns.kinds().is_empty());
    }

    #[test]
    fn elements_up_to_the_byte_budget_are_kept() {
        let frame = r#"<hyperlinks><hyperlink ref="A1" location=""/></hyperlinks>"#.len();
        let links = |length: usize| {
            elements(&format!(
                r#"<hyperlinks><hyperlink ref="A1" location="{}"/></hyperlinks>"#,
                "X".repeat(length)
            ))
        };
        let at_budget = links(MAX_ELEMENT_BYTES - frame);
        assert_eq!(at(&at_budget, Place::BeforePrint).len(), MAX_ELEMENT_BYTES);
        let over = Elements {
            links_unread: true,
            ..Elements::default()
        };
        assert_eq!(links(MAX_ELEMENT_BYTES - frame + 1), over);
    }

    #[test]
    fn sheets_past_the_workbook_budget_keep_nothing() {
        assert_eq!(ElementBudget::workbook().left, MAX_WORKBOOK_ELEMENT_BYTES);
        let filter = r#"<sortState ref="A1:B2"/>"#;
        let calc = "<sheetCalcPr/>";
        let mut budget = ElementBudget {
            left: 2 * filter.len(),
        };
        assert_eq!(written(&elements_within(filter, &mut budget)), filter);
        assert_eq!(written(&elements_within(filter, &mut budget)), filter);
        assert_eq!(budget.left, 0);
        assert_eq!(elements_within(calc, &mut budget), Elements::default());

        let mut budget = ElementBudget {
            left: filter.len() + calc.len(),
        };
        assert_eq!(written(&elements_within(filter, &mut budget)), filter);
        let both = format!(r#"{filter}<sheetProtection sheet="1"/>"#);
        assert_eq!(elements_within(&both, &mut budget), Elements::default());
        assert_eq!(budget.left, 0);
        assert_eq!(elements_within(calc, &mut budget), Elements::default());
    }

    #[test]
    fn an_element_past_the_budget_in_the_file_is_not_rebuilt() {
        let filter = r#"<sortState ref="A1:B2"/>"#;
        let tagged = r#"<sortState ref="A1:B2" xr:uid="{00000000-0000-0000-0000-000000000001}"/>"#;
        let mut budget = ElementBudget { left: filter.len() };
        assert_eq!(elements_within(tagged, &mut budget), Elements::default());
        let mut budget = ElementBudget { left: filter.len() };
        assert_eq!(written(&elements_within(filter, &mut budget)), filter);
    }

    #[test]
    fn escaping_stops_just_past_the_limit() {
        let quotes = "\"".repeat(1_000);
        let mut out = String::new();
        assert!(matches!(
            push_escaped(&mut out, &quotes, attribute_entity, 60),
            Err(Unbuildable::TooLarge)
        ));
        assert!(out.len() <= 60 + "&quot;".len(), "{}", out.len());
        let mut out = String::new();
        assert!(push_escaped(&mut out, "\"\"", attribute_entity, 12).is_ok());
        assert_eq!(out, "&quot;&quot;");
    }

    #[test]
    fn an_element_whose_escaped_text_passes_the_budget_is_not_kept() {
        let quoted = format!(r#"<sheetProtection algorithmName='{}'/>"#, "\"".repeat(100));
        let mut budget = ElementBudget { left: quoted.len() };
        assert_eq!(elements_within(&quoted, &mut budget), Elements::default());
        assert_eq!(budget.left, 0);
    }

    #[test]
    fn cell_positions_stay_on_the_grid() {
        assert_eq!(cell_position("B7"), Some((7, 2)));
        assert_eq!(cell_position("$XFD$1048576"), Some((1_048_576, 16_384)));
        for outside in ["XFE1", "A0", "A1048577", "A", "7", "AAAA1", "A1B", ""] {
            assert_eq!(cell_position(outside), None, "{outside}");
        }
    }

    #[test]
    fn only_numbers_and_quoted_texts_are_literal() {
        for literal in ["3", " -1.5e3 ", r#""a""b""#, r#""""#] {
            assert!(is_literal(literal), "{literal}");
        }
        for formula in ["A1", r#""a"b""#, r#"""#, "inf", "NaN", r#""a"&B1"#] {
            assert!(!is_literal(formula), "{formula}");
        }
    }

    fn note_parts(drawing_id: &str, table_ids: &[&str]) -> SheetNotes {
        let part = |name: &str, text: &str| NotePart {
            name: name.to_string(),
            text: text.to_string(),
        };
        SheetNotes::Read(Box::new(NoteParts {
            comments: part(
                "xl/comments1.xml",
                concat!(
                    r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
                    r#"<commentList><comment ref="A2"><text><t>a</t></text></comment>"#,
                    r#"</commentList></comments>"#
                ),
            ),
            drawing: VmlDrawing {
                id: drawing_id.to_string(),
                part: part(
                    "xl/drawings/vmldrawing1.vml",
                    concat!(
                        r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" "#,
                        r#"xmlns:o="urn:schemas-microsoft-com:office:office" "#,
                        r#"xmlns:x="urn:schemas-microsoft-com:office:excel">"#,
                        r#"<o:shapelayout><o:idmap data="1"/></o:shapelayout>"#,
                        r#"<v:shape id="_x0000_s1025"><x:ClientData ObjectType="Note">"#,
                        r#"<x:Row>1</x:Row><x:Column>0</x:Column></x:ClientData></v:shape></xml>"#
                    ),
                ),
            },
            other_drawing: None,
            threaded: None,
            persons: Arc::default(),
            note_ids: vec![drawing_id.to_string(), "rId9".to_string()],
            table_ids: table_ids.iter().map(|id| id.to_string()).collect(),
            beside: BesideNotes::AtMostTables,
        }))
    }

    fn noted(body: &str, drawing_id: &str) -> Elements {
        let mut sheet = elements(body);
        sheet.links_read(&known(&[SheetLink::Comments, SheetLink::Drawing]));
        sheet.notes_read(&note_parts(drawing_id, &[]));
        sheet
    }

    #[test]
    fn notes_alone_move_with_their_cells_and_keep_the_relationships() {
        let mut sheet = noted(r#"<legacyDrawing r:id="rId1"/>"#, "rId1");
        let read = sheet.notes().unwrap().print();
        let before = sheet.moved(rows_from(1)).unwrap();
        assert_eq!(sheet.relationships(), Relationships::Kept);
        assert_eq!(before.notes().unwrap().print(), read);
        assert_ne!(sheet.notes().unwrap().print(), read);
        assert_eq!(sheet.moved_elsewhere("Moved"), None);
        assert!(sheet.notes().is_some());
        assert_eq!(sheet.left_in(Remains::TablesOnly).notes(), None);
        assert!(sheet.left_in(Remains::Unlinked).notes().is_some());
        assert!(sheet.left_in(Remains::Nothing).notes().is_some());
    }

    #[test]
    fn notes_beside_another_element_in_the_relationships_are_dropped_by_a_move() {
        let mut beside = noted(
            r#"<drawing r:id="rId2"/><legacyDrawing r:id="rId1"/>"#,
            "rId1",
        );
        assert!(beside.notes().is_some());
        beside.moved(rows_from(1));
        assert_eq!(beside.relationships(), Relationships::Dropped);
        assert_eq!(beside.notes(), None);
        let other_id = noted(r#"<legacyDrawing r:id="rId2"/>"#, "rId1");
        assert_eq!(other_id.notes(), None);
        let header = noted(r#"<legacyDrawingHF r:id="rId1"/>"#, "rId1");
        assert_eq!(header.notes(), None);
    }

    #[test]
    fn the_sheet_tells_the_drawing_of_its_notes_from_the_one_of_its_header() {
        let read = |body: &str, first: &str, second: &str| {
            let SheetNotes::Read(mut parts) = note_parts(first, &[]) else {
                unreachable!();
            };
            let mut other = parts.drawing.clone();
            other.id = second.to_string();
            let header = "<xml/>".to_string();
            if second == "rId1" {
                parts.drawing.part.text = header;
            } else {
                other.part.text = header;
            }
            parts.other_drawing = Some(other);
            let mut sheet = elements(body);
            sheet.notes_read(&SheetNotes::Read(parts));
            sheet
        };
        let both = r#"<legacyDrawing r:id="rId1"/><legacyDrawingHF r:id="rId7"/>"#;
        for (first, second) in [("rId1", "rId7"), ("rId7", "rId1")] {
            let mut sheet = read(both, first, second);
            assert!(sheet.notes().is_some());
            sheet.moved(rows_from(1));
            assert_eq!(sheet.relationships(), Relationships::Dropped);
        }
        for body in [
            r#"<legacyDrawing r:id="rId1"/>"#,
            r#"<legacyDrawing r:id="rId1"/><legacyDrawingHF r:id="rId8"/>"#,
            r#"<legacyDrawing r:id="rId8"/><legacyDrawingHF r:id="rId7"/>"#,
            r#"<legacyDrawingHF r:id="rId7"/>"#,
        ] {
            let sheet = read(body, "rId1", "rId7");
            assert!(sheet.notes().is_none(), "{body}");
            assert!(sheet.may_follow_rows(), "{body}");
        }
    }

    const NOTES_AND_TABLES: &str = concat!(
        r#"<legacyDrawing r:id="rId1"/>"#,
        r#"<tableParts count="2"><tablePart r:id="rId2"/><tablePart r:id="rId3"/></tableParts>"#
    );

    fn noted_beside_tables() -> Elements {
        let mut sheet = elements(NOTES_AND_TABLES);
        sheet.links_read(&known(&[
            SheetLink::Comments,
            SheetLink::Drawing,
            SheetLink::Table,
        ]));
        sheet.notes_read(&note_parts("rId1", &["rId2", "rId3"]));
        sheet
    }

    fn table_ids(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    #[test]
    fn notes_beside_tables_move_with_their_cells_while_every_table_shifts() {
        let mut sheet = noted_beside_tables();
        let read = sheet.notes().unwrap().print();
        let before = sheet
            .moved_keeping_tables(rows_from(1), &table_ids(&["rId3", "rId2"]))
            .unwrap();
        assert_eq!(before.notes().unwrap().print(), read);
        assert_eq!(sheet.relationships(), Relationships::Kept);
        assert_ne!(sheet.notes().unwrap().print(), read);
        assert_eq!(written(&sheet), NOTES_AND_TABLES);
        assert_eq!(
            sheet.moved_elsewhere_with_tables("Moved", true, &table_ids(&["rId2", "rId3"])),
            None
        );
        assert!(sheet.notes().is_some());
    }

    #[test]
    fn notes_beside_a_table_a_move_drops_stay_and_move() {
        let read = noted_beside_tables().notes().unwrap().print();
        let one_table = concat!(
            r#"<legacyDrawing r:id="rId1"/>"#,
            r#"<tableParts count="1"><tablePart r:id="rId2"/></tableParts>"#
        );
        let mut one_left = noted_beside_tables();
        one_left.moved_keeping_tables(rows_from(1), &table_ids(&["rId2"]));
        assert_eq!(written(&one_left), one_table);
        assert_ne!(one_left.notes().unwrap().print(), read);
        // Then the other one goes too, and the notes are alone in the next move.
        one_left.moved_keeping_tables(rows_from(1), &[]);
        assert_eq!(written(&one_left), r#"<legacyDrawing r:id="rId1"/>"#);
        let alone = one_left.notes().unwrap().print();
        one_left.moved(rows_from(1));
        assert_ne!(one_left.notes().unwrap().print(), alone);
        assert_eq!(one_left.moved_elsewhere("Moved"), None);

        // A move on another sheet drops a table and moves no note.
        for (left, body) in [
            (table_ids(&["rId2"]), one_table),
            (Vec::new(), r#"<legacyDrawing r:id="rId1"/>"#),
        ] {
            let mut elsewhere = noted_beside_tables();
            let before = elsewhere.clone();
            assert_eq!(
                elsewhere.moved_elsewhere_with_tables("Moved", false, &left),
                Some(before)
            );
            assert_eq!(written(&elsewhere), body);
            assert_eq!(elsewhere.notes().unwrap().print(), read);
        }
        // Tables the carried layer cannot shift move through `moved`.
        let mut unmanaged = noted_beside_tables();
        unmanaged.moved(rows_from(1));
        assert_eq!(unmanaged.relationships(), Relationships::Dropped);
        assert_eq!(unmanaged.notes(), None);
    }

    fn followed(sheet: &mut Elements, moves: &RowMoves) -> Elements {
        let followed = sheet
            .following_rows(moves, CopiedAround::default())
            .unwrap()
            .unwrap();
        sheet.follow_rows(followed).0.unwrap()
    }

    // Rows 1 and 3 change places in columns A and B.
    fn swapped_rows() -> RowMoves {
        RowMoves::sorted(Range::parse_a1("A1:B3").unwrap(), &[(1, 3), (2, 2), (3, 1)])
    }

    #[test]
    fn links_and_notes_beside_each_other_follow_a_sort() {
        let body = |web: &str, place: &str| {
            format!(
                concat!(
                    r#"<hyperlinks><hyperlink ref="{}" r:id="rId4"/><hyperlink ref="{}" "#,
                    r#"location="A1"/></hyperlinks><drawing r:id="rId2"/><legacyDrawing r:id="rId1"/>"#
                ),
                web, place
            )
        };
        let mut sheet = noted(&body("A1:B1", "C3"), "rId1");
        let read = sheet.notes().unwrap().print();
        let original = sheet.clone();
        assert!(sheet.may_follow_rows());
        let before = followed(&mut sheet, &swapped_rows());
        assert_eq!(before, original);
        assert_eq!(written(&sheet), body("A3:B3", "C3"));
        // The note is on row 2, which stays.
        assert_eq!(sheet.notes().unwrap().print(), read);
        assert_eq!(sheet.relationships(), Relationships::Kept);

        let removed = RowMoves::removed(Range::parse_a1("A1:B5").unwrap(), &[1]);
        followed(&mut sheet, &removed);
        assert_eq!(written(&sheet), body("A2:B2", "C3"));
        assert_ne!(sheet.notes().unwrap().print(), read);
    }

    #[test]
    fn a_sheet_whose_last_link_went_still_accounts_for_its_links() {
        let mut sheet = elements(r#"<hyperlinks><hyperlink ref="A1" location="A9"/></hyperlinks>"#);
        let removed = RowMoves::removed(Range::parse_a1("A1:A2").unwrap(), &[1]);
        followed(&mut sheet, &removed);
        assert_eq!(written(&sheet), "");
        assert!(sheet.kinds().contains(&Unsupported::Hyperlinks));
        assert!(!sheet.may_follow_rows());
    }

    #[test]
    fn what_cannot_follow_a_sort_refuses_it() {
        let moves = swapped_rows();
        let links = |reference: &str| {
            elements(&format!(
                r#"<hyperlinks><hyperlink ref="{reference}" location="A9"/></hyperlinks>"#
            ))
        };
        for reference in ["A1:A2", "B3:C3", "A2:B9"] {
            assert!(
                matches!(
                    links(reference).following_rows(&moves, CopiedAround::default()),
                    Err(EngineError::LinkWouldSplit(range)) if range.to_string() == reference
                ),
                "{reference}"
            );
        }
        for reference in ["A2:C2", "A4:B9", "C1:C9"] {
            let followed = links(reference)
                .following_rows(&moves, CopiedAround::default())
                .unwrap();
            assert!(followed.is_none(), "{reference}");
        }
        for reference in ["A:A", "", "A1 B3"] {
            assert!(
                matches!(
                    links(reference).following_rows(&moves, CopiedAround::default()),
                    Err(EngineError::LinksCannotMove)
                ),
                "{reference}"
            );
        }
        let mut unread = elements(r#"<legacyDrawing r:id="rId1"/>"#);
        unread.notes_read(&SheetNotes::Unread);
        let in_file = CopiedAround {
            notes: true,
            links: false,
        };
        assert!(matches!(
            unread.following_rows(&moves, in_file),
            Err(EngineError::NotesCannotMove)
        ));
        // A save left them out of the file.
        let left_out = unread.following_rows(&moves, CopiedAround::default());
        assert!(left_out.unwrap().is_none());
        let nothing = RowMoves::removed(Range::parse_a1("A1:B3").unwrap(), &[]);
        let followed = unread.following_rows(&nothing, in_file);
        assert!(followed.unwrap().is_none());
        // A move that dropped the relationships took the notes with them.
        unread.moved(rows_from(1));
        assert!(!unread.may_follow_rows());
    }

    #[test]
    fn what_only_the_file_has_refuses_a_sort_while_a_save_copies_it() {
        const FOREIGN: &str = r#"<f:other xmlns:f="urn:f"/>"#;
        let copies = |notes: bool, links: bool| CopiedAround { notes, links };
        let refusal = |sheet: &Elements, copied: CopiedAround| {
            sheet.following_rows(&swapped_rows(), copied).err()
        };
        let read = |body: &str, notes: &SheetNotes| {
            let mut sheet = elements(body);
            sheet.notes_read(notes);
            sheet
        };
        let unread_links = |attribute: &str| {
            format!(r#"<hyperlinks><hyperlink ref="A1" {attribute}/>{FOREIGN}</hyperlinks>"#)
        };
        let beside_notes = format!(
            r#"{}<legacyDrawing r:id="rId1"/>"#,
            unread_links(r#"r:id="rId4""#)
        );
        let sheet = read(&beside_notes, &note_parts("rId1", &[]));
        assert_eq!(sheet.relationships(), Relationships::Dropped);
        assert!(matches!(
            refusal(&sheet, copies(true, true)),
            Some(EngineError::NotesCannotMove)
        ));
        assert!(matches!(
            refusal(&sheet, copies(false, true)),
            Some(EngineError::LinksCannotMove)
        ));
        assert!(refusal(&sheet, copies(false, false)).is_none());

        let place = read(&unread_links(r#"location="A9""#), &SheetNotes::Absent);
        assert_eq!(place.relationships(), Relationships::Kept);
        assert!(matches!(
            refusal(&place, copies(true, true)),
            Some(EngineError::LinksCannotMove)
        ));
        assert!(refusal(&place, copies(true, false)).is_none());

        // Neither notes nor links among what is not read.
        let drawing = format!(r#"<drawing r:id="rId2">{FOREIGN}</drawing>"#);
        let neither = read(&drawing, &SheetNotes::Absent);
        assert_eq!(neither.relationships(), Relationships::Dropped);
        assert!(!neither.may_follow_rows());
        assert!(refusal(&neither, copies(true, true)).is_none());
    }

    #[test]
    fn a_moved_sheet_and_its_undo_still_tell_what_was_not_read() {
        let place = r#"<hyperlinks><hyperlink ref="A1" location="A9"/><f:other xmlns:f="urn:f"/></hyperlinks>"#;
        let drawing = r#"<legacyDrawing r:id="rId1"><f:other xmlns:f="urn:f"/></legacyDrawing>"#;
        let mut dropped = elements(&format!("{place}{drawing}"));
        dropped.notes_read(&note_parts("rId1", &[]));
        assert_eq!(dropped.relationships(), Relationships::Dropped);
        let read = dropped.clone();
        for op in [rows_from(1), columns_from(1)] {
            assert_eq!(dropped.moved(op), None);
            assert_eq!(dropped.moved_keeping_tables(op, &[]), None);
        }
        assert_eq!(dropped.moved_elsewhere("Moved"), None);
        let elsewhere = dropped.moved_elsewhere_with_tables("Moved", true, &table_ids(&["rId2"]));
        assert_eq!(elsewhere, None);
        assert_eq!(dropped, read);

        // What was linked goes, and the undo gives it back with the marks.
        let mut kept = elements(place);
        kept.notes_read(&SheetNotes::Unread);
        assert_eq!(kept.relationships(), Relationships::Kept);
        let read = kept.clone();
        assert_eq!(kept.moved(rows_from(1)), Some(read.clone()));
        assert!(!kept.may_follow_rows());
        let mut kept = read.clone();
        assert_eq!(kept.moved_elsewhere("Moved"), Some(read));
        assert!(!kept.may_follow_rows());
    }

    #[test]
    fn a_sheet_that_cannot_be_parsed_tells_that_it_mentions_links() {
        assert!(Elements::unread("<worksheet><a:b/><hyperlinks/>").links_unread());
        assert!(!Elements::unread("<worksheet><a:b/>").may_follow_rows());
    }

    // The file lost a table, and an undo gave it back to the workbook alone.
    #[test]
    fn a_file_that_lost_a_table_takes_the_notes_and_the_tables_it_has() {
        let sheet = noted_beside_tables();
        let read = sheet.notes().unwrap().print();
        let alone = sheet.left_in(Remains::NotesOnly);
        assert_eq!(alone.relationships(), Relationships::NotesOnly);
        assert_eq!(written(&alone), r#"<legacyDrawing r:id="rId1"/>"#);
        assert_eq!(alone.notes().unwrap().print(), read);
        assert_eq!(alone.restored_kinds(), sheet.restored_kinds());

        let both = sheet.left_in(Remains::NotesAndTables);
        assert_eq!(both.relationships(), Relationships::NotesAndTables);
        assert_eq!(written(&both), NOTES_AND_TABLES);
        let allowed = |ids: &[&str]| table_ids(ids).into_iter().collect::<BTreeSet<_>>();
        let (all, lost) = both.with_allowed_table_rels(&allowed(&["rId2", "rId3"]));
        assert!(!lost);
        assert_eq!(all, both);
        let (one, lost) = both.with_allowed_table_rels(&allowed(&["rId3"]));
        assert!(lost);
        assert_eq!(one.table_part_rel_ids(), ["rId3"]);
        assert_eq!(one.relationships(), Relationships::NotesAndTables);
        let (none, lost) = both.with_allowed_table_rels(&BTreeSet::new());
        assert!(lost);
        assert_eq!(none.relationships(), Relationships::NotesOnly);
        assert_eq!(none.notes().unwrap().print(), read);
    }

    // A table the relationships hold but tableParts does not list is loaded and never
    // shifted, so the notes cannot keep the relationships whole.
    #[test]
    fn notes_beside_tables_the_sheet_does_not_list_are_not_kept() {
        let mut unlisted = elements(r#"<legacyDrawing r:id="rId1"/>"#);
        unlisted.notes_read(&note_parts("rId1", &["rId2"]));
        assert_eq!(unlisted.notes(), None);
        unlisted.moved(rows_from(1));
        assert_eq!(unlisted.relationships(), Relationships::Dropped);
        for table_ids in [&["rId2"][..], &["rId2", "rId3", "rId4"]] {
            let mut other = elements(NOTES_AND_TABLES);
            other.notes_read(&note_parts("rId1", table_ids));
            assert_eq!(other.notes(), None, "{table_ids:?}");
        }
    }

    #[test]
    fn notes_go_with_relationships_a_move_elsewhere_drops() {
        let mut sheet = elements(r#"<legacyDrawing r:id="rId1"/>"#);
        sheet.notes_read(&note_parts("rId1", &[]));
        assert!(sheet.notes().is_some());
        sheet.moved_elsewhere("Moved");
        assert_eq!(sheet.relationships(), Relationships::Dropped);
        assert_eq!(sheet.notes(), None);
    }

    #[test]
    fn display_notes_survive_dropped_relationships_and_never_affect_hash_or_restored_kinds() {
        let plain = elements(r#"<drawing r:id="rId2"/><legacyDrawing r:id="rId1"/>"#);
        let mut with_display = plain.clone();
        with_display.notes_read_if_understood(&note_parts("rId1", &[]));
        assert!(with_display.notes().is_none());
        assert_eq!(with_display.cell_notes().len(), 1);
        assert_eq!(hashed(&with_display), hashed(&plain));
        assert_eq!(with_display.kinds(), plain.kinds());
        assert_eq!(with_display.restored_kinds(), plain.restored_kinds());
        assert!(
            !with_display
                .restored_kinds()
                .contains(&Unsupported::Comments)
        );
        assert_eq!(with_display.left_in(Remains::All), plain);
        assert_eq!(
            with_display.left_in(Remains::Nothing),
            plain.left_in(Remains::Nothing)
        );

        let before = with_display.moved_elsewhere("Sheet2").unwrap();
        assert_eq!(before, plain);
        assert_eq!(with_display.relationships(), Relationships::Dropped);
        assert_eq!(with_display.cell_notes().len(), 1);

        let prev = with_display.shift_display_notes(rows_from(1)).unwrap();
        assert_eq!(prev.as_deref().unwrap().len(), 1);
        assert_eq!(with_display.cell_notes()[0].at.to_string(), "A3");
    }
}
