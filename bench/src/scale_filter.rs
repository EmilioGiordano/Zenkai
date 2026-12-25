use std::collections::HashMap;
use std::hint::black_box;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use zenkai_engine::{Engine, Workbook, open_xlsx};
use zenkai_grid::{GridCell, Layout, cached_ranges, merge_cached_cells};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, ShownValues};

use crate::scale_memory as mem;
use crate::scale_spans::{self, Recorder};

const SHEET: SheetId = SheetId(0);
// The app refuses a copy of visible cells made of more areas (MAX_COPY_BLOCKS in
// crates/app/src/internal_clip.rs).
const MAX_COPY_BLOCKS: usize = 2_000;
// And more cells than this (MAX_COPY_CELLS in crates/app/src/clipboard.rs).
const MAX_COPY_CELLS: u64 = 1_000_000;
// The rows a full-height window on a 1080p screen shows.
const WINDOW_HEIGHT: f32 = 1_080.0;
const WINDOW_WIDTH: f32 = 1_920.0;
const FRAMES: u32 = 200;
const FRAME_ROW_STEP: i64 = 5_000;
// One wheel notch moves three rows (`on_scroll` in crates/grid/src/grid.rs).
const WHEEL_ROWS: u32 = 3;
const WHEEL_STEPS: u32 = 200;
const WHEEL_MIDDLE_ROW: i64 = 500_000;

pub struct Criterion<'a> {
    pub column: ColIdx,
    pub value: &'a str,
}

impl<'a> Criterion<'a> {
    pub fn parse(letters: &str, value: &'a str) -> Result<Criterion<'a>> {
        if !letters.bytes().all(|byte| byte.is_ascii_alphabetic()) {
            bail!("bad column letters {letters}");
        }
        let column = CellPos::parse_a1(&format!("{letters}1"))
            .map(|pos| pos.col)
            .ok_or_else(|| anyhow!("bad column letters {letters}"))?;
        Ok(Criterion { column, value })
    }
}

// The filter commands of issues #390 and #460 in the order a user ran them, each followed
// by what the app does on the UI thread after an edit.
pub fn run(path: &Path, first: &Criterion, second: &Criterion) -> Result<()> {
    let recorder = scale_spans::install()?;

    let stage = recorder.begin("open");
    let mut workbook = open_xlsx(path)
        .with_context(|| format!("opening {}", path.display()))?
        .workbook;
    let end = workbook.used_end(SHEET);
    stage.end(&format!(
        "used_end={}{}",
        end.col.letters(),
        end.row.get() + 1
    ));
    mem::check_cap("open")?;
    let table = Range::new(CellPos::default(), end);

    let stage = recorder.begin("filter_on");
    workbook.toggle_auto_filter(SHEET, table)?;
    stage.end("");
    view_after_edit(&recorder, &workbook);

    let stage = recorder.begin("value_list");
    let list = workbook.filter_values(SHEET, first.column, "")?;
    stage.end(&format!("items={}", list.items.len()));
    let most: Vec<String> = list
        .items
        .into_iter()
        .map(|item| item.text)
        .filter(|text| text != first.value)
        .collect();

    apply(&recorder, &mut workbook, "filter_first", first)?;
    let layout = view_after_edit(&recorder, &workbook);
    frames(&recorder, &layout);
    wheel_steps(&recorder, &workbook, &layout)?;
    let stage = recorder.begin("skipped_rows");
    let skipped = workbook.skipped_rows(SHEET, table)?.len();
    stage.end(&format!("rows={skipped}"));
    copy_visible(&recorder, &mut workbook, &layout, table)?;

    apply_values(
        &recorder,
        &mut workbook,
        "filter_change",
        first.column,
        &most,
    )?;
    view_after_edit(&recorder, &workbook);
    undo(&recorder, &mut workbook, "undo_change")?;

    let stage = recorder.begin("filter_clear");
    workbook.clear_filters(SHEET)?;
    stage.end("");
    mem::check_cap("filter_clear")?;
    view_after_edit(&recorder, &workbook);
    undo(&recorder, &mut workbook, "undo_clear")?;
    let stage = recorder.begin("redo_clear");
    workbook.redo()?;
    stage.end("");
    mem::check_cap("redo_clear")?;

    apply(&recorder, &mut workbook, "filter_second", second)?;
    let layout = view_after_edit(&recorder, &workbook);
    frames(&recorder, &layout);
    copy_visible(&recorder, &mut workbook, &layout, table)?;

    undo(&recorder, &mut workbook, "undo")?;
    view_after_edit(&recorder, &workbook);

    apply_values(&recorder, &mut workbook, "filter_most", first.column, &most)?;
    view_after_edit(&recorder, &workbook);
    undo(&recorder, &mut workbook, "undo_most")?;

    // Every row has an entry by now, which the first filter had to create.
    apply(&recorder, &mut workbook, "filter_first_again", first)?;
    view_after_edit(&recorder, &workbook);

    let stage = recorder.begin("filter_off");
    workbook.toggle_auto_filter(SHEET, table)?;
    stage.end("");
    mem::check_cap("filter_off")?;
    view_after_edit(&recorder, &workbook);

    println!(
        "process peak_commit_mb={:.0}",
        mem::to_mb(mem::peak_commit_bytes()?)
    );
    Ok(())
}

fn apply(
    recorder: &Recorder,
    workbook: &mut Workbook,
    name: &'static str,
    criterion: &Criterion,
) -> Result<()> {
    let value = criterion.value.to_string();
    apply_values(recorder, workbook, name, criterion.column, &[value])
}

fn apply_values(
    recorder: &Recorder,
    workbook: &mut Workbook,
    name: &'static str,
    column: ColIdx,
    values: &[String],
) -> Result<()> {
    let shown = ShownValues {
        values: values.to_vec(),
        blanks: false,
    };
    let stage = recorder.begin(name);
    workbook.set_column_filter(SHEET, column, Some(shown))?;
    let first = values.first().map_or("", String::as_str);
    stage.end(&format!(
        "column={} values={} first={first}",
        column.letters(),
        values.len()
    ));
    mem::check_cap(name)
}

fn undo(recorder: &Recorder, workbook: &mut Workbook, name: &'static str) -> Result<()> {
    let stage = recorder.begin(name);
    let profile = workbook.undo_profiled()?;
    stage.end(&format!(
        "edit_ms={:.1} recalc_ms={:.1} recalc={:?} warm_used_areas_ms={:.1}",
        profile.edit.as_secs_f64() * 1000.0,
        profile.recalculation.as_secs_f64() * 1000.0,
        profile.mode,
        profile.warm_used_areas.as_secs_f64() * 1000.0,
    ));
    mem::check_cap(name)
}

// After every edit the app rebuilds the sheet view on the UI thread: the sizes of the
// sheet, the grid layout made from them and the filter bar.
fn view_after_edit(recorder: &Recorder, workbook: &Workbook) -> Layout {
    let stage = recorder.begin("view_sizes");
    let sizes = workbook.sizes(SHEET);
    stage.end(&format!("row_entries={}", sizes.rows.len()));

    let stage = recorder.begin("view_layout");
    let layout = Layout::from_sizes(&sizes);
    stage.end("");

    let stage = recorder.begin("view_filter_bar");
    let view = workbook.auto_filter(SHEET);
    let extra = view.map_or_else(
        || "filter=none".to_string(),
        |view| {
            format!(
                "found={} total={} hidden_runs={}",
                view.found,
                view.total,
                view.filtered_out.len()
            )
        },
    );
    stage.end(&extra);
    layout
}

// What the grid does with the layout on every frame: render clones the Rc it keeps the
// layout in, then the rows that fill the window are found from the scroll origin.
fn frames(recorder: &Recorder, layout: &Layout) {
    let kept = Rc::new(layout.clone());
    let stage = recorder.begin("frames");
    let start = Instant::now();
    let mut shown = 0;
    for frame in 0..FRAMES {
        let cloned = black_box(Rc::clone(&kept));
        let top = cloned.row_from(RowIdx::clamped(i64::from(frame) * FRAME_ROW_STEP));
        shown += cloned.shown_rows(top, WINDOW_HEIGHT).len();
    }
    let per_frame_us = start.elapsed().as_secs_f64() * 1_000_000.0 / f64::from(FRAMES);
    stage.end(&format!(
        "frames={FRAMES} per_frame_us={per_frame_us:.1} rows_shown={shown}"
    ));
}

// What one wheel notch costs on the UI thread: the grid moves its origin three shown rows
// and finds the rows on screen, then the app reads the cached ranges (those rows with one
// screen above and below) from the engine and the grid merges them into its cache. A step
// must not rebuild the hidden row index or touch the filter.
fn wheel_steps(recorder: &Recorder, workbook: &Workbook, layout: &Layout) -> Result<()> {
    let cols = layout.shown_cols(ColIdx::default(), WINDOW_WIDTH);
    for (name, start) in [
        ("wheel_top", RowIdx::default()),
        ("wheel_middle", RowIdx::clamped(WHEEL_MIDDLE_ROW)),
    ] {
        let stage = recorder.begin(name);
        let started = Instant::now();
        let mut top = layout.row_from(start);
        let (mut cells, mut ranges, mut slowest_ms, mut merge_ms) = (0, 0, 0.0f64, 0.0f64);
        let mut cache = Rc::new(HashMap::new());
        for _ in 0..WHEEL_STEPS {
            let step = Instant::now();
            top = layout
                .rows_after(top, WHEEL_ROWS)
                .last()
                .copied()
                .unwrap_or(top);
            let shown = layout.shown_rows(top, WINDOW_HEIGHT);
            let margin = u32::try_from(shown.len()).unwrap_or(u32::MAX).max(1);
            let mut rows = layout.rows_before(top, margin, RowIdx::default());
            rows.extend(&shown);
            if let Some(last) = shown.last() {
                rows.extend(layout.rows_after(*last, margin));
            }
            let cached = cached_ranges(&rows, &cols, 0, 0);
            let (read, fresh) = read_like_the_app(workbook, &cached)?;
            let merging = Instant::now();
            cache = Rc::new(merge_cached_cells(cache, fresh, &cached));
            merge_ms += merging.elapsed().as_secs_f64() * 1000.0;
            cells += read;
            ranges += cached.len();
            slowest_ms = slowest_ms.max(step.elapsed().as_secs_f64() * 1000.0);
        }
        let per_step_ms = started.elapsed().as_secs_f64() * 1000.0 / f64::from(WHEEL_STEPS);
        let steps = WHEEL_STEPS as usize;
        let rebuilt: Vec<&str> = recorder
            .closed_names()
            .into_iter()
            .filter(|span| *span == "hidden_rows_index" || span.starts_with("filter_"))
            .collect();
        stage.end(&format!(
            "steps={WHEEL_STEPS} per_step_ms={per_step_ms:.2} merge_ms={:.3} slowest_ms={slowest_ms:.2} cells_per_step={} ranges_per_step={} cached_cells={}",
            merge_ms / f64::from(WHEEL_STEPS),
            cells / steps,
            ranges / steps,
            cache.len()
        ));
        if !rebuilt.is_empty() {
            bail!("a wheel step ran {rebuilt:?}");
        }
    }
    Ok(())
}

// The engine calls `read_cells` and `add_formatted_blanks` in crates/app/src/document.rs make for
// every cell of the cached ranges: cells past the used range only ask for line and rule styles.
fn read_like_the_app(
    workbook: &Workbook,
    ranges: &[Range],
) -> Result<(usize, HashMap<CellPos, GridCell>)> {
    let end = workbook.used_end(SHEET);
    let limit = CellPos::new(end.row.offset(1), end.col.offset(1));
    let mut read = 0;
    let mut fresh = HashMap::new();
    let beyond: Vec<CellPos> = ranges
        .iter()
        .flat_map(Range::positions)
        .filter(|pos| pos.row > limit.row || pos.col > limit.col)
        .collect();
    black_box(workbook.line_styles(SHEET, &beyond)?);
    for pos in ranges.iter().flat_map(Range::positions) {
        black_box(workbook.rule_style(SHEET, pos)?);
        if pos.row > limit.row || pos.col > limit.col {
            continue;
        }
        let view = black_box(workbook.cell(SHEET, pos));
        if !view.text.is_empty() {
            let number_as_text = workbook.number_text_flag(SHEET, pos);
            fresh.insert(
                pos,
                GridCell {
                    text: view.text.into(),
                    kind: view.kind,
                    style: view.style,
                    number_as_text,
                },
            );
        }
        read += 1;
    }
    Ok((read, fresh))
}

// Select Visible Cells Only over the table, then Copy: one engine copy per run of shown rows.
fn copy_visible(
    recorder: &Recorder,
    workbook: &mut Workbook,
    layout: &Layout,
    table: Range,
) -> Result<()> {
    let stage = recorder.begin("copy_shape");
    let runs = layout.shown_row_runs(table.start.row, table.end.row);
    stage.end(&format!("row_runs={}", runs.len()));
    if runs.len() > MAX_COPY_BLOCKS {
        println!(
            "stage=copy_visible skipped: the app refuses {} areas, more than {MAX_COPY_BLOCKS}",
            runs.len()
        );
        return Ok(());
    }
    let cells = shown_cells(&runs, table);
    if cells > MAX_COPY_CELLS {
        println!(
            "stage=copy_visible skipped: the app refuses {cells} cells, more than {MAX_COPY_CELLS}"
        );
        return Ok(());
    }
    let stage = recorder.begin("copy_visible");
    // The app keeps every block alive in the internal clipboard until the copy is replaced.
    let mut copied = Vec::with_capacity(runs.len());
    for (first, last) in &runs {
        let block = Range::new(
            CellPos::new(*first, table.start.col),
            CellPos::new(*last, table.end.col),
        );
        copied.push(workbook.copy(SHEET, block)?);
    }
    let text_bytes: usize = copied.iter().map(|block| block.text.len()).sum();
    stage.end(&format!("blocks={} text_bytes={text_bytes}", runs.len()));
    mem::check_cap("copy_visible")
}

fn shown_cells(runs: &[(RowIdx, RowIdx)], table: Range) -> u64 {
    let rows: u64 = runs
        .iter()
        .map(|(first, last)| u64::from(last.get() - first.get() + 1))
        .sum();
    rows * u64::from(table.cols())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn criteria_name_their_column_by_letters() {
        let criterion = Criterion::parse("C", "P-00012").unwrap();
        assert_eq!(criterion.column, ColIdx::new(2).unwrap());
        assert_eq!(criterion.value, "P-00012");
        assert!(Criterion::parse("1", "x").is_err());
    }

    #[test]
    fn shown_cells_count_the_rows_of_every_run_across_the_table_width() {
        let table = Range::new(
            CellPos::default(),
            CellPos::new(RowIdx::clamped(99), ColIdx::clamped(3)),
        );
        let runs = [
            (RowIdx::clamped(0), RowIdx::clamped(0)),
            (RowIdx::clamped(10), RowIdx::clamped(14)),
        ];
        assert_eq!(shown_cells(&runs, table), 6 * 4);
        assert_eq!(shown_cells(&[], table), 0);
    }

    #[test]
    fn criteria_reject_a_column_that_is_not_letters_only() {
        for letters in ["B2", "2B", "B ", "", "B$"] {
            assert!(Criterion::parse(letters, "x").is_err(), "{letters:?}");
        }
    }

    // Stages read committed memory, which the bench measures on Windows and Linux only.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn every_stage_runs_on_a_small_table() {
        let _peak = crate::PEAK_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("table.xlsx");
        let mut book = rust_xlsxwriter::Workbook::new();
        let sheet = book.add_worksheet();
        for (col, header) in (0u16..).zip(["Id", "City", "Product"]) {
            sheet.write_string(0, col, header).unwrap();
        }
        for row in 1..=40u32 {
            sheet.write_number(row, 0, f64::from(row)).unwrap();
            sheet
                .write_string(row, 1, format!("City{:02}", row % 4))
                .unwrap();
            sheet
                .write_string(row, 2, format!("P-{:05}", row % 10))
                .unwrap();
        }
        book.save(&path).unwrap();
        let city = Criterion::parse("B", "City01").unwrap();
        let product = Criterion::parse("C", "P-00003").unwrap();
        run(&path, &city, &product).unwrap();
        run(&path, &city, &product).unwrap();
    }
}
