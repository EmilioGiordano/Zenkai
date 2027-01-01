// A save that starts from the file on disk: every part the workbook did not change is
// copied without inflating it, and only the changed sheets, or their changed rows, are
// written again.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{BufWriter, Seek, Write};
use std::sync::Arc;

use ironcalc::base::types::{DefinedName, SheetState, Workbook, Worksheet};
use ironcalc::export::{LoadCalculation, get_defined_name_formulas, get_filter_database_xml};
use zenkai_xlsx_reader::{
    AddedSheet, BaseFacts, BasePackage, CONTENT_TYPES_PART, EndSpaces, ExternalLink,
    FILTER_DATABASE, MovedLinks, NameFormula, NamesPlace, OtherSheet, PackageLists, ReadError,
    Removal, RemovedSheet, RenamedSheet, RowFormulas, SHARED_STRINGS_PART, STYLES_PART,
    SheetRenames, SheetStates, StringChanges, StyleAppendix, TabMark, TakenItems, TextUsers,
    ViewEdit, WORKBOOK_PART, Written, active_sheets, allocate_note_parts, cannot_splice,
    content_types_with_notes, is_cannot_splice, may_read_several_sheets, normalized_part_name,
    relationships_part, shared_strings_part, sheet_rels_with_notes, with_first_window_on,
    with_full_calculation, with_sheets_in_order,
};

use crate::circular_errors::{CircularErrors, changed_load, load_calculation};
use crate::error::EngineError;
use crate::excel_request::{PivotTables, asked_load};
use crate::external_links::NamedLinks;
use crate::file::Unsupported;
use crate::fingerprint::{BookPrint, DynamicArrays, SheetPrint, filter_areas, name_formulas};
use crate::held::Held;
use crate::new_notes::{ShapeBlocks, empty_comments_bytes, empty_vml_bytes};
use crate::old_parts::write_while_checking;
use crate::save::{
    Asked, History, ModelData, SHEET_BUFFER_BYTES, SaveTarget, SheetJob, rejected, sheet_job,
    write_sheet,
};
use crate::save_parts::{Packing, PartWriter};
use crate::save_rows::{RowCopy, RowJob, dirty_blocks, row_job, write_rows};
use crate::saved::{
    AllocatedNotes, Contents, FileStrings, Metadata, Remains, SavedFile, SheetList, Strings,
    selected_sheet, sheet_ids, sheet_names, sheet_states,
};
use crate::sheet_elements::{Elements, Relationships};
use crate::sheet_notes::{Notes, NotesStorage};
use crate::sheet_settings::{Carried, SheetSettings};
use crate::sheet_zoom::{sheet_zooms, zoom_edit};
use crate::table_cells::TablesAsCells;
use crate::table_headers::{headers_match, tables_on};
use crate::table_links::{STRICT_NAMESPACES, TableLink, table_relationships};
use crate::table_range::tables_valid_on_sheet;
use crate::table_references::{forget_dropped_tables, kept_tables, names_any_table};
use crate::table_shift::{CarriedTable, SheetTables, xml_digest};
use crate::text_runs::TextRuns;
use crate::unused_texts::{
    EMPTY_ITEM, TextLimits, fits, packing, unused_in, used_among, with_equal_texts, without_unused,
};
use crate::whole_tables::WholeTables;

const EXTERNAL_LINK_RELATIONSHIPS: &str = "xl/externallinks/_rels/";
// Looking through this much XML takes a few milliseconds, against tens of microseconds to spawn
// the thread that does it.
const MIN_BYTES_READ_BESIDE: u64 = 256 * 1024;

enum SheetPatch {
    Whole(Box<SheetJob>),
    Rows(Box<RowJob>),
    // Nothing but its views changed: the part is copied with them.
    Views { part: String, views: ViewEdit },
    // Its views were checked, and nothing else of it changes.
    OtherSheet { part: String, views: ViewEdit },
}

impl SheetPatch {
    fn part(&self) -> &str {
        match self {
            SheetPatch::Whole(job) => &job.part,
            SheetPatch::Rows(job) => &job.part,
            SheetPatch::Views { part, .. } | SheetPatch::OtherSheet { part, .. } => part,
        }
    }

    fn views_in_place(&self) -> Option<(&str, &ViewEdit)> {
        match self {
            SheetPatch::Whole(_) | SheetPatch::OtherSheet { .. } => None,
            SheetPatch::Rows(job) => Some((job.part.as_str(), &job.views)),
            SheetPatch::Views { part, views } => Some((part.as_str(), views)),
        }
    }

    // The sheet with the cells written; none when only its views are.
    fn cells(&self) -> Option<&Worksheet> {
        match self {
            SheetPatch::Whole(job) => Some(&job.sheet),
            SheetPatch::Rows(job) => Some(&job.sheet),
            SheetPatch::Views { .. } | SheetPatch::OtherSheet { .. } => None,
        }
    }

    fn writes_cells(&self) -> bool {
        self.cells().is_some()
    }
}

pub(crate) struct PatchPlan {
    pub(crate) base: Arc<SavedFile>,
    sheets: Vec<SheetPatch>,
    // None when the part is copied as it is.
    strings: Option<StringsPatch>,
    // The styles the edits created, which go at the end of the file's styles part.
    styles: Option<Box<StyleAppendix>>,
    filter_names: Option<FilterNames>,
    // The defined names that point somewhere else than in the file.
    names: Vec<NameFormula>,
    // Shifted table XML parts whose contents differ from what the saved file holds.
    tables: Vec<(String, Vec<u8>)>,
    // Worksheet `.rels` parts pruned to keep only the listed relationship IDs, of the tables
    // and the notes the sheet is written with.
    kept_rels: Vec<(String, Vec<String>)>,
    // The `.rels` parts of the sheets whose tables an earlier save left out of the file.
    table_links: Vec<LinksAgain>,
    // Worksheet parts whose `.rels` are dropped by a whole rewrite.
    drop_rels: Vec<String>,
    // The notes of the rewritten sheets that moved since the file was written, whose parts
    // are written again with them.
    notes: Vec<Notes>,
    // Pre-rendered note parts overwriting previously allocated parts on disk.
    note_parts: Vec<(String, Vec<u8>)>,
    // Sheets getting their first note parts in this save, by worksheet part name.
    new_notes: Vec<(String, Notes)>,
    // The links to other workbooks the formulas name and the file does not list.
    links: Vec<ExternalLink>,
    // What the file asks of Excel on opening, once it is not what it asked before.
    load: Option<LoadCalculation>,
    circular_errors: CircularErrors,
    // The sheets the file holds under another name.
    renamed: Vec<RenamedSheet>,
    // The sheets it holds and the workbook does not.
    removed: Vec<RemovedSheet>,
    // The sheets it lacks.
    added: Vec<AddedSheet>,
    states: SheetStates,
    // The sheet on screen, once it is not the one the file has in front.
    front: Option<u32>,
    // The ids of all of them, once they are not the ones of the file with the new ones after.
    order: Option<Vec<u32>>,
    // For a file that goes to another folder.
    pub(crate) moved_links: Option<MovedLinks>,
    // The old part of a sheet written whole is looked through meanwhile from this many bytes on.
    pub(crate) read_beside_from: u64,
}

impl PatchPlan {
    pub(crate) fn writes_new_notes(&self) -> bool {
        !self.new_notes.is_empty()
    }
}

enum StringsPatch {
    Append(AppendedStrings),
    // The whole part, for a file that keeps its texts in the cells.
    Add { part: String, packing: Packing },
}

// What the copy of the shared strings part takes.
struct AppendedStrings {
    // How many strings the file's part holds.
    in_file: usize,
    // By number, in order: the elements that go in the place of those of the file.
    replaced: Vec<(usize, Cow<'static, str>)>,
    // Whole <si> elements for the strings the model added since, which go after those.
    added: String,
    // `Unmarked` when the copy must also mark the texts Excel would trim.
    spaces: EndSpaces,
    packing: Packing,
}

struct StringsPlan {
    patch: Option<StringsPatch>,
    written: Strings,
}

// None when only a save that writes everything can write the texts. `sheets` are all those
// written: only they can hold a text a list of the file lacks.
fn strings_plan(
    in_file: &Strings,
    sheet_list: SheetList,
    book: &Workbook,
    sheets: &[SheetPatch],
    removed: &[RemovedSheet],
    asked: Asked<'_>,
    runs: &TextRuns,
) -> Option<StringsPlan> {
    let texts = &book.shared_strings;
    let writes_cells = sheets.iter().any(SheetPatch::writes_cells);
    let as_it_is = StringsPlan {
        patch: None,
        written: in_file.clone(),
    };
    let file = match in_file {
        Strings::Aligned(file) => file,
        Strings::Absent if !writes_cells || texts.is_empty() => return Some(as_it_is),
        Strings::Absent if sheet_list == SheetList::Refused => {
            tracing::info!(
                "the file cannot take a shared strings part; the save writes everything"
            );
            return None;
        }
        Strings::Absent => return added_strings(book, asked.text_limits, runs),
    };
    let added = match writes_cells {
        true => texts.get(file.count..),
        false => Some(&[] as &[String]),
    };
    let Some(added) = added else {
        tracing::info!("the shared strings shrank; the save writes everything");
        return None;
    };
    let cells = || sheets.iter().filter_map(SheetPatch::cells);
    let back = with_equal_texts(
        used_among(cells(), &file.emptied, texts),
        &file.emptied,
        texts,
    );
    // A save of the document with an edit repairs the part; one without edits, and a
    // recovery copy, copy it as it is.
    let edited =
        asked.target == SaveTarget::Document && (asked.history == History::Edited || writes_cells);
    let rewritten = asked.target == SaveTarget::Document && writes_cells;
    // Only the texts of the file: a new one that no cell holds never gets into it.
    let left_out: Vec<usize> = match file.users {
        TextUsers::Worksheets if rewritten || !removed.is_empty() => {
            unused_in(texts, 0, book.worksheets.iter())
                .into_iter()
                .filter(|number| {
                    *number < file.count && file.emptied.binary_search(number).is_err()
                })
                .collect()
        }
        _ => Vec::new(),
    };
    let spaces = match edited {
        true => file.spaces,
        false => EndSpaces::Marked,
    };
    let mut replaced: Vec<(usize, Cow<'static, str>)> = left_out
        .iter()
        .map(|number| (*number, EMPTY_ITEM.into()))
        .collect();
    let limit = asked.text_limits.part;
    let mut copied = file.bytes + spaces.marking_bytes();
    for number in &back {
        let text = std::slice::from_ref(texts.get(*number)?);
        let item = match file.taken.get(number) {
            Some(item) if fits(item, copied, limit) => item.to_string(),
            _ => runs.items_of(text, *number, copied, limit),
        };
        copied += item.len() as u64;
        replaced.push((*number, item.into()));
    }
    replaced.sort_unstable_by_key(|(number, _)| *number);
    if added.is_empty() && replaced.is_empty() && spaces == EndSpaces::Marked {
        return Some(as_it_is);
    }
    let items = runs.items_of(added, file.count, copied, limit);
    let (items, emptied) = without_unused(items, added, file.count, cells());
    if !fits(&items, copied, limit) {
        tracing::info!("the texts do not fit after those of the file; the save writes everything");
        return None;
    }
    let still_empty = file.emptied.iter().filter(|number| !back.contains(number));
    let mut all_emptied: Vec<usize> = still_empty
        .copied()
        .chain(left_out)
        .chain(emptied)
        .collect();
    all_emptied.sort_unstable();
    let written = FileStrings {
        count: file.count + added.len(),
        spaces: match edited {
            true => EndSpaces::Marked,
            false => file.spaces,
        },
        bytes: copied + items.len() as u64,
        users: file.users,
        emptied: all_emptied.into(),
        taken: match back.iter().any(|number| file.taken.contains_key(number)) {
            true => Arc::new(
                file.taken
                    .iter()
                    .filter(|(number, _)| !back.contains(number))
                    .map(|(number, item)| (*number, Arc::clone(item)))
                    .collect(),
            ),
            false => Arc::clone(&file.taken),
        },
    };
    Some(StringsPlan {
        patch: Some(StringsPatch::Append(AppendedStrings {
            in_file: file.count,
            replaced,
            added: items,
            spaces,
            packing: packing(texts, &written.emptied, asked.text_limits.empty),
        })),
        written: Strings::Aligned(written),
    })
}

// The part a file without one gets. The sheets that are copied keep their texts in the cells,
// and an open takes the part as the list of the file only when it holds those too.
fn added_strings(book: &Workbook, limits: TextLimits, runs: &TextRuns) -> Option<StringsPlan> {
    let texts = &book.shared_strings;
    let part = shared_strings_part(&runs.items_of(texts, 0, 0, limits.part));
    let (part, emptied) = without_unused(part, texts, 0, book.worksheets.iter());
    if !fits(&part, 0, limits.part) {
        tracing::info!("the texts do not fit in a new part; the save writes everything");
        return None;
    }
    let written = Strings::Aligned(FileStrings {
        count: texts.len(),
        spaces: EndSpaces::Marked,
        bytes: part.len() as u64,
        users: TextUsers::Worksheets,
        emptied: emptied.as_slice().into(),
        taken: Arc::default(),
    });
    let packing = packing(texts, &emptied, limits.empty);
    Some(StringsPlan {
        patch: Some(StringsPatch::Add { part, packing }),
        written,
    })
}

// The `_xlnm._FilterDatabase` names of the workbook part, written again once a filter moved,
// was added or was removed: those of the sheets at `replaced` give way to `xml`.
struct FilterNames {
    replaced: Vec<usize>,
    xml: String,
}

// The names whose formula is not the one in the file, both lists by the name's place. The
// range of a filter is not among them: `FilterNames` writes it from the filter.
fn moved_names(
    book: &Workbook,
    saved: &[u64],
    current: &[u64],
    kept_tables: &BTreeSet<String>,
) -> Vec<NameFormula> {
    let mut seen: HashMap<(&str, Option<u32>), usize> = HashMap::new();
    let filtered: HashSet<u32> = book
        .worksheets
        .iter()
        .filter(|sheet| sheet.auto_filter.is_some())
        .map(|sheet| sheet.sheet_id)
        .collect();
    let mut moved = Vec::new();
    for (name, (saved, current)) in book.defined_names.iter().zip(saved.iter().zip(current)) {
        let count = seen.entry((name.name.as_str(), name.sheet_id)).or_insert(0);
        let of_filter = name.name.eq_ignore_ascii_case(FILTER_DATABASE)
            && name.sheet_id.is_some_and(|sheet| filtered.contains(&sheet));
        if saved != current && !of_filter {
            moved.push((name, *count));
        }
        *count += 1;
    }
    let names: Vec<&DefinedName> = moved.iter().map(|(name, _)| *name).collect();
    let formulas = get_defined_name_formulas(book, &names, &|table| kept_tables.contains(table));
    moved
        .into_iter()
        .zip(formulas)
        .map(|((name, repeat), xml)| NameFormula {
            name: name.name.clone(),
            sheet_id: name.sheet_id,
            repeat,
            xml,
        })
        .collect()
}

// The sheets hidden or shown since the file was written, by position.
fn state_edits(saved: &Contents, book: &Workbook) -> SheetStates {
    let changed = book
        .worksheets
        .iter()
        .zip(&saved.sheet_states)
        .filter(|(sheet, in_file)| sheet.state != **in_file)
        .map(|(sheet, _)| (sheet.sheet_id, sheet.state.clone()))
        .collect();
    let mut visible = book
        .worksheets
        .iter()
        .filter(|sheet| sheet.state == SheetState::Visible);
    let instead = book
        .worksheets
        .get(selected_sheet(book))
        .filter(|sheet| sheet.state == SheetState::Visible)
        .or_else(|| visible.next());
    SheetStates {
        changed,
        instead: instead.map(|sheet| sheet.sheet_id),
    }
}

// `deleted` are the ids of the sheets gone since, which a new one may have taken.
fn front_now(on_disk: &Contents, book: &Workbook, deleted: &HashSet<u32>) -> Option<u32> {
    let front = book.worksheets.get(selected_sheet(book))?;
    let in_file = on_disk.sheet_ids.get(on_disk.selected);
    let same = in_file == Some(&front.sheet_id) && !deleted.contains(&front.sheet_id);
    (front.state == SheetState::Visible && !same).then_some(front.sheet_id)
}

// By position: a patch save has the sheets of the file in its order.
fn renamed_sheets(saved: &Contents, names: &[String]) -> Vec<RenamedSheet> {
    let in_file = saved.sheet_ids.iter().zip(&saved.sheet_names);
    in_file
        .zip(names)
        .filter(|((_, old), new)| old != new)
        .map(|((&sheet_id, old), new)| RenamedSheet {
            sheet_id,
            old: old.clone(),
            new: new.clone(),
        })
        .collect()
}

// What the written file will hold, for the next save to copy from.
pub(crate) struct Patched {
    pub(crate) plan: PatchPlan,
    pub(crate) contents: Contents,
    // What the rewritten sheets held in the file and are written without.
    pub(crate) dropped: BTreeSet<Unsupported>,
}

// None when the workbook changed in a way only a full save writes: a sheet that is gone, which
// names there are, a style the file already holds, or a dynamic array in a file
// that may lack the metadata part.
pub(crate) fn patch_plan(
    base: Arc<SavedFile>,
    book: &BookPrint,
    prints: &[SheetPrint],
    data: ModelData<'_>,
    asked: Asked<'_>,
    carried: &Carried,
) -> Result<Option<Patched>, EngineError> {
    let on_disk = &base.contents;
    let Some(mut deleted) = carried.deleted_after(on_disk.deletion) else {
        tracing::info!("the deletion of a sheet was undone; the save writes everything");
        return Ok(None);
    };
    deleted.extend(on_disk.reused_ids(data.book, carried));
    let origins = on_disk
        .origins(data.book, &deleted)
        .filter(|_| on_disk.book.without_sheets(&deleted) == *book);
    let Some(origins) = origins else {
        tracing::info!("the sheet list or the names changed; the save writes everything");
        return Ok(None);
    };
    if origins.iter().all(Option::is_none) {
        tracing::info!("no sheet of the file is left; the save writes everything");
        return Ok(None);
    }
    let is_new = |index: usize| origins.get(index) == Some(&None);
    let in_place = origins
        .iter()
        .copied()
        .eq((0..on_disk.sheet_ids.len()).map(Some));
    let arranged = (!in_place).then(|| on_disk.arranged(&origins, data, prints, &deleted));
    let saved = arranged.as_ref().unwrap_or(on_disk);
    let removed: Vec<RemovedSheet> = on_disk
        .sheet_ids
        .iter()
        .zip(on_disk.sheet_names.iter().zip(&on_disk.worksheets))
        .filter(|(id, _)| deleted.contains(id))
        .map(|(id, (name, part))| RemovedSheet {
            sheet_id: *id,
            name: name.clone(),
            part: part.clone(),
        })
        .collect();
    // The formulas still name the table, and Excel repairs a file that lacks it.
    let deleted_tables = on_disk.book.tables_of(&deleted);
    if !deleted_tables.is_empty()
        && data
            .formulas
            .iter()
            .any(|formulas| names_any_table(formulas, &deleted_tables))
    {
        tracing::info!("a formula reads a table of a deleted sheet; the save writes everything");
        return Ok(None);
    }
    let names_now = sheet_names(data.book);
    let renamed = renamed_sheets(saved, &names_now);
    let certain = base.sheet_list == SheetList::Editable && saved.names_place == NamesPlace::Found;
    if lacks_writable_tables(saved, data.book, carried, &origins) {
        tracing::info!("the file lacks a table it can hold; the save writes everything");
        return Ok(None);
    }
    let states = state_edits(saved, data.book);
    // Like a zoom, no reason to write everything.
    let front = front_now(on_disk, data.book, &deleted).filter(|_| certain);
    if (!renamed.is_empty() || arranged.is_some() || !states.is_empty()) && !certain {
        tracing::info!("the list of sheets cannot be edited in place; the save writes everything");
        return Ok(None);
    }
    if !saved.styles.unchanged(&data.book.styles)? {
        tracing::info!("a style the file holds changed; the save writes everything");
        return Ok(None);
    }
    let refused = |index: usize| saved.refused_by_excel.get(index) == Some(&true);
    // One that an earlier try found to read a deleted sheet cannot be copied as it is either.
    let reads_deleted = |index: usize| {
        let part = saved.worksheets.get(index);
        !removed.is_empty() && part.is_some_and(|part| base.unspliceable.contains(part))
    };
    let linked_again: BTreeMap<usize, Vec<TableLink>> = (0..prints.len())
        .filter(|&index| !is_new(index))
        .filter_map(|index| Some((index, tables_to_link(data, carried, saved, index)?)))
        .collect();
    let changed: Vec<usize> = (0..prints.len())
        .filter(|&index| {
            is_new(index)
                || linked_again.contains_key(&index)
                || prints[index].changed_since(&saved.sheets[index])
                || refused(index)
                || reads_deleted(index)
        })
        .collect();
    let new_arrays = changed
        .iter()
        .any(|&index| prints[index].dynamic_arrays() == DynamicArrays::Present);
    if new_arrays && saved.metadata == Metadata::Unknown {
        tracing::info!("a changed sheet holds a dynamic array; the save writes everything");
        return Ok(None);
    }
    tracing::info!(
        changed = changed.len(),
        sheets = prints.len(),
        "the save copies the sheets that did not change"
    );
    let filters = filter_areas(data.book);
    let renamed_filter = saved
        .sheet_names
        .iter()
        .zip(&names_now)
        .zip(&filters)
        .any(|((old, new), filter)| old != new && filter.is_some());
    let filter_names = (filters != saved.filters || renamed_filter).then(|| FilterNames {
        replaced: (0..filters.len())
            .filter(|&index| {
                filters[index].is_some() || saved.filters.get(index).is_some_and(Option::is_some)
            })
            .collect(),
        xml: get_filter_database_xml(&data.book.worksheets),
    });
    let mut held = saved.held.clone();
    let mut remains = saved.remains.clone();
    let mut kept_table_rels = saved.kept_table_rels.clone();
    let mut allocated_notes = saved.allocated_notes.clone();
    let mut table_digests = saved.table_digests.clone();
    let mut dropped = BTreeSet::new();
    let mut kept_rels: Vec<(String, Vec<String>)> = Vec::new();
    let mut drop_rels: Vec<String> = Vec::new();
    let mut table_links = Vec::with_capacity(linked_again.len());
    for (&index, links) in &linked_again {
        let part = saved
            .worksheets
            .get(index)
            .ok_or_else(|| rejected("a sheet with tables is not in the saved file"))?;
        let notes = allocated_notes.get_mut(index).and_then(Option::as_mut);
        table_links.push(LinksAgain::of(part, links, notes)?);
        held.link_tables(index);
        if let Some(in_file) = remains.get_mut(index) {
            *in_file = Remains::Relinked;
        }
        if let Some(rel_ids) = kept_table_rels.get_mut(index) {
            *rel_ids = Some(links.iter().map(|link| link.rel_id.clone()).collect());
        }
    }
    // A sheet copied from the file holds what its remains say, which an undo since may
    // have put back into the model without the file holding it.
    let copied = data
        .book
        .worksheets
        .iter()
        .zip(&remains)
        .enumerate()
        .filter(|(index, _)| changed.binary_search(index).is_err());
    for (_, (sheet, &in_file)) in copied {
        dropped.extend(carried.unwritable_restored(sheet, in_file));
    }
    dropped.extend(on_disk.left_out_of_copies(carried));
    let held_in_file = kept_tables(data.book, carried, &saved.held, &saved.kept_table_rels);
    let mut sheets = Vec::with_capacity(changed.len());
    let mut notes = Vec::new();
    let mut note_parts = Vec::new();
    let mut new_notes = Vec::new();
    let mut whole: BTreeSet<usize> = (0..prints.len())
        .filter(|&index| is_new(index) || refused(index) || linked_again.contains_key(&index))
        .collect();
    let moved = !origins.iter().flatten().is_sorted()
        || !origins.iter().is_sorted_by_key(|origin| origin.is_none());
    // A parsed formula holds the place of the sheet it reads, so a move changes it too.
    let edits_other_sheets = moved || !renamed.is_empty() || !removed.is_empty();
    let mut written_whole = BTreeSet::new();
    let mut written_errors = Vec::new();
    let any_changed = !changed.is_empty();
    let mut pending = changed;
    // A sheet that names a table this save unlinks or links again is written whole, also when it
    // did not change: a copy of its rows would name a table the file no longer holds, or the cells
    // of one it holds.
    let kept = loop {
        for index in std::mem::take(&mut pending) {
            let (Some(part), Some(&in_file)) = (saved.worksheets.get(index), remains.get(index))
            else {
                return Err(rejected("a changed sheet is not in the saved file"));
            };
            let part = part.clone();
            let intact = tables_intact(data, carried, &held, index);
            // A sheet written row by row keeps everything the file holds around its rows, which
            // is only right while its tables still match their headers.
            let blocks = if intact && !whole.contains(&index) && !base.unspliceable.contains(&part)
            {
                let allowed = kept_table_rels.get(index).and_then(Option::as_ref);
                let has_alloc = saved
                    .allocated_notes
                    .get(index)
                    .is_some_and(Option::is_some);
                let copy = match edits_other_sheets
                    && (loses_when_whole(data, carried, &held, index, in_file, allowed, has_alloc)
                        || loses_errors_when_whole(saved, &prints[index], index))
                {
                    true => RowCopy::WhenPossible,
                    false => RowCopy::WhenCheaper,
                };
                dirty_blocks(&saved.sheets[index], &prints[index], copy)
            } else {
                None
            };
            tracing::debug!(
                sheet = index,
                intact,
                dirty_blocks = blocks.as_ref().map(BTreeSet::len),
                "a changed sheet is written"
            );
            if let Some(blocks) = blocks {
                if let Some(sheet) = data.book.worksheets.get(index) {
                    dropped.extend(carried.unwritable_restored(sheet, in_file));
                }
                let mut job = row_job(data, carried, index, part, blocks, &prints[index].bounds())?;
                job.views.zoom = zoom_edit(data.book, carried, &saved.zooms, index);
                written_errors.push((index, job.replaced_errors));
                sheets.push(SheetPatch::Rows(Box::new(job)));
                continue;
            }
            let in_file = match intact {
                true => in_file,
                false => in_file.unmatched(),
            };
            let mut job = sheet_job(data, carried, index, part, index == saved.selected, in_file)?;
            if let Some(Some(allowed)) = kept_table_rels.get(index)
                && let Some(settings) = &mut job.settings
            {
                let (filtered, lost_table) = settings.elements.with_allowed_table_rels(allowed);
                if lost_table {
                    settings.elements = filtered;
                    dropped.insert(Unsupported::Tables);
                }
            }
            // With the ids that the links of its tables left free.
            let alloc = allocated_notes.get(index).cloned().flatten();
            let alloc = alloc.as_ref();
            let sheet_notes = job
                .settings
                .as_ref()
                .and_then(|settings| settings.elements.notes())
                .cloned();
            let written = job
                .settings
                .as_ref()
                .map(|settings| settings.elements.kinds())
                .unwrap_or_default();
            let relationships = match (alloc, job.relationships()) {
                (Some(_), Relationships::Dropped) => Relationships::NotesOnly,
                (Some(_), Relationships::TablesOnly) => Relationships::NotesAndTables,
                (_, other) => other,
            };
            let in_model = data
                .book
                .worksheets
                .get(index)
                .and_then(|sheet| carried.get(sheet.sheet_id))
                .and_then(|settings| settings.elements.notes());
            if sheet_notes.is_none() && in_model.is_some_and(Notes::holds_written_text) {
                dropped.insert(Unsupported::Comments);
            }
            let mut read_notes_rewritten = None;
            if let Some(alloc) = alloc {
                job.settings
                    .get_or_insert_with(SheetSettings::default)
                    .elements
                    .with_legacy_drawing(&alloc.drawing_rel_id);
                if prints[index].notes_moved_since(&saved.sheets[index]) {
                    let storage = in_model.map_or(NotesStorage::New, Notes::storage);
                    if alloc.storage == NotesStorage::InFile && storage == NotesStorage::New {
                        dropped.insert(Unsupported::Comments);
                    }
                    if let Some(Some(parts)) = allocated_notes.get_mut(index) {
                        parts.storage = storage;
                    }
                    match sheet_notes.as_ref().filter(|notes| !notes.is_empty()) {
                        Some(sheet_notes) => {
                            note_parts.extend(sheet_notes.parts_as(
                                &alloc.comments,
                                &alloc.drawing,
                                alloc.shape_block,
                            )?);
                        }
                        None => {
                            note_parts.push((alloc.comments.clone(), empty_comments_bytes()));
                            note_parts
                                .push((alloc.drawing.clone(), empty_vml_bytes(alloc.shape_block)));
                        }
                    }
                }
            } else if let Some(sheet_notes) = sheet_notes {
                // Once a save took the sheet's own note parts out of the file, their names may
                // be those of another sheet's.
                let in_own_parts = !sheet_notes.is_new()
                    && match relationships {
                        Relationships::Kept
                        | Relationships::NotesOnly
                        | Relationships::NotesAndTables => true,
                        Relationships::TablesOnly | Relationships::Dropped => false,
                    };
                if in_own_parts {
                    if prints[index].notes_moved_since(&saved.sheets[index]) {
                        notes.push(sheet_notes);
                    }
                } else if !sheet_notes.is_empty() {
                    read_notes_rewritten = (!sheet_notes.is_new()).then(|| sheet_notes.clone());
                    new_notes.push((job.part.clone(), sheet_notes));
                }
            }
            let mut lost = held.rewrite(index, written, relationships)?;
            if let Some(notes) = read_notes_rewritten {
                lost.remove(&Unsupported::Comments);
                if notes.own_the_only_drawing() {
                    lost.remove(&Unsupported::Images);
                }
            }
            dropped.extend(lost);
            if let Some(sheet) = data.book.worksheets.get(index) {
                dropped.extend(carried.unwritable_restored(sheet, in_file));
            }
            if relationships == Relationships::Dropped {
                drop_rels.push(job.part.clone());
            }
            if relationships != Relationships::Kept {
                let elements = job.settings.as_ref().map(|settings| &settings.elements);
                let tables = elements
                    .map(Elements::table_part_rel_ids)
                    .unwrap_or_default();
                // Its part is written from the links.
                let keeps_part =
                    relationships != Relationships::Dropped && !linked_again.contains_key(&index);
                if keeps_part {
                    let of_notes: Vec<String> = match alloc {
                        Some(alloc) => {
                            vec![alloc.drawing_rel_id.clone(), alloc.comments_rel_id.clone()]
                        }
                        // Notes that go into other parts have ids of a part the file lacks.
                        None if relationships == Relationships::TablesOnly => Vec::new(),
                        None => elements
                            .and_then(Elements::notes)
                            .map(Notes::rel_ids)
                            .unwrap_or_default()
                            .to_vec(),
                    };
                    let keep_ids = tables.iter().chain(&of_notes).cloned().collect();
                    kept_rels.push((relationships_part(&job.part), keep_ids));
                }
                // What the file had of them tells which ones it can link again.
                if in_file != Remains::Unmatched
                    && let Some(slot) = kept_table_rels.get_mut(index)
                {
                    *slot = Some(tables.into_iter().collect());
                }
            }
            *remains
                .get_mut(index)
                .ok_or_else(|| rejected("a changed sheet is not in the saved file"))? =
                in_file.rewritten(relationships);
            written_errors.push((index, job.replaced_errors));
            sheets.push(SheetPatch::Whole(Box::new(job)));
            written_whole.insert(index);
        }
        let kept = kept_tables(data.book, carried, &held, &kept_table_rels);
        let turned: BTreeSet<String> = held_in_file.symmetric_difference(&kept).cloned().collect();
        if turned.is_empty() {
            break kept;
        }
        pending = data
            .formulas
            .iter()
            .enumerate()
            .filter(|(index, formulas)| {
                !written_whole.contains(index) && names_any_table(formulas, &turned)
            })
            .map(|(index, _)| index)
            .collect();
        if pending.is_empty() {
            break kept;
        }
        let new_arrays = pending.iter().any(|&index| {
            prints
                .get(index)
                .is_some_and(|print| print.dynamic_arrays() == DynamicArrays::Present)
        });
        if new_arrays && saved.metadata == Metadata::Unknown {
            tracing::info!(
                "a sheet naming a table the file loses or gets back holds a dynamic array; the save writes everything"
            );
            return Ok(None);
        }
        sheets.retain(|job| {
            !pending.iter().any(|&index| {
                saved
                    .worksheets
                    .get(index)
                    .is_some_and(|part| part == job.part())
            })
        });
        whole.extend(pending.iter().copied());
    };
    let (styles, appendix) = match any_changed {
        true => {
            let written = written_whole
                .iter()
                .filter_map(|&index| data.book.worksheets.get(index));
            let Some(grown) = saved.styles.grown(&data.book.styles, written)? else {
                tracing::info!(
                    "a written sheet needs the format of a rule and the styles part takes none; the save writes everything"
                );
                return Ok(None);
            };
            grown
        }
        false => (saved.styles, None),
    };
    let mut stored_errors = saved.stored_errors.clone();
    // A sheet written by rows and then whole is there twice, the last time as it is written.
    for (index, written) in written_errors {
        let now = prints[index].replaced_errors();
        let (Some(in_file), Some(stored)) =
            (saved.stored_errors.get(index), stored_errors.get_mut(index))
        else {
            return Err(rejected("a changed sheet is not in the saved file"));
        };
        if in_file.lost_by(written, now) {
            dropped.insert(Unsupported::ErrorValues);
        }
        *stored = in_file.after(written, now);
    }
    let written: HashSet<String> = sheets.iter().map(|job| job.part().to_string()).collect();
    for (index, part) in saved.worksheets.iter().enumerate() {
        if !written.contains(part)
            && let Some(zoom) = zoom_edit(data.book, carried, &saved.zooms, index)
        {
            sheets.push(SheetPatch::Views {
                part: part.clone(),
                views: ViewEdit {
                    zoom: Some(zoom),
                    tabs: Vec::new(),
                },
            });
        }
    }
    let Some(strings) = strings_plan(
        &saved.strings,
        base.sheet_list,
        data.book,
        &sheets,
        &removed,
        asked,
        carried.text_runs(),
    ) else {
        return Ok(None);
    };
    let mut tables = Vec::new();
    let left_out: BTreeSet<String> = data
        .book
        .tables
        .keys()
        .filter(|table| !kept.contains(*table))
        .cloned()
        .collect();
    let defined = match left_out.is_empty() {
        true => HashMap::new(),
        false => carried.defined_tables(data.book),
    };
    let mut cells = TablesAsCells::new(data.book, defined, &left_out);
    for (index, sheet) in data.book.worksheets.iter().enumerate() {
        let in_file = remains.get(index).copied().unwrap_or(Remains::Nothing);
        if !in_file.links_tables() {
            continue;
        }
        let Some(SheetTables::Tracked(list)) = carried.sheet_tables(sheet.sheet_id) else {
            continue;
        };
        let allowed = kept_table_rels.get(index).and_then(Option::as_ref);
        for table in list {
            if allowed.is_some_and(|ids| !ids.contains(&table.rel_id)) {
                continue;
            }
            let (xml, digest) = match cells.in_formulas_of(table, &sheet.name) {
                Some(xml) => {
                    let digest = xml_digest(&xml);
                    (Cow::Owned(xml), digest)
                }
                None => (Cow::Borrowed(&*table.xml), table.digest),
            };
            if table_digests.get(&table.part).copied() != Some(digest) {
                tables.push((table.part.clone(), xml.into_owned().into_bytes()));
                table_digests.insert(table.part.clone(), digest);
            }
        }
    }
    for sheet in &mut sheets {
        let formulas = match sheet {
            SheetPatch::Whole(job) => &mut job.formulas,
            SheetPatch::Rows(job) => &mut job.formulas,
            SheetPatch::Views { .. } | SheetPatch::OtherSheet { .. } => continue,
        };
        forget_dropped_tables(formulas, data.book, &kept);
    }
    let mut named_links = NamedLinks::default();
    named_links.add_names(data.book);
    for sheet in &sheets {
        match sheet {
            SheetPatch::Whole(job) => named_links.add_formulas(&job.formulas),
            SheetPatch::Rows(job) => named_links.add_formulas(&job.formulas),
            SheetPatch::Views { .. } | SheetPatch::OtherSheet { .. } => {}
        }
    }
    let links = named_links.missing_from(saved.links);
    if asked.target == SaveTarget::Document {
        named_links.check_listed(saved.links.saturating_add(links.len()), || {
            let mut written = NamedLinks::default();
            written.add_names(data.book);
            for sheet in &sheets {
                match sheet {
                    SheetPatch::Whole(job) => job.add_links_in_cells(&mut written),
                    SheetPatch::Rows(job) => written.add_formulas(&job.formulas),
                    SheetPatch::Views { .. } | SheetPatch::OtherSheet { .. } => {}
                }
            }
            written
        })?;
    }
    let name_prints = name_formulas(data.book);
    let names = moved_names(data.book, &saved.names, &name_prints, &kept);
    if !names.is_empty() && saved.names_place == NamesPlace::Uncertain {
        tracing::info!(
            "a name changed where the file cannot be edited; the save writes everything"
        );
        return Ok(None);
    }
    let mut circular_errors = CircularErrors::default();
    for print in prints {
        circular_errors.join(print.circular_errors());
    }
    let pivot_tables = match dropped.contains(&Unsupported::PivotTables) {
        true => PivotTables::Missing,
        false => saved.pivot_tables,
    };
    // Only the 0 written for a circle is worth a save that writes everything.
    let asked_now = match (asked_load(asked.left, pivot_tables), base.sheet_list) {
        (LoadCalculation::Full, SheetList::Refused) => saved.load,
        (load, _) => load,
    };
    let load_now = load_calculation(asked_now, [circular_errors]);
    let load = changed_load(saved, data.book, load_now);
    if load.is_some() && base.sheet_list == SheetList::Refused {
        tracing::info!("the options of the file cannot be edited; the save writes everything");
        return Ok(None);
    }
    let ids_now = sheet_ids(data.book);
    let order = moved.then(|| ids_now.clone());
    let added = (0..prints.len())
        .filter(|&index| is_new(index))
        .filter_map(|index| {
            Some(AddedSheet {
                sheet_id: *saved.sheet_ids.get(index)?,
                name: names_now.get(index)?.clone(),
                part: saved.worksheets.get(index)?.clone(),
            })
        })
        .collect();
    let contents = Contents {
        worksheets: saved.worksheets.clone(),
        strings: strings.written,
        styles,
        book: book.clone(),
        filters,
        names: name_prints,
        names_place: saved.names_place,
        sheets: prints.to_vec(),
        zooms: sheet_zooms(data.book, carried),
        selected: match front {
            Some(_) => selected_sheet(data.book),
            None => saved.selected,
        },
        metadata: saved.metadata,
        held,
        remains,
        sheet_ids: ids_now,
        copy_sources: carried.copy_sources().clone(),
        sheet_names: names_now,
        sheet_states: sheet_states(data.book),
        table_digests,
        kept_table_rels,
        allocated_notes,
        losses_through: carried.losses(),
        deletion: carried.deletion(),
        taken_out: Vec::new(),
        refused_by_excel: vec![false; prints.len()],
        stored_errors,
        links: saved.links.saturating_add(links.len()),
        load: load_now,
        pivot_tables,
    };
    Ok(Some(Patched {
        plan: PatchPlan {
            // `choose` sets it.
            moved_links: None,
            read_beside_from: MIN_BYTES_READ_BESIDE,
            base,
            sheets,
            strings: strings.patch,
            styles: appendix.map(Box::new),
            filter_names,
            names,
            tables,
            kept_rels,
            table_links,
            drop_rels,
            notes,
            note_parts,
            new_notes,
            links,
            load,
            circular_errors,
            renamed,
            removed,
            added,
            states,
            front,
            order,
        },
        contents,
        dropped,
    }))
}

// Whether a file that was written whole, which has nothing else to lose, lacks a table that
// another whole save would write.
fn lacks_writable_tables(
    saved: &Contents,
    book: &Workbook,
    carried: &Carried,
    origins: &[Option<usize>],
) -> bool {
    let written_whole = |remains: &Remains| match remains {
        Remains::Nothing | Remains::TablesAlone => true,
        Remains::All
        | Remains::TablesOnly
        | Remains::NotesOnly
        | Remains::NotesAndTables
        | Remains::Relinked
        | Remains::Unlinked
        | Remains::Unmatched => false,
    };
    if !carried.holds_tables() || !saved.remains.iter().all(written_whole) {
        return false;
    }
    let tables = WholeTables::of(book, carried);
    (0..origins.len()).any(|index| {
        let in_file = saved.kept_table_rels.get(index).and_then(Option::as_ref);
        let links_none = saved.remains.get(index) == Some(&Remains::Nothing);
        let has = |rel_id: &String| !links_none && in_file.is_none_or(|ids| ids.contains(rel_id));
        tables.rel_ids(index).iter().any(|rel_id| !has(rel_id))
    })
}

// The `.rels` part of a sheet whose tables the save links again.
#[derive(Debug)]
struct LinksAgain {
    rels_part: String,
    xml: String,
    tables: Vec<String>,
    with_notes: bool,
}

impl LinksAgain {
    // `notes` are those an earlier save gave parts of their own. The tables keep their ids, which
    // the model names, so the notes take others.
    fn of(
        sheet_part: &str,
        links: &[TableLink],
        notes: Option<&mut AllocatedNotes>,
    ) -> Result<LinksAgain, EngineError> {
        let mut xml = table_relationships(links);
        let with_notes = notes.is_some();
        if let Some(notes) = notes {
            (xml, notes.drawing_rel_id, notes.comments_rel_id) =
                sheet_rels_with_notes(Some(&xml), sheet_part, &notes.drawing, &notes.comments)
                    .map_err(rejected)?;
        }
        Ok(LinksAgain {
            rels_part: relationships_part(sheet_part),
            xml,
            tables: links.iter().map(|link| link.part.clone()).collect(),
            with_notes,
        })
    }
}

// The links to the tables of a sheet that a save left out while a header did not name its column,
// once every header does.
fn tables_to_link(
    data: ModelData<'_>,
    carried: &Carried,
    saved: &Contents,
    index: usize,
) -> Option<Vec<TableLink>> {
    if saved.remains.get(index) != Some(&Remains::Unmatched) {
        return None;
    }
    let sheet = data.book.worksheets.get(index)?;
    let Some(SheetTables::Tracked(tables)) = carried.sheet_tables(sheet.sheet_id) else {
        return None;
    };
    let written = carried
        .written(sheet)?
        .elements
        .left_in(Remains::TablesOnly)
        .table_part_rel_ids();
    let allowed = saved.kept_table_rels.get(index)?.as_ref();
    let left: Vec<&CarriedTable> = tables
        .iter()
        .filter(|table| allowed.is_none_or(|ids| ids.contains(&table.rel_id)))
        .collect();
    let linkable = |table: &&CarriedTable| {
        written.contains(&table.rel_id)
            && saved.table_digests.contains_key(&table.part)
            // Its links are of another kind.
            && !table.xml.contains(STRICT_NAMESPACES)
    };
    if left.is_empty()
        || !left.iter().all(linkable)
        || !tables_valid_on_sheet(tables, data.book, sheet)
    {
        return None;
    }
    let links = left.iter().map(|table| TableLink::to(table));
    Some(links.collect())
}

// Whether the file holds something of the sheet that is not written with it. `in_file` and
// `allowed`, the table relationships left there, are what the file holds before the save.
fn loses_when_whole(
    data: ModelData<'_>,
    carried: &Carried,
    held: &Held,
    index: usize,
    in_file: Remains,
    allowed: Option<&BTreeSet<String>>,
    has_alloc: bool,
) -> bool {
    let settings = data
        .book
        .worksheets
        .get(index)
        .and_then(|sheet| carried.get(sheet.sheet_id));
    let elements = settings
        .map(|settings| settings.elements.left_in(in_file))
        .unwrap_or_default();
    let relationships = match (has_alloc, elements.relationships()) {
        (true, Relationships::Dropped) => Relationships::NotesOnly,
        (true, Relationships::TablesOnly) => Relationships::NotesAndTables,
        (_, other) => other,
    };
    allowed.is_some_and(|allowed| elements.with_allowed_table_rels(allowed).1)
        || !held
            .lost_if_rewritten(index, elements.kinds(), relationships)
            .is_empty()
}

fn loses_errors_when_whole(saved: &Contents, print: &SheetPrint, index: usize) -> bool {
    let now = print.replaced_errors();
    saved
        .stored_errors
        .get(index)
        .is_some_and(|in_file| in_file.lost_by(now, now))
}

// A sheet keeps its relationships only while each of its tables can be checked and its
// header cells still hold the column names the table part holds.
fn tables_intact(data: ModelData<'_>, carried: &Carried, held: &Held, index: usize) -> bool {
    let Some(sheet) = data.book.worksheets.get(index) else {
        return false;
    };
    match carried.sheet_tables(sheet.sheet_id) {
        Some(SheetTables::Tracked(tables)) => {
            if tables.is_empty() {
                if held.links_to(index, Unsupported::Tables) {
                    return carried
                        .get(sheet.sheet_id)
                        .is_some_and(|settings| settings.elements.left_every_table_out());
                }
                return true;
            }
            tables_valid_on_sheet(tables, data.book, sheet)
        }
        Some(SheetTables::Unmanaged { .. }) => {
            // A table part IronCalc did not read cannot be checked.
            if held.links_to(index, Unsupported::Tables) && tables_on(data.book, sheet).is_empty() {
                return false;
            }
            headers_match(data.book, sheet)
        }
        None => !held.links_to(index, Unsupported::Tables),
    }
}

fn base_unusable(base: &SavedFile) -> impl Fn(&dyn std::fmt::Display) -> EngineError + '_ {
    |reason| EngineError::BaseUnusable {
        path: base.path.clone(),
        reason: reason.to_string(),
    }
}

// A file can change on disk and keep its length and modification time; what the rewritten
// sheets point into is read again before anything is copied.
fn check_facts(base: &SavedFile, package: &mut BasePackage) -> Result<BaseFacts, EngineError> {
    let unusable = base_unusable(base);
    let facts = package.facts().map_err(|e| unusable(&e))?;
    let saved = &base.contents;
    if facts.worksheets != saved.worksheets || facts.styles != saved.styles.counts {
        return Err(unusable(
            &"its sheets or styles are not the ones it was read with",
        ));
    }
    Ok(facts)
}

fn check_strings(
    base: &SavedFile,
    package: &mut BasePackage,
    names: &[String],
    strings_part: &str,
) -> Result<(), EngineError> {
    let unusable = base_unusable(base);
    let present = names.iter().any(|name| name == strings_part);
    let same = match &base.contents.strings {
        Strings::Absent => !present,
        Strings::Aligned(file) => {
            present && package.shared_string_count().map_err(|e| unusable(&e))? == Some(file.count)
        }
    };
    if !same {
        return Err(unusable(
            &"its shared strings are not the ones it was read with",
        ));
    }
    Ok(())
}

// What a save could not write, or not in place, and what it took out of the file.
#[derive(Debug, Default)]
pub(crate) struct Refused {
    // Their rows: the save failed, and the next one writes the sheets whole.
    pub(crate) rows: Vec<String>,
    // Their zoom alone: the save went on, and the file keeps the zoom it has.
    pub(crate) zooms: Vec<String>,
    // The sheet on screen as the one in front: the save went on, and the file keeps its own.
    pub(crate) front: bool,
    // The request for a calculation on opening: the save went on, and the file does not have it.
    pub(crate) load: bool,
    // The new, moved, renamed, hidden or shown sheets, or the shared strings part the file lacks:
    // the save failed, and the next one writes everything.
    pub(crate) sheet_list: SheetList,
    // Texts no cell holds, that an undo may bring back.
    pub(crate) taken_items: TakenItems,
    // Newly allocated note parts written into the patched file, by worksheet part name.
    pub(crate) allocated_notes: Vec<(String, AllocatedNotes)>,
}

// `error` stopped a part from following the sheets of the list.
fn list_failed(base: &SavedFile, refused: &mut Refused, error: &std::io::Error) -> EngineError {
    if !is_cannot_splice(error) {
        return base_unusable(base)(error);
    }
    refused.sheet_list = SheetList::Refused;
    EngineError::SheetListNotCopied {
        path: base.path.clone(),
        reason: error.to_string(),
    }
}

// Of the `copied` parts, the ones that may read several sheets at once. The model tells it of the
// rows of a worksheet, and the open of what is around them, so most are not read here.
fn parts_over_several<'a>(
    worksheets: &[String],
    held: &Held,
    copied: impl Iterator<Item = &'a String>,
) -> Vec<(&'a str, RowFormulas)> {
    let worksheets = worksheets.iter().map(String::as_str);
    let places: HashMap<&str, usize> = worksheets.zip(0..).collect();
    copied
        .filter_map(|part| match places.get(part.as_str()) {
            Some(place) => held
                .reads_several_sheets(*place)
                .then_some((part.as_str(), RowFormulas::OfTheModel)),
            None => {
                may_read_several_sheets(part).then_some((part.as_str(), RowFormulas::OfThePart))
            }
        })
        .collect()
}

// An error when a part goes on reading several sheets whose first and last went past each other
// on the way to `order`.
fn check_ends_in_order<'a>(
    base: &mut BasePackage,
    contents: &Contents,
    order: &[u32],
    copied: impl Iterator<Item = &'a String>,
) -> std::io::Result<()> {
    let sheet_names = contents.sheet_names.iter().map(String::as_str);
    let in_file = contents.sheet_ids.iter().copied().zip(sheet_names);
    let moved = SheetRenames::moved(in_file, order);
    for (part, rows) in parts_over_several(&contents.worksheets, &contents.held, copied) {
        if base.names_any_sheet_of(&moved, part, rows)? {
            return Err(cannot_splice(
                "a part reads several sheets whose ends passed",
            ));
        }
    }
    Ok(())
}

// The lists as `rewritten` holds them or as they are, with the names of their parts.
fn package_lists(
    base: &mut BasePackage,
    rewritten: &HashMap<String, Vec<u8>>,
) -> Result<([String; 3], PackageLists), ReadError> {
    let [workbook, relationships, content_types] = PackageLists::PARTS;
    let (workbook_name, workbook) = base.text_of(workbook, rewritten)?;
    let (relationships_name, relationships) = base.text_of(relationships, rewritten)?;
    let (types_name, content_types) = base.text_of(content_types, rewritten)?;
    let lists = PackageLists {
        workbook,
        relationships,
        content_types,
    };
    Ok(([workbook_name, relationships_name, types_name], lists))
}

// The sheet each window of the written file opens on, and whether it opened on another one.
struct Windows {
    // `None` when the file does not tell.
    active: Vec<Option<u32>>,
    moved: Vec<bool>,
}

impl Windows {
    fn of(was_active: &[Option<u32>], written: &str) -> std::io::Result<Windows> {
        let active = active_sheets(written)?;
        let moved = active
            .iter()
            .enumerate()
            .map(|(window, now)| was_active.get(window) != Some(now))
            .collect();
        Ok(Windows { active, moved })
    }

    // The tabs of a sheet to select or unselect, `changed` when it was hidden or shown. The file is
    // read for what it has selected, as its sheets may be grouped, which the model does not know.
    fn marks_in(
        &self,
        base: &mut BasePackage,
        sheet_id: u32,
        part: &str,
        changed: bool,
    ) -> std::io::Result<Vec<TabMark>> {
        if !changed && !self.moved.contains(&true) {
            return Ok(Vec::new());
        }
        let tabs = base.tab_by_window(part)?;
        let marks = self.active.iter().zip(&self.moved).enumerate();
        Ok(marks
            .filter(|(_, (_, moved))| changed || **moved)
            .map(|(window, (active, _))| TabMark {
                window,
                selected: *active == Some(sheet_id),
            })
            .filter(|mark| match tabs.get(&mark.window) {
                Some(selected) => *selected != mark.selected,
                // A sheet without views gets the one of the first window.
                None => mark.selected && mark.window == 0,
            })
            .collect())
    }

    // `None` when the sheet stays as it is.
    fn other_sheet(
        &self,
        base: &mut BasePackage,
        sheet: &OtherSheet,
    ) -> std::io::Result<Option<SheetPatch>> {
        let tabs = self.marks_in(base, sheet.sheet_id, &sheet.part, false)?;
        if tabs.is_empty() {
            return Ok(None);
        }
        let views = ViewEdit { zoom: None, tabs };
        base.copy_other_sheet_with_views(&sheet.part, &views, &mut std::io::sink())?;
        Ok(Some(SheetPatch::OtherSheet {
            part: sheet.part.clone(),
            views,
        }))
    }
}

// The relationships parts, by the names the package keeps, whose relative links are read from the
// folder of the file.
fn linking_parts(
    base: &mut BasePackage,
    names: &[String],
    worksheets: &HashSet<&str>,
) -> Vec<String> {
    let has_base = base.has_link_base().unwrap_or_else(|error| {
        tracing::warn!(%error, "the base of the links is not known; those of the cells are copied");
        true
    });
    let of_sheets: HashSet<String> = match has_base {
        true => HashSet::new(),
        false => worksheets
            .iter()
            .map(|part| normalized_part_name(&relationships_part(part)))
            .collect(),
    };
    names
        .iter()
        .filter(|name| {
            let name = normalized_part_name(name);
            // Excel reads the workbooks of formulas from the folder of the file even when there
            // is a base for the links of the cells.
            name.starts_with(EXTERNAL_LINK_RELATIONSHIPS) || of_sheets.contains(&name)
        })
        .cloned()
        .collect()
}

// The workbook part of a save, before the sheets its windows open on are written in it.
struct WrittenList<'a> {
    before: String,
    workbook: String,
    // The sheets hidden or shown, once a sheet was or one was deleted.
    states: Option<&'a SheetStates>,
    removed: &'a HashSet<u32>,
    // The parts of the worksheets left, by their ids.
    in_file: &'a HashMap<u32, String>,
    other_sheets: &'a [OtherSheet],
}

// What a save writes for the sheets the windows open on.
struct Fronts {
    workbook: String,
    // By worksheet part.
    tabs: HashMap<String, Vec<TabMark>>,
    other_sheets: Vec<SheetPatch>,
    // Of the first window.
    active: Option<u32>,
}

impl WrittenList<'_> {
    // `front` is the sheet the first window opens on, when it is another one.
    fn fronts(&self, base: &mut BasePackage, front: Option<u32>) -> std::io::Result<Fronts> {
        let mut workbook = match self.states {
            Some(states) => states.written_in(&self.workbook)?,
            None => self.workbook.clone(),
        };
        if let Some(front) = front {
            workbook = with_first_window_on(&workbook, front)?;
        }
        let was_active: Vec<Option<u32>> = active_sheets(&self.before)?
            .into_iter()
            .map(|active| active.filter(|id| !self.removed.contains(id)))
            .collect();
        let windows = Windows::of(&was_active, &workbook)?;
        let mut tabs = HashMap::new();
        for (id, part) in self.in_file {
            let changed = self
                .states
                .is_some_and(|states| states.changed.iter().any(|(changed, _)| changed == id));
            let marks = windows.marks_in(base, *id, part, changed)?;
            if !marks.is_empty() {
                tabs.insert(part.clone(), marks);
            }
        }
        let mut other_sheets = Vec::new();
        for sheet in self.other_sheets {
            match windows.other_sheet(base, sheet) {
                Ok(tabs) => other_sheets.extend(tabs),
                // It would stay grouped with the sheet that takes its place.
                Err(error) if front.is_some() && is_cannot_splice(&error) => return Err(error),
                // A tab is no reason to write everything, which would lose the sheet.
                Err(error) => {
                    tracing::warn!(%error, part = %sheet.part, "the tab of a sheet that is not shown stays as it is");
                }
            }
        }
        Ok(Fronts {
            active: windows.active.first().copied().flatten(),
            workbook,
            tabs,
            other_sheets,
        })
    }
}

// An error means a sheet that `sheets` does not write whole cannot take its marks.
fn check_marks(
    base: &mut BasePackage,
    sheets: &[SheetPatch],
    tabs: &HashMap<String, Vec<TabMark>>,
) -> std::io::Result<()> {
    for (part, marks) in tabs {
        let written = sheets.iter().find(|sheet| sheet.part() == part);
        if matches!(written, Some(SheetPatch::Whole(_))) {
            continue;
        }
        let zoom = written
            .and_then(SheetPatch::views_in_place)
            .and_then(|(_, views)| views.zoom);
        let views = ViewEdit {
            zoom,
            tabs: marks.clone(),
        };
        base.check_views(part, &views)?;
    }
    Ok(())
}

// Into the part just started.
fn write_styles<W: Write + Seek>(
    base: &mut BasePackage,
    saved: &SavedFile,
    appendix: &StyleAppendix,
    parts: &mut PartWriter<W>,
) -> Result<(), EngineError> {
    let mut buffered = BufWriter::new(parts);
    base.copy_styles(saved.contents.styles.counts, appendix, &mut buffered)
        .map_err(|error| base_unusable(saved)(&error))?;
    buffered.flush().map_err(rejected)
}

// Returns what was written, part by part, for the verification.
pub(crate) fn write_patch<W: Write + Seek>(
    mut plan: PatchPlan,
    writer: W,
    refused: &mut Refused,
) -> Result<(W, Vec<(String, Written)>), EngineError> {
    let saved = plan.base.as_ref();
    let value_metadata = saved.contents.metadata.value_metadata();
    let read_failed = base_unusable(saved);
    let read_failed = |error: zenkai_xlsx_reader::ReadError| read_failed(&error);
    let copy_failed = base_unusable(saved);
    let copy_failed = |error: std::io::Error| copy_failed(&error);
    let checks = tracing::info_span!("save_base_checks").entered();
    let mut base = BasePackage::open(&saved.path).map_err(read_failed)?;
    let names = base.part_names().map_err(read_failed)?;
    // The parts every reader opens by a fixed name are written back under the spelling the
    // package keeps them.
    let strings_part = base.entry_name(SHARED_STRINGS_PART).map_err(read_failed)?;
    let writes_cells = plan.sheets.iter().any(SheetPatch::writes_cells);
    let styles_part = base.entry_name(STYLES_PART).map_err(read_failed)?;
    let facts = check_facts(saved, &mut base)?;
    let renames = !plan.renamed.is_empty();
    let relists =
        renames || !plan.removed.is_empty() || !plan.added.is_empty() || plan.order.is_some();
    // A name of a filter tells its sheet by its place in the list, which the model does not know
    // when the file lists chart sheets too.
    if relists && plan.filter_names.is_some() && facts.listed_sheets != facts.worksheets.len() {
        let error = cannot_splice("the place of a filtered sheet is not certain");
        return Err(list_failed(saved, refused, &error));
    }
    base.rename_sheets(plan.renamed);
    let worksheets: HashSet<&str> = saved
        .contents
        .worksheets
        .iter()
        .map(String::as_str)
        .collect();
    let (mut strings_left, new_strings) = match plan.strings {
        Some(StringsPatch::Append(appended)) => (Some(appended), None),
        Some(StringsPatch::Add { part, packing }) => (None, Some((part, packing))),
        None => (None, None),
    };
    let (mut styles_left, new_styles) = match names.contains(&styles_part) {
        true => (plan.styles, None),
        false => (None, plan.styles),
    };
    // Appending and repairing check the count as they copy.
    if writes_cells && strings_left.is_none() {
        check_strings(saved, &mut base, &names, &strings_part)?;
    }
    // A rewritten sheet written without the elements that point into its relationships
    // part leaves the part out; the parts it pointed at stay, unreferenced. A sheet written
    // row by row keeps the part around its rows, and with it its relationships. The part is
    // left out under the spelling the package keeps it, which may differ from the sheet's.
    let mut rels: HashSet<String> = HashSet::new();
    for sheet_part in &plan.drop_rels {
        rels.insert(
            base.entry_name(&relationships_part(sheet_part))
                .map_err(read_failed)?,
        );
    }
    let chain = if !writes_cells
        && plan.tables.is_empty()
        && plan.order.is_none()
        && plan.removed.is_empty()
    {
        None
    } else {
        base.calc_chain().map_err(read_failed)?
    };
    let (mut dropped, mut rewritten): (Vec<String>, HashMap<String, Vec<u8>>) = match chain {
        Some(chain) => (chain.dropped, chain.rewritten.into_iter().collect()),
        None => (Vec::new(), HashMap::new()),
    };
    // Before the deleted sheets are taken out: a table the file has reading one no longer does.
    let mut tables = HashSet::with_capacity(plan.tables.len());
    for (part, bytes) in plan.tables {
        let exact = names
            .iter()
            .find(|name| name.eq_ignore_ascii_case(&part))
            .ok_or_else(|| base_unusable(saved)(&"a table part is missing from it"))?
            .clone();
        tables.insert(exact.clone());
        rewritten.insert(exact, bytes);
    }
    let mut left_out = Vec::new();
    if !plan.removed.is_empty() {
        let written_whole: HashSet<&str> = plan
            .sheets
            .iter()
            .filter(|sheet| matches!(sheet, SheetPatch::Whole(_)))
            .map(SheetPatch::part)
            .collect();
        let removal = base
            .without_sheets(
                &plan.removed,
                &plan.states,
                &worksheets,
                &written_whole,
                &rewritten,
            )
            .map_err(|error| list_failed(saved, refused, &error))?;
        match removal {
            Removal::Done {
                rewritten: lists,
                dropped: gone,
            } => {
                rewritten.extend(lists);
                left_out.clone_from(&gone);
                dropped.extend(gone);
            }
            Removal::ReadBy(parts) => {
                refused.rows = parts;
                return Err(EngineError::RowsNotCopied {
                    path: saved.path.clone(),
                    reason: "a sheet reads a deleted one".to_string(),
                });
            }
        }
    }
    if renames {
        let (name, workbook) = base
            .workbook_with_renamed_sheets(&rewritten)
            .map_err(|error| list_failed(saved, refused, &error))?;
        rewritten.insert(name, workbook);
    }
    if !plan.added.is_empty() {
        let (part_names, mut lists) = package_lists(&mut base, &rewritten).map_err(read_failed)?;
        lists
            .add_sheets(&plan.added, &names)
            .map_err(|error| list_failed(saved, refused, &error))?;
        rewritten.extend(part_names.into_iter().zip(lists.into_parts()));
    }
    if let Some(order) = &plan.order {
        let (name, workbook) = base
            .text_of(WORKBOOK_PART, &rewritten)
            .map_err(read_failed)?;
        let workbook = with_sheets_in_order(&workbook, order)
            .map_err(|error| list_failed(saved, refused, &error))?;
        rewritten.insert(name, workbook.into_bytes());
    }
    let removed_ids: HashSet<u32> = plan.removed.iter().map(|sheet| sheet.sheet_id).collect();
    let in_file: HashMap<u32, String> = saved
        .contents
        .sheet_ids
        .iter()
        .copied()
        .zip(saved.contents.worksheets.iter().cloned())
        .filter(|(id, _)| !removed_ids.contains(id))
        .collect();
    let mut active = None;
    let mut tabs: HashMap<String, Vec<TabMark>> = HashMap::new();
    let relisted = !plan.states.is_empty() || !plan.removed.is_empty();
    let mut fronts = None;
    if relisted || plan.front.is_some() {
        let (_, before) = base
            .text_of(WORKBOOK_PART, &HashMap::new())
            .map_err(read_failed)?;
        let (name, workbook) = base
            .text_of(WORKBOOK_PART, &rewritten)
            .map_err(read_failed)?;
        let list = WrittenList {
            before,
            workbook,
            states: relisted.then_some(&plan.states),
            removed: &removed_ids,
            in_file: &in_file,
            other_sheets: &facts.other_sheets,
        };
        if plan.front.is_some() {
            let written = list.fronts(&mut base, plan.front).and_then(|fronts| {
                check_marks(&mut base, &plan.sheets, &fronts.tabs)?;
                Ok(fronts)
            });
            match written {
                Ok(written) => fronts = Some((name.clone(), written)),
                // Which sheet is in front is no reason to fail a save or to write everything.
                Err(error) if is_cannot_splice(&error) => {
                    tracing::warn!(%error, "the sheet on screen is not saved as the one in front");
                    refused.front = true;
                }
                Err(error) => return Err(list_failed(saved, refused, &error)),
            }
        }
        if fronts.is_none() && relisted {
            let written = list
                .fronts(&mut base, None)
                .map_err(|error| list_failed(saved, refused, &error))?;
            fronts = Some((name, written));
        }
    }
    if let Some((name, fronts)) = fronts {
        active = fronts.active;
        tabs = fronts.tabs;
        plan.sheets.extend(fronts.other_sheets);
        rewritten.insert(name, fronts.workbook.into_bytes());
    } else if plan
        .sheets
        .iter()
        .any(|job| matches!(job, SheetPatch::Whole(_)))
    {
        let (_, workbook) = base
            .text_of(WORKBOOK_PART, &rewritten)
            .map_err(read_failed)?;
        match active_sheets(&workbook) {
            Ok(sheets) => active = sheets.first().copied().flatten(),
            Err(error) => {
                tracing::warn!(%error, "the sheet the file opens on is not known");
            }
        }
    }
    // The names tell their sheets by their places in the list, which has to be the new one.
    if plan.filter_names.is_some() || !plan.names.is_empty() {
        let filters = plan
            .filter_names
            .as_ref()
            .map(|names| (names.replaced.as_slice(), names.xml.as_str()));
        let workbook = base
            .workbook_with_names(&plan.names, filters, &rewritten)
            .map_err(read_failed)?;
        rewritten.insert(
            base.entry_name(WORKBOOK_PART).map_err(read_failed)?,
            workbook,
        );
    }
    base.check_renamed_names(&rewritten)
        .map_err(|error| list_failed(saved, refused, &error))?;
    if !plan.removed.is_empty() {
        base.check_names_without_sheets(&plan.removed, &rewritten)
            .map_err(|error| list_failed(saved, refused, &error))?;
    }
    let mut new_parts = Vec::new();
    if !plan.links.is_empty() {
        let (part_names, mut lists) = package_lists(&mut base, &rewritten).map_err(read_failed)?;
        new_parts = lists.add_links(plan.links, &names).map_err(read_failed)?;
        rewritten.extend(part_names.into_iter().zip(lists.into_parts()));
    }
    if new_strings.is_some() || new_styles.is_some() {
        let (part_names, mut lists) = package_lists(&mut base, &rewritten).map_err(read_failed)?;
        if new_strings.is_some() {
            lists
                .add_shared_strings()
                .map_err(|error| list_failed(saved, refused, &error))?;
        }
        if new_styles.is_some() {
            lists
                .add_styles()
                .map_err(|error| list_failed(saved, refused, &error))?;
        }
        rewritten.extend(part_names.into_iter().zip(lists.into_parts()));
    }
    if let Some(load) = plan.load {
        let (name, workbook) = base
            .text_of(WORKBOOK_PART, &rewritten)
            .map_err(read_failed)?;
        match with_full_calculation(&workbook, load == LoadCalculation::Full) {
            Ok(workbook) => {
                rewritten.insert(name, workbook.into_bytes());
            }
            Err(error)
                if load == LoadCalculation::Full
                    && plan.circular_errors == CircularErrors::Absent =>
            {
                tracing::warn!(%error, "the file cannot be marked to ask for a calculation");
                refused.load = true;
            }
            Err(error) => return Err(list_failed(saved, refused, &error)),
        }
    }
    if relists {
        match base.properties_without_sheet_titles() {
            Ok(properties) => rewritten.extend(properties),
            Err(error) => tracing::warn!(%error, "the extended properties are copied as they are"),
        }
    }
    match base.core_without_empty_dates() {
        Ok(core) => rewritten.extend(core),
        Err(error) => tracing::warn!(%error, "the core properties are copied as they are"),
    }
    for (rels_part, keep_ids) in &plan.kept_rels {
        let exact = base.entry_name(rels_part).map_err(read_failed)?;
        let bytes = base
            .relationships_keeping_ids(&exact, keep_ids)
            .map_err(read_failed)?;
        rewritten.insert(exact, bytes);
    }
    for again in plan.table_links {
        let held = |part: &String| names.iter().any(|name| name.eq_ignore_ascii_case(part));
        let exact = base.entry_name(&again.rels_part).map_err(read_failed)?;
        let in_file = names.contains(&exact);
        // Without notes in the file, the save that left the tables out left its part out too.
        if in_file != again.with_notes || !again.tables.iter().all(held) {
            return Err(base_unusable(saved)(
                &"the tables of a sheet cannot be linked again",
            ));
        }
        match in_file {
            true => {
                rewritten.insert(exact, again.xml.into_bytes());
            }
            false => new_parts.push((exact, again.xml.into_bytes())),
        }
    }
    if let Some(links) = &plan.moved_links {
        let left_out: HashSet<String> = rels
            .iter()
            .chain(&dropped)
            .map(|name| name.to_ascii_lowercase())
            .collect();
        let linking: Vec<String> = linking_parts(&mut base, &names, &worksheets)
            .into_iter()
            .filter(|name| !left_out.contains(&name.to_ascii_lowercase()))
            .collect();
        for name in linking {
            match base.relationships_with_moved_links(&name, links, &rewritten) {
                Ok(moved) => rewritten.extend(moved),
                Err(error) => {
                    tracing::warn!(%error, %name, "the links are copied as they are");
                }
            }
        }
    }
    if !plan.new_notes.is_empty() {
        let mut taken = base
            .all_known_parts(&names, &rewritten)
            .map_err(read_failed)?;
        for (part, _) in &new_parts {
            taken.insert(normalized_part_name(part));
            taken.insert(normalized_part_name(&relationships_part(part)));
        }
        if new_strings.is_some() {
            taken.insert(normalized_part_name(SHARED_STRINGS_PART));
        }
        if new_styles.is_some() {
            taken.insert(normalized_part_name(STYLES_PART));
        }
        let mut blocks = ShapeBlocks::default();
        for (_, sheet_notes) in &plan.new_notes {
            sheet_notes.take_read_blocks(&mut blocks);
        }
        let drawings = names
            .iter()
            .filter(|name| name.to_ascii_lowercase().ends_with(".vml"));
        for name in drawings {
            match base.text_of(name, &rewritten) {
                Ok((_, vml)) => blocks.take_those_of(&vml),
                Err(error) => {
                    tracing::debug!(%error, %name, "the shape ids of a drawing are not known");
                }
            }
        }
        let mut added_types = Vec::with_capacity(plan.new_notes.len());
        for (sheet_part, sheet_notes) in plan.new_notes {
            let (comments_part, drawing_part) = allocate_note_parts(&mut taken);
            let rels_name = base
                .entry_name(&relationships_part(&sheet_part))
                .map_err(read_failed)?;
            let existing_rels = if rels.remove(&rels_name) {
                None
            } else if let Some(bytes) = rewritten.get(&rels_name) {
                Some(String::from_utf8(bytes.clone()).map_err(rejected)?)
            } else if let Some(at) = new_parts.iter().position(|(part, _)| *part == rels_name) {
                // The links to its tables, which this save writes again.
                Some(String::from_utf8(new_parts.remove(at).1).map_err(rejected)?)
            } else if names.contains(&rels_name) {
                Some(
                    base.text_of(&rels_name, &HashMap::new())
                        .map_err(read_failed)?
                        .1,
                )
            } else {
                None
            };
            let (rels_xml, drawing_rel_id, comments_rel_id) = sheet_rels_with_notes(
                existing_rels.as_deref(),
                &sheet_part,
                &drawing_part,
                &comments_part,
            )
            .map_err(|error| list_failed(saved, refused, &error))?;
            if names.contains(&rels_name) {
                rewritten.insert(rels_name, rels_xml.into_bytes());
            } else {
                new_parts.push((rels_name, rels_xml.into_bytes()));
            }
            let Some(SheetPatch::Whole(job)) = plan
                .sheets
                .iter_mut()
                .find(|patch| patch.part() == sheet_part.as_str())
            else {
                return Err(rejected("a sheet with new notes is not written whole"));
            };
            job.settings
                .get_or_insert_with(SheetSettings::default)
                .elements
                .with_legacy_drawing(&drawing_rel_id);
            let shape_block = sheet_notes.shape_block(&mut blocks);
            new_parts.extend(sheet_notes.parts_as(&comments_part, &drawing_part, shape_block)?);
            added_types.push((comments_part.clone(), drawing_part.clone()));
            refused.allocated_notes.push((
                sheet_part,
                AllocatedNotes {
                    comments: comments_part,
                    drawing: drawing_part,
                    drawing_rel_id,
                    comments_rel_id,
                    shape_block,
                    storage: sheet_notes.storage(),
                },
            ));
        }
        let (types_name, types_xml) = base
            .text_of(CONTENT_TYPES_PART, &rewritten)
            .map_err(read_failed)?;
        let updated_types = content_types_with_notes(&types_xml, &added_types)
            .map_err(|error| list_failed(saved, refused, &error))?;
        rewritten.insert(types_name, updated_types.into_bytes());
    }
    let mut sheets: HashMap<String, SheetPatch> = HashMap::with_capacity(plan.sheets.len());
    for job in &mut plan.sheets {
        match job {
            SheetPatch::Whole(job) => {
                tabs.remove(&job.part);
                if let Some(active) = active {
                    job.selected = active == job.sheet.sheet_id;
                }
            }
            SheetPatch::Rows(job) => {
                job.views.tabs = tabs.remove(&job.part).unwrap_or_default();
            }
            SheetPatch::Views { part, views } => {
                views.tabs = tabs.remove(part).unwrap_or_default();
            }
            SheetPatch::OtherSheet { .. } => {}
        }
    }
    let marked = tabs.into_iter().map(|(part, tabs)| SheetPatch::Views {
        part,
        views: ViewEdit { zoom: None, tabs },
    });
    plan.sheets.extend(marked);
    for mut job in plan.sheets {
        // A zoom is no reason to fail a save or to write a sheet whole.
        if let Some((part, views)) = job.views_in_place()
            && !views.is_empty()
            && let Err(error) = base.check_views(part, views)
        {
            if !is_cannot_splice(&error) {
                return Err(copy_failed(error));
            }
            if !views.tabs.is_empty() {
                return Err(list_failed(saved, refused, &error));
            }
            tracing::warn!(%error, %part, "the zoom of a sheet is not saved");
            refused.zooms.push(part.to_string());
            match &mut job {
                SheetPatch::Rows(rows) => rows.views = ViewEdit::default(),
                SheetPatch::Views { .. } | SheetPatch::OtherSheet { .. } | SheetPatch::Whole(_) => {
                    continue;
                }
            }
        }
        sheets.insert(job.part().to_string(), job);
    }
    drop(checks);
    let mut notes: HashMap<String, Vec<u8>> = HashMap::new();
    for sheet_notes in &plan.notes {
        notes.extend(sheet_notes.parts()?);
    }
    for (part, bytes) in plan.note_parts {
        notes.insert(normalized_part_name(&part), bytes);
    }
    if let Some(order) = &plan.order {
        let copied = names.iter().filter(|name| {
            !rewritten.contains_key(*name)
                && !rels.contains(*name)
                && !dropped.iter().any(|gone| gone.eq_ignore_ascii_case(name))
                && !matches!(sheets.get(*name), Some(SheetPatch::Whole(_)))
        });
        check_ends_in_order(&mut base, &saved.contents, order, copied)
            .map_err(|error| list_failed(saved, refused, &error))?;
    }
    let mut parts = PartWriter::new(writer)?;
    for (index, name) in names.into_iter().enumerate() {
        let rows = match worksheets.contains(name.as_str()) {
            true => RowFormulas::OfTheModel,
            false => RowFormulas::OfThePart,
        };
        let from_the_model = tables.contains(&name)
            || matches!(sheets.get(&name), Some(SheetPatch::Whole(_)))
            || notes.contains_key(&normalized_part_name(&name));
        let checked_meanwhile = renames
            && matches!(sheets.get(&name), Some(SheetPatch::Whole(_)))
            && base.declared_bytes(&name).map_err(copy_failed)? >= plan.read_beside_from;
        if from_the_model && !checked_meanwhile {
            base.check_renamed(&name, rows)
                .map_err(|error| list_failed(saved, refused, &error))?;
        }
        if let Some(job) = sheets.remove(&name) {
            match job {
                SheetPatch::Whole(job) => {
                    let _span =
                        tracing::debug_span!("save_part", kind = "whole", part = %name).entered();
                    let write = || write_sheet(&mut parts, *job, value_metadata);
                    match checked_meanwhile {
                        true => write_while_checking(&mut base, &name, write, |error| {
                            list_failed(saved, refused, &error)
                        })?,
                        false => write()?,
                    }
                }
                SheetPatch::Rows(job) => {
                    let _span =
                        tracing::debug_span!("save_part", kind = "rows", part = %name).entered();
                    parts.start_generated(&name)?;
                    if let Err(error) = write_rows(&mut base, &mut parts, &job, value_metadata) {
                        if !is_cannot_splice(&error) {
                            return Err(copy_failed(error));
                        }
                        refused.rows = vec![name];
                        return Err(EngineError::RowsNotCopied {
                            path: saved.path.clone(),
                            reason: error.to_string(),
                        });
                    }
                }
                SheetPatch::Views { views, .. } => {
                    let _span =
                        tracing::debug_span!("save_part", kind = "views", part = %name).entered();
                    parts.start_generated(&name)?;
                    let mut buffered = BufWriter::with_capacity(SHEET_BUFFER_BYTES, &mut parts);
                    // The views were checked before, so only a renamed sheet can be refused here.
                    base.copy_with_views(&name, &views, &mut buffered)
                        .map_err(|error| match is_cannot_splice(&error) {
                            true => list_failed(saved, refused, &error),
                            false => copy_failed(error),
                        })?;
                    buffered.flush().map_err(rejected)?;
                }
                SheetPatch::OtherSheet { views, .. } => {
                    let _span =
                        tracing::debug_span!("save_part", kind = "views", part = %name).entered();
                    parts.start_generated(&name)?;
                    let mut buffered = BufWriter::new(&mut parts);
                    base.copy_other_sheet_with_views(&name, &views, &mut buffered)
                        .map_err(|error| match is_cannot_splice(&error) {
                            true => list_failed(saved, refused, &error),
                            false => copy_failed(error),
                        })?;
                    buffered.flush().map_err(rejected)?;
                }
            }
        } else if rels.contains(&name) || dropped.iter().any(|d| d.eq_ignore_ascii_case(&name)) {
            continue;
        } else if !notes.is_empty()
            && let Some(bytes) = notes.remove(&normalized_part_name(&name))
        {
            let _span = tracing::debug_span!("save_part", kind = "notes", part = %name).entered();
            parts.start_generated(&name)?;
            parts.write_all(&bytes).map_err(rejected)?;
        } else if let Some(bytes) = rewritten.remove(&name) {
            let _span = tracing::debug_span!("save_part", kind = "package", part = %name).entered();
            parts.start_generated(&name)?;
            parts.write_all(&bytes).map_err(rejected)?;
        } else if let Some(appendix) = styles_left.take_if(|_| name == styles_part) {
            let _span = tracing::debug_span!("save_part", kind = "styles", part = %name).entered();
            parts.start_generated(&name)?;
            write_styles(&mut base, saved, &appendix, &mut parts)?;
        } else if let Some(strings) = strings_left.take_if(|_| name == strings_part) {
            let _span = tracing::debug_span!("save_part", kind = "strings", part = %name).entered();
            parts.start_packed(&name, strings.packing)?;
            let mut buffered = BufWriter::new(&mut parts);
            refused.taken_items = base
                .copy_shared_strings(
                    strings.in_file,
                    StringChanges {
                        replaced: &strings.replaced,
                        appended: strings.added.as_bytes(),
                    },
                    strings.spaces,
                    &mut buffered,
                )
                .map_err(copy_failed)?;
            buffered.flush().map_err(rejected)?;
        } else if renames {
            let _span = tracing::debug_span!("save_part", kind = "renamed", part = %name).entered();
            let named = base
                .names_renamed_sheet(&name, rows)
                .map_err(|error| list_failed(saved, refused, &error))?;
            if named {
                parts.start_generated(&name)?;
                let mut buffered = BufWriter::with_capacity(SHEET_BUFFER_BYTES, &mut parts);
                base.copy_renamed(&name, rows, &mut buffered)
                    .map_err(|error| list_failed(saved, refused, &error))?;
                buffered.flush().map_err(rejected)?;
            } else {
                parts.copy(name, |zip| base.copy_raw(index, zip).map_err(copy_failed))?;
            }
        } else {
            let _span = tracing::debug_span!("save_part", kind = "copied", part = %name).entered();
            parts.copy(name, |zip| base.copy_raw(index, zip).map_err(copy_failed))?;
        }
    }
    for added in &plan.added {
        let Some(SheetPatch::Whole(job)) = sheets.remove(&added.part) else {
            return Err(rejected("a new sheet is not among those to write"));
        };
        let _span = tracing::debug_span!("save_part", kind = "new", part = %added.part).entered();
        write_sheet(&mut parts, *job, value_metadata)?;
    }
    if !sheets.is_empty()
        || strings_left.is_some()
        || styles_left.is_some()
        || !rewritten.is_empty()
        || !notes.is_empty()
    {
        return Err(base_unusable(saved)(&"a part is missing from it"));
    }
    for (name, bytes) in new_parts {
        parts.start_generated(&name)?;
        parts.write_all(&bytes).map_err(rejected)?;
    }
    if let Some((part, packing)) = new_strings {
        parts.start_packed(SHARED_STRINGS_PART, packing)?;
        parts.write_all(part.as_bytes()).map_err(rejected)?;
    }
    if let Some(appendix) = new_styles {
        parts.start_generated(STYLES_PART)?;
        write_styles(&mut base, saved, &appendix, &mut parts)?;
    }
    let (writer, mut written) =
        tracing::info_span!("save_zip_finish").in_scope(|| parts.finish())?;
    written.extend(left_out.into_iter().map(|part| (part, Written::LeftOut)));
    written.extend(
        rels.into_iter()
            .map(|part| (part, Written::RelationshipsDropped)),
    );
    Ok((writer, written))
}

#[cfg(test)]
impl PatchPlan {
    // Writing a whole sheet stops at the first cell that holds another formula.
    pub(crate) fn lose_formulas_after_the_first(&mut self) {
        for sheet in &mut self.sheets {
            if let SheetPatch::Whole(job) = sheet {
                job.formulas.truncate(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};
    use std::sync::Arc;

    use ironcalc::base::Model;
    use zenkai_xlsx_reader::{EndSpaces, RowFormulas, TextUsers};

    use super::{parts_over_several, patch_plan};
    use crate::error::EngineError;
    use crate::excel_request::PivotTables;
    use crate::fingerprint::{book_print, filter_areas, name_formulas};
    use crate::held::Held;
    use crate::save::{Asked, History, ModelData, SaveTarget};
    use crate::saved::{
        Contents, FileStrings, Metadata, Remains, SavedFile, SheetList, Stamp, Strings, sheet_ids,
        sheet_names, sheet_prints, sheet_states,
    };
    use crate::sheet_settings::Carried;
    use crate::style_growth::StylesBase;
    use crate::unused_texts::TextLimits;

    #[test]
    fn a_moved_sheet_reads_again_only_what_may_read_several_at_once() {
        let worksheets = [1, 2, 3].map(|n| format!("xl/worksheets/sheet{n}.xml"));
        let others = [
            "customXml/item1.xml",
            "xl/media/image1.png",
            "xl/pivotCache/pivotCacheRecords1.xml",
            "xl/charts/chart1.xml",
        ];
        let others = others.map(str::to_string);
        let copied = || worksheets.iter().chain(&others);
        let mut held = Held::written_whole(vec![BTreeSet::new(); 3]);
        let chart = ("xl/charts/chart1.xml", RowFormulas::OfThePart);
        assert_eq!(parts_over_several(&worksheets, &held, copied()), [chart]);
        held.several_sheets_found(1);
        let held = held.arranged(&[Some(1), None, Some(0)]);
        assert_eq!(
            parts_over_several(&worksheets, &held, copied()),
            [
                (worksheets[0].as_str(), RowFormulas::OfTheModel),
                (worksheets[1].as_str(), RowFormulas::OfTheModel),
                chart
            ]
        );
    }

    #[test]
    fn a_changed_sheet_missing_from_the_saved_parts_fails_the_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        std::fs::write(&path, b"").unwrap();
        let carried = Carried::default();
        let mut model = Model::new_empty("b", "en", "UTC", "en").unwrap();
        let sheets = sheet_prints(ModelData::of(&model), &carried).unwrap();
        model.set_user_input(0, 1, 1, "5".to_string()).unwrap();
        model.evaluate();
        let data = ModelData::of(&model);
        let book = book_print(data.book).unwrap();
        let base = SavedFile {
            path: path.clone(),
            stamp: Stamp::of(&path).unwrap(),
            contents: Contents {
                worksheets: Vec::new(),
                strings: Strings::Aligned(FileStrings {
                    count: data.book.shared_strings.len(),
                    spaces: EndSpaces::Marked,
                    bytes: 0,
                    users: TextUsers::Worksheets,
                    emptied: Arc::default(),
                    taken: Arc::default(),
                }),
                styles: StylesBase::written(&data.book.styles).unwrap(),
                book: book.clone(),
                filters: filter_areas(data.book),
                names: name_formulas(data.book),
                names_place: zenkai_xlsx_reader::NamesPlace::Found,
                sheets,
                zooms: Vec::new(),
                selected: 0,
                metadata: Metadata::Written,
                held: Held::written_whole(vec![BTreeSet::new()]),
                remains: vec![Remains::All],
                sheet_ids: sheet_ids(data.book),
                copy_sources: HashMap::new(),
                sheet_names: sheet_names(data.book),
                sheet_states: sheet_states(data.book),
                table_digests: std::collections::HashMap::new(),
                kept_table_rels: vec![None],
                allocated_notes: vec![None],
                losses_through: 0,
                deletion: 0,
                taken_out: Vec::new(),
                refused_by_excel: vec![false],
                stored_errors: Vec::new(),
                links: 0,
                load: ironcalc::export::LoadCalculation::AsSet,
                pivot_tables: PivotTables::Missing,
            },
            unspliceable: Vec::new(),
            sheet_list: SheetList::Editable,
        };
        let prints = sheet_prints(data, &carried).unwrap();
        let Err(EngineError::Rejected(reason)) = patch_plan(
            Arc::new(base),
            &book,
            &prints,
            data,
            Asked {
                path: &path,
                target: SaveTarget::Document,
                history: History::Edited,
                text_limits: TextLimits::OF_AN_OPEN,
                left: ironcalc::base::LeftToExcel::Nothing,
            },
            &carried,
        ) else {
            panic!("a plan for a sheet the saved file lacks was not rejected");
        };
        assert!(reason.contains("not in the saved file"), "{reason}");
    }
}
