use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufWriter, Seek, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use ironcalc::base::Model;
use ironcalc::base::expressions::parser::Node;
use ironcalc::base::expressions::parser::static_analysis::StaticResult;
use ironcalc::base::types::{Workbook, Worksheet};
use ironcalc::export::{ValueMetadata, get_package_parts, write_worksheet_xml};
use zenkai_xlsx_reader::limits::MAX_ENTRY_BYTES;
use zenkai_xlsx_reader::{
    EndSpaces, ExternalLink, NamesPlace, PackageLists, SHARED_STRINGS_PART, Written,
};

use crate::carried_moves::{Counts, Restored};
use crate::error::EngineError;
use crate::external_links::NamedLinks;
use crate::file::{Unsupported, create_temp, remove_temp};
use crate::fingerprint::{SheetPrint, book_print, filter_areas, name_formulas};
use crate::held::Held;
use crate::preflight::run_with_engine_stack;
use crate::replaced_errors::{ReplacedErrors, StoredErrors};
use crate::save_parts::PartWriter;
use crate::save_patch::{PatchPlan, Patched, Refused, patch_plan, write_patch};
use crate::save_sheet::{SheetWriter, prepare, sheet_properties};
use crate::saved::{
    Contents, KnownFile, Metadata, Remains, SavedFile, SavedSlot, SheetList, Stamp, Strings,
    same_file, selected_sheet, sheet_ids, sheet_names, sheet_prints, sheet_states,
};
use crate::sheet_copy::{CopiedSheet, copied_sheet};
use crate::sheet_elements::Relationships;
use crate::sheet_settings::{Carried, SheetSettings, tab_colored};
use crate::sheet_zoom::{sheet_zooms, zoomed};
use crate::string_marks::{MARKS_LEFT_OUT, within_limit};
use crate::style_growth::StylesBase;
use crate::table_references::{forget_dropped_tables, kept_tables};
use crate::unused_texts::{UnusedTexts, fitting};

// IronCalc's rows are written in many small pieces; the settings writer and the deflate
// stream take them in chunks this large.
pub(crate) const SHEET_BUFFER_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveTarget {
    // The workbook's own file: later saves copy the parts they do not change from it.
    Document,
    // A copy elsewhere, such as a recovery file, that leaves the workbook's file as it is.
    Copy,
}

pub(crate) struct SheetJob {
    pub(crate) part: String,
    pub(crate) sheet: Worksheet,
    pub(crate) formulas: Vec<(Node, StaticResult)>,
    pub(crate) settings: Option<SheetSettings>,
    pub(crate) selected: bool,
    pub(crate) replaced_errors: ReplacedErrors,
}

impl SheetJob {
    // Whether the sheet's relationships part goes with it: only then are the elements
    // pointing into it written.
    pub(crate) fn relationships(&self) -> Relationships {
        self.settings
            .as_ref()
            .map_or(Relationships::Dropped, |s| s.elements.relationships())
    }

    pub(crate) fn add_links_in_cells(&self, named: &mut NamedLinks) {
        let used: HashSet<i32> = self
            .sheet
            .sheet_data
            .iter()
            .filter_map(|(_, _, cell)| cell.get_formula())
            .collect();
        for (index, formula) in (0..).zip(&self.formulas) {
            if used.contains(&index) {
                named.add_formulas(std::slice::from_ref(formula));
            }
        }
    }
}

// Everything a full save writes, copied out of the model so the file is written without
// holding the workbook.
pub(crate) struct FullPlan {
    parts: Vec<(String, Vec<u8>)>,
    sheets: Vec<SheetJob>,
    strings_limit: u64,
}

enum Plan {
    Full(FullPlan),
    Patch(Box<PatchPlan>),
}

pub struct SaveSnapshot {
    path: PathBuf,
    plan: Plan,
    slot: SavedSlot,
    // The file at the workbook's own path as it was last seen, whether or not a save copies
    // from it, taken with the snapshot so a later save cannot move it under this one.
    known: Option<Arc<KnownFile>>,
    // For a save to the workbook's own file, what the file will hold, so the next save
    // compares against what was written and never against edits made after the snapshot.
    adoption: Option<Contents>,
    // What the save warns about that an undo or redo put back; forgotten once it succeeds.
    restored: Restored,
    seen: Counts,
    fate: Fate,
}

impl SaveSnapshot {
    // Only for a save the user chose after being told the file changed: it writes over
    // whatever the file holds now.
    pub fn replacing_changed_file(mut self) -> SaveSnapshot {
        self.known = None;
        self
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    #[cfg(test)]
    pub(crate) fn with_strings_limit(mut self, limit: u64) -> SaveSnapshot {
        match &mut self.plan {
            Plan::Full(plan) => plan.strings_limit = limit,
            Plan::Patch(plan) => plan.strings_limit = limit,
        }
        self
    }

    // Relative to the workbook's own file, so a copy elsewhere reports what it lacks too.
    pub fn dropped(&self) -> &[Unsupported] {
        &self.fate.dropped
    }

    pub fn kept(&self) -> &[Unsupported] {
        &self.fate.kept
    }
}

struct Fate {
    dropped: Vec<Unsupported>,
    kept: Vec<Unsupported>,
}

impl Fate {
    fn full(
        left_out: BTreeSet<Unsupported>,
        lost: BTreeSet<Unsupported>,
        written: &[BTreeSet<Unsupported>],
    ) -> Fate {
        let kept: BTreeSet<Unsupported> = written.iter().flatten().copied().collect();
        Fate {
            dropped: left_out.union(&lost).copied().collect(),
            kept: kept.into_iter().collect(),
        }
    }

    fn keep(&mut self, kind: Unsupported) {
        self.dropped.retain(|dropped| *dropped != kind);
        self.kept.push(kind);
        self.kept.sort();
        self.kept.dedup();
    }

    fn lose(&mut self, kind: Unsupported) {
        self.dropped.push(kind);
        self.dropped.sort();
        self.dropped.dedup();
    }
}

pub(crate) fn rejected(error: impl ToString) -> EngineError {
    EngineError::Rejected(format!("saving the workbook: {}", error.to_string()))
}

// The parts of the model a save copies. They are plain data, so the copy can run on the
// engine's stack: formulas nest deeply, and cloning or hashing them recurses.
#[derive(Clone, Copy)]
pub(crate) struct ModelData<'m> {
    pub(crate) book: &'m ironcalc::base::types::Workbook,
    pub(crate) formulas: &'m [Arc<Vec<(Node, StaticResult)>>],
}

impl<'m> ModelData<'m> {
    pub(crate) fn of(model: &'m Model<'_>) -> ModelData<'m> {
        ModelData {
            book: &model.workbook,
            formulas: &model.parsed_formulas,
        }
    }
}

// `remains` is what the file the sheet is written into holds of it.
pub(crate) fn sheet_job(
    data: ModelData<'_>,
    carried: &Carried,
    index: usize,
    part: String,
    selected: bool,
    remains: Remains,
) -> Result<SheetJob, EngineError> {
    let sheet = data
        .book
        .worksheets
        .get(index)
        .ok_or_else(|| rejected("a sheet is missing"))?;
    let formulas = data
        .formulas
        .get(index)
        .ok_or_else(|| rejected("a sheet has no formulas"))?;
    let settings = tab_colored(
        carried
            .written(sheet)
            .map(|settings| settings.left_in(remains)),
        &sheet.color,
    );
    let settings = zoomed(settings, carried.zoom(sheet.sheet_id));
    let CopiedSheet {
        sheet,
        formulas,
        replaced_errors,
    } = copied_sheet(sheet, formulas)?;
    Ok(SheetJob {
        part,
        sheet,
        formulas,
        settings,
        selected,
        replaced_errors,
    })
}

// The kinds an undo or redo put back that a whole save does not write.
fn unwritable_restored(data: ModelData<'_>, carried: &Carried) -> BTreeSet<Unsupported> {
    data.book
        .worksheets
        .iter()
        .flat_map(|sheet| carried.unwritable_restored(sheet, Remains::Nothing))
        .collect()
}

fn written_whole(data: ModelData<'_>, carried: &Carried) -> Vec<BTreeSet<Unsupported>> {
    data.book
        .worksheets
        .iter()
        .map(|sheet| carried.kinds_written_whole(sheet.sheet_id))
        .collect()
}

fn full_part(index: usize) -> String {
    format!("xl/worksheets/sheet{}.xml", index + 1)
}

fn full_sheets(data: ModelData<'_>, carried: &Carried) -> Result<Vec<SheetJob>, EngineError> {
    let _span = tracing::info_span!("save_full_sheets").entered();
    let selected = selected_sheet(data.book);
    (0..data.book.worksheets.len())
        .map(|index| {
            let part = full_part(index);
            let mut job = sheet_job(
                data,
                carried,
                index,
                part,
                index == selected,
                Remains::Nothing,
            )?;
            // A save that writes every part writes no table part.
            forget_dropped_tables(&mut job.formulas, data.book, &BTreeSet::new());
            Ok(job)
        })
        .collect()
}

// `source` is what the workbook's file holds.
fn loses_error_values(sheets: &[SheetJob], source: Option<&SavedFile>) -> bool {
    sheets.iter().any(|job| {
        let in_file = source
            .and_then(|file| file.contents.stored_errors_of(job.sheet.sheet_id))
            .unwrap_or(StoredErrors::AsRead);
        in_file.lost_by(job.replaced_errors, job.replaced_errors)
    })
}

// The links to other workbooks of a file whose every part is written. Only Zenkai reads a copy
// for recovery, so one is written even if Excel would refuse it.
fn full_links(
    sheets: &[SheetJob],
    book: &Workbook,
    carried: &Carried,
    target: SaveTarget,
) -> Result<Vec<ExternalLink>, EngineError> {
    let mut named = NamedLinks::default();
    named.add_names(book);
    for job in sheets {
        named.add_formulas(&job.formulas);
    }
    let links = carried.links().with_missing(&named);
    if target == SaveTarget::Document {
        named.check_listed(links.len(), || {
            let mut in_cells = NamedLinks::default();
            for job in sheets {
                job.add_links_in_cells(&mut in_cells);
            }
            in_cells
        })?;
    }
    Ok(links)
}

fn package_parts(
    model: &Model<'_>,
    links: Vec<ExternalLink>,
) -> Result<Vec<(String, Vec<u8>)>, EngineError> {
    let sheets: HashSet<u32> = sheet_ids(&model.workbook).into_iter().collect();
    let left_out = model
        .workbook
        .defined_names
        .iter()
        .filter(|name| name.sheet_id.is_some_and(|id| !sheets.contains(&id)))
        .count();
    if left_out > 0 {
        tracing::warn!(
            left_out,
            "names of sheets that are not in the workbook are not saved"
        );
    }
    let parts = get_package_parts(model).map_err(|e| rejected(format!("{e:?}")))?;
    match links.is_empty() {
        true => Ok(parts
            .into_iter()
            .map(|(name, text)| (name, text.into_bytes()))
            .collect()),
        false => with_links(parts, links),
    }
}

fn with_links(
    parts: Vec<(String, String)>,
    links: Vec<ExternalLink>,
) -> Result<Vec<(String, Vec<u8>)>, EngineError> {
    let text_of = |part: &str| {
        parts
            .iter()
            .find(|(name, _)| name == part)
            .map(|(_, text)| text.clone())
            .ok_or_else(|| rejected(format!("{part} is missing")))
    };
    let [workbook, relationships, content_types] = PackageLists::PARTS;
    let mut lists = PackageLists {
        workbook: text_of(workbook)?,
        relationships: text_of(relationships)?,
        content_types: text_of(content_types)?,
    };
    let added = lists.add_links(links, &[]).map_err(rejected)?;
    let mut listed: HashMap<&str, String> = PackageLists::PARTS
        .into_iter()
        .zip([lists.workbook, lists.relationships, lists.content_types])
        .collect();
    Ok(parts
        .into_iter()
        .map(|(name, text)| {
            let text = listed.remove(name.as_str()).unwrap_or(text);
            (name, text.into_bytes())
        })
        .chain(added)
        .collect())
}

pub(crate) fn full_plan(model: &Model<'_>, carried: &Carried) -> Result<FullPlan, EngineError> {
    let data = ModelData::of(model);
    let sheets = run_with_engine_stack(|| full_sheets(data, carried))?;
    let links = full_links(&sheets, data.book, carried, SaveTarget::Document)?;
    Ok(FullPlan {
        parts: package_parts(model, links)?,
        sheets,
        strings_limit: MAX_ENTRY_BYTES,
    })
}

fn full_contents(
    data: ModelData<'_>,
    carried: &Carried,
    book: u64,
    sheets: Vec<SheetPrint>,
    links: usize,
) -> Result<Contents, EngineError> {
    let held = Held::written_whole(written_whole(data, carried));
    let stored_errors = sheets
        .iter()
        .map(|print| StoredErrors::Replaced(print.replaced_errors()))
        .collect();
    Ok(Contents {
        worksheets: (0..sheets.len()).map(full_part).collect(),
        remains: vec![Remains::Nothing; sheets.len()],
        sheet_ids: sheet_ids(data.book),
        copy_sources: carried.copy_sources().clone(),
        sheet_names: sheet_names(data.book),
        sheet_states: sheet_states(data.book),
        table_digests: HashMap::new(),
        kept_table_rels: vec![None; sheets.len()],
        held: match carried.links().kept() {
            true => held.with_external_links(),
            false => held,
        },
        strings: Strings::Aligned(data.book.shared_strings.len(), EndSpaces::Marked),
        styles: StylesBase::written(&data.book.styles)?,
        book,
        filters: filter_areas(data.book),
        names: name_formulas(data.book),
        names_place: NamesPlace::Found,
        sheets,
        zooms: sheet_zooms(data.book, carried),
        selected: selected_sheet(data.book),
        metadata: Metadata::Written,
        losses_through: carried.losses(),
        deletion: carried.deletion(),
        refused_by_excel: vec![false; data.book.worksheets.len()],
        stored_errors,
        links,
    })
}

enum Chosen {
    Full(Vec<SheetJob>, Vec<ExternalLink>),
    Patch(Box<PatchPlan>),
}

struct Asked<'a> {
    path: &'a Path,
    target: SaveTarget,
    history: History,
}

struct Choice {
    chosen: Chosen,
    adoption: Option<Contents>,
    fate: Fate,
}

// `opened` is what the workbook's file held when it was opened, for when the engine knows
// nothing newer about it, and `tables_in_names` the tables the defined names read.
fn choose(
    asked: Asked<'_>,
    data: ModelData<'_>,
    tables_in_names: &BTreeSet<String>,
    carried: &Carried,
    slot: &SavedSlot,
    opened: &[Unsupported],
) -> Result<Choice, EngineError> {
    let Asked {
        path,
        target,
        history,
    } = asked;
    let source = slot.current();
    let through = source
        .as_ref()
        .map_or(0, |file| file.contents.losses_through);
    let lost: BTreeSet<Unsupported> = carried.dropped_after(through).collect();
    let whole_fate = |sheets: &[SheetJob]| {
        let written = written_whole(data, carried);
        let left_out = match &source {
            Some(file) => file.contents.left_out_whole(data, carried, &written),
            None => {
                let lost = sheet_ids(data.book)
                    .into_iter()
                    .any(|id| carried.validations_lost(id));
                let validations = lost.then_some(Unsupported::DataValidation);
                opened.iter().copied().chain(validations).collect()
            }
        };
        let mut lost = &lost | &unwritable_restored(data, carried);
        if loses_error_values(sheets, source.as_deref()) {
            lost.insert(Unsupported::ErrorValues);
        }
        let mut fate = Fate::full(left_out, lost, &written);
        if carried.links().kept() {
            fate.keep(Unsupported::ExternalLinks);
            let already_lost = source
                .as_ref()
                .is_some_and(|file| file.contents.metadata == Metadata::Written);
            if !carried.links().all_kept() && !already_lost {
                fate.lose(Unsupported::ExternalLinks);
            }
        }
        fate
    };
    let base = source.clone().filter(|base| base.same_kind(path));
    if base.is_none() && target == SaveTarget::Copy {
        let sheets = full_sheets(data, carried)?;
        let links = full_links(&sheets, data.book, carried, target)?;
        return Ok(Choice {
            fate: whole_fate(&sheets),
            chosen: Chosen::Full(sheets, links),
            adoption: None,
        });
    }
    let book = tracing::info_span!("save_book_print").in_scope(|| book_print(data.book))?;
    let prints =
        tracing::info_span!("save_sheet_prints").in_scope(|| sheet_prints(data, carried))?;
    let patched = match base {
        Some(base) => tracing::info_span!("save_patch_plan")
            .in_scope(|| patch_plan(base, book, &prints, data, target, history, carried))?
            .filter(|patched| {
                // A patch copies the names whose text is the same, and Excel repairs a file
                // with a name that reads a table it lacks.
                let kept = kept_tables(data.book, &patched.contents.held);
                let holds_them = tables_in_names.is_subset(&kept);
                if !holds_them {
                    tracing::info!(
                        "a name reads a table the file loses; the save writes everything"
                    );
                }
                holds_them
            }),
        None => {
            tracing::info!("no file of the same kind to copy from; the save writes everything");
            None
        }
    };
    let (chosen, contents, fate) = match patched {
        Some(Patched {
            plan,
            contents,
            dropped,
        }) => {
            let fate = Fate {
                dropped: dropped.union(&lost).copied().collect(),
                kept: contents.held.all().into_iter().collect(),
            };
            (Chosen::Patch(Box::new(plan)), contents, fate)
        }
        None => {
            let sheets = full_sheets(data, carried)?;
            let links = full_links(&sheets, data.book, carried, target)?;
            let contents = full_contents(data, carried, book, prints, links.len())?;
            let fate = whole_fate(&sheets);
            (Chosen::Full(sheets, links), contents, fate)
        }
    };
    Ok(Choice {
        chosen,
        adoption: (target == SaveTarget::Document).then_some(contents),
        fate,
    })
}

// Whether the workbook has a step to undo since it was opened or made: the next save then
// writes an edit, also one that left every sheet as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum History {
    Untouched,
    Edited,
}

// Runs under the workbook's read lock; everything here is proportional to the
// workbook in memory, never to the file on disk.
pub(crate) fn snapshot(
    path: &Path,
    target: SaveTarget,
    model: &Model<'_>,
    history: History,
    carried: &Carried,
    slot: &SavedSlot,
    opened: &[Unsupported],
) -> Result<SaveSnapshot, EngineError> {
    let _span = tracing::info_span!("save_snapshot").entered();
    let data = ModelData::of(model);
    let tables_in_names = model.tables_in_names();
    let asked = Asked {
        path,
        target,
        history,
    };
    let Choice {
        chosen,
        adoption,
        fate,
    } = run_with_engine_stack(|| choose(asked, data, &tables_in_names, carried, slot, opened))?;
    let plan = match chosen {
        Chosen::Patch(plan) => Plan::Patch(plan),
        Chosen::Full(sheets, links) => Plan::Full(FullPlan {
            parts: tracing::info_span!("save_package_parts")
                .in_scope(|| package_parts(model, links))?,
            sheets,
            strings_limit: MAX_ENTRY_BYTES,
        }),
    };
    Ok(SaveSnapshot {
        path: path.to_path_buf(),
        plan,
        slot: slot.clone(),
        known: slot.known(),
        adoption,
        restored: carried.restored().clone(),
        seen: carried.restored().seen(),
        fate,
    })
}

pub(crate) fn write_sheet<W: Write + Seek>(
    parts: &mut PartWriter<W>,
    mut job: SheetJob,
    value_metadata: ValueMetadata,
) -> Result<(), EngineError> {
    parts.start_generated(&job.part)?;
    let dimension = prepare(&mut job.sheet, job.settings.as_ref());
    let properties = sheet_properties(job.settings.as_ref(), &job.sheet);
    let mut sheet_writer = SheetWriter::new(&mut *parts, job.settings.as_ref(), properties);
    let mut buffered = BufWriter::with_capacity(SHEET_BUFFER_BYTES, &mut sheet_writer);
    write_worksheet_xml(
        &mut buffered,
        &job.sheet,
        &job.formulas,
        &dimension,
        job.selected,
        value_metadata,
    )
    .map_err(rejected)?;
    buffered.flush().map_err(rejected)?;
    drop(buffered);
    sheet_writer.finish().map_err(rejected)?;
    Ok(())
}

// Returns what was written, part by part, for the verification.
pub(crate) fn write_full<W: Write + Seek>(
    plan: FullPlan,
    writer: W,
    refused: &mut Refused,
) -> Result<(W, Vec<(String, Written)>), EngineError> {
    let mut parts = PartWriter::new(writer)?;
    for (name, mut content) in plan.parts {
        if name == SHARED_STRINGS_PART {
            let items = String::from_utf8(content).map_err(rejected)?;
            let sheets = plan.sheets.iter().map(|job| &job.sheet);
            let (items, unused) = fitting(items, 0, 0, plan.strings_limit, sheets);
            refused.unused_texts = unused;
            let marked = items.len();
            content = within_limit(items, 0, plan.strings_limit).into_bytes();
            if content.len() < marked {
                tracing::warn!("{MARKS_LEFT_OUT}");
            }
        }
        let _span = tracing::debug_span!("save_part", kind = "package", part = %name).entered();
        parts.start_generated(&name)?;
        parts.write_all(&content).map_err(rejected)?;
    }
    for job in plan.sheets {
        let _span = tracing::debug_span!("save_part", kind = "whole", part = %job.part).entered();
        // A full save writes its own metadata part.
        write_sheet(&mut parts, job, ValueMetadata::Dropped)?;
    }
    parts.finish()
}

fn write_error(path: &Path) -> impl Fn(io::Error) -> EngineError + '_ {
    move |source| EngineError::Write {
        path: path.to_path_buf(),
        source,
    }
}

fn write_plan<W: Write + Seek>(
    plan: Plan,
    writer: W,
    refused: &mut Refused,
) -> Result<(W, Vec<(String, Written)>), EngineError> {
    tracing::info_span!("save_write").in_scope(|| match plan {
        Plan::Full(plan) => write_full(plan, writer, refused),
        Plan::Patch(plan) => write_patch(*plan, writer, refused),
    })
}

// A copied part reads the old file and writes the new one in the same call, whose error does
// not say which of the two failed.
struct WatchedWriter<W> {
    inner: W,
    failure: Rc<Cell<Option<io::Error>>>,
}

impl<W> WatchedWriter<W> {
    fn noted<T>(&self, result: io::Result<T>) -> io::Result<T> {
        result.map_err(|error| {
            if error.kind() == io::ErrorKind::Interrupted {
                return error;
            }
            let passed_on = io::Error::new(error.kind(), error.to_string());
            // Dropping an unfinished archive writes again, and fails for less clear reasons.
            self.failure.set(self.failure.take().or(Some(error)));
            passed_on
        })
    }
}

impl<W: Write> Write for WatchedWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(bytes);
        self.noted(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        let flushed = self.inner.flush();
        self.noted(flushed)
    }
}

impl<W: Seek> Seek for WatchedWriter<W> {
    fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
        let moved = self.inner.seek(to);
        self.noted(moved)
    }
}

fn watching_writes<W: Write + Seek, T>(
    inner: W,
    path: &Path,
    write: impl FnOnce(WatchedWriter<W>) -> Result<(WatchedWriter<W>, T), EngineError>,
) -> Result<(W, T), EngineError> {
    let failure = Rc::new(Cell::new(None));
    let watched = WatchedWriter {
        inner,
        failure: failure.clone(),
    };
    match write(watched) {
        Ok((watched, value)) => Ok((watched.inner, value)),
        Err(error) => Err(failure.take().map_or(error, write_error(path))),
    }
}

fn write_temp(
    plan: Plan,
    file: BufWriter<File>,
    temp: &Path,
    refused: &mut Refused,
) -> Result<Vec<(String, Written)>, EngineError> {
    let (file, written) = watching_writes(file, temp, |file| write_plan(plan, file, refused))?;
    let file = file
        .into_inner()
        .map_err(|error| write_error(temp)(error.into_error()))?;
    tracing::info_span!("save_sync")
        .in_scope(|| file.sync_all())
        .map_err(write_error(temp))?;
    Ok(written)
}

fn unchanged(base: Option<&SavedFile>) -> Result<(), EngineError> {
    match base {
        Some(base) if Stamp::of(&base.path).ok() != Some(base.stamp) => {
            Err(EngineError::ChangedOnDisk(base.path.clone()))
        }
        _ => Ok(()),
    }
}

// A save to the workbook's own file must find it as the workbook last saw it. A file that
// is gone holds nothing to lose.
fn target_unchanged(known: Option<&KnownFile>, path: &Path) -> Result<(), EngineError> {
    let Some(known) = known.filter(|known| same_file(&known.path, path)) else {
        return Ok(());
    };
    match Stamp::of(&known.path) {
        Ok(stamp) if stamp == known.stamp => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        _ => Err(EngineError::ChangedOnDisk(known.path.clone())),
    }
}

fn verify(
    temp: &Path,
    base: Option<&SavedFile>,
    written: &[(String, Written)],
) -> Result<(), EngineError> {
    zenkai_xlsx_reader::check_written(temp, base.map(|base| base.path.as_path()), written)
        .map_err(|e| EngineError::VerifyFailed(e.to_string()))
}

fn adopt(slot: &SavedSlot, path: &Path, contents: Contents) {
    match Stamp::of(path) {
        Ok(stamp) => {
            slot.set_known(Some(KnownFile {
                path: path.to_path_buf(),
                stamp,
            }));
            slot.set(Some(SavedFile {
                path: path.to_path_buf(),
                stamp,
                contents,
                unspliceable: Vec::new(),
                sheet_list: SheetList::Editable,
            }));
        }
        Err(error) => {
            tracing::warn!(?path, %error, "the next save asks before replacing the file");
            slot.set_known(Some(KnownFile {
                path: path.to_path_buf(),
                stamp: Stamp::never_matching(),
            }));
            slot.set(None);
        }
    }
}

// Writes what `save_xlsx` would into `writer`, for measuring a save without touching the
// disk: no temp file, no verification, no rename, and the next save copies from the same file.
pub fn write_xlsx_unverified<W: Write + Seek + Send>(
    snapshot: SaveSnapshot,
    writer: W,
) -> Result<W, EngineError> {
    let plan = snapshot.plan;
    if let Plan::Patch(plan) = &plan {
        unchanged(Some(&plan.base))?;
    }
    let (writer, _) = run_with_engine_stack(|| write_plan(plan, writer, &mut Refused::default()))?;
    Ok(writer)
}

// Written to a sibling temp file, read back, then renamed over the target: the original
// is never truncated and survives any failure before the rename. A file a save copies
// from must not change from the snapshot until the rename.
pub fn save_xlsx(snapshot: SaveSnapshot) -> Result<(), EngineError> {
    let SaveSnapshot {
        path,
        plan,
        slot,
        known,
        adoption,
        restored,
        seen,
        fate: _,
    } = snapshot;
    let (file, temp) = create_temp(&path)?;
    let file = BufWriter::new(file);
    let held = match &plan {
        Plan::Patch(plan) => Some(plan.base.clone()),
        Plan::Full(_) => None,
    };
    let base = held.as_deref();
    let mut refused = Refused::default();
    let known = known.as_deref();
    let checked = unchanged(base)
        .and_then(|()| target_unchanged(known, &path))
        .and_then(|()| run_with_engine_stack(|| write_temp(plan, file, &temp, &mut refused)))
        .and_then(|written| {
            tracing::info_span!("save_verify").in_scope(|| verify(&temp, base, &written))
        })
        .and_then(|()| unchanged(base))
        .and_then(|()| target_unchanged(known, &path));
    if let Err(error) = checked {
        remove_temp(&temp);
        // A file that cannot be copied from must not keep every later save from working;
        // a temp file that cannot be created or written says nothing about it.
        let base_failed = matches!(
            error,
            EngineError::ChangedOnDisk(_)
                | EngineError::BaseUnusable { .. }
                | EngineError::VerifyFailed(_)
        );
        if let (Some(held), Some(part)) = (&held, refused.rows) {
            tracing::warn!(%error, %part, "a sheet cannot be spliced; the next save writes it whole");
            slot.refuse_splice(held, part);
        } else if let (Some(held), SheetList::Refused) = (&held, refused.sheet_list) {
            tracing::warn!(%error, "the sheets cannot be changed in place; the next save writes everything");
            slot.refuse_sheet_list(held);
        } else if (base.is_some() && base_failed) || matches!(error, EngineError::ChangedOnDisk(_))
        {
            if base.is_some() {
                tracing::warn!(%error, "copying from the saved file failed; the next save writes it whole");
            } else {
                tracing::warn!(%error, "the file changed on disk; the next save copies nothing from it");
            }
            slot.set(None);
        }
        return Err(error);
    }
    // A write by another program between the last check and the rename goes unnoticed: the
    // check and the rename cannot be one atomic step.
    let renamed = tracing::info_span!("save_rename").in_scope(|| fs::rename(&temp, &path));
    if let Err(source) = renamed {
        remove_temp(&temp);
        return Err(EngineError::Write { path, source });
    }
    if let Some(mut contents) = adoption {
        if let Some(base) = &held {
            contents.keep_zooms_of(&base.contents, &refused.zooms);
        }
        if refused.unused_texts == UnusedTexts::LeftOut {
            contents.strings = Strings::OnlyUsed;
        }
        adopt(&slot, &path, contents);
        restored.forget(&seen);
    }
    Ok(())
}

#[cfg(test)]
mod corruption;

#[cfg(test)]
mod failed_writes;

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, SheetId};

    use crate::workbook::{Engine, Workbook};

    fn book() -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        let rows = vec![vec![
            "2".to_string(),
            "=A1*3".to_string(),
            "text".to_string(),
        ]];
        book.set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        book
    }

    fn strings_part(path: &std::path::Path) -> String {
        use std::io::Read;
        let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        let mut text = String::new();
        archive
            .by_name("xl/sharedStrings.xml")
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        text
    }

    fn save_within(book: &Workbook, path: &std::path::Path, limit: u64) -> String {
        let snapshot = book.save_snapshot(path, super::SaveTarget::Document);
        super::save_xlsx(snapshot.unwrap().with_strings_limit(limit)).unwrap();
        strings_part(path)
    }

    const MARKED: &str = "<si><t xml:space=\"preserve\">";

    #[test]
    fn a_save_marks_the_spaces_at_the_ends_of_texts_past_any_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        // A workbook never saved, so its save writes every part.
        let typed = || {
            let mut book = Workbook::new_empty().unwrap();
            type_in(&mut book, "A1", "  first  ");
            book
        };

        // A full write.
        let marked = save_within(&typed(), &path, u64::MAX);
        assert!(marked.contains(MARKED), "{marked}");
        let limit = marked.len() as u64 - 1;
        assert_eq!(save_within(&typed(), &path, limit), marked);

        // A patch marks the older text of a file without marks, and the one it appends.
        edit_part(&path, "xl/sharedStrings.xml", |part| {
            part.replace(MARKED, "<si><t>")
        });
        let mut book = crate::file::open_xlsx(&path).unwrap().workbook;
        type_in(&mut book, "B1", "  second  ");
        let patched = save_within(&book, &path, limit);
        for text in ["first", "second"] {
            let item = format!("{MARKED}  {text}  </t></si>");
            assert!(patched.contains(&item), "{patched}");
        }
        assert!(!patched.contains("uniqueCount"), "not a patch: {patched}");
    }

    fn type_in(book: &mut Workbook, cell: &str, text: &str) {
        let cell = CellPos::parse_a1(cell).unwrap();
        book.set_input(SheetId(0), cell, text).unwrap();
    }

    fn assert_reads(path: &std::path::Path, expected: [&str; 3]) {
        let book = crate::file::open_xlsx(path).unwrap().workbook;
        let read =
            ["A1", "A2", "A3"].map(|cell| book.input(SheetId(0), CellPos::parse_a1(cell).unwrap()));
        assert_eq!(read, expected);
    }

    // The history keeps the text replaced in A2, between two others the cells hold.
    fn type_and_replace(book: &mut Workbook) {
        type_in(book, "A2", "replaced");
        type_in(book, "A3", "a < b");
        type_in(book, "A2", "last");
    }

    const REPLACED: &str = "<si><t>replaced</t></si>";
    const EMPTY: &str = "<si><t></t></si>";

    // After a save without the replaced text: it comes back with an undo, and goes again.
    fn assert_undone_and_saved_again(book: &mut Workbook, path: &std::path::Path, limit: u64) {
        book.undo().unwrap();
        let undone = save_within(book, path, limit);
        assert!(undone.contains(REPLACED), "{undone}");
        assert_reads(path, ["first", "replaced", "a < b"]);
        book.redo().unwrap();
        type_in(book, "A1", "other");
        let again = save_within(book, path, limit);
        assert!(!again.contains(REPLACED), "{again}");
        assert_reads(path, ["other", "last", "a < b"]);
    }

    #[test]
    fn a_full_save_past_the_limit_leaves_out_the_texts_no_cell_holds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let typed = || {
            let mut book = Workbook::new_empty().unwrap();
            type_in(&mut book, "A1", "first");
            type_and_replace(&mut book);
            book
        };
        let whole = save_within(&typed(), &path, u64::MAX);
        assert!(whole.contains(REPLACED), "{whole}");
        let limit = whole.len() as u64;
        assert_eq!(save_within(&typed(), &path, limit), whole);

        let mut book = typed();
        let used = save_within(&book, &path, limit - 1);
        assert_eq!(used, whole.replace(REPLACED, EMPTY));
        assert_reads(&path, ["first", "last", "a < b"]);
        assert_undone_and_saved_again(&mut book, &path, limit - 1);
    }

    #[test]
    fn a_patched_save_past_the_limit_leaves_out_the_texts_no_cell_holds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let opened = || {
            let mut book = Workbook::new_empty().unwrap();
            type_in(&mut book, "A1", "first");
            save_within(&book, &path, u64::MAX);
            let mut book = crate::file::open_xlsx(&path).unwrap().workbook;
            type_and_replace(&mut book);
            book
        };
        let whole = save_within(&opened(), &path, u64::MAX);
        assert!(whole.contains(REPLACED), "{whole}");
        assert!(!whole.contains("uniqueCount"), "not a patch: {whole}");
        // The limit counts the list as it was before the patch took its counts out.
        let roomy = whole.len() as u64 + 1_000;
        assert_eq!(save_within(&opened(), &path, roomy), whole);

        let mut book = opened();
        let limit = whole.len() as u64 - 1;
        let used = save_within(&book, &path, limit);
        assert_eq!(used, whole.replace(REPLACED, EMPTY));
        assert_reads(&path, ["first", "last", "a < b"]);
        assert_undone_and_saved_again(&mut book, &path, limit);
    }

    #[test]
    fn a_leftover_temp_file_does_not_block_a_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let leftovers = crate::file::Leftovers::plant(dir.path(), "book.xlsx");
        super::save_xlsx(
            book()
                .save_snapshot(&path, super::SaveTarget::Document)
                .unwrap(),
        )
        .unwrap();
        let reopened = crate::file::open_xlsx(&path).unwrap().workbook;
        let b1 = CellPos::parse_a1("B1").unwrap();
        assert_eq!(reopened.cell(SheetId(0), b1).text, "6");
        assert!(leftovers.skipped_all());
        leftovers.assert_untouched();
    }

    fn edit_part(path: &std::path::Path, part: &str, edit: impl Fn(String) -> String) {
        use std::io::{Read, Write};
        let file = std::fs::File::open(path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).unwrap();
            let name = entry.name().to_string();
            let mut text = String::new();
            entry.read_to_string(&mut text).unwrap();
            if name == part {
                text = edit(text);
            }
            out.start_file(name, zip::write::FileOptions::default())
                .unwrap();
            out.write_all(text.as_bytes()).unwrap();
        }
        drop(archive);
        std::fs::write(path, out.finish().unwrap().into_inner()).unwrap();
    }

    #[test]
    fn a_zoom_the_file_did_not_take_is_not_remembered_as_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let document = super::SaveTarget::Document;
        super::save_xlsx(book().save_snapshot(&path, document).unwrap()).unwrap();
        // Zenkai writes no such list of views; other tools' files may hold one.
        edit_part(&path, "xl/worksheets/sheet1.xml", |part| {
            part.replacen("<sheetData", "<sheetViews/><sheetData", 1)
        });
        let mut book = crate::file::open_xlsx(&path).unwrap().workbook;
        let key = book.sheet_key(SheetId(0)).unwrap();
        let zoom = zenkai_types::SheetZoom::new(150).unwrap();
        book.set_zoom(key, zoom);
        let snapshot = book.save_snapshot(&path, document).unwrap();
        let slot = snapshot.slot.clone();
        super::save_xlsx(snapshot).unwrap();
        let file = slot.current().unwrap();
        assert_eq!(file.contents.zooms, [zenkai_types::SheetZoom::default()]);
        assert_eq!(book.zoom(SheetId(0)), zoom);
    }

    #[test]
    fn a_saved_file_replaces_the_target_and_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        std::fs::write(&path, b"old contents").unwrap();
        super::save_xlsx(
            book()
                .save_snapshot(&path, super::SaveTarget::Document)
                .unwrap(),
        )
        .unwrap();
        let reopened = crate::file::open_xlsx(&path).unwrap().workbook;
        let b1 = CellPos::parse_a1("B1").unwrap();
        assert_eq!(reopened.cell(SheetId(0), b1).text, "6");
        assert_eq!(reopened.input(SheetId(0), b1), "=A1*3");
        let leftovers: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(leftovers.len(), 1, "the temp file is gone");
    }

    #[test]
    fn a_save_written_to_memory_reopens_and_leaves_the_file_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        super::save_xlsx(
            book()
                .save_snapshot(&path, super::SaveTarget::Document)
                .unwrap(),
        )
        .unwrap();
        let before = std::fs::read(&path).unwrap();
        let mut reopened = crate::file::open_xlsx(&path).unwrap().workbook;
        reopened
            .set_input(SheetId(0), CellPos::default(), "5")
            .unwrap();
        let snapshot = reopened
            .save_snapshot(&path, super::SaveTarget::Document)
            .unwrap();
        let bytes = super::write_xlsx_unverified(snapshot, std::io::Cursor::new(Vec::new()))
            .unwrap()
            .into_inner();
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let copy = dir.path().join("copy.xlsx");
        std::fs::write(&copy, bytes).unwrap();
        let written = crate::file::open_xlsx(&copy).unwrap().workbook;
        let b1 = CellPos::parse_a1("B1").unwrap();
        assert_eq!(written.cell(SheetId(0), b1).text, "15");
    }

    #[test]
    fn a_failed_save_leaves_no_file_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing").join("book.xlsx");
        assert!(
            super::save_xlsx(
                book()
                    .save_snapshot(&path, super::SaveTarget::Document)
                    .unwrap()
            )
            .is_err()
        );
        assert!(!dir.path().join("missing").exists());
    }

    #[test]
    fn the_snapshot_does_not_see_later_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = book();
        let snapshot = book
            .save_snapshot(&path, super::SaveTarget::Document)
            .unwrap();
        book.set_input(SheetId(0), CellPos::default(), "5").unwrap();
        super::save_xlsx(snapshot).unwrap();
        let reopened = crate::file::open_xlsx(&path).unwrap().workbook;
        assert_eq!(reopened.input(SheetId(0), CellPos::default()), "2");
    }

    fn saved_and_reopened(dir: &std::path::Path) -> (std::path::PathBuf, Workbook) {
        let path = dir.join("book.xlsx");
        super::save_xlsx(
            book()
                .save_snapshot(&path, super::SaveTarget::Document)
                .unwrap(),
        )
        .unwrap();
        let reopened = crate::file::open_xlsx(&path).unwrap().workbook;
        (path, reopened)
    }

    // Only a save that writes every part writes which sheets are hidden.
    fn full_snapshot(
        book: &mut Workbook,
        path: &std::path::Path,
        target: super::SaveTarget,
    ) -> super::SaveSnapshot {
        let added = book.add_sheet().unwrap();
        book.hide_sheet(added).unwrap();
        let snapshot = book.save_snapshot(path, target).unwrap();
        assert!(matches!(snapshot.plan, super::Plan::Full(_)));
        snapshot
    }

    fn changed_by_another_program(path: &std::path::Path) -> Vec<u8> {
        std::fs::write(path, b"theirs, longer than the stamp it replaces").unwrap();
        std::fs::read(path).unwrap()
    }

    fn is_changed_on_disk(saved: Result<(), crate::error::EngineError>) -> bool {
        matches!(saved, Err(crate::error::EngineError::ChangedOnDisk(_)))
    }

    #[test]
    fn a_full_save_over_a_changed_file_is_refused_every_time_until_replace_is_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut book) = saved_and_reopened(dir.path());
        let theirs = changed_by_another_program(&path);
        let snapshot = full_snapshot(&mut book, &path, super::SaveTarget::Document);
        assert!(is_changed_on_disk(super::save_xlsx(snapshot)));
        assert_eq!(std::fs::read(&path).unwrap(), theirs);
        let again = book
            .save_snapshot(&path, super::SaveTarget::Document)
            .unwrap();
        assert!(is_changed_on_disk(super::save_xlsx(again)));
        assert_eq!(std::fs::read(&path).unwrap(), theirs);
        let replacing = book
            .save_snapshot(&path, super::SaveTarget::Document)
            .unwrap()
            .replacing_changed_file();
        super::save_xlsx(replacing).unwrap();
        let next = book
            .save_snapshot(&path, super::SaveTarget::Document)
            .unwrap();
        super::save_xlsx(next).unwrap();
        assert_eq!(
            crate::file::open_xlsx(&path)
                .unwrap()
                .workbook
                .sheets()
                .len(),
            2
        );
    }

    #[test]
    fn a_full_save_over_an_unchanged_file_is_written_and_stamps_it_again() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut book) = saved_and_reopened(dir.path());
        let snapshot = full_snapshot(&mut book, &path, super::SaveTarget::Document);
        super::save_xlsx(snapshot).unwrap();
        let snapshot = full_snapshot(&mut book, &path, super::SaveTarget::Document);
        super::save_xlsx(snapshot).unwrap();
        changed_by_another_program(&path);
        let snapshot = full_snapshot(&mut book, &path, super::SaveTarget::Document);
        assert!(is_changed_on_disk(super::save_xlsx(snapshot)));
    }

    #[test]
    fn a_save_as_to_a_new_path_is_not_guarded_by_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut book) = saved_and_reopened(dir.path());
        changed_by_another_program(&path);
        let target = dir.path().join("copy.xlsx");
        let snapshot = full_snapshot(&mut book, &target, super::SaveTarget::Document);
        super::save_xlsx(snapshot).unwrap();
        assert!(crate::file::open_xlsx(&target).is_ok());
        changed_by_another_program(&target);
        let snapshot = full_snapshot(&mut book, &target, super::SaveTarget::Document);
        assert!(is_changed_on_disk(super::save_xlsx(snapshot)));
    }

    #[test]
    fn another_spelling_of_the_path_is_the_same_file() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut book) = saved_and_reopened(dir.path());
        let theirs = changed_by_another_program(&path);
        let spelled = dir.path().join(".").join("book.xlsx");
        let snapshot = full_snapshot(&mut book, &spelled, super::SaveTarget::Document);
        assert!(is_changed_on_disk(super::save_xlsx(snapshot)));
        assert_eq!(std::fs::read(&path).unwrap(), theirs);
    }

    #[test]
    fn a_file_with_nothing_to_copy_from_is_still_guarded() {
        let dir = tempfile::tempdir().unwrap();
        let (path, book) = saved_and_reopened(dir.path());
        let elsewhere = dir.path().join("elsewhere.xlsx");
        let probe = book
            .save_snapshot(&elsewhere, super::SaveTarget::Copy)
            .unwrap();
        probe.slot.set(None);
        let theirs = changed_by_another_program(&path);
        let snapshot = book
            .save_snapshot(&path, super::SaveTarget::Document)
            .unwrap();
        assert!(matches!(snapshot.plan, super::Plan::Full(_)));
        assert!(is_changed_on_disk(super::save_xlsx(snapshot)));
        assert_eq!(std::fs::read(&path).unwrap(), theirs);
    }

    #[test]
    fn a_full_save_over_a_deleted_file_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut book) = saved_and_reopened(dir.path());
        std::fs::remove_file(&path).unwrap();
        let snapshot = full_snapshot(&mut book, &path, super::SaveTarget::Document);
        super::save_xlsx(snapshot).unwrap();
        assert!(crate::file::open_xlsx(&path).is_ok());
    }
}
