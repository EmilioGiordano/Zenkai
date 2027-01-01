use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use ironcalc::base::types::{SheetState, Workbook};
use ironcalc::export::{LoadCalculation, ValueMetadata, names_a_sheet};
use zenkai_types::SheetZoom;
use zenkai_xlsx_reader::{
    EndSpaces, NamesPlace, PackageLayout, PartNames, SharedStrings, TakenItems, TextUsers,
};

use crate::error::EngineError;
use crate::excel_request::PivotTables;
use crate::external_links::names_unlisted;
use crate::file::Unsupported;
use crate::fingerprint::{
    BookPrint, FilterArea, ROW_PRINT_BUDGET_BYTES, SheetPrint, book_print, filter_areas,
    name_formulas, sheet_print,
};
use crate::held::Held;
use crate::replaced_errors::{ReplacedErrors, StoredErrors};
use crate::save::ModelData;
use crate::sheet_elements::{CopiedAround, Relationships};
use crate::sheet_notes::NotesStorage;
use crate::sheet_settings::{Carried, CopySource};
use crate::sheet_zoom::sheet_zooms;
use crate::style_growth::StylesBase;
use crate::table_headers::tables_on;

// A file is taken as unchanged on disk while its length and modification time are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    len: u64,
    modified: SystemTime,
}

impl Stamp {
    // Matches no file, so a path that could not be stamped is asked about on the next save.
    pub(crate) fn never_matching() -> Stamp {
        Stamp {
            len: u64::MAX,
            modified: SystemTime::UNIX_EPOCH,
        }
    }

    pub fn modified(&self) -> SystemTime {
        self.modified
    }

    pub fn of(path: &Path) -> io::Result<Stamp> {
        let metadata = std::fs::metadata(path)?;
        Ok(Stamp {
            len: metadata.len(),
            modified: metadata.modified()?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Strings {
    Absent,
    Aligned(FileStrings),
}

// A shared strings part that holds the model's first `count` strings in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileStrings {
    pub(crate) count: usize,
    pub(crate) spaces: EndSpaces,
    // Never less than the part takes: a copy may drop its counts.
    pub(crate) bytes: u64,
    pub(crate) users: TextUsers,
    // The numbers, in order, of the strings no cell held, which are empty in it. A save that
    // copies the part writes back those a cell holds again.
    pub(crate) emptied: Arc<[usize]>,
    // The items of `emptied` that held fonts or readings, which the model does not have.
    pub(crate) taken: Arc<BTreeMap<usize, Arc<str>>>,
}

// Whether the file holds the metadata part a dynamic array formula's cm="1" points into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Metadata {
    Written,
    Unknown,
}

impl Metadata {
    // Only the file the model was read from is `Unknown`, and every save that writes a metadata
    // part of its own makes the file `Written`: a `vm` read with the model points into the
    // part only while the file still holds it, even after an undo brings the cell back.
    pub(crate) fn value_metadata(self) -> ValueMetadata {
        match self {
            Metadata::Unknown => ValueMetadata::Kept,
            Metadata::Written => ValueMetadata::Dropped,
        }
    }
}

// What the file still holds of a sheet's elements that only a save into that same file
// writes back (`sheet_elements`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Remains {
    // Everything the sheet was read with, and its relationships part.
    All,
    // Only its surviving table relationships remain in the file's relationships part.
    TablesOnly,
    // Only the relationships of its notes, and nothing pointing at a table.
    NotesOnly,
    // Only the relationships of its notes and of its surviving tables.
    NotesAndTables,
    // Its elements, without the relationships part or anything pointing into it.
    Unlinked,
    // As `Unlinked`, by a save that found a header that did not name its column. The parts of its
    // tables are still in the file, and it links them again once the headers do.
    Unmatched,
    // As `Unmatched`, once a save linked the tables again. Its notes stay in parts of their own.
    Relinked,
    // Only the few a whole save writes too, which wrote the sheet from the model.
    Nothing,
    // As `Nothing`, with the links to its tables.
    TablesAlone,
}

impl Remains {
    pub(crate) fn unlinked(self) -> Remains {
        match self {
            Remains::All
            | Remains::TablesOnly
            | Remains::NotesOnly
            | Remains::NotesAndTables
            | Remains::Relinked
            | Remains::Unlinked => Remains::Unlinked,
            Remains::Unmatched | Remains::Nothing => self,
            Remains::TablesAlone => Remains::Nothing,
        }
    }

    // What is left in the file by a save that cannot tell its tables from their headers.
    pub(crate) fn unmatched(self) -> Remains {
        match self {
            Remains::All
            | Remains::TablesOnly
            | Remains::NotesAndTables
            | Remains::Relinked
            | Remains::Unmatched => Remains::Unmatched,
            Remains::NotesOnly | Remains::Unlinked => Remains::Unlinked,
            Remains::Nothing | Remains::TablesAlone => Remains::Nothing,
        }
    }

    // What the file holds once the sheet is rewritten into it, keeping its relationships
    // part or not. The sheet is written from what the file held (`Elements::left_in`), so
    // `relationships` never tells of more than that.
    pub(crate) fn rewritten(self, relationships: Relationships) -> Remains {
        let left = match relationships {
            Relationships::Kept => return self,
            Relationships::TablesOnly => Remains::TablesOnly,
            Relationships::NotesOnly => Remains::NotesOnly,
            Relationships::NotesAndTables => Remains::NotesAndTables,
            Relationships::Dropped => return self.unlinked(),
        };
        match self {
            Remains::All | Remains::TablesOnly | Remains::NotesOnly | Remains::NotesAndTables => {
                left
            }
            Remains::Relinked | Remains::TablesAlone if !left.links_tables() => self.unlinked(),
            Remains::Unlinked
            | Remains::Unmatched
            | Remains::Relinked
            | Remains::Nothing
            | Remains::TablesAlone => self,
        }
    }

    pub(crate) fn links_tables(self) -> bool {
        match self {
            Remains::All
            | Remains::TablesOnly
            | Remains::NotesAndTables
            | Remains::Relinked
            | Remains::TablesAlone => true,
            Remains::NotesOnly | Remains::Unlinked | Remains::Unmatched | Remains::Nothing => false,
        }
    }
}

// A sheet some save took out of the file, which an undo may bring back.
#[derive(Clone, Debug)]
pub(crate) struct TakenOut {
    id: u32,
    // `Contents::deletion` of the last file that held it.
    deletion: u64,
    held: BTreeSet<Unsupported>,
}

// Note parts created by Zenkai for a sheet whose `Carried` does not name the file's own parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AllocatedNotes {
    pub(crate) comments: String,
    pub(crate) drawing: String,
    pub(crate) drawing_rel_id: String,
    pub(crate) comments_rel_id: String,
    pub(crate) shape_block: u32,
    // Of the notes they hold: an undo takes away those created, never those read.
    pub(crate) storage: NotesStorage,
}

// What a save knows about the file it writes before the rename gives it a stamp.
#[derive(Clone, Debug)]
pub(crate) struct Contents {
    pub(crate) worksheets: Vec<String>,
    pub(crate) strings: Strings,
    pub(crate) styles: StylesBase,
    pub(crate) book: BookPrint,
    // The filter ranges the workbook part names, by sheet position.
    pub(crate) filters: Vec<Option<FilterArea>>,
    // The formulas of the defined names it holds, as `name_formulas` tells them.
    pub(crate) names: Vec<u64>,
    pub(crate) names_place: NamesPlace,
    pub(crate) sheets: Vec<SheetPrint>,
    // By sheet position. Kept out of the prints: a zoom is written in place, so it alone
    // never makes a save write a sheet again.
    pub(crate) zooms: Vec<SheetZoom>,
    // The sheet the file opens on. A save that copies the workbook part keeps it.
    pub(crate) selected: usize,
    pub(crate) metadata: Metadata,
    pub(crate) held: Held,
    // By position, as `worksheets`.
    pub(crate) remains: Vec<Remains>,
    // The model's id of each sheet, by position, as `worksheets`.
    pub(crate) sheet_ids: Vec<u32>,
    // `Carried::copy_sources` when the file was written: the save that wrote it said what those
    // copies lack.
    pub(crate) copy_sources: HashMap<u32, CopySource>,
    // By position, as `worksheets`.
    pub(crate) sheet_names: Vec<String>,
    // By position, as `worksheets`.
    pub(crate) sheet_states: Vec<SheetState>,
    // Table part digests currently on disk, keyed by exact archive part name.
    pub(crate) table_digests: HashMap<String, u64>,
    // For sheets whose `.rels` was pruned, the table relationship IDs still present in it.
    pub(crate) kept_table_rels: Vec<Option<BTreeSet<String>>>,
    // By position, as `worksheets`: note parts written for sheets whose carried notes did not
    // come from those parts of the file on disk.
    pub(crate) allocated_notes: Vec<Option<AllocatedNotes>>,
    // The losses `Carried` counted when the file was written: it lacks those, and only
    // later ones are still in it.
    pub(crate) losses_through: u64,
    // `Carried::deletion` when the file was written. A deleted sheet changes what the others
    // read, also in what a save copies without reading.
    pub(crate) deletion: u64,
    pub(crate) taken_out: Vec<TakenOut>,
    // By position, as `worksheets`: whether the part holds something Excel refuses, which an
    // earlier Zenkai wrote. The next save writes the sheet whole, edited or not.
    pub(crate) refused_by_excel: Vec<bool>,
    // By position, as `worksheets`.
    pub(crate) stored_errors: Vec<StoredErrors>,
    // How many links to other workbooks its workbook part lists.
    pub(crate) links: usize,
    // `AsSet` for a file just read, whose settings hold what it asks for, unless it asks because
    // of its circles (`SavedSlot::asks_for_circles`).
    pub(crate) load: LoadCalculation,
    pub(crate) pivot_tables: PivotTables,
}

impl Contents {
    // Where each sheet of `book` is in the file, None for a new one, which may have the id of one
    // of `deleted`. Nothing when the file holds another sheet the book does not.
    pub(crate) fn origins(
        &self,
        book: &Workbook,
        deleted: &HashSet<u32>,
    ) -> Option<Vec<Option<usize>>> {
        let places: HashMap<u32, usize> = self
            .sheet_ids
            .iter()
            .enumerate()
            .map(|(place, id)| (*id, place))
            .filter(|(id, _)| !deleted.contains(id))
            .collect();
        let mut origins = Vec::with_capacity(book.worksheets.len());
        for sheet in &book.worksheets {
            origins.push(places.get(&sheet.sheet_id).copied());
        }
        let found = origins.iter().flatten().collect::<HashSet<_>>().len();
        (found == places.len()).then_some(origins)
    }

    // Where each of `ids`, the sheets of `book`, is in the file, None for one it does not hold.
    pub(crate) fn places_of(
        &self,
        ids: &[u32],
        book: &Workbook,
        carried: &Carried,
    ) -> Vec<Option<usize>> {
        let reused = self.reused_ids(book, carried);
        let places: HashMap<u32, usize> = self.sheet_ids.iter().copied().zip(0..).collect();
        let place = |id: &u32| places.get(id).filter(|_| !reused.contains(id)).copied();
        ids.iter().map(place).collect()
    }

    pub(crate) fn copied_around(&self, id: u32) -> CopiedAround {
        let Some(place) = self.sheet_ids.iter().position(|own| *own == id) else {
            return CopiedAround::default();
        };
        CopiedAround {
            notes: self.remains.get(place) == Some(&Remains::All),
            links: self.held.has_element(place, Unsupported::Hyperlinks),
        }
    }

    // The ids of the sheets of the file that another sheet of `book` has now: the next one added
    // takes that of a sheet whose adding was undone after the save.
    pub(crate) fn reused_ids(&self, book: &Workbook, carried: &Carried) -> HashSet<u32> {
        let sources = carried.copy_sources();
        let in_file: HashSet<u32> = self.sheet_ids.iter().copied().collect();
        sheet_ids(book)
            .into_iter()
            .filter(|id| in_file.contains(id))
            .filter(|id| self.copy_sources.get(id) != sources.get(id))
            .collect()
    }

    // As if the file held the sheets of `data` where they are now, the new ones visible, empty and
    // in the parts a save writes them to, and none of `deleted`. `prints` are those of the sheets
    // of `data`.
    pub(crate) fn arranged(
        &self,
        origins: &[Option<usize>],
        data: ModelData<'_>,
        prints: &[SheetPrint],
        deleted: &HashSet<u32>,
    ) -> Contents {
        let last_number = self
            .worksheets
            .iter()
            .filter_map(|part| {
                let stem = part.strip_suffix(".xml")?;
                let digits = stem.trim_start_matches(|c: char| !c.is_ascii_digit());
                digits.parse::<u32>().ok()
            })
            .fold(0u64, |last, number| last.max(u64::from(number)));
        let mut new_parts =
            (last_number + 1..).map(|number| format!("xl/worksheets/sheet{number}.xml"));
        let mut worksheets = arranged(&self.worksheets, origins, String::new());
        for part in worksheets.iter_mut().filter(|part| part.is_empty()) {
            *part = new_parts.next().unwrap_or_default();
        }
        let names_now = sheet_names(data.book);
        let sheets = origins.iter().zip(prints).map(|(origin, now)| {
            let in_file = origin.and_then(|place| self.sheets.get(place));
            in_file.unwrap_or(now).clone()
        });
        let sheet_names = origins.iter().zip(names_now).map(|(origin, now)| {
            let in_file = origin.and_then(|place| self.sheet_names.get(place));
            in_file.cloned().unwrap_or(now)
        });
        let selected = origins
            .iter()
            .position(|origin| *origin == Some(self.selected));
        Contents {
            worksheets,
            sheets: sheets.collect(),
            sheet_ids: sheet_ids(data.book),
            sheet_names: sheet_names.collect(),
            sheet_states: arranged(&self.sheet_states, origins, SheetState::Visible),
            filters: arranged(&self.filters, origins, None),
            zooms: arranged(&self.zooms, origins, SheetZoom::default()),
            selected: selected.unwrap_or(self.selected),
            book: self.book.without_sheets(deleted),
            names: self.book.left_of(&self.names, deleted),
            held: self.held.arranged(origins),
            remains: arranged(&self.remains, origins, Remains::Nothing),
            kept_table_rels: arranged(&self.kept_table_rels, origins, None),
            allocated_notes: arranged(&self.allocated_notes, origins, None),
            refused_by_excel: arranged(&self.refused_by_excel, origins, false),
            stored_errors: arranged(
                &self.stored_errors,
                origins,
                StoredErrors::Replaced(ReplacedErrors::default()),
            ),
            ..self.clone()
        }
    }

    // What the copies made since lack of the sheets they were made from, as the file holds them.
    // For a copy of a sheet the file does not hold, itself a copy, that is the one before it.
    pub(crate) fn left_out_of_copies(&self, carried: &Carried) -> BTreeSet<Unsupported> {
        let made_since = carried
            .copy_sources()
            .iter()
            .filter(|(copy, source)| self.copy_sources.get(copy) != Some(source));
        made_since
            .filter_map(|(copy, source)| {
                let source = source
                    .chain()
                    .filter(|source| carried.copied_from_file(source, self.deletion))
                    .find_map(|source| {
                        self.sheet_ids.iter().position(|id| *id == source.sheet_id)
                    })?;
                let written = carried.kinds_written_whole(*copy);
                Some(&self.held.of_sheet(source) - &written)
            })
            .flatten()
            .collect()
    }

    // What the file held of the sheets that are back in the book since a save took them out, and
    // `written`, what a save writes of each sheet of the book, lacks.
    pub(crate) fn lost_with_deletions(
        &self,
        data: ModelData<'_>,
        carried: &Carried,
        written: &[BTreeSet<Unsupported>],
    ) -> BTreeSet<Unsupported> {
        let mut lost = BTreeSet::new();
        for (id, written) in sheet_ids(data.book).into_iter().zip(written) {
            let back = self
                .taken_out
                .iter()
                .filter(|sheet| sheet.id == id && !carried.deleted_since(id, sheet.deletion));
            lost.extend(back.flat_map(|sheet| &sheet.held - written));
        }
        lost
    }

    // The `taken_out` of the file a save of `data` writes after this one.
    pub(crate) fn taken_out_by(&self, data: ModelData<'_>, carried: &Carried) -> Vec<TakenOut> {
        let live: HashSet<u32> = sheet_ids(data.book).into_iter().collect();
        let in_file = self
            .sheet_ids
            .iter()
            .enumerate()
            .map(|(index, id)| TakenOut {
                id: *id,
                deletion: self.deletion,
                held: self.held.of_sheet(index),
            });
        self.taken_out
            .iter()
            .cloned()
            .chain(in_file)
            .filter(|sheet| !sheet.held.is_empty())
            .filter(|sheet| {
                !live.contains(&sheet.id) || carried.deleted_since(sheet.id, sheet.deletion)
            })
            .collect()
    }

    // By the sheet's own id, as the sheets may have moved. A sheet the file lacks has none.
    pub(crate) fn stored_errors_of(&self, sheet_id: u32) -> Option<StoredErrors> {
        let index = self.sheet_ids.iter().position(|id| *id == sheet_id)?;
        self.stored_errors.get(index).copied()
    }

    pub(crate) fn keep_taken_items(&mut self, items: TakenItems) {
        if let Strings::Aligned(file) = &mut self.strings
            && !items.is_empty()
        {
            let items = items
                .into_iter()
                .map(|(number, item)| (number, item.into()));
            Arc::make_mut(&mut file.taken).extend(items);
        }
    }

    pub(crate) fn record_allocated_notes(&mut self, added: Vec<(String, AllocatedNotes)>) {
        for (sheet_part, alloc) in added {
            if let Some(index) = self
                .worksheets
                .iter()
                .position(|part| part.eq_ignore_ascii_case(&sheet_part))
            {
                self.held.note_parts_added(index, &alloc.drawing);
                if let Some(slot) = self.allocated_notes.get_mut(index) {
                    *slot = Some(alloc);
                }
            }
        }
    }

    pub(crate) fn set_allocated_notes(&mut self, allocated: Vec<Option<AllocatedNotes>>) {
        for (index, alloc) in allocated.iter().enumerate() {
            if let Some(alloc) = alloc {
                self.held.note_parts_added(index, &alloc.drawing);
            }
        }
        self.allocated_notes = allocated;
    }

    // For the sheets in `parts`, whose zoom could not be written over that of `file`.
    pub(crate) fn keep_zooms_of(&mut self, file: &Contents, parts: &[String]) {
        for (index, part) in self.worksheets.iter().enumerate() {
            if parts.contains(part)
                && let (Some(zoom), Some(in_file)) =
                    (self.zooms.get_mut(index), file.zooms.get(index))
            {
                *zoom = *in_file;
            }
        }
    }

    // The sheet on screen could not take the place of the one `file` has in front.
    pub(crate) fn keep_front_of(&mut self, file: &Contents) {
        let in_file = file.sheet_ids.get(file.selected);
        let place = self.sheet_ids.iter().position(|id| Some(id) == in_file);
        self.selected = place.unwrap_or(self.selected);
    }

    // Whether each copy made since was made from a sheet of the file. One made from another copy,
    // or from a sheet an undo brought back, may lack what a deleted sheet held.
    fn traces_copies(&self, carried: &Carried, in_file: &HashSet<u32>) -> bool {
        carried
            .copy_sources()
            .iter()
            .filter(|(copy, source)| self.copy_sources.get(copy) != Some(source))
            .all(|(_, source)| {
                in_file.contains(&source.sheet_id)
                    && carried.copied_from_file(source, self.deletion)
            })
    }

    // What only sheets that are gone from the book held, which no save can lose. Tables and
    // validations have rules of their own.
    fn gone_with_sheets(&self, data: ModelData<'_>, carried: &Carried) -> BTreeSet<Unsupported> {
        // A deletion is known by the id of its sheet, which a damaged file gives to two.
        let ids: HashSet<u32> = self.sheet_ids.iter().copied().collect();
        if ids.len() != self.sheet_ids.len() || !self.traces_copies(carried, &ids) {
            return BTreeSet::new();
        }
        let live: HashSet<u32> = sheet_ids(data.book).into_iter().collect();
        let is_gone =
            |id: u32, deletion: u64| !live.contains(&id) || carried.deleted_since(id, deletion);
        let (gone, left): (Vec<usize>, Vec<usize>) = (0..self.sheet_ids.len())
            .partition(|&index| is_gone(self.sheet_ids[index], self.deletion));
        let taken_out = self
            .taken_out
            .iter()
            .filter(|sheet| is_gone(sheet.id, sheet.deletion))
            .flat_map(|sheet| sheet.held.iter().copied());
        let mut kinds: BTreeSet<Unsupported> = gone
            .into_iter()
            .flat_map(|index| self.held.of_sheet(index))
            .chain(taken_out)
            .collect();
        let mut still_held = self.left_out_of_copies(carried);
        still_held.extend(left.into_iter().flat_map(|index| self.held.of_sheet(index)));
        still_held.extend([Unsupported::Tables, Unsupported::DataValidation]);
        kinds.retain(|kind| !still_held.contains(kind) && self.held.goes_with_sheets(*kind));
        kinds
    }

    // What the file holds that a save writing every part leaves out. Excel deletes a sheet's
    // tables with it: those only deleted sheets linked are no loss while no sheet left has one.
    // `written` is what that save writes of each sheet.
    pub(crate) fn left_out_whole(
        &self,
        data: ModelData<'_>,
        carried: &Carried,
        written: &[BTreeSet<Unsupported>],
    ) -> BTreeSet<Unsupported> {
        let mut held = &self.held.all() - &self.gone_with_sheets(data, carried);
        let live: HashSet<u32> = sheet_ids(data.book).into_iter().collect();
        let linking_live: Vec<bool> = self
            .sheet_ids
            .iter()
            .enumerate()
            .filter(|(index, _)| self.held.links_to(*index, Unsupported::Tables))
            .map(|(_, id)| live.contains(id))
            .collect();
        let live_tables = carried.holds_tables()
            || data
                .book
                .worksheets
                .iter()
                .any(|sheet| !tables_on(data.book, sheet).is_empty());
        if !linking_live.is_empty() && !linking_live.contains(&true) && !live_tables {
            held.remove(&Unsupported::Tables);
        }
        if !self.loses_validations(data, carried, written) {
            held.remove(&Unsupported::DataValidation);
        }
        held
    }

    pub(crate) fn sheets_with_tables(&self) -> HashSet<u32> {
        let ids = self.sheet_ids.iter().enumerate();
        ids.filter(|(index, _)| self.held.links_to(*index, Unsupported::Tables))
            .map(|(_, id)| *id)
            .collect()
    }

    // Those of a deleted sheet go with it. What the file holds of a sheet tells what it still
    // can lose; a sheet added since, as a copy of another, tells it itself.
    fn loses_validations(
        &self,
        data: ModelData<'_>,
        carried: &Carried,
        written: &[BTreeSet<Unsupported>],
    ) -> bool {
        let kind = Unsupported::DataValidation;
        let reused = self.reused_ids(data.book, carried);
        let in_file: HashMap<u32, bool> = (0..)
            .zip(&self.sheet_ids)
            .filter(|(_, id)| !carried.deleted_since(**id, self.deletion) && !reused.contains(id))
            .map(|(index, id)| (*id, self.held.has_element(index, kind)))
            .collect();
        self.held.in_other_parts(kind)
            || sheet_ids(data.book)
                .into_iter()
                .zip(written)
                .filter(|(_, kinds)| !kinds.contains(&kind))
                .any(|(id, _)| match in_file.get(&id) {
                    Some(held) => *held,
                    None => carried.validations_lost(id),
                })
    }
}

pub(crate) fn sheet_names(book: &Workbook) -> Vec<String> {
    let names = book.worksheets.iter().map(|sheet| sheet.name.clone());
    names.collect()
}

// What the file keeps by sheet, with each one where `origins` puts it and `new` for a new one.
pub(crate) fn arranged<T: Clone>(by_sheet: &[T], origins: &[Option<usize>], new: T) -> Vec<T> {
    let in_file = |origin: &Option<usize>| origin.and_then(|place| by_sheet.get(place));
    let placed = origins.iter().map(in_file);
    placed.map(|held| held.unwrap_or(&new).clone()).collect()
}

pub(crate) fn sheet_states(book: &Workbook) -> Vec<SheetState> {
    let states = book.worksheets.iter().map(|sheet| sheet.state.clone());
    states.collect()
}

// Whether a save can change which sheets a file lists, and their names, in place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SheetList {
    #[default]
    Editable,
    // Some part names a renamed sheet where a save cannot follow it, or has what a new one needs,
    // or the workbook part does not say where its calculation options are.
    Refused,
}

pub(crate) fn sheet_ids(book: &Workbook) -> Vec<u32> {
    book.worksheets.iter().map(|sheet| sheet.sheet_id).collect()
}

// The workbook's file on disk as it was last read or written, so a save can copy the
// parts that did not change since.
#[derive(Debug)]
pub(crate) struct SavedFile {
    pub(crate) path: PathBuf,
    pub(crate) stamp: Stamp,
    pub(crate) contents: Contents,
    // Worksheet parts a row-level save found it cannot splice, so the next save writes them
    // whole instead of finding out again after the work is done, and those an open found with
    // misplaced elements, which a splice would leave there.
    pub(crate) unspliceable: Vec<String>,
    pub(crate) sheet_list: SheetList,
}

impl SavedFile {
    // Only into a file of its own kind: the parts of an .xlsm are not those of an .xlsx.
    // Whether the file is still as it was is checked by the save, outside the lock.
    pub(crate) fn same_kind(&self, target: &Path) -> bool {
        let extension = |path: &Path| {
            path.extension()
                .map(|extension| extension.to_ascii_lowercase())
        };
        extension(&self.path) == extension(target)
    }
}

// The file a workbook was opened from or last saved to, whether or not a save can copy
// from it: a save to that path must find it as it was, or ask.
#[derive(Clone, Debug)]
pub(crate) struct KnownFile {
    pub(crate) path: PathBuf,
    pub(crate) stamp: Stamp,
}

// Two spellings of one file are one file; a path that does not resolve is only itself, so a
// Save As to a name that does not exist yet is never taken for the workbook's own file.
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[derive(Debug, Default)]
struct Remembered {
    file: Option<Arc<SavedFile>>,
    known: Option<Arc<KnownFile>>,
    // The file whose folder the relative links are read from, None when it is not known. A
    // copy for recovery has those of the file it was made from.
    links_of: Option<PathBuf>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SavedSlot(Arc<Mutex<Remembered>>);

impl SavedSlot {
    fn lock(&self) -> std::sync::MutexGuard<'_, Remembered> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn current(&self) -> Option<Arc<SavedFile>> {
        self.lock().file.clone()
    }

    // Only the file saves copy from; what is known of the path on disk stays.
    pub(crate) fn set(&self, file: Option<SavedFile>) {
        self.lock().file = file.map(Arc::new);
    }

    // The file just read asks for a calculation because of its circles, and the settings of
    // `book` no longer do. Nothing else holds the file yet.
    pub(crate) fn asks_for_circles(&self, book: &Workbook) {
        let print = book_print(book);
        let mut held = self.lock();
        match print {
            Ok(print) => {
                if let Some(file) = held.file.as_mut().and_then(Arc::get_mut) {
                    file.contents.book = print;
                    file.contents.load = LoadCalculation::Full;
                }
            }
            Err(error) => {
                tracing::warn!(%error, "the first save writes the whole file");
                held.file = None;
            }
        }
    }

    pub(crate) fn links_of(&self) -> Option<PathBuf> {
        self.lock().links_of.clone()
    }

    pub(crate) fn read_links_of(&self, file: Option<&Path>) {
        self.lock().links_of = file.map(Path::to_path_buf);
    }

    // Links that nobody knows where to read from stay so.
    pub(crate) fn links_moved_to(&self, file: &Path) {
        let mut held = self.lock();
        if held.links_of.is_some() {
            held.links_of = Some(file.to_path_buf());
        }
    }

    pub(crate) fn known(&self) -> Option<Arc<KnownFile>> {
        self.lock().known.clone()
    }

    pub(crate) fn set_known(&self, known: Option<KnownFile>) {
        self.lock().known = known.map(Arc::new);
    }

    // The file at `from` can be found at `to` from now on, unchanged.
    pub(crate) fn moved(&self, from: &Path, to: &Path) {
        let mut held = self.lock();
        if let Some(file) = held.file.as_ref().filter(|file| file.path == from) {
            let file = SavedFile {
                path: to.to_path_buf(),
                stamp: file.stamp,
                contents: file.contents.clone(),
                unspliceable: file.unspliceable.clone(),
                sheet_list: file.sheet_list,
            };
            held.file = Some(Arc::new(file));
        }
        if let Some(known) = held.known.as_ref().filter(|known| known.path == from) {
            let known = KnownFile {
                path: to.to_path_buf(),
                stamp: known.stamp,
            };
            held.known = Some(Arc::new(known));
        }
    }

    // A slot that holds another file than `base` by now is left alone.
    pub(crate) fn forget(&self, base: &Arc<SavedFile>) {
        let mut held = self.lock();
        if held
            .file
            .as_ref()
            .is_some_and(|held| Arc::ptr_eq(held, base))
        {
            held.file = None;
        }
    }

    // Keeps the file `base` for later saves, minus the splice of `part`. A slot that holds
    // another file by now is left alone.
    pub(crate) fn refuse_splice(&self, base: &Arc<SavedFile>, parts: Vec<String>) {
        let mut unspliceable = base.unspliceable.clone();
        unspliceable.extend(parts);
        self.refuse(base, unspliceable, base.sheet_list);
    }

    // As `refuse_splice`, for the list of its sheets.
    pub(crate) fn refuse_sheet_list(&self, base: &Arc<SavedFile>) {
        self.refuse(base, base.unspliceable.clone(), SheetList::Refused);
    }

    fn refuse(&self, base: &Arc<SavedFile>, unspliceable: Vec<String>, sheet_list: SheetList) {
        let mut held = self.lock();
        if !held
            .file
            .as_ref()
            .is_some_and(|held| Arc::ptr_eq(held, base))
        {
            return;
        }
        held.file = Some(Arc::new(SavedFile {
            path: base.path.clone(),
            stamp: base.stamp,
            contents: base.contents.clone(),
            unspliceable,
            sheet_list,
        }));
    }
}

pub(crate) fn sheet_prints(
    data: ModelData<'_>,
    carried: &Carried,
) -> Result<Vec<SheetPrint>, EngineError> {
    let mut budget = ROW_PRINT_BUDGET_BYTES;
    data.book
        .worksheets
        .iter()
        .zip(data.formulas)
        .map(|(sheet, formulas)| {
            let moves = carried.moves(sheet.sheet_id);
            sheet_print(
                sheet,
                formulas,
                carried.written(sheet).as_deref(),
                moves,
                &mut budget,
            )
        })
        .collect()
}

pub(crate) fn selected_sheet(book: &Workbook) -> usize {
    book.views.get(&0).map_or(0, |view| view.sheet as usize)
}

// Where an opened file's parts are and what they hold that Zenkai does not model.
pub(crate) struct OpenedParts {
    pub(crate) layout: PackageLayout,
    pub(crate) held: Held,
}

// A file just read by the streaming reader, unchanged on disk while it was read.
pub(crate) struct FileOnDisk<'a> {
    pub(crate) path: &'a Path,
    pub(crate) stamp: Stamp,
    pub(crate) parts: OpenedParts,
}

// Judged on the formulas the model read, before anything edits them. Only what Excel is known
// to refuse counts: a sheet it may have written itself stays as it is, though a save never
// shares all it finds shared.
fn refused_by_excel(layout: &PackageLayout, data: ModelData<'_>, links: usize) -> Vec<bool> {
    (0..layout.worksheets.len())
        .map(|index| {
            let formulas = data.formulas.get(index);
            let refused_value = layout.refused_values.get(index) == Some(&true);
            refused_value
                || formulas.is_some_and(|formulas| names_unlisted(data.book, formulas, links))
                || layout.shared_formulas.get(index).is_some_and(|shared| {
                    shared.iter().any(|&number| {
                        usize::try_from(number)
                            .ok()
                            .and_then(|number| formulas?.get(number))
                            .is_some_and(|(formula, _)| names_a_sheet(formula))
                    })
                })
        })
        .collect()
}

// When a save could copy from the file: its strings and cell formats line up with the
// model's, so a rewritten sheet's indexes mean the same there, and each part name is there once, so
// the part a save rewrites is the one a reader reads. `data` must still hold the values
// the file stores, before any recalculation.
pub(crate) fn opened(
    FileOnDisk {
        path,
        stamp,
        parts: OpenedParts { layout, held },
    }: FileOnDisk<'_>,
    data: ModelData<'_>,
    carried: &Carried,
) -> Option<SavedFile> {
    let strings = match layout.shared_strings {
        SharedStrings::Absent => Strings::Absent,
        SharedStrings::Aligned {
            items,
            bytes,
            spaces,
            users,
        } => Strings::Aligned(FileStrings {
            count: items,
            spaces,
            bytes,
            users,
            emptied: Arc::default(),
            taken: Arc::default(),
        }),
        SharedStrings::Unaligned => {
            tracing::info!("the shared strings do not line up; the first save writes everything");
            return None;
        }
    };
    let aligned = layout.worksheets.len() == data.book.worksheets.len()
        && layout.part_names == PartNames::Unique;
    if !aligned {
        tracing::info!("the sheet parts do not line up; the first save writes everything");
        return None;
    }
    let refused_by_excel = refused_by_excel(&layout, data, carried.links().listed());
    let is_misplaced = |id: u32| carried.get(id).is_some_and(|settings| settings.misplaced);
    let misplaced: Vec<String> = data
        .book
        .worksheets
        .iter()
        .zip(&layout.worksheets)
        .filter(|(sheet, _)| is_misplaced(sheet.sheet_id))
        .map(|(_, part)| part.clone())
        .collect();
    let prints = StylesBase::opened(layout.styles, &data.book.styles).and_then(|styles| {
        let book = book_print(data.book)?;
        Ok((styles, book, sheet_prints(data, carried)?))
    });
    match prints {
        Ok((None, ..)) => {
            tracing::info!("the styles do not line up; the first save writes everything");
            None
        }
        Ok((Some(styles), book, sheets)) => Some(SavedFile {
            path: path.to_path_buf(),
            stamp,
            contents: Contents {
                remains: vec![Remains::All; layout.worksheets.len()],
                sheet_ids: sheet_ids(data.book),
                copy_sources: carried.copy_sources().clone(),
                sheet_names: sheet_names(data.book),
                sheet_states: sheet_states(data.book),
                kept_table_rels: vec![None; layout.worksheets.len()],
                allocated_notes: vec![None; layout.worksheets.len()],
                table_digests: carried.table_digests(),
                worksheets: layout.worksheets,
                strings,
                styles,
                book,
                filters: filter_areas(data.book),
                names: name_formulas(data.book),
                names_place: layout.names_place,
                stored_errors: sheets
                    .iter()
                    .map(|print| StoredErrors::read(print.replaced_errors()))
                    .collect(),
                sheets,
                zooms: sheet_zooms(data.book, carried),
                selected: selected_sheet(data.book),
                metadata: Metadata::Unknown,
                pivot_tables: PivotTables::of(&held),
                held,
                losses_through: carried.losses(),
                deletion: carried.deletion(),
                taken_out: Vec::new(),
                refused_by_excel,
                links: carried.links().listed(),
                load: LoadCalculation::AsSet,
            },
            unspliceable: misplaced,
            sheet_list: SheetList::Editable,
        }),
        Err(error) => {
            tracing::warn!(%error, "the first save writes the whole file");
            None
        }
    }
}
