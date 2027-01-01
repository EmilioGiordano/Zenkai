#![forbid(unsafe_code)]

mod added_parts;
mod assemble;
mod base;
mod diff;
mod document_details;
mod drawing_cells;
mod end_spaces;
mod external_links;
mod formulas;
mod layout;
pub mod limits;
mod links;
mod load_calculation;
mod lost_references;
mod moved_links;
mod nesting;
mod note_parts;
mod notes;
mod package;
mod parallel;
mod rich_errors;
mod shapes;
mod shared_strings;
mod shared_texts;
mod sheet_data;
mod sheet_list;
mod sheet_removal;
mod sheet_stream;
mod splice;
mod stream;
mod string_items;
mod styles_part;
#[cfg(test)]
mod test_sheets;
mod text;
mod unit_pool;
mod verify;
mod workbook_settings;
mod written_limits;

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek};
use std::num::NonZeroU64;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ironcalc::base::types::Workbook;
use ironcalc::import::{AmbiguousPart, PartEntries, relationship_part_name};

pub use added_parts::shared_strings_part;
pub use base::{
    BaseFacts, BasePackage, CONTENT_TYPES_PART, CalcChain, FILTER_DATABASE, NameFormula,
    NamesPlace, WORKBOOK_PART, may_read_several_sheets,
};
pub use diff::workbook_differences;
pub use document_details::{DocumentDetails, document_details};
pub use end_spaces::EndSpaces;
pub use external_links::{
    ExternalLink, ExternalLinks, MAX_EXTERNAL_LINK_BYTES, MAX_EXTERNAL_LINKS, PackageLists,
    external_links,
};
pub use layout::{PackageLayout, PartNames, SharedStrings};
pub use limits::CellBudget;
pub use links::{
    LinkOwners, SheetLink, SheetLinks, SheetTablePart, normalized_part_name, relationships_part,
};
pub use load_calculation::with_full_calculation;
pub use moved_links::MovedLinks;
pub use nesting::check_joined_nesting;
pub use note_parts::{allocate_note_parts, content_types_with_notes, sheet_rels_with_notes};
pub use notes::{
    BesideNotes, MAX_NOTE_PART_BYTES, MAX_WORKBOOK_NOTE_BYTES, NotePart, NoteParts, SheetNotes,
    VmlDrawing,
};
pub use package::{OtherSheet, TextUsers};
pub use rich_errors::importer_rich_errors;
pub use shared_strings::{SHARED_STRINGS_PART, StringChanges, TakenItems};
pub use sheet_list::{
    AddedSheet, RenamedSheet, SheetStates, active_sheets, with_first_window_on,
    with_sheets_in_order,
};
pub use sheet_removal::{Removal, RemovedSheet};
pub use splice::{
    AnchorKind, ReachingAnchor, RowFormulas, RowSpan, SheetRenames, TabMark, ViewEdit, ViewZoom,
    cannot_splice, is_cannot_splice, reads_several_sheets, with_sheets_renamed_in_xml,
};
pub use styles_part::{STYLES_PART, StyleAppendix, StyleCounts, StylesShape};
pub use text::decode_xlsx_escapes;
pub use text::decoded_xlsx_chars;
pub use verify::{PartDigest, Written, check_written, check_xml};
pub use workbook_settings::loses_workbook_settings;

use crate::formulas::Names;
use crate::package::{importer_part_loads, importer_worksheet_paths, read_package, stub_archive};
use crate::parallel::{Job, Open, ReadPlan, SheetStreams, SheetTask};
use crate::sheet_stream::{StreamedSheet, Tuning, stream_config, stream_worksheet};
use crate::stream::{
    Budgets, CHUNK_BYTES, CompressedMeter, Counted, PartUse, read_part_if_checked,
    read_sheet_to_inspect,
};

pub use stream::{has_checked_element, start_tag_names};

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("{0}")]
    Unsafe(String),
    #[error("the file could not be read: {0}")]
    Unreadable(String),
    #[error("the file uses something this reader leaves to IronCalc: {0}")]
    Unsupported(String),
    #[error("the file is no longer being read")]
    Cancelled,
}

impl From<AmbiguousPart> for ReadError {
    fn from(error: AmbiguousPart) -> Self {
        ReadError::Unreadable(error.to_string())
    }
}

pub type Inspect<'a> = dyn Fn(&str, &[u8]) -> Result<(), ReadError> + Sync + 'a;

pub struct OpenedBook {
    pub book: Workbook,
    pub sheet_configs: Vec<String>,
    pub sheet_tables: Vec<Option<Vec<SheetTablePart>>>,
    pub layout: PackageLayout,
    // By position, as the layout's worksheets.
    pub notes: Vec<SheetNotes>,
    // By position too: the ids that lead to the printer settings the package holds.
    pub printer_settings: Vec<BTreeSet<String>>,
    // The positions of the sheets read without all their conditional formatting rules.
    pub sheets_with_rules_cut: Vec<usize>,
}

// Parts the model never uses and IronCalc's importer never parses are never
// decompressed; the caller still learns about them through `inspect`. The entry is judged
// by the part it spells once empty, `.` and `..` segments are applied, as the importer
// finds it: `xl/media/../theme/theme1.xml` is the theme. One that spells no part is kept.
pub fn skipped_part(name: &str) -> bool {
    let Some(part) = relationship_part_name("", name, None) else {
        return false;
    };
    let part = part.to_ascii_lowercase();
    [
        "xl/pivotcache/",
        "xl/pivottables/",
        "xl/drawings/",
        "xl/charts/",
        "xl/media/",
    ]
    .iter()
    .any(|prefix| part.starts_with(prefix))
}

// Builds the same workbook as IronCalc's `load_from_xlsx_bytes`. The zip is read
// from the file without copying it whole into memory, each worksheet streams its
// rows into the model as its XML is read, and every decompressed byte is counted
// against the budgets. Every archive entry is passed to `inspect` once, worksheets
// without their cells, which this reader checks itself while streaming them. Any
// error means the file is left to IronCalc's reader, except `Unsafe`, which refuses
// it. The sheet configurations come back alongside for the caller's settings.
pub fn read_xlsx_file(
    path: &Path,
    name: &str,
    locale: &str,
    timezone: &str,
    inspect: &Inspect<'_>,
) -> Result<OpenedBook, ReadError> {
    read_xlsx_file_cancellable(path, name, locale, timezone, inspect, &Arc::default())
}

// Setting `cancel` stops the read at the next chunk or phase boundary with `Cancelled`.
pub fn read_xlsx_file_cancellable(
    path: &Path,
    name: &str,
    locale: &str,
    timezone: &str,
    inspect: &Inspect<'_>,
    cancel: &Arc<AtomicBool>,
) -> Result<OpenedBook, ReadError> {
    let open = || {
        let file = File::open(path).map_err(|e| ReadError::Unreadable(e.to_string()))?;
        let meter = CompressedMeter::new();
        let archive = zip::ZipArchive::new(meter.wrap(BufReader::new(file)))
            .map_err(|e| ReadError::Unreadable(e.to_string()))?;
        Ok((archive, meter))
    };
    read_from(
        &open,
        &ReadPlan::detect(),
        name,
        locale,
        timezone,
        inspect,
        cancel,
    )
}

pub fn read_xlsx(
    bytes: &[u8],
    name: &str,
    locale: &str,
    timezone: &str,
    inspect: &Inspect<'_>,
) -> Result<OpenedBook, ReadError> {
    read_xlsx_planned(bytes, &ReadPlan::detect(), name, locale, timezone, inspect)
}

fn read_xlsx_planned(
    bytes: &[u8],
    plan: &ReadPlan,
    name: &str,
    locale: &str,
    timezone: &str,
    inspect: &Inspect<'_>,
) -> Result<OpenedBook, ReadError> {
    let open = || {
        let meter = CompressedMeter::new();
        let archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes)))
            .map_err(|e| ReadError::Unreadable(e.to_string()))?;
        Ok((archive, meter))
    };
    read_from(
        &open,
        plan,
        name,
        locale,
        timezone,
        inspect,
        &Arc::default(),
    )
}

// Worksheets stream on several threads, which share the memory budget, so the cell that
// first crosses it, and the figures in its refusal, depend on timing. A refusal is
// therefore read again on one thread, which gives the refusal a single thread gives.
fn read_from<R: Read + Seek>(
    open: &Open<'_, R>,
    plan: &ReadPlan,
    name: &str,
    locale: &str,
    timezone: &str,
    inspect: &Inspect<'_>,
    cancel: &Arc<AtomicBool>,
) -> Result<OpenedBook, ReadError> {
    match read_planned(open, plan, name, locale, timezone, inspect, cancel) {
        Err(ReadError::Unsafe(_)) if !plan.is_serial() => read_planned(
            open,
            &plan.single_threaded(),
            name,
            locale,
            timezone,
            inspect,
            cancel,
        ),
        other => other,
    }
}

// Whatever fails once a cancel is requested is the cancel: workers stop quietly, which
// the main thread would otherwise report as a missing part and hand to the fallback.
fn read_planned<R: Read + Seek>(
    open: &Open<'_, R>,
    plan: &ReadPlan,
    name: &str,
    locale: &str,
    timezone: &str,
    inspect: &Inspect<'_>,
    cancel: &Arc<AtomicBool>,
) -> Result<OpenedBook, ReadError> {
    match read_phases(open, plan, name, locale, timezone, inspect, cancel) {
        Err(_) if cancel.load(Ordering::Relaxed) => Err(ReadError::Cancelled),
        other => other,
    }
}

fn check_not_cancelled(cancel: &AtomicBool) -> Result<(), ReadError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(ReadError::Cancelled);
    }
    Ok(())
}

fn read_phases<R: Read + Seek>(
    open: &Open<'_, R>,
    plan: &ReadPlan,
    name: &str,
    locale: &str,
    timezone: &str,
    inspect: &Inspect<'_>,
    cancel: &Arc<AtomicBool>,
) -> Result<OpenedBook, ReadError> {
    let (mut archive, meter) = open()?;
    let meter = &meter;
    tracing::info_span!("open_check_archive").in_scope(|| limits::check_archive(&mut archive))?;
    let budgets = Budgets::with_whole_cap(plan.cells, plan.whole_cap).with_stop(cancel.clone());
    let mut package = tracing::info_span!("open_read_package")
        .in_scope(|| read_package(&mut archive, meter, &budgets))?;
    package.check_no_part_is_skipped()?;
    let mut entries = PartEntries::default();
    package.rich_errors = rich_errors::rich_errors(&mut archive, &mut entries, meter, &budgets)?;
    let package = package;

    let positions: std::collections::HashMap<&str, usize> = package
        .worksheets
        .iter()
        .enumerate()
        .map(|(position, part)| (part.path.as_str(), position))
        .collect();
    let declared_span = tracing::info_span!("open_declared_sizes").entered();
    let mut declared = 0u64;
    let mut tasks = Vec::new();
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|e| ReadError::Unreadable(e.to_string()))?;
        if let Some(&position) = positions.get(entry.name()) {
            declared = declared.saturating_add(entry.size());
            if entry.size() >= plan.min_sheet_bytes {
                tasks.push(SheetTask { index, position });
            }
        }
    }
    drop(declared_span);
    // The importer reads these two by name, under whatever spelling the archive keeps them.
    let strings_name = entries.entry_name(&mut archive, SHARED_STRINGS_PART)?;
    let styles_name = entries.entry_name(&mut archive, STYLES_PART)?;
    if positions.contains_key(strings_name.as_str()) {
        return Err(ReadError::Unsupported(
            "a worksheet is also the shared strings".to_string(),
        ));
    }
    let known = KnownParts {
        worksheets: positions,
        shared_strings: &strings_name,
        importer_parts: importer_part_loads(
            &mut archive,
            &mut entries,
            meter,
            &budgets,
            &package.importer_sheets,
            budgets.whole_cap(),
        )?,
    };
    budgets.expect_sheet_bytes(declared);
    let job = Job::new(open, &package, &budgets, &tasks, plan);
    let entries_span = tracing::info_span!("open_entries").entered();
    let sheets = std::thread::scope(|scope| {
        let mut streams = SheetStreams::start(scope, &job);
        let sheets = stream_entries(
            &mut archive,
            meter,
            &package,
            &known,
            &budgets,
            inspect,
            &mut streams,
        );
        if sheets.is_err() {
            budgets.cancel();
        }
        if let Some(streams) = streams {
            streams.finish();
        }
        sheets
    })?;
    drop(entries_span);
    check_not_cancelled(cancel)?;

    let shared = tracing::info_span!("open_shared_strings").in_scope(|| {
        guarded(|| string_items::shared_strings(&mut archive, &strings_name, meter, &budgets))
    })?;
    check_not_cancelled(cancel)?;

    // The importer is given the strings, so the stub need not hold them.
    let mut replaced =
        std::collections::HashMap::from([(strings_name.clone(), b"<sst/>".to_vec())]);
    let mut cells = Vec::with_capacity(sheets.len());
    let mut configs = Vec::with_capacity(sheets.len());
    for (part, sheet) in package.worksheets.iter().zip(sheets) {
        let Some(streamed) = sheet else {
            return Err(ReadError::Unreadable(
                "a worksheet part is missing".to_string(),
            ));
        };
        configs.push(
            String::from_utf8(streamed.settings)
                .map_err(|e| ReadError::Unreadable(e.to_string()))?,
        );
        replaced.insert(part.path.clone(), streamed.stub);
        cells.push(streamed.cells);
    }
    let stub = tracing::info_span!("open_stub_archive")
        .in_scope(|| stub_archive(&mut archive, &replaced))?;
    drop(replaced);
    check_not_cancelled(cancel)?;

    let ironcalc::import::LoadedWorkbook {
        mut workbook,
        sheets_with_rules_cut,
        unknown_column_style,
    } = tracing::info_span!("open_ironcalc_load").in_scope(|| {
        guarded(|| {
            ironcalc::import::load_from_xlsx_bytes_reporting(
                &stub,
                Some(shared.strings),
                None,
                name,
                locale,
                timezone,
            )
            .map_err(|e| ReadError::Unreadable(format!("{e:?}")))
        })
    })?;
    let same_sheets = workbook.worksheets.len() == package.worksheets.len()
        && workbook
            .worksheets
            .iter()
            .zip(&package.worksheets)
            .all(|(built, part)| built.name == part.name);
    if !same_sheets {
        return Err(ReadError::Unsupported(
            "IronCalc read a different list of sheets".to_string(),
        ));
    }
    if unknown_column_style {
        return Err(ReadError::Unsupported(
            "a column style past cellXfs".to_string(),
        ));
    }
    check_not_cancelled(cancel)?;
    let worksheet_paths: Vec<String> = package
        .worksheets
        .iter()
        .map(|part| part.path.clone())
        .collect();
    let links::SheetLinksAndTables {
        links: sheet_links,
        tables: sheet_tables,
        printer_settings,
        owners: link_owners,
    } = tracing::info_span!("open_sheet_links").in_scope(|| {
        links::sheet_links_and_tables(&mut archive, meter, &budgets, &worksheet_paths)
    })?;
    let only_worksheets = package.worksheets.len() == package.sheet_names.len();
    let link_owners = match only_worksheets {
        true => link_owners,
        false => LinkOwners::OthersToo,
    };
    let notes = tracing::info_span!("open_sheet_notes").in_scope(|| {
        notes::sheet_notes(
            &mut archive,
            meter,
            &budgets,
            &worksheet_paths,
            &sheet_links,
        )
    })?;
    let shared_strings = tracing::info_span!("open_shared_strings_layout").in_scope(|| {
        layout::shared_strings_layout(
            &mut archive,
            &strings_name,
            meter,
            &budgets,
            &package,
            workbook.shared_strings.len(),
        )
    })?;
    let styles = tracing::info_span!("open_style_counts")
        .in_scope(|| styles_part::style_counts(&mut archive, &styles_name, meter, &budgets))?;
    let part_names = tracing::info_span!("open_part_names").in_scope(|| {
        layout::names_in_order(&mut archive).map(|names| layout::part_names_of(&names))
    })?;
    let mut layout = PackageLayout {
        worksheets: worksheet_paths,
        shared_strings,
        styles,
        part_names,
        names_place: package.names_place,
        sheet_links,
        link_owners,
        shared_formulas: Vec::new(),
        text_runs: std::collections::BTreeMap::new(),
        refused_values: cells.iter().map(|cells| cells.refused_value).collect(),
    };
    let names = Names {
        sheets: &package.sheet_names,
        defined_names: &package.defined_names,
        tables: &workbook.tables,
    };
    let jobs: Vec<(&str, &[crate::sheet_data::FormulaJob])> = package
        .worksheets
        .iter()
        .zip(&cells)
        .map(|(part, cells)| (part.name.as_str(), cells.jobs.as_slice()))
        .collect();
    let mut converted = tracing::info_span!("open_convert_formulas")
        .in_scope(|| formulas::convert(&jobs, &names, cancel))?;
    drop(jobs);
    if let Some(had) = shared_texts::split_unparsed(&mut cells, &converted, &budgets)? {
        let added: Vec<(&str, &[crate::sheet_data::FormulaJob])> = package
            .worksheets
            .iter()
            .zip(&cells)
            .zip(had)
            .map(|((part, cells), had)| (part.name.as_str(), &cells.jobs[had..]))
            .collect();
        converted.append(formulas::convert(&added, &names, cancel)?)?;
    }
    check_not_cancelled(cancel)?;
    tracing::info_span!("open_fill")
        .in_scope(|| {
            guarded(|| {
                let filled = assemble::fill(&mut workbook, cells, converted, &shared.runs)?;
                layout.shared_formulas = filled.shared_formulas;
                layout.text_runs = shared.runs;
                layout.text_runs.extend(filled.text_runs);
                Ok(workbook)
            })
        })
        .map(|book| OpenedBook {
            book,
            sheet_configs: configs,
            sheet_tables,
            layout,
            notes,
            printer_settings,
            sheets_with_rules_cut,
        })
}

// The archive entries the walk reads in their own way.
struct KnownParts<'a> {
    // Each worksheet's position in the workbook.
    worksheets: std::collections::HashMap<&'a str, usize>,
    shared_strings: &'a str,
    importer_parts: std::collections::HashMap<String, NonZeroU64>,
}

// Every archive entry in order: worksheets from their thread or streamed here, the other
// parts read here and handed to `inspect`. A sheet streamed here is small, so no workers.
fn stream_entries<R: Read + Seek>(
    archive: &mut zip::ZipArchive<Counted<R>>,
    meter: &CompressedMeter,
    package: &package::Package,
    known: &KnownParts<'_>,
    budgets: &Budgets,
    inspect: &Inspect<'_>,
    streams: &mut Option<SheetStreams<'_>>,
) -> Result<Vec<Option<StreamedSheet>>, ReadError> {
    let mut sheets: Vec<Option<StreamedSheet>> =
        (0..package.worksheets.len()).map(|_| None).collect();
    for index in 0..archive.len() {
        let entry_name = {
            let entry = archive
                .by_index(index)
                .map_err(|e| ReadError::Unreadable(e.to_string()))?;
            entry.name().to_string()
        };
        if let Some(&position) = known.worksheets.get(entry_name.as_str()) {
            let streamed = match streams.as_mut().and_then(|streams| streams.take(index)) {
                Some(streamed) => streamed?,
                None => {
                    let entry = archive
                        .by_index(index)
                        .map_err(|e| ReadError::Unreadable(e.to_string()))?;
                    let _sheet_span =
                        tracing::info_span!("open_sheet", sheet = position, bytes = entry.size())
                            .entered();
                    stream_worksheet(
                        entry,
                        meter,
                        &entry_name,
                        package.names_of(position),
                        budgets,
                        Tuning::production(0),
                    )?
                }
            };
            // The rows were checked while streaming; the configuration carries the
            // same feature flags and validation limits as a whole part would.
            nesting::check_nesting(&entry_name, &streamed.stub)?;
            inspect(&entry_name, &streamed.stub)?;
            sheets[position] = Some(streamed);
            continue;
        }
        if skipped_part(&entry_name) && !known.importer_parts.contains_key(&entry_name) {
            inspect(&entry_name, &[])?;
            continue;
        }
        let part_use = match entry_name == known.shared_strings {
            true => PartUse::SharedStrings,
            false => PartUse::of(&entry_name, &known.importer_parts),
        };
        let (_, part, _) =
            read_part_if_checked(archive, index, meter, budgets, part_use, NonZeroU64::MIN)?;
        inspect(&entry_name, &part)?;
    }
    Ok(sheets)
}

// Every part of the archive, streamed once with the budgets enforced and handed to
// `inspect`; parts the model never uses arrive without their bytes. Worksheets are
// read whole here, so this is for readers that parse the rows themselves. Only `inspect`
// parses anything here, so no part is the importer's.
pub fn scan_parts(bytes: &[u8], inspect: &Inspect<'_>) -> Result<(), ReadError> {
    let meter = CompressedMeter::new();
    let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes)))
        .map_err(|e| ReadError::Unreadable(e.to_string()))?;
    limits::check_archive(&mut archive)?;
    let budgets = Budgets::production();
    let importer_parts = std::collections::HashMap::new();
    for index in 0..archive.len() {
        let entry_name = {
            let entry = archive
                .by_index(index)
                .map_err(|e| ReadError::Unreadable(e.to_string()))?;
            entry.name().to_string()
        };
        if skipped_part(&entry_name) {
            inspect(&entry_name, &[])?;
            continue;
        }
        let (_, part, _) = read_part_if_checked(
            &mut archive,
            index,
            &meter,
            &budgets,
            PartUse::of(&entry_name, &importer_parts),
            NonZeroU64::MIN,
        )?;
        inspect(&entry_name, &part)?;
    }
    Ok(())
}

// The single walk for readers that inflate every part themselves: each entry
// streams once through the budgets, so even a part this scan never parses cannot
// smuggle past the caps, and parts the preflight checks are still handed over.
pub fn scan_with_caps(bytes: &[u8], inspect: &Inspect<'_>) -> Result<(), ReadError> {
    let meter = CompressedMeter::new();
    let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes)))
        .map_err(|e| ReadError::Unreadable(e.to_string()))?;
    limits::check_archive(&mut archive)?;
    scan_archive(&mut archive, &meter, &Budgets::production(), inspect)
}

fn scan_archive<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    meter: &CompressedMeter,
    budgets: &Budgets,
    inspect: &Inspect<'_>,
) -> Result<(), ReadError> {
    // The importer loads the worksheets the package relationships name, so those parts
    // are the ones counted, once for every sheet naming them. Where the package has no
    // readable index the importer fails on the file, so every part is counted only as a
    // guard. A part the importer parses beside the sheets, wherever it lies, is checked
    // whole and charged for every time it is parsed, as the importer keeps a copy per
    // sheet. Every part still streams through the caps below, and IronCalc still decides
    // the file.
    let mut entries = PartEntries::default();
    let package_sheets = importer_worksheet_paths(archive, &mut entries, meter, budgets)?;
    let part_loads = match &package_sheets {
        Some(sheets) => importer_part_loads(
            archive,
            &mut entries,
            meter,
            budgets,
            sheets,
            package::PEEK_CAP_BYTES,
        )?,
        None => std::collections::HashMap::new(),
    };
    let strings_name = entries.entry_name(archive, SHARED_STRINGS_PART)?;
    for index in 0..archive.len() {
        let entry_name = {
            let entry = archive
                .by_index(index)
                .map_err(|e| ReadError::Unreadable(e.to_string()))?;
            entry.name().to_string()
        };
        // Worksheet cells reach IronCalc's reader past this walk, so they are
        // counted on the same pass and charged to the memory budget cells share
        // with the streaming reader; anything over refuses the file. A sheet the
        // package names under a skipped prefix is still a sheet, never skipped.
        let loads = match &package_sheets {
            Some(sheets) => sheets.by_entry.get(&entry_name).copied(),
            None => Some(NonZeroU64::MIN),
        };
        let count_cells = loads.is_some();
        if skipped_part(&entry_name) && !count_cells && !part_loads.contains_key(&entry_name) {
            let entry = archive
                .by_index(index)
                .map_err(|e| ReadError::Unreadable(e.to_string()))?;
            let mut guard = budgets.stream(entry, meter, &entry_name);
            let mut chunk = [0u8; CHUNK_BYTES];
            while guard.read_chunk(&mut chunk)? != 0 {}
            inspect(&entry_name, &[])?;
            continue;
        }
        // `importer_strings` bounds how the shared strings are held, unless the importer
        // parses the part as something else too.
        let part_use = if count_cells {
            PartUse::ImportedWorksheet
        } else if entry_name == strings_name && !part_loads.contains_key(&entry_name) {
            PartUse::SharedStrings
        } else {
            PartUse::of(&entry_name, &part_loads)
        };
        let (_, mut part, usage) = read_part_if_checked(
            archive,
            index,
            meter,
            budgets,
            part_use,
            part_loads
                .get(&entry_name)
                .copied()
                .unwrap_or(NonZeroU64::MIN),
        )?;
        if let Some(loads) = loads {
            budgets.check_importer_usage(usage.repeated(loads))?;
        }
        // What a save drops from a sheet can be a mere attribute, which no element name tells.
        // Without a package that names its sheets the importer fails, so nothing is saved.
        if part.is_empty() && count_cells && package_sheets.is_some() {
            part = read_sheet_to_inspect(archive, index, meter, budgets)?;
        }
        inspect(&entry_name, &part)?;
    }
    Ok(())
}

// The shared strings to give IronCalc's importer when the part is too large for it to
// read; None when it reads them itself.
pub fn importer_strings(bytes: &[u8]) -> Result<Option<Vec<String>>, ReadError> {
    let meter = CompressedMeter::new();
    let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes)))
        .map_err(|e| ReadError::Unreadable(e.to_string()))?;
    string_items::strings_past_tree(&mut archive, &meter, &Budgets::production())
}

// The worksheet configurations for a reader that parses the rows itself, without
// decompressing any sheetData into memory. A part that fails to stream is reported
// as unsupported content instead of silently keeping the default settings, whose
// layout and view would then be lost on save; only an unsafe part refuses the file.
// The rows are kept as start tags alone, so a caller checks the nesting of what it parses.
pub fn sheet_configs_from_bytes(bytes: &[u8]) -> Result<Vec<String>, ReadError> {
    let meter = CompressedMeter::new();
    let archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes)))
        .map_err(|e| ReadError::Unreadable(e.to_string()))?;
    sheet_configs_from(archive, &meter)
}

// None when the package's sheet list does not match `sheet_names`, as when IronCalc
// loaded a different set of sheets than `read_package` sees.
pub fn sheet_notes_from_bytes(
    bytes: &[u8],
    sheet_names: &[&str],
) -> Result<Option<Vec<SheetNotes>>, ReadError> {
    let meter = CompressedMeter::new();
    let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes)))
        .map_err(|e| ReadError::Unreadable(e.to_string()))?;
    limits::check_archive(&mut archive)?;
    let budgets = Budgets::production();
    let package = read_package(&mut archive, &meter, &budgets)?;
    let same_sheets = package.worksheets.len() == sheet_names.len()
        && package
            .worksheets
            .iter()
            .zip(sheet_names)
            .all(|(part, name)| part.name == *name);
    if !same_sheets {
        return Ok(None);
    }
    let worksheet_paths: Vec<String> = package
        .worksheets
        .iter()
        .map(|part| part.path.clone())
        .collect();
    let links =
        links::sheet_links_and_tables(&mut archive, &meter, &budgets, &worksheet_paths)?.links;
    notes::sheet_notes(&mut archive, &meter, &budgets, &worksheet_paths, &links).map(Some)
}

fn sheet_configs_from<R: Read + Seek>(
    mut archive: zip::ZipArchive<Counted<R>>,
    meter: &CompressedMeter,
) -> Result<Vec<String>, ReadError> {
    limits::check_archive(&mut archive)?;
    let budgets = Budgets::production();
    let package = read_package(&mut archive, meter, &budgets)?;
    let mut configs = Vec::with_capacity(package.worksheets.len());
    for part in &package.worksheets {
        let entry = archive
            .by_name(&part.path)
            .map_err(|e| ReadError::Unreadable(e.to_string()))?;
        match stream_config(entry, meter, &part.path, &budgets) {
            Ok(config) => {
                configs.push(
                    String::from_utf8(config).map_err(|e| ReadError::Unreadable(e.to_string()))?,
                );
            }
            Err(ReadError::Unsafe(reason)) => return Err(ReadError::Unsafe(reason)),
            Err(error) => {
                return Err(ReadError::Unsupported(format!(
                    "a worksheet configuration could not be read ({error})"
                )));
            }
        }
    }
    Ok(configs)
}

pub const MAX_LISTED_SHEETS: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedSheet {
    pub name: String,
    pub hidden: bool,
}

// The sheet names of one file, in workbook order, from the package metadata alone:
// no worksheet, shared strings or styles part is ever inflated. The archive goes
// through the same entry and size caps as a full open.
pub fn list_sheets(path: &Path) -> Result<Vec<ListedSheet>, ReadError> {
    let file = File::open(path).map_err(|e| ReadError::Unreadable(e.to_string()))?;
    let meter = CompressedMeter::new();
    let mut archive = zip::ZipArchive::new(meter.wrap(BufReader::new(file)))
        .map_err(|e| ReadError::Unreadable(e.to_string()))?;
    list_sheets_from(&mut archive, &meter)
}

fn list_sheets_from<R: Read + Seek>(
    archive: &mut zip::ZipArchive<Counted<R>>,
    meter: &CompressedMeter,
) -> Result<Vec<ListedSheet>, ReadError> {
    limits::check_archive(archive)?;
    let package = read_package(archive, meter, &Budgets::production())?;
    if package.sheet_names.len() > MAX_LISTED_SHEETS {
        return Err(ReadError::Unsafe(format!(
            "{} sheets in the workbook",
            package.sheet_names.len()
        )));
    }
    Ok(package
        .sheet_names
        .into_iter()
        .zip(package.hidden)
        .map(|(name, hidden)| ListedSheet { name, hidden })
        .collect())
}

// IronCalc's importer and parser can panic on malformed input; here that only means the
// file goes to the regular reader.
fn guarded<T>(job: impl FnOnce() -> Result<T, ReadError>) -> Result<T, ReadError> {
    catch_unwind(AssertUnwindSafe(job)).unwrap_or_else(|_| {
        Err(ReadError::Unsupported(
            "IronCalc stopped on part of this file".to_string(),
        ))
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::Mutex;

    use super::*;

    fn zipped(entries: &[(&str, &[u8])], deflated: bool) -> Vec<u8> {
        let mut options = zip::write::FileOptions::default();
        if deflated {
            options = options.compression_method(zip::CompressionMethod::Deflated);
        }
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(body).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    const MAIN_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

    fn listing_archive(sheets: &[(&str, &str)], extra: &[(&str, &[u8])]) -> Vec<u8> {
        let mut workbook = String::new();
        let mut rels = String::new();
        for (index, (name, state)) in sheets.iter().enumerate() {
            let id = index + 1;
            workbook.push_str(&format!(
                "<sheet name=\"{name}\" sheetId=\"{id}\" {state} r:id=\"rId{id}\"/>"
            ));
            rels.push_str(&format!(
                "<Relationship Id=\"rId{id}\" Type=\"{REL_NS}/worksheet\" Target=\"worksheets/sheet{id}.xml\"/>"
            ));
        }
        let workbook = format!(
            "<workbook xmlns=\"{MAIN_NS}\" xmlns:r=\"{REL_NS}\"><sheets>{workbook}</sheets></workbook>"
        );
        let rels = format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels}</Relationships>"
        );
        let mut entries: Vec<(&str, &[u8])> = vec![
            ("xl/workbook.xml", workbook.as_bytes()),
            ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
        ];
        entries.extend_from_slice(extra);
        zipped(&entries, true)
    }

    fn listed(bytes: &[u8]) -> Result<Vec<ListedSheet>, ReadError> {
        let meter = CompressedMeter::new();
        let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes))).unwrap();
        list_sheets_from(&mut archive, &meter)
    }

    #[test]
    fn listing_returns_names_in_order_with_the_hidden_state() {
        let bytes = listing_archive(
            &[
                ("Ventas", ""),
                ("Oculta", "state=\"hidden\""),
                ("Año 2024 日本", ""),
                ("Muy", "state=\"veryHidden\""),
            ],
            &[],
        );
        let sheets = listed(&bytes).unwrap();
        let summary: Vec<(&str, bool)> =
            sheets.iter().map(|s| (s.name.as_str(), s.hidden)).collect();
        assert_eq!(
            summary,
            [
                ("Ventas", false),
                ("Oculta", true),
                ("Año 2024 日本", false),
                ("Muy", true),
            ]
        );
    }

    #[test]
    fn listing_never_inflates_a_worksheet_or_the_other_big_parts() {
        let bomb = vec![0u8; 70 * 1024 * 1024];
        let bytes = listing_archive(
            &[("A", ""), ("B", "")],
            &[
                ("xl/worksheets/sheet1.xml", &bomb),
                ("xl/worksheets/sheet2.xml", b"not xml at all <<<"),
                ("xl/sharedStrings.xml", &bomb),
                ("xl/styles.xml", &bomb),
            ],
        );
        assert_eq!(listed(&bytes).unwrap().len(), 2);
    }

    #[test]
    fn listing_refuses_a_workbook_part_that_is_a_zip_bomb() {
        let mut bomb = b"<workbook><sheets>".to_vec();
        bomb.resize(70 * 1024 * 1024, b' ');
        let bytes = zipped(&[("xl/workbook.xml", &bomb)], true);
        let error = listed(&bytes).unwrap_err();
        assert!(matches!(error, ReadError::Unsafe(_)), "{error}");
    }

    #[test]
    fn listing_refuses_more_sheets_than_the_cap() {
        let names: Vec<String> = (0..=MAX_LISTED_SHEETS).map(|n| format!("S{n}")).collect();
        let sheets: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "")).collect();
        let error = listed(&listing_archive(&sheets, &[])).unwrap_err();
        assert!(matches!(error, ReadError::Unsafe(_)), "{error}");
        let within = &sheets[..MAX_LISTED_SHEETS];
        assert_eq!(
            listed(&listing_archive(within, &[])).unwrap().len(),
            MAX_LISTED_SHEETS
        );
    }

    #[test]
    fn listing_a_package_without_a_workbook_is_unreadable() {
        let bytes = zipped(&[("hello.txt", b"hi")], false);
        let error = listed(&bytes).unwrap_err();
        assert!(matches!(error, ReadError::Unreadable(_)), "{error}");
    }

    #[test]
    fn the_single_scan_walk_refuses_a_bomb_it_never_parses() {
        let bomb = vec![0u8; 70 * 1024 * 1024];
        let bytes = zipped(&[("xl/media/blob.bin", &bomb)], true);
        let error = scan_with_caps(&bytes, &|_, _| Ok(())).unwrap_err();
        assert!(matches!(error, ReadError::Unsafe(_)), "{error}");
        assert!(error.to_string().contains("150"), "{error}");
    }

    #[test]
    fn an_unreadable_sheet_config_is_unsupported_not_empty_settings() {
        const WORKBOOK: &[u8] = b"<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"Good\" sheetId=\"1\" r:id=\"rId1\"/><sheet name=\"Broken\" sheetId=\"2\" r:id=\"rId2\"/></sheets></workbook>";
        const RELS: &[u8] = b"<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet2.xml\"/></Relationships>";
        const GOOD: &[u8] = b"<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row></sheetData></worksheet>";
        const BROKEN: &[u8] = b"<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row>";
        let bytes = zipped(
            &[
                ("xl/workbook.xml", WORKBOOK),
                ("xl/_rels/workbook.xml.rels", RELS),
                ("xl/worksheets/sheet1.xml", GOOD),
                ("xl/worksheets/sheet2.xml", BROKEN),
            ],
            false,
        );
        let error = sheet_configs_from_bytes(&bytes).unwrap_err();
        assert!(matches!(error, ReadError::Unsupported(_)), "{error}");
        assert!(error.to_string().contains("configuration"), "{error}");
    }

    fn sheet_with_cells(cells: u32) -> String {
        let mut rows = String::new();
        for row in 1..=cells {
            rows.push_str(&format!(
                "<row r=\"{row}\"><c r=\"A{row}\"><v>1</v></c></row>"
            ));
        }
        format!(
            "<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>{rows}</sheetData></worksheet>"
        )
    }

    #[test]
    fn the_fallback_walk_charges_worksheet_cells_to_the_budget() {
        let sheet = sheet_with_cells(300);
        let bytes = zipped(&[("xl/worksheets/sheet1.xml", sheet.as_bytes())], false);
        let tiny = Budgets::with_cells(CellBudget::max_cells_for_test(100));
        let meter = CompressedMeter::new();
        let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes.as_slice()))).unwrap();
        let error = scan_archive(&mut archive, &meter, &tiny, &|_, _| Ok(())).unwrap_err();
        assert!(matches!(error, ReadError::Unsafe(_)), "{error}");
        assert!(error.to_string().contains("needs about"), "{error}");
        let roomy = Budgets::with_cells(CellBudget::max_cells_for_test(10_000));
        let meter = CompressedMeter::new();
        let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes.as_slice()))).unwrap();
        scan_archive(&mut archive, &meter, &roomy, &|_, _| Ok(())).unwrap();
    }

    #[test]
    fn the_fallback_walk_charges_prefixed_worksheet_cells_to_the_budget() {
        let mut rows = String::new();
        for row in 1..=300 {
            rows.push_str(&format!(
                "<x:row r=\"{row}\"><x:c r=\"A{row}\"><v>1</v></x:c></x:row>"
            ));
        }
        let sheet = format!(
            "<worksheet xmlns:x=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>{rows}</sheetData></worksheet>"
        );
        let bytes = zipped(&[("xl/worksheets/sheet1.xml", sheet.as_bytes())], false);
        let tiny = Budgets::with_cells(CellBudget::max_cells_for_test(100));
        let meter = CompressedMeter::new();
        let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes.as_slice()))).unwrap();
        let error = scan_archive(&mut archive, &meter, &tiny, &|_, _| Ok(())).unwrap_err();
        assert!(matches!(error, ReadError::Unsafe(_)), "{error}");
        assert!(error.to_string().contains("needs about"), "{error}");
        let roomy = Budgets::with_cells(CellBudget::max_cells_for_test(10_000));
        let meter = CompressedMeter::new();
        let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes.as_slice()))).unwrap();
        scan_archive(&mut archive, &meter, &roomy, &|_, _| Ok(())).unwrap();
    }

    #[test]
    fn the_fallback_walk_charges_the_dom_of_the_bytes_really_inflated() {
        let padding = " ".repeat(5_000);
        let sheet = format!(
            "<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">{padding}<sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row></sheetData></worksheet>"
        );
        let bytes = zipped(&[("xl/worksheets/sheet1.xml", sheet.as_bytes())], true);
        let tiny = Budgets::with_cells(CellBudget::max_cells_for_test(100));
        let meter = CompressedMeter::new();
        let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes.as_slice()))).unwrap();
        let error = scan_archive(&mut archive, &meter, &tiny, &|_, _| Ok(())).unwrap_err();
        assert!(matches!(error, ReadError::Unsafe(_)), "{error}");
        assert!(
            error.to_string().contains("xl/worksheets/sheet1.xml"),
            "{error}"
        );
        let roomy = Budgets::with_cells(CellBudget::max_cells_for_test(10_000));
        let meter = CompressedMeter::new();
        let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes.as_slice()))).unwrap();
        scan_archive(&mut archive, &meter, &roomy, &|_, _| Ok(())).unwrap();
    }

    // A theme, a table or comments the importer parses whole.
    #[test]
    fn the_fallback_walk_caps_strings_whole_only_when_the_importer_parses_them_as_more() {
        let strings = format!("<sst>{}</sst>", "<si><t>a</t></si>".repeat(200));
        let walk = |theme: &str| {
            let workbook = format!(
                "<workbook xmlns=\"{MAIN_NS}\" xmlns:r=\"{REL_NS}\"><sheets><sheet name=\"A\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
            );
            let rels = format!(
                "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{REL_NS}/worksheet\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId2\" Type=\"{REL_NS}/theme\" Target=\"{theme}\"/></Relationships>"
            );
            let bytes = zipped(
                &[
                    ("xl/workbook.xml", workbook.as_bytes()),
                    ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
                    ("xl/worksheets/sheet1.xml", sheet_with_cells(1).as_bytes()),
                    (SHARED_STRINGS_PART, strings.as_bytes()),
                ],
                true,
            );
            let cells = CellBudget::max_cells_for_test(u64::MAX);
            let budgets = Budgets::with_whole_cap(cells, 1_000);
            let meter = CompressedMeter::new();
            let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes))).unwrap();
            scan_archive(&mut archive, &meter, &budgets, &|_, _| Ok(()))
        };
        walk("theme/theme1.xml").unwrap();
        let error = walk("sharedStrings.xml").unwrap_err();
        assert!(error.to_string().contains("kept whole"), "{error}");
    }

    #[test]
    fn the_fallback_walk_counts_sheets_outside_the_usual_folder() {
        const WORKBOOK: &[u8] = b"<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"Odd\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>";
        const RELS: &[u8] = b"<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"/data/worksheets/s1.xml\"/></Relationships>";
        let sheet = sheet_with_cells(300);
        let bytes = zipped(
            &[
                ("xl/workbook.xml", WORKBOOK),
                ("xl/_rels/workbook.xml.rels", RELS),
                ("data/worksheets/s1.xml", sheet.as_bytes()),
            ],
            false,
        );
        let tiny = Budgets::with_cells(CellBudget::max_cells_for_test(100));
        let meter = CompressedMeter::new();
        let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes.as_slice()))).unwrap();
        let error = scan_archive(&mut archive, &meter, &tiny, &|_, _| Ok(())).unwrap_err();
        assert!(matches!(error, ReadError::Unsafe(_)), "{error}");
        assert!(error.to_string().contains("needs about"), "{error}");
    }

    // Empty cells are 4 bytes of XML but a full cell each to the budget, so a part of
    // them trips the cell count long before the DOM charge on its bytes would.
    fn bare_cells(count: usize) -> String {
        format!(
            "<worksheet xmlns=\"{MAIN_NS}\"><sheetData>{}</sheetData></worksheet>",
            "<c/>".repeat(count)
        )
    }

    fn package_naming(target: &str) -> (Vec<u8>, Vec<u8>) {
        let workbook = format!(
            "<workbook xmlns=\"{MAIN_NS}\" xmlns:r=\"{REL_NS}\"><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
        );
        let rels = format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{REL_NS}/worksheet\" Target=\"{target}\"/></Relationships>"
        );
        (workbook.into_bytes(), rels.into_bytes())
    }

    // The fast reader hands the workbook part as it is to IronCalc's importer, so the date
    // system it names reaches the model the same way on both paths.
    #[test]
    fn the_fast_reader_reads_the_1904_date_system_as_ironcalc_does() {
        let shape = crate::test_sheets::SheetShape::plain(30, 5);
        let sheet = crate::test_sheets::sheet_xml(&shape).into_bytes();
        let plain = crate::test_sheets::workbook_with_sheets(&[sheet]);
        let mut archive = zip::ZipArchive::new(Cursor::new(plain)).unwrap();
        let mut entries = Vec::new();
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).unwrap();
            let mut body = Vec::new();
            entry.read_to_end(&mut body).unwrap();
            if entry.name() == WORKBOOK_PART {
                let xml = String::from_utf8(body).unwrap();
                assert!(xml.contains("<bookViews>"));
                body = xml
                    .replacen("<bookViews>", "<workbookPr date1904=\"1\"/><bookViews>", 1)
                    .into_bytes();
            }
            entries.push((entry.name().to_string(), body));
        }
        let entries: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|(name, body)| (name.as_str(), body.as_slice()))
            .collect();
        let bytes = zipped(&entries, true);
        let fast = read_xlsx(&bytes, "Book", "en", "UTC", &|_, _| Ok(()))
            .unwrap()
            .book;
        let ironcalc = ironcalc::import::load_from_xlsx_bytes(&bytes, "Book", "en", "UTC").unwrap();
        assert_eq!(
            fast.settings.date_system,
            ironcalc::base::types::DateSystem::Date1904
        );
        assert_eq!(
            workbook_differences(&ironcalc, &fast, 10),
            Vec::<String>::new()
        );
    }

    fn read_with_flag(bytes: &[u8], cancel: &Arc<AtomicBool>) -> Result<OpenedBook, ReadError> {
        let open = || {
            let meter = CompressedMeter::new();
            let archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes)))
                .map_err(|e| ReadError::Unreadable(e.to_string()))?;
            Ok((archive, meter))
        };
        read_from(
            &open,
            &ReadPlan::detect(),
            "Book",
            "en",
            "UTC",
            &|_, _| Ok(()),
            cancel,
        )
    }

    #[test]
    fn a_raised_cancel_stops_the_read_before_any_workbook_is_built() {
        let (workbook, rels) = package_naming("worksheets/sheet1.xml");
        let sheet = sheet_with_cells(50);
        let bytes = zipped(
            &[
                ("xl/workbook.xml", workbook.as_slice()),
                ("xl/_rels/workbook.xml.rels", rels.as_slice()),
                ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
            ],
            false,
        );
        let cancel = Arc::new(AtomicBool::new(true));
        let error = read_with_flag(&bytes, &cancel).err();
        assert!(matches!(error, Some(ReadError::Cancelled)), "{error:?}");
    }

    #[test]
    fn a_read_that_is_not_cancelled_never_reports_a_cancel() {
        let (workbook, rels) = package_naming("worksheets/sheet1.xml");
        let sheet = sheet_with_cells(50);
        let bytes = zipped(
            &[
                ("xl/workbook.xml", workbook.as_slice()),
                ("xl/_rels/workbook.xml.rels", rels.as_slice()),
                ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
            ],
            false,
        );
        let error = read_with_flag(&bytes, &Arc::default()).err();
        assert!(!matches!(error, Some(ReadError::Cancelled)), "{error:?}");
    }

    fn walk_refused(entries: &[(&str, &[u8])], max_cells: u64) -> bool {
        let bytes = zipped(entries, false);
        let budgets = Budgets::with_cells(CellBudget::max_cells_for_test(max_cells));
        let meter = CompressedMeter::new();
        let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes.as_slice()))).unwrap();
        match scan_archive(&mut archive, &meter, &budgets, &|_, _| Ok(())) {
            Ok(()) => false,
            Err(error) => {
                assert!(matches!(error, ReadError::Unsafe(_)), "{error}");
                true
            }
        }
    }

    #[test]
    fn a_part_the_package_does_not_name_as_a_sheet_is_not_counted_as_one() {
        let (workbook, rels) = package_naming("worksheets/sheet1.xml");
        let small = bare_cells(1);
        let orphan = bare_cells(200);
        let named = [
            ("xl/workbook.xml", workbook.as_slice()),
            ("xl/_rels/workbook.xml.rels", rels.as_slice()),
            ("xl/worksheets/sheet1.xml", small.as_bytes()),
        ];
        let with_orphan = [
            named.to_vec(),
            vec![("xl/worksheets/orphan.xml", orphan.as_bytes())],
        ]
        .concat();
        assert!(!walk_refused(&with_orphan, 1_000));
        let as_the_sheet = [
            ("xl/workbook.xml", workbook.as_slice()),
            ("xl/_rels/workbook.xml.rels", rels.as_slice()),
            ("xl/worksheets/sheet1.xml", orphan.as_bytes()),
        ];
        assert!(walk_refused(&as_the_sheet, 1_000));
    }

    #[test]
    fn every_way_a_relationship_can_name_a_sheet_is_still_counted() {
        let sheet = bare_cells(200);
        // Targets resolve as the importer resolves them, and find the entry spelled another
        // way when the package holds no entry by that exact name.
        for (target, entry) in [
            ("worksheets/sheet1.xml", "xl/worksheets/sheet1.xml"),
            ("/xl/worksheets/sheet1.xml", "xl/worksheets/sheet1.xml"),
            (
                "/xl/./worksheets/../worksheets/sheet1.xml",
                "xl/worksheets/sheet1.xml",
            ),
            ("/data/s1.xml", "data/s1.xml"),
            ("./worksheets/s1.xml", "xl/worksheets/s1.xml"),
            ("worksheets/./s1.xml", "xl/worksheets/s1.xml"),
            ("../data/s1.xml", "data/s1.xml"),
            ("sheets/s1.dat", "xl/sheets/s1.dat"),
            ("Worksheets/Sheet1.XML", "xl/Worksheets/Sheet1.XML"),
            ("worksheets//sheet1.xml", "xl/worksheets//sheet1.xml"),
            ("worksheets/sheet1.xml", "xl//worksheets/sheet1.xml"),
            ("./worksheets/s1.xml", "xl/./worksheets/s1.xml"),
            ("../data/s1.xml", "xl/../data/s1.xml"),
            ("worksheets/sheet1.xml", "xl/Worksheets/Sheet1.XML"),
        ] {
            let (workbook, rels) = package_naming(target);
            let entries = [
                ("xl/workbook.xml", workbook.as_slice()),
                ("xl/_rels/workbook.xml.rels", rels.as_slice()),
                (entry, sheet.as_bytes()),
            ];
            assert!(walk_refused(&entries, 1_000), "{target}");
        }
    }

    fn archive_with_package(workbook: &str, rels: &str, entry: &str) -> bool {
        archive_with_package_at(workbook, rels, entry, &bare_cells(200), 1_000)
    }

    fn archive_with_package_at(
        workbook: &str,
        rels: &str,
        entry: &str,
        sheet: &str,
        max_cells: u64,
    ) -> bool {
        let entries = [
            ("xl/workbook.xml", workbook.as_bytes()),
            ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
            (entry, sheet.as_bytes()),
        ];
        walk_refused(&entries, max_cells)
    }

    fn rels_of(items: &[(&str, &str)]) -> String {
        let items: String = items
            .iter()
            .map(|(id, target)| {
                format!(
                    "<Relationship Id=\"{id}\" Type=\"{REL_NS}/worksheet\" Target=\"{target}\"/>"
                )
            })
            .collect();
        format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{items}</Relationships>"
        )
    }

    fn workbook_of(sheets: &[(&str, &str)]) -> String {
        let sheets: String = sheets
            .iter()
            .enumerate()
            .map(|(index, (name, id))| {
                format!(
                    "<sheet name=\"{name}\" sheetId=\"{}\" r:id=\"{id}\"/>",
                    index + 1
                )
            })
            .collect();
        format!(
            "<workbook xmlns=\"{MAIN_NS}\" xmlns:r=\"{REL_NS}\"><sheets>{sheets}</sheets></workbook>"
        )
    }

    #[test]
    fn sheets_of_a_package_read_package_refuses_are_still_counted() {
        // Two sheets on one part: read_package refuses it, the importer still loads it.
        let workbook = workbook_of(&[("A", "rId1"), ("B", "rId2")]);
        let rels = rels_of(&[("rId1", "/data/s1.xml"), ("rId2", "/data/s1.xml")]);
        assert!(archive_with_package(&workbook, &rels, "data/s1.xml"));
    }

    #[test]
    fn a_sheet_name_with_an_exclamation_mark_is_read() {
        let names = ["hey!", "!", "a!B2", "a'!b"];
        let sheets = listed(&listing_archive(&names.map(|name| (name, "")), &[])).unwrap();
        assert_eq!(
            names.to_vec(),
            sheets.iter().map(|sheet| &sheet.name).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_sheet_name_up_to_excels_limit_is_read_and_a_longer_one_refused() {
        for longest in ["N".repeat(31), "日".repeat(31)] {
            let sheets = listed(&listing_archive(&[(longest.as_str(), "")], &[])).unwrap();
            assert_eq!(sheets[0].name, longest);
        }
        let longer = "N".repeat(32);
        let error = listed(&listing_archive(&[(longer.as_str(), "")], &[])).unwrap_err();
        assert!(matches!(error, ReadError::Unreadable(_)), "{error}");
    }

    #[test]
    fn the_fallback_walk_refuses_a_sheet_name_past_excels_limit() {
        let longer = "N".repeat(32);
        let workbook = workbook_of(&[(longer.as_str(), "rId1")]);
        let rels = rels_of(&[("rId1", "/data/s1.xml")]);
        let sheet = bare_cells(1);
        let bytes = zipped(
            &[
                ("xl/workbook.xml", workbook.as_bytes()),
                ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
                ("data/s1.xml", sheet.as_bytes()),
            ],
            false,
        );
        let budgets = Budgets::with_cells(CellBudget::max_cells_for_test(u64::MAX));
        let meter = CompressedMeter::new();
        let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes.as_slice()))).unwrap();
        let error = scan_archive(&mut archive, &meter, &budgets, &|_, _| Ok(())).unwrap_err();
        assert!(matches!(error, ReadError::Unreadable(_)), "{error}");
    }

    #[test]
    fn a_sheet_under_a_skipped_prefix_is_counted_and_an_unnamed_one_is_not() {
        for prefix in ["drawings", "charts", "media", "pivotCache", "pivotTables"] {
            let workbook = workbook_of(&[("A", "rId1")]);
            let rels = rels_of(&[("rId1", &format!("{prefix}/s.xml"))]);
            let entry = format!("xl/{prefix}/s.xml");
            assert!(archive_with_package(&workbook, &rels, &entry), "{prefix}");
            let other = rels_of(&[("rId1", "worksheets/small.xml")]);
            assert!(!archive_with_package(&workbook, &other, &entry), "{prefix}");
        }
    }

    // A workbook part of exactly `size` bytes, padded with a comment.
    fn workbook_of_size(sheets: &[(&str, &str)], size: usize) -> String {
        let plain = workbook_of(sheets);
        let comment = "<!---->".len();
        let padding = size - plain.len() - comment;
        let at = plain.find("<sheets>").unwrap();
        format!(
            "{}<!--{}-->{}",
            &plain[..at],
            "x".repeat(padding),
            &plain[at..]
        )
    }

    #[test]
    fn a_workbook_part_past_the_peek_cap_is_refused() {
        let cap = package::PEEK_CAP_BYTES as usize;
        // 300,000 cells cost more than this budget, which still holds the 8 MB part's DOM.
        let budget = 2_100_000;
        let cells = bare_cells(300_000);
        let rels = rels_of(&[("rId1", "/data/s1.xml")]);
        for (size, peeked) in [(cap, true), (cap + 1, false)] {
            let workbook = workbook_of_size(&[("A", "rId1")], size);
            let elsewhere = [
                ("xl/workbook.xml", workbook.as_bytes()),
                ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
                ("data/s1.xml", cells.as_bytes()),
            ];
            // Past the cap the workbook index cannot say which parts are sheets or how
            // often, so the file is refused whatever else it holds.
            assert!(walk_refused(&elsewhere, budget), "{size}");
            let usual = [
                ("xl/workbook.xml", workbook.as_bytes()),
                ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
                ("xl/worksheets/s1.xml", cells.as_bytes()),
            ];
            // Within the cap only the part the relationships name is a sheet.
            assert_eq!(walk_refused(&usual, budget), !peeked, "{size}");
        }
    }

    #[test]
    fn many_sheets_naming_one_part_are_charged_for_each_load() {
        // 200 cells cost 104,000 bytes: one sheet fits this budget, three do not.
        let cells = bare_cells(200);
        let load = |sheets: usize| {
            let names: Vec<(String, String)> = (1..=sheets)
                .map(|n| (format!("S{n}"), format!("rId{n}")))
                .collect();
            let listed: Vec<(&str, &str)> = names
                .iter()
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .collect();
            let rels: Vec<(&str, &str)> = names
                .iter()
                .map(|(_, id)| (id.as_str(), "/data/s1.xml"))
                .collect();
            archive_with_package_at(
                &workbook_of(&listed),
                &rels_of(&rels),
                "data/s1.xml",
                &cells,
                1_800,
            )
        };
        assert!(!load(1));
        assert!(load(3));
        assert!(load(40));
    }

    // One 4,000 byte comments part costs 64,000 bytes of DOM; the budget holds 70,000.
    fn commented_sheets_refused(
        sheets: usize,
        shared: bool,
        comments_folder: &str,
        max_cells: u64,
    ) -> bool {
        let names: Vec<(String, String)> = (1..=sheets)
            .map(|n| (format!("S{n}"), format!("rId{n}")))
            .collect();
        let listed: Vec<(&str, &str)> = names
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let sheet_targets: Vec<String> = (1..=sheets)
            .map(|n| format!("worksheets/sheet{n}.xml"))
            .collect();
        let rels: Vec<(&str, &str)> = names
            .iter()
            .zip(&sheet_targets)
            .map(|((_, id), target)| (id.as_str(), target.as_str()))
            .collect();
        let workbook = workbook_of(&listed);
        let workbook_rels = rels_of(&rels);
        let comments = format!(
            "<comments xmlns=\"{MAIN_NS}\"><commentList/>{}</comments>",
            " ".repeat(4_000)
        );
        let sheet = bare_cells(1);
        let sheet_rels: Vec<(String, String)> = (1..=sheets)
            .map(|n| {
                let target = if shared { 1 } else { n };
                (
                    format!("xl/worksheets/_rels/sheet{n}.xml.rels"),
                    format!(
                        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{REL_NS}/comments\" Target=\"{comments_folder}comments{target}.xml\"/></Relationships>"
                    ),
                )
            })
            .collect();
        let sheet_names: Vec<String> = (1..=sheets)
            .map(|n| format!("xl/worksheets/sheet{n}.xml"))
            .collect();
        let comment_names: Vec<String> = (1..=if shared { 1 } else { sheets })
            .map(|n| format!("xl/comments{n}.xml"))
            .collect();
        let mut entries: Vec<(&str, &[u8])> = vec![
            ("xl/workbook.xml", workbook.as_bytes()),
            ("xl/_rels/workbook.xml.rels", workbook_rels.as_bytes()),
        ];
        for name in &sheet_names {
            entries.push((name.as_str(), sheet.as_bytes()));
        }
        for (name, body) in &sheet_rels {
            entries.push((name.as_str(), body.as_bytes()));
        }
        for name in &comment_names {
            entries.push((name.as_str(), comments.as_bytes()));
        }
        walk_refused(&entries, max_cells)
    }

    #[test]
    fn many_sheets_naming_one_comments_part_are_charged_for_each_load() {
        for folder in ["../", "/xl/", "./.././"] {
            assert!(
                !commented_sheets_refused(1, true, folder, 1_000),
                "{folder}"
            );
            assert!(commented_sheets_refused(3, true, folder, 1_000), "{folder}");
            assert!(
                commented_sheets_refused(40, true, folder, 1_000),
                "{folder}"
            );
        }
    }

    #[test]
    fn a_comments_part_per_sheet_is_charged_once() {
        for folder in ["../", "/xl/"] {
            assert!(
                !commented_sheets_refused(1, false, folder, 1_000),
                "{folder}"
            );
            assert!(
                !commented_sheets_refused(3, false, folder, 1_000),
                "{folder}"
            );
            assert!(
                !commented_sheets_refused(40, false, folder, 10_000),
                "{folder}"
            );
        }
    }

    // The importer follows each sheet's relationships from the target that sheet names, so
    // two spellings of one entry read two relationships parts, and both are charged.
    #[test]
    fn comments_named_by_any_spelling_of_a_sheet_are_charged() {
        let workbook = workbook_of(&[("A", "rId1"), ("B", "rId2"), ("C", "rId3"), ("D", "rId4")]);
        let workbook_rels = rels_of(&[
            ("rId1", "worksheets/sheet1.xml"),
            ("rId2", "worksheets/Sheet1.xml"),
            ("rId3", "worksheets/Sheet1.xml"),
            ("rId4", "worksheets/Sheet1.xml"),
        ]);
        let plain_rels = "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"/>";
        let commented_rels = format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{REL_NS}/comments\" Target=\"../comments1.xml\"/></Relationships>"
        );
        let comments = format!(
            "<comments xmlns=\"{MAIN_NS}\"><commentList/>{}</comments>",
            " ".repeat(4_000)
        );
        let sheet = bare_cells(1);
        let entries = [
            ("xl/workbook.xml", workbook.as_bytes()),
            ("xl/_rels/workbook.xml.rels", workbook_rels.as_bytes()),
            ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
            ("xl/worksheets/_rels/sheet1.xml.rels", plain_rels.as_bytes()),
            (
                "xl/worksheets/_rels/Sheet1.xml.rels",
                commented_rels.as_bytes(),
            ),
            ("xl/comments1.xml", comments.as_bytes()),
        ];
        assert!(walk_refused(&entries, 1_000));
    }

    #[test]
    fn the_last_of_a_repeated_relationship_id_decides_the_sheet() {
        let workbook = workbook_of(&[("A", "rId1")]);
        let rels = rels_of(&[("rId1", "/data/small.xml"), ("rId1", "/data/big.xml")]);
        assert!(archive_with_package(&workbook, &rels, "data/big.xml"));
        let rels = rels_of(&[("rId1", "/data/big.xml"), ("rId1", "/data/small.xml")]);
        assert!(!archive_with_package(&workbook, &rels, "data/big.xml"));
    }

    #[test]
    fn without_a_readable_package_every_part_under_the_usual_folder_is_counted() {
        let sheet = bare_cells(200);
        for broken in [&b"<workbook"[..], b""] {
            let entries = [
                ("xl/workbook.xml", broken),
                ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
                ("xl/Worksheets/other.xml", sheet.as_bytes()),
            ];
            assert!(walk_refused(&entries, 1_000));
        }
        let entries = [("xl/worksheets/sheet1.xml", sheet.as_bytes())];
        assert!(walk_refused(&entries, 1_000));
        assert!(!walk_refused(&entries, 10_000));
    }

    #[test]
    fn the_single_scan_walk_hands_checked_parts_over() {
        const WORKBOOK: &[u8] = b"<workbook><definedNames><definedName name=\"x\">1</definedName></definedNames></workbook>";
        let bytes = zipped(
            &[
                (
                    "xl/styles.xml",
                    b"<styleSheet><fonts count=\"1\"/></styleSheet>",
                ),
                ("xl/workbook.xml", WORKBOOK),
                ("xl/media/note.bin", b"plain"),
            ],
            false,
        );
        let seen = Mutex::new(Vec::new());
        scan_with_caps(&bytes, &|name, part| {
            seen.lock().unwrap().push((name.to_string(), part.len()));
            Ok(())
        })
        .unwrap();
        let seen = seen.into_inner().unwrap();
        assert_eq!(
            seen.iter()
                .find(|(name, _)| name == "xl/workbook.xml")
                .map(|(_, len)| *len),
            Some(WORKBOOK.len()),
            "{seen:?}"
        );
        for (name, len) in &seen {
            if name == "xl/workbook.xml" {
                continue;
            }
            assert_eq!(*len, 0, "{name} needs no bytes");
        }
    }
}
