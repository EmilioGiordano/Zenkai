use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use zenkai_agent::settings::SettingsError;
use zenkai_engine::{
    Engine, EngineError, FillDirection, Orientation, ShownCells, Unsupported, Workbook,
    YearlessDates, save_xlsx,
};
use zenkai_grid::{
    CycleReference, Direction, EditCell, EditMode, FillGesture, FilterBar, Grid, GridEvent, Hidden,
    InsertLineBreak, MAX_TYPED_PREVIEW_CELLS, MenuTarget, ScrollToActive, SelectAll, SelectColumn,
    SelectRow, SheetView, spans_all_columns, spans_all_rows,
};
use zenkai_i18n::t;
use zenkai_types::{
    BorderPreset, CellNote, CellPos, CellStyle, ColIdx, Contents, FilterView, FontSize, HAlign,
    LineAxis, LineChange, LineSize, NumberFormat, Range, Rgb, Rotation, SheetId, SheetZoom,
    StyleChange, Underline, VAlign, WorkbookId,
};

mod agent_access;
mod agent_calls;
mod agent_chip;
#[cfg(test)]
mod agent_copy_mode_paths;
mod agent_files;
#[cfg(test)]
mod agent_moved_sheet_paths;
mod agent_review;
#[cfg(test)]
mod agent_review_moves;
#[cfg(test)]
mod agent_review_written;
#[cfg(test)]
mod alignment_paths;
#[cfg(test)]
mod announced_paths;
mod areas;
#[cfg(test)]
mod autofit_paths;
mod background_copy;
#[cfg(test)]
mod background_copy_paths;
#[cfg(test)]
mod busy_pill_paths;
#[cfg(test)]
mod calm_panels_paths;
#[cfg(test)]
mod calm_panels_strips;
#[cfg(test)]
mod calm_panels_writes;
mod chat_dock;
#[cfg(test)]
mod chat_history_paths;
#[cfg(test)]
mod chat_link_paths;
mod close_dialog;
mod closing;
#[cfg(test)]
mod command_paths;
mod condfmt;
mod condfmt_actions;
mod condfmt_add;
mod condfmt_check;
mod condfmt_clear;
mod condfmt_combo;
mod condfmt_job;
#[cfg(test)]
mod condfmt_paths;
mod condfmt_preview;
mod condfmt_render;
mod csv_files;
#[cfg(test)]
mod csv_notes_paths;
#[cfg(test)]
mod csv_restart_paths;
#[cfg(test)]
mod csv_sheets_paths;
#[cfg(test)]
mod delete_sheet_paths;
pub(crate) mod dialog_button;
pub(crate) mod dialog_controls;
mod dialog_gate;
#[cfg(test)]
mod dialog_shortcut_paths;
#[cfg(test)]
mod disabled_paths;
mod display;
mod duplicate_actions;
mod duplicate_removal;
#[cfg(test)]
mod edit_spilled_paths;
mod error_convert;
mod error_convert_orchestration;
mod error_convert_render;
mod error_convert_report;
mod error_ignore;
mod fill_handle;
mod fill_series;
mod fill_series_actions;
mod fill_series_controls;
mod fill_series_dialog;
mod fill_series_fields;
mod fill_series_run;
#[cfg(test)]
mod filter_paths;
mod filters;
#[cfg(test)]
mod find_all_paths;
mod find_bar;
mod find_controls;
mod find_jobs;
mod find_list;
#[cfg(test)]
mod find_paths;
mod find_render;
mod find_replace;
#[cfg(test)]
mod find_tab_paths;
#[cfg(test)]
mod focus_ring_paths;
mod format_alignment_tab;
mod format_cells;
mod format_dial;
mod format_dialog_view;
mod format_font_tab;
mod format_painter;
mod format_summary;
mod formula_bar_click;
#[cfg(test)]
mod formula_bar_paths;
mod goal_seek;
mod goal_seek_dialog;
#[cfg(test)]
mod goal_seek_paths;
mod grid_forward;
#[cfg(test)]
mod long_formula_paths;
mod messages;
mod move_copy;
#[cfg(test)]
mod move_copy_paths;
#[cfg(test)]
mod moved_sheet_paths;
#[cfg(test)]
mod multi_area_paths;
#[cfg(test)]
mod name_box_paths;
mod note_card;
#[cfg(test)]
mod note_card_paths;
#[cfg(test)]
mod note_create_paths;
mod note_delete;
mod note_editor;
mod note_editor_dialog;
mod note_editor_follow;
#[cfg(test)]
mod note_editor_paths;
mod note_editor_signature;
#[cfg(test)]
mod note_test_helpers;
mod notice_card;
mod notices;
#[cfg(test)]
mod open_notice_paths;
mod palette_names;
mod pane_focus;
#[cfg(test)]
mod pane_focus_edges;
#[cfg(test)]
mod pane_focus_paths;
#[cfg(test)]
mod paste_fill_paths;
mod paste_special_alert;
mod paste_special_check;
mod paste_special_dialog;
#[cfg(test)]
mod paste_special_letter_paths;
mod paste_special_letters;
mod paste_special_render;
mod paste_special_run;
#[cfg(test)]
mod paste_special_sheet_paths;
mod paste_special_warning;
mod paste_special_write;
mod paste_tiled;
mod pdfs;
mod refused_text;
#[cfg(test)]
mod refused_text_paths;
#[cfg(test)]
mod region_paths;
mod region_scan;
mod remove_duplicates;
mod remove_duplicates_dialog;
mod remove_duplicates_warning;
mod rotation;
#[cfg(test)]
mod rotation_paths;
mod rules_notice;
#[cfg(test)]
mod rules_notice_paths;
mod save_flow;
#[cfg(test)]
mod save_session_paths;
#[cfg(test)]
mod selected_sheet_paths;
mod settings_gate;
mod sheet_commands;
#[cfg(test)]
mod sheet_layout_paths;
#[cfg(test)]
mod sheet_zoom_paths;
mod size_dialog;
#[cfg(test)]
mod sort_hidden_paths;
#[cfg(test)]
mod sort_selection_paths;
mod sort_warning;
#[cfg(test)]
mod sort_warning_paths;
mod space_panel;
#[cfg(test)]
mod status_totals_paths;
mod tab_color;
mod text_actions;
mod text_columns;
mod text_columns_actions;
mod text_columns_checks;
mod text_columns_choices;
mod text_columns_combo;
mod text_columns_dialog;
mod text_columns_finish;
mod text_columns_format_group;
mod text_columns_modals;
mod text_columns_model;
mod text_columns_open;
#[cfg(test)]
mod text_columns_paths;
mod text_columns_preview;
mod text_columns_preview_run;
mod text_columns_report;
mod text_columns_ruler;
mod text_columns_split;
mod text_columns_step_one;
mod text_columns_step_three;
mod text_columns_step_two;
mod text_columns_steps;
mod text_columns_table;
mod text_columns_widgets;
mod text_save;
mod text_watch;
mod texts;
mod trace_select;
#[cfg(test)]
mod typed_dates_paths;
#[cfg(test)]
mod typed_text_paths;
mod typing_kept;
mod unhide;
#[cfg(windows)]
mod update_cards;
mod updates;
mod whats_new;

use crate::prompt_gate::{PROMPT_OPEN_CONTEXT, PromptGate};
use agent_calls::{AgentLink, Decision};
use areas::{Budget, in_areas_step, in_every_area, total_cells, within_budget};
use chat_dock::ChatDock;
use region_scan::{Verdict, any_time};
use typing_kept::Typing;
use zenkai_agent::settings::{HeldChange, PermissionMode};

use crate::accents;
use crate::actions::*;
use crate::agent_settings::{self, AgentConfig, HeldDecision};
use crate::auto_sum;
use crate::autofit::{AUTOFIT_CHAR_WIDTH, MAX_AUTOFIT_CELLS, grow_rows};
use crate::calm::{Calm, Rule, SHELL_RADIUS};
use crate::chart::{self, ChartKind};
use crate::chart_panel::{self, ChartPanel};
use crate::chat_layout::{ChatLayout, ChatLayoutState};
use crate::clipboard::{self, LeftCopy, PastedValue};
use crate::close_prompt::{CloseGoal, Departure};
use crate::csv_export_size::ExportSize;
use crate::csv_io;
use crate::csv_preview::Format as ColumnFormat;
use crate::decimals;
use crate::document::{self, ChangedFile, Document, DocumentSave, EditMark, EditTrace, FileJob};
use crate::documents::{Documents, Step};
use crate::failure::{Failure, offer_another_location, offers_another_location, save_failure};
use crate::files;
use crate::filter::texts::records_found;
use crate::filter::visible::{PasteAction, PasteRoute, filtered_out, paste_route};
use crate::find::FindMemory;
use crate::focus_ring;
use crate::font_draft::STANDARD_SIZES;
use crate::font_names::SystemFonts;
use crate::format_dialog::{FormatDialog, FormatTab};
use crate::go_to::{self, GoToError};
use crate::interface_scale::{self, rem_px};
use crate::internal_clip::{CopyOutcome, InternalClip, RunningCopy, refused_for_areas};
use crate::jump::jump_target;
use crate::keymap;
use crate::line_size::Lines;
use crate::memory;
use crate::move_copy_dialog::MoveCopyDialog;
use crate::open_loads::OpenLoads;
use crate::palette;
use crate::pane_cycle;
use crate::panel_width::{Panel, Resize};
use crate::pending_save::{AfterJob, JobEnd};
use crate::previews::TypedPreviews;
use crate::recent;
use crate::recovery;
use crate::refresh::{CellsRefresh, MissedRefreshes};
use crate::selection_menu;
use crate::session::{SaveOrder, Session};
use crate::sheet_tabs::{self, StripTab};
use crate::sidebar_item::human_size;
use crate::space_appearance::SpaceAppearance;
use crate::spaces::Neighbour;
use crate::stale_view::StaleRequest;
use crate::start_view;
use crate::stats::{self, SelectionStats};
use crate::stats_jobs::StatsJobs;
use crate::tab_color_card::TabColorCard;
use crate::theme;
use crate::toolbar;
use crate::unhide_dialog::UnhideDialog;
use crate::visible_cells::{CopyScope, CopyShape, VisibleMark};
use zenkai_agent::status_summary::{StatusSummary, SummaryItem};

mod budget;
mod csv_import;
mod generate;
#[cfg(test)]
mod harness;
#[cfg(test)]
mod kept_values_paths;
mod lifecycle;
mod line_edit;
mod line_resize;
#[cfg(test)]
mod line_size_paths;
mod macro_save;
#[cfg(test)]
mod macro_save_paths;
mod main_window;
mod panels;
mod prompt;
#[cfg(test)]
mod restart_loss_paths;
#[cfg(test)]
mod restored_parts_paths;
mod search;
#[cfg(test)]
mod search_accents_paths;
mod sidebar;
mod theme_picker;
#[cfg(test)]
mod theme_picker_paths;
mod title_bar;
#[cfg(test)]
mod title_bar_paths;
#[cfg(test)]
mod undo_limit_paths;
mod waiting_paste;
#[cfg(test)]
mod whats_new_paths;
#[cfg(test)]
mod whole_line_edit_paths;
#[cfg(test)]
mod whole_line_insert_paths;
#[cfg(test)]
mod whole_line_paths;
#[cfg(test)]
mod whole_line_table_paths;
mod workbooks;
use crate::job_pill::{JobPill, LongJob, SHOW_AFTER};
use dialog_controls::{FieldState, text_field};
use gpui_kit::component::Icon;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::Button;
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState};
use gpui_kit::component::command::{Command, CommandState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu};
use gpui_kit::component::spinner::Spinner;
use lifecycle::{Lifecycle, Persistence};
use notice_card::{STATUS_BAR_HEIGHT, severity_icon, severity_title};
use notices::{Lifetime, Notices, Severity};
use palette_names::NameCutter;
use panels::PanelsState;
use paste_special_dialog::PasteSpecialDialog;
use search::SearchOverlay;
use sidebar::SidebarState;
use size_dialog::SizeDialog;
use sort_warning::SelectionSort;
use theme_picker::ThemePicker;
use title_bar::PalettePlace;

struct FormulaBarEdit {
    input: Entity<InputState>,
    pos: CellPos,
    // The edit only lands where it started: same document, same sheet.
    sheet: SheetId,
    generation: u64,
    original: SharedString,
    _events: Subscription,
}

#[derive(Clone, Copy)]
enum StructureEdit {
    Lines(LineAxis, LineChange),
    FreezePanes,
}

fn first_value(rows: Vec<Vec<PastedValue>>) -> PastedValue {
    let first = rows.into_iter().flatten().next();
    first.unwrap_or_else(|| PastedValue::Typed(String::new()))
}

// The window keeps the tooltip of a component `Button` until the pointer leaves it, so it stays
// when the pill goes away first. This one goes with its element.
fn pill_tip(name: &'static str, tip: String) -> Stateful<Div> {
    div()
        .id(name)
        .debug_selector(move || name.into())
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
}

// Excel asks with a dialog for a plain cell range; without one, only whole rows or columns act.
fn sort_verdict(workspace: &Workspace, _: &App) -> Verdict {
    if workspace.editing_blocked() {
        return Verdict::Quiet;
    }
    let read_only = workspace
        .documents
        .sheet_on_screen()
        .is_some_and(|document| document.read_only);
    if read_only {
        return Verdict::Say(t!("notice.read_only_refused").to_string());
    }
    Verdict::Go
}

fn selection_edit(change: LineChange, selection: Range) -> Option<StructureEdit> {
    match (spans_all_rows(&selection), spans_all_columns(&selection)) {
        (true, false) => Some(StructureEdit::Lines(LineAxis::Column, change)),
        (false, true) => Some(StructureEdit::Lines(LineAxis::Row, change)),
        _ => None,
    }
}

const SAVE_AGAIN_POLL: Duration = Duration::from_millis(50);
const SAVE_AGAIN_LIMIT: Duration = Duration::from_secs(300);
// Windows makes the first answer the default button, so Cancel goes first.
const CHANGED_FILE_REPLACE: usize = 1;
const CHANGED_FILE_SAVE_AS: usize = 2;
const MAX_AUTOSUM_SCAN: usize = 10_000;
const BAR_FIELD_HEIGHT: f32 = 28.0;

// A single copied cell pasted over this many visible cells or fewer keeps its formats.
const MAX_FORMATTED_FILL: u64 = 5_000;

struct CsvExport {
    id: WorkbookId,
    path: PathBuf,
    sheets: usize,
    generation: u64,
}

pub struct Workspace {
    documents: Documents,
    grid: Entity<Grid>,
    stats: Option<SelectionStats>,
    stats_request: u64,
    // The request `stats` answers, which is an earlier one while newer totals are being made.
    stats_answered: u64,
    stats_jobs: StatsJobs,
    trace_requests: u64,
    active_input: SharedString,
    active_style: CellStyle,
    notices: Notices,
    notice_focus: FocusHandle,
    review_focus: FocusHandle,
    notice_hovered: bool,
    notice_focused: Cell<bool>,
    messages: Option<messages::MessagesPanel>,
    toast: Option<agent_access::Toast>,
    toast_generation: u64,
    busy: Option<SharedString>,
    save_as_flows: save_flow::SaveAsFlows,
    job_pill: JobPill,
    export_cancels: std::collections::HashMap<WorkbookId, Arc<AtomicBool>>,
    large_csv_confirmed: std::collections::HashMap<WorkbookId, u64>,
    open_loads: OpenLoads,
    escape_cancelled_open: bool,
    last_recalc: Option<Duration>,
    diagnostics: bool,
    clipboard_source: Option<Arc<InternalClip>>,
    refused_texts: refused_text::RefusedTexts,
    left_copy: Option<LeftCopy>,
    format_painter: crate::format_painter::FormatPainter,
    pending_paints: Vec<format_painter::PendingPaint>,
    visible_mark: VisibleMark,
    running_copy: RunningCopy,
    waiting_paste: Option<waiting_paste::WaitingPaste>,
    // The AutoFilter of the sheet on screen, as the grid last drew it.
    filter_bar: Option<Arc<FilterBar>>,
    filter_list: Option<filters::FilterSession>,
    filter_job: Option<filters::FilterJob>,
    note_card: note_card::NoteCardState,
    note_deletes: Vec<note_delete::DeleteNotesJob>,
    note_editor: Option<note_editor::NoteEditor>,
    held_command: Option<dialog_gate::HeldCommand>,
    rotation_job: Option<rotation::RotationJob>,
    chart: Option<ChartPanel>,
    palette: Option<Entity<CommandState>>,
    // What held the focus in the dialog that the palette, the search or the theme picker was
    // opened over.
    focus_under_overlay: Option<FocusHandle>,
    // Around the palette, the search and the theme picker: a press on a row takes the focus
    // out of the search input of the list, but not out of this.
    overlay_focus: FocusHandle,
    search: Option<SearchOverlay>,
    theme_picker: Option<ThemePicker>,
    csv_preview: Option<csv_import::CsvSession>,
    // Bumped by every CSV read, re-parse, import and cancel; a background result is
    // applied only if no newer request started meanwhile.
    csv_request: u64,
    show_formulas: bool,
    formula_bar: Option<FormulaBarEdit>,
    // The last formatting change, which F4 repeats on the selection as in Excel.
    last_style: Option<StyleChange>,
    recent: Vec<PathBuf>,
    recent_saves: Arc<AtomicU64>,
    format_dialog: Option<FormatDialog>,
    // The tab Ctrl+1 opens on: the one used last in this session.
    format_tab: FormatTab,
    system_fonts: SystemFonts,
    tab_color: Option<TabColorCard>,
    unhide: Option<UnhideDialog>,
    move_copy: Option<MoveCopyDialog>,
    // A dialog closed without a window at hand, so the next frame gives the grid focus back.
    pub(super) refocus_grid: bool,
    size_dialog: Option<SizeDialog>,
    paste_special: Option<PasteSpecialDialog>,
    paste_run: Option<paste_special_run::PasteRun>,
    duplicates: remove_duplicates::Duplicates,
    duplicates_requests: u64,
    region_requests: u64,
    condfmt: condfmt::CondFmt,
    removal: Option<duplicate_removal::Removal>,
    text_columns: text_columns::Session,
    text_columns_requests: u64,
    text_preview_requests: u64,
    text_splitting: Option<text_columns::Splitting>,
    conversion: Option<error_convert::Conversion>,
    conversion_requests: u64,
    error_state: Option<error_convert::ErrorState>,
    error_menu: Option<CellPos>,
    error_item: error_convert::ErrorMenuItem,
    error_tag_hovered: bool,
    error_focus: FocusHandle,
    undo_transient: Option<(WorkbookId, EditMark, error_convert::UndoSlot)>,
    // The Find options and whether their row shows, kept for the session across close and reopen.
    find_memory: FindMemory,
    goal_seek: goal_seek::Session,
    goal_seek_requests: u64,
    fill_run: Option<fill_handle::FillDownRun>,
    lines_inserting: Option<line_edit::LinesInserting>,
    inserted_lines: Option<line_edit::InsertedLines>,
    undoing_insert: Option<line_edit::UndoingInsert>,
    fill_status: fill_handle::FillStatus,
    fill_series: fill_series::Session,
    fill_series_requests: u64,
    fill_series_busy: Option<SharedString>,
    // The title is rebuilt on the next frame, which has the window the end of a removal lacks.
    retitle: bool,
    generate: Option<generate::GenerateSession>,
    colors: toolbar::ColorPickers,
    focus: FocusHandle,
    panes: pane_focus::PaneFocus,
    session_lock: Option<recovery::SessionLock>,
    recovery_dir: Option<PathBuf>,
    rename: Option<(Entity<InputState>, Subscription)>,
    go_to: Option<(Entity<InputState>, Subscription)>,
    previews: TypedPreviews,
    last_tab_click: Option<(Instant, SheetId)>,
    memory_mb: u64,
    memory_sampler: Option<Task<()>>,
    memory_budget_mb: u64,
    last_unload: Option<Instant>,
    // The workbook being written to disk to leave memory; one at a time, as each needs a copy
    // of itself in memory while it is encoded.
    hibernating: Option<WorkbookId>,
    // Since when the window has been hidden in the tray.
    hidden_since: Option<Instant>,
    sidebar: SidebarState,
    panels: PanelsState,
    text_panes: texts::TextPanes,
    pdf_panes: pdfs::PdfPanes,
    notes_pane: Option<whats_new::NotesPane>,
    pdf_places: crate::pdf_places::PdfPlaces,
    pdf_client: crate::pdf::PdfClient,
    text_watch: text_watch::TextWatch,
    lifecycle: Lifecycle,
    persistence: Persistence,
    // A stronger goal asked while a close was already running; it decides how that close ends.
    pending_goal: Option<CloseGoal>,
    // Saves ahead of closing a tab or the app; `None` when no close waits on a save.
    departure: Option<Departure>,
    close_dialog: Option<close_dialog::CloseDialog>,
    // The next edit batch shows no Calculating label or pill: its job shows its own progress.
    quiet_next_batch: bool,
    // The height Find All's list and the grid share, measured a frame late, and the list's
    // height in the frame drawn last; the list takes what leaves the grid five rows.
    find_room: Option<Pixels>,
    find_list_drawn: Rc<Cell<Pixels>>,
    prompts: PromptGate,
    saved_session: Option<Session>,
    unwritten_session: Option<(PathBuf, Session, SaveOrder)>,
    session_writing: bool,
    cell_refresh: CellRefresh,
    missed: MissedRefreshes,
    space_panel: Option<space_panel::SpacePanel>,
    agent: AgentLink,
    chat: ChatDock,
    // The settings problem already shown, so a reload with the same error stays quiet.
    shown_settings_problem: Option<SettingsError>,
    // A settings.json change that gives agents more power, as last shown for confirmation.
    shown_held: Option<HeldChange>,
    held_shown_at: Instant,
    held_focus: FocusHandle,
    held_return_focus: Option<FocusHandle>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CellRefresh {
    Idle,
    Scheduled,
}

// A save over the document's own file, which stops before dropping anything not accepted.
enum Overwrite {
    InPlace,
    Original,
    Confirmed(Vec<Unsupported>),
}

impl Overwrite {
    fn accepted(&self) -> &[Unsupported] {
        match self {
            Overwrite::InPlace | Overwrite::Original => &[],
            Overwrite::Confirmed(lost) => lost,
        }
    }
}

enum Saved {
    Written {
        kept: Vec<Unsupported>,
        // What a copy under a new name lacks of the original; empty for a save over a file.
        lacks: Vec<Unsupported>,
    },
    Refused {
        dropped: Vec<Unsupported>,
        overwrite: Overwrite,
    },
    BaseChanged {
        overwrite: Overwrite,
    },
}

#[derive(Debug, PartialEq)]
enum TargetAction {
    RefuseOriginal,
    ConfirmReplacingOriginal,
    SaveOverOriginal,
    ConfirmReplacingExisting,
    SaveNew,
}

fn target_action(
    probe: &files::TargetProbe,
    renamed: bool,
    never_overwritten: bool,
    may_lose_unseen_content: bool,
) -> TargetAction {
    if probe.same_as_source {
        if never_overwritten {
            TargetAction::RefuseOriginal
        } else if may_lose_unseen_content {
            TargetAction::ConfirmReplacingOriginal
        } else {
            TargetAction::SaveOverOriginal
        }
    } else if renamed && probe.exists {
        TargetAction::ConfirmReplacingExisting
    } else {
        TargetAction::SaveNew
    }
}

#[derive(Debug, PartialEq)]
enum DelimitedAction {
    Export,
    SaveInPlace,
}

// The native dialog already warns about an existing file, and a delimited name is never
// rewritten by Zenkai. Naming the CSV the document is open as saves it, as Save does.
fn delimited_action(probe: &files::TargetProbe) -> DelimitedAction {
    if probe.same_as_source {
        DelimitedAction::SaveInPlace
    } else {
        DelimitedAction::Export
    }
}

enum Replacing {
    Existing,
    Original(Vec<Unsupported>),
}

pub(crate) fn activates_button(event: &KeyDownEvent) -> bool {
    matches!(event.keystroke.key.as_str(), "enter" | "space")
        && !event.keystroke.modifiers.modified()
}

impl Workspace {
    pub fn new(initial: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Workspace {
        let mut workspace = Self::assemble(window, cx);
        workspace.persistence = Persistence::UserFiles;
        workspace.start_memory_sampler(window, cx);
        workspace.start_session(initial, window, cx);
        workspace.load_recent(cx);
        workspace
    }

    // Everything but what reads or writes the user's files and samples the machine's memory,
    // so the app tests build the same workspace without touching either.
    fn assemble(window: &mut Window, cx: &mut Context<Self>) -> Workspace {
        let grid = cx.new(|cx| {
            let mut grid = Grid::new(t!("grid.sheet_label").into(), cx);
            grid.set_size_tip(line_resize::size_tip());
            grid
        });
        let subscription = cx.subscribe_in(&grid, window, Self::on_grid_event);
        let colors = toolbar::ColorPickers {
            font: cx.new(|cx| ColorPickerState::new(window, cx)),
            fill: cx.new(|cx| ColorPickerState::new(window, cx)),
        };
        let font_color = cx.subscribe_in(
            &colors.font,
            window,
            |this, _, ColorPickerEvent::Change(color), window, cx| {
                this.style(StyleChange::FontColor(color.map(rgb_of)), window, cx);
            },
        );
        let fill_color = cx.subscribe_in(
            &colors.fill,
            window,
            |this, _, ColorPickerEvent::Change(color), window, cx| {
                this.style(StyleChange::Fill(color.map(rgb_of)), window, cx);
            },
        );
        theme::follow_system(window, cx);
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            theme::follow_system(window, cx);
        });
        let activation = cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                agent_settings::reload(cx);
            }
        });
        let update_reports = cx.observe_global::<crate::updates::Updates>(Self::show_update_report);
        let settings = cx.observe_global_in::<AgentConfig>(window, Self::on_settings_changed);
        let kept_theme = cx.observe_global_in::<theme::Kept>(window, Self::point_at_kept_theme);
        let space_look = cx.observe_global::<SpaceAppearance>(|this, cx| {
            this.persist_session(cx);
            cx.notify();
        });
        let quit = cx.on_app_quit(|this, cx| {
            this.stop_bridge();
            let tree = this.shutdown_chat(cx);
            let executor = cx.background_executor().clone();
            async move {
                if let Some(tree) = tree {
                    executor.spawn(async move { tree.close() }).await;
                }
            }
        });
        let mut workspace = Workspace {
            documents: Documents::new(empty_workbook()),
            grid,
            stats: None,
            stats_request: 0,
            stats_answered: 0,
            stats_jobs: StatsJobs::default(),
            trace_requests: 0,
            active_input: SharedString::default(),
            active_style: CellStyle::default(),
            notices: Notices::default(),
            notice_focus: cx.focus_handle(),
            review_focus: cx.focus_handle(),
            notice_hovered: false,
            notice_focused: Cell::new(false),
            messages: None,
            toast: None,
            toast_generation: 0,
            busy: None,
            save_as_flows: save_flow::SaveAsFlows::default(),
            job_pill: JobPill::default(),
            export_cancels: std::collections::HashMap::new(),
            large_csv_confirmed: std::collections::HashMap::new(),
            open_loads: OpenLoads::default(),
            escape_cancelled_open: false,
            last_recalc: None,
            diagnostics: false,
            clipboard_source: None,
            refused_texts: refused_text::RefusedTexts::default(),
            left_copy: None,
            format_painter: crate::format_painter::FormatPainter::Off,
            pending_paints: Vec::new(),
            visible_mark: VisibleMark::default(),
            running_copy: RunningCopy::default(),
            waiting_paste: None,
            filter_bar: None,
            filter_list: None,
            filter_job: None,
            note_card: note_card::NoteCardState::new(cx),
            note_deletes: Vec::new(),
            note_editor: None,
            held_command: None,
            rotation_job: None,
            chart: None,
            palette: None,
            focus_under_overlay: None,
            overlay_focus: cx.focus_handle(),
            search: None,
            theme_picker: None,
            csv_preview: None,
            csv_request: 0,
            show_formulas: false,
            formula_bar: None,
            last_style: None,
            recent: Vec::new(),
            recent_saves: Arc::new(AtomicU64::new(0)),
            format_dialog: None,
            format_tab: FormatTab::Number,
            system_fonts: SystemFonts::default(),
            tab_color: None,
            unhide: None,
            move_copy: None,
            refocus_grid: false,
            size_dialog: None,
            paste_special: None,
            paste_run: None,
            duplicates: remove_duplicates::Duplicates::default(),
            duplicates_requests: 0,
            region_requests: 0,
            condfmt: condfmt::CondFmt::default(),
            text_columns: text_columns::Session::default(),
            text_columns_requests: 0,
            text_preview_requests: 0,
            text_splitting: None,
            removal: None,
            conversion: None,
            conversion_requests: 0,
            error_state: None,
            error_menu: None,
            error_item: error_convert::ErrorMenuItem::default(),
            error_tag_hovered: false,
            error_focus: cx.focus_handle(),
            undo_transient: None,
            find_memory: FindMemory::default(),
            goal_seek: goal_seek::Session::default(),
            goal_seek_requests: 0,
            fill_run: None,
            lines_inserting: None,
            inserted_lines: None,
            undoing_insert: None,
            fill_status: fill_handle::FillStatus::default(),
            fill_series: fill_series::Session::default(),
            fill_series_requests: 0,
            fill_series_busy: None,
            retitle: false,
            generate: None,
            colors,
            focus: cx.focus_handle(),
            panes: pane_focus::PaneFocus::new(cx),
            session_lock: None,
            recovery_dir: None,
            rename: None,
            go_to: None,
            previews: TypedPreviews::default(),
            last_tab_click: None,
            memory_mb: 0,
            memory_sampler: None,
            memory_budget_mb: memory::budget_mb(),
            last_unload: None,
            hibernating: None,
            hidden_since: None,
            sidebar: SidebarState::new(cx),
            panels: PanelsState::new(cx),
            text_panes: texts::TextPanes::new(),
            pdf_panes: pdfs::PdfPanes::new(),
            notes_pane: None,
            pdf_places: crate::pdf_places::PdfPlaces::default(),
            pdf_client: crate::pdf::PdfClient::next_to_exe(memory::budget_bytes()),
            text_watch: text_watch::TextWatch::default(),
            lifecycle: Lifecycle::Running,
            persistence: Persistence::Off,
            pending_goal: None,
            departure: None,
            close_dialog: None,
            quiet_next_batch: false,
            find_room: None,
            find_list_drawn: Rc::default(),
            prompts: PromptGate::default(),
            saved_session: None,
            unwritten_session: None,
            session_writing: false,
            cell_refresh: CellRefresh::Idle,
            missed: MissedRefreshes::default(),
            space_panel: None,
            agent: Self::start_tool_service(window, cx),
            chat: ChatDock::default(),
            shown_settings_problem: None,
            shown_held: None,
            held_shown_at: cx.background_executor().now(),
            held_focus: cx.focus_handle(),
            held_return_focus: None,
            _subscriptions: vec![
                subscription,
                appearance,
                activation,
                settings,
                kept_theme,
                space_look,
                update_reports,
                quit,
                font_color,
                fill_color,
            ],
        };
        workspace.check_entries(cx);
        workspace.reset_grid(window, cx);
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let goal = main_window::close_goal(cx);
            let asked = this.update(cx, |this, cx| this.request_close(goal, window, cx));
            asked.is_err()
        });
        #[cfg(windows)]
        workspace._subscriptions.push(cx.observe_window_visibility(
            window,
            |this, visibility, window, cx| {
                crate::tray::note_visibility(visibility, cx);
                if visibility.is_visible() {
                    this.wake_stepped_aside(window, cx);
                }
            },
        ));
        workspace
    }

    fn reset_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_sheet_view(cx);
        self.refresh_stats(cx);
        window.set_window_title(&self.window_title());
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
    }

    fn active_sheet(&self) -> Option<SheetId> {
        self.documents.active().map(|document| document.sheet)
    }

    fn window_title(&self) -> String {
        self.documents.shown_title()
    }

    fn load_sheet_view(&mut self, cx: &mut Context<Self>) {
        self.forget_find_results();
        self.filter_list = None;
        self.reset_note_hover(cx);
        let view = self.shown_sheet_view(cx);
        self.grid.update(cx, |grid, cx| grid.reset(view, cx));
        self.sync_active_note_description(cx);
        self.sync_format_painter_grid(cx);
        self.sync_pending_highlight(cx);
        self.sync_review_marks(cx);
        self.refresh_cells(cx);
    }

    // The view the grid is about to show; the filter in it is what the workspace answers
    // copies, totals and pastes from until the next one. A busy workbook gives an empty view,
    // read again the moment it is free.
    fn shown_sheet_view(&mut self, cx: &mut Context<Self>) -> SheetView {
        let view = self.sheet_view();
        if let Some(document) = self.documents.active() {
            let (id, generation) = (document.id, document.generation());
            if view.is_ok() {
                self.missed.view_done(generation);
            } else {
                self.missed.miss_view(generation);
                self.wait_for_workbook(id, cx);
            }
        }
        let (view, notes) = view.unwrap_or_else(|empty| (*empty, Arc::default()));
        self.filter_bar = view.filter.clone();
        self.apply_sheet_notes(notes, cx);
        view
    }

    fn filter_view(&self) -> Option<&FilterView> {
        self.filter_bar.as_deref().map(|bar| &bar.view)
    }

    // The error is what to show while the workbook is busy.
    fn sheet_view(&mut self) -> Result<(SheetView, Arc<[CellNote]>), Box<SheetView>> {
        let Some(document) = self.documents.active_mut() else {
            return Ok((SheetView::default(), Arc::default()));
        };
        let sheet = document.sheet;
        let zoom = document.zoom();
        let layout = document.layout();
        document
            .workbook()
            .zip(layout)
            .map(|(wb, layout)| {
                let (frozen_rows, frozen_cols) = wb.frozen(sheet);
                let notes = match wb.cell_notes(sheet) {
                    Ok(notes) => notes,
                    Err(error) => {
                        tracing::warn!(%error, "could not read cell notes of the shown sheet");
                        Arc::default()
                    }
                };
                let view = SheetView {
                    used_end: wb.used_end(sheet),
                    layout,
                    frozen_rows,
                    frozen_cols,
                    hidden: Hidden {
                        gridlines: !wb.gridlines_shown(sheet),
                        headings: !wb.headings_shown(sheet),
                    },
                    merges: wb.merged(sheet),
                    filter: filters::filter_bar(&wb, sheet),
                    zoom,
                };
                (view, notes)
            })
            .ok_or_else(|| {
                Box::new(SheetView {
                    zoom,
                    ..SheetView::default()
                })
            })
    }

    // Mouse moves, wheel ticks and key repeats can outnumber frames; one read per frame,
    // right before it is drawn, is all the screen can show.
    fn schedule_cell_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cell_refresh == CellRefresh::Scheduled {
            return;
        }
        self.cell_refresh = CellRefresh::Scheduled;
        let this = cx.weak_entity();
        window.on_next_frame(move |_, cx| {
            this.update(cx, |this, cx| {
                this.cell_refresh = CellRefresh::Idle;
                this.refresh_cells(cx);
            })
            .ok();
        });
    }

    fn refresh_cells(&mut self, cx: &mut Context<Self>) {
        self.update_condfmt_preview(cx);
        self.fetch_cells(CellsRefresh::Merge, cx);
    }

    fn fetch_cells(&mut self, refresh: CellsRefresh, cx: &mut Context<Self>) {
        // While the workbook is busy the grid keeps the last values it knows; the refresh
        // is retried the moment the workbook is free, not only when a batch ends.
        let window = self.grid.read(cx).runs_window();
        let ranges = self.grid.read(cx).cached_ranges();
        let Some(document) = self.documents.active() else {
            return;
        };
        let (id, generation) = (document.id, document.generation());
        let refresh = self.missed.upgraded(generation, refresh);
        let Some(mut cells) = document.cells(&ranges, self.show_formulas) else {
            self.missed.miss_cells(generation, refresh);
            self.show_stale_cells(&ranges, cx);
            self.wait_for_workbook(id, cx);
            return;
        };
        self.previews
            .apply(generation, document.sheet, &ranges, &mut cells);
        if let Some(preview) = self.condfmt_preview_cells(document) {
            preview.apply(&mut cells);
        }
        self.missed.cells_done(generation);
        let runs = document.workbook().map_or_else(Vec::new, |workbook| {
            crate::center_runs::center_runs_for(
                &workbook,
                document.sheet,
                &window,
                &ranges,
                &cells,
                self.show_formulas,
            )
        });
        self.grid.update(cx, |grid, cx| {
            match refresh {
                CellsRefresh::Merge => grid.merge_cells(cells, &ranges, cx),
                CellsRefresh::Replace => grid.replace_cells(cells, cx),
            }
            grid.set_center_runs(runs, cx);
        });
        self.refresh_error_state(cx);
    }

    // While a batch recalculates, rows the grid never loaded show their values from before
    // it. They merge into the cache only inside the part the copy covers, so nothing outside
    // it is wiped; the refresh after the batch replaces them with the new values.
    fn show_stale_cells(&mut self, ranges: &[Range], cx: &mut Context<Self>) {
        let Some(document) = self.documents.active() else {
            return;
        };
        let Some((mut cells, covered)) = document.stale_cells(ranges, self.show_formulas) else {
            return;
        };
        self.previews
            .apply(document.generation(), document.sheet, &covered, &mut cells);
        self.grid
            .update(cx, |grid, cx| grid.merge_cells(cells, &covered, cx));
    }

    // A background task waits for the lock, so the UI thread never does, and then hands the
    // missed refreshes back to the foreground.
    fn wait_for_workbook(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get(id) else {
            return;
        };
        let generation = document.generation();
        if !self.missed.start_waiting(generation) {
            return;
        }
        let shared = document.shared_workbook();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move { drop(document::read_shared(&shared)) })
                .await;
            let update = this.update(cx, |this, cx| {
                this.missed.stop_waiting(generation);
                this.retry_missed(id, cx);
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while waiting for a workbook");
            }
        })
        .detach();
    }

    fn retry_missed(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let shown = self.documents.active_id() == Some(id);
        let typed_on = self.sheet_typed_on(id, cx);
        let Some(document) = self.documents.get_mut(id) else {
            return;
        };
        let generation = document.generation();
        if document.sheets_stale() {
            let sheet_before = document.sheet;
            document.sync_sheets();
            let typing = Typing::after_change(typed_on, document);
            let sheets_version = document.sheets_version();
            let left_hidden = document.take_left_hidden();
            if document.sheets_stale() {
                self.wait_for_workbook(id, cx);
            } else {
                self.close_sheet_dialogs_gone_stale(generation, sheets_version);
                if let Some(name) = left_hidden {
                    self.notify(
                        Severity::Info,
                        t!("notice.hidden_sheet_left", name = name),
                        cx,
                    );
                }
                let moved = self.active_sheet() != Some(sheet_before);
                if shown && (moved || typing == Typing::SheetGone) {
                    self.show_changed_sheets(typing, cx);
                }
            }
            cx.notify();
        }
        if !shown {
            return;
        }
        let missed = self.missed.take(generation);
        if missed.view {
            let view = self.shown_sheet_view(cx);
            self.grid.update(cx, |grid, cx| grid.update_view(view, cx));
            self.sync_active_note_description(cx);
        }
        // Another view shows other cells, and the totals leave out the rows its filter hides.
        let refresh = missed.cells.or(missed.view.then_some(CellsRefresh::Merge));
        if let Some(refresh) = refresh {
            self.fetch_cells(refresh, cx);
        }
        if missed.stats || missed.view {
            self.refresh_stats(cx);
        }
    }

    fn refresh_chart(&mut self) {
        if let (Some(panel), Some(wb)) = (
            &mut self.chart,
            self.documents.active().and_then(Document::workbook),
        ) {
            panel.refresh(&wb);
        }
    }

    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette_holds_focus(window, cx) {
            self.close_palette(window, cx);
            return;
        }
        if !self.close_note_editor(window, cx) {
            return;
        }
        self.remember_focus_under_overlay(window, cx);
        self.search = None;
        self.revert_theme_preview(cx);
        let state = cx.new(|cx| CommandState::new(window, cx));
        state.update(cx, |state, cx| state.focus(window, cx));
        self.palette = Some(state);
        cx.notify();
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.leave_overlay(window, cx);
        cx.notify();
    }

    // A confirmed command has already run when this is called, and a command that opens a
    // dialog has moved focus into it, where ClosePalette would never reach the workspace.
    fn dismiss_palette_after_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let palette_held_focus = self.palette_holds_focus(window, cx);
        self.palette = None;
        if palette_held_focus || window.focused(cx).is_none() {
            self.leave_overlay(window, cx);
        }
        cx.notify();
    }

    fn render_palette(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let state = self.palette.as_ref()?;
        let place = OverlayPlace {
            scrim: Some(Calm::of(cx).scrim()),
            ..OverlayPlace::floating(t!("palette.placeholder"), window)
        };
        let workspace = cx.entity().downgrade();
        let mut names = NameCutter::new(place.width, state.focus_handle(cx), window, cx);
        let toggles = self.palette_toggles(cx);
        let query = accents::Query::of(state, cx);
        let groups = palette::groups(&self.recent, toggles, &query, |name, action| {
            names.cut(name, action, window, cx)
        });
        Some(command_overlay(
            groups
                .into_iter()
                .fold(Command::new(state), Command::group)
                .placeholder(t!("palette.placeholder"))
                .empty(|_, _, cx| nothing_matches(t!("palette.none"), cx))
                .on_query(accents::reveal_highlight(state))
                .rounded(rem_px(SHELL_RADIUS))
                .border_color(Calm::of(cx).hairline_strong)
                .on_confirm(move |_, window, cx| {
                    if let Err(error) = workspace.update(cx, |this, cx| {
                        this.dismiss_palette_after_command(window, cx)
                    }) {
                        tracing::debug!(%error, "the workspace closed before the palette");
                    }
                })
                .on_cancel(|window, cx| window.dispatch_action(Box::new(ClosePalette), cx)),
            "Palette",
            place,
            &self.overlay_focus,
            cx,
            || Box::new(ClosePalette),
        ))
    }

    fn close_chart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chart = None;
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn insert_chart(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.single_area(cx) else {
            return;
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        let Some(workbook) = document.workbook() else {
            return;
        };
        self.chart = Some(ChartPanel::new(&workbook, document.sheet, source));
        cx.notify();
    }

    fn set_chart_kind(&mut self, kind: ChartKind, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.chart {
            panel.kind = kind;
            cx.notify();
        }
    }

    fn copy_chart_mermaid(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = &self.chart {
            let text = chart::to_mermaid(&panel.data, panel.kind);
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.notify(Severity::Info, t!("chart.copied_mermaid"), cx);
        }
    }

    fn export_chart_svg(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &self.chart else {
            return;
        };
        let svg = chart::to_svg(&panel.data, panel.kind);
        let directory = self
            .documents
            .active()
            .and_then(|document| document.path.as_ref())
            .and_then(|p| p.parent().map(PathBuf::from))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        let path = cx.prompt_for_new_path(&directory, Some("chart.svg"));
        cx.spawn_in(window, async move |this, cx| {
            let chosen = match path.await {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) => return,
                Ok(Err(error)) => {
                    tracing::warn!(%error, "export dialog failed");
                    return;
                }
                Err(error) => {
                    tracing::warn!(%error, "export dialog dropped");
                    return;
                }
            };
            let target = chosen.clone();
            let written = cx
                .background_executor()
                .spawn(
                    async move { zenkai_engine::write_atomic(&target, svg.as_bytes(), |_| Ok(())) },
                )
                .await;
            let update = this.update(cx, |this, cx| match written {
                Ok(()) => this.notify(
                    Severity::Info,
                    t!("chart.saved", path = chosen.display()),
                    cx,
                ),
                Err(error) => {
                    this.notify(Severity::Error, t!("chart.save_failed", error = error), cx)
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during chart export");
            }
        })
        .detach();
    }

    // The grid leaves the screen: the bar shows no totals and none are made.
    fn clear_stats(&mut self) {
        self.stats_request += 1;
        self.stats_jobs.cancel();
        self.stats = None;
    }

    // Ends what `StatsJobs::hold` began.
    fn release_stats(&mut self, cx: &mut Context<Self>) {
        // With an edit queued the workbook may still be as it was; its end refreshes them.
        let edited = self.documents.active().is_some_and(Document::has_pending);
        if self.stats_jobs.release() && !edited {
            self.refresh_stats(cx);
        }
    }

    fn refresh_stats(&mut self, cx: &mut Context<Self>) {
        self.stats_request += 1;
        self.stats_jobs.cancel();
        let selection = self.grid.read(cx).selection();
        let Some(document) = self.documents.active() else {
            self.stats = None;
            cx.notify();
            return;
        };
        let sheet = document.sheet;
        let areas = self.grid.read(cx).selected_areas();
        let small = stats::is_small(&areas);
        let (id, generation) = (document.id, document.generation());
        if let Some(wb) = document.workbook() {
            self.missed.stats_done(generation);
            if small {
                self.stats_answered = self.stats_request;
                self.stats = stats::compute_small(
                    &wb,
                    sheet,
                    &areas,
                    crate::filter::visible::filtered_out(self.filter_view()),
                );
            }
            self.active_input = wb
                .edit_text(sheet, selection.active, zenkai_i18n::active().language())
                .into();
            self.active_style = wb.cell(sheet, selection.active).style;
            let formula = self.active_input.clone();
            let formula = if formula.starts_with('=') {
                formula
            } else {
                SharedString::default()
            };
            self.grid
                .update(cx, |grid, _| grid.set_active_formula(formula));
        } else {
            self.missed.miss_stats(generation);
            self.wait_for_workbook(id, cx);
        }
        if !small {
            self.drop_stats_if_late(cx);
            self.start_stats_job(areas, cx);
        }
        cx.notify();
    }

    fn drop_stats_if_late(&mut self, cx: &mut Context<Self>) {
        if self.stats.is_none() {
            return;
        }
        let request = self.stats_request;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(stats::OUTDATED_SHOWN).await;
            let update = this.update(cx, |this, cx| {
                if this.stats_answered < request {
                    this.stats = None;
                    cx.notify();
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during selection statistics");
            }
        })
        .detach();
    }

    // A result is dropped when the selection or the document changed while it ran. After an
    // edit the end of its batch asks for the totals again.
    fn start_stats_job(&mut self, areas: Vec<Range>, cx: &mut Context<Self>) {
        let Some(document) = self.documents.active() else {
            return;
        };
        let sheet = document.sheet;
        let (request, generation) = (self.stats_request, document.generation());
        let Some(shared) = document.begin_read() else {
            return;
        };
        let Some(reading) = self.stats_jobs.start() else {
            return;
        };
        let filter = self.filter_bar.clone();
        cx.spawn(async move |this, cx| {
            let stats = cx
                .background_executor()
                .spawn(async move {
                    let stats = stats::compute(
                        &shared,
                        sheet,
                        &areas,
                        crate::filter::visible::filtered_out(
                            filter.as_deref().map(|bar| &bar.view),
                        ),
                        &reading.cancel,
                    );
                    drop(reading);
                    stats
                })
                .await;
            let update = this.update(cx, |this, cx| {
                let current = this.documents.active().is_some_and(|document| {
                    document.is_current(generation) && !document.has_pending()
                });
                if this.stats_request == request && current && stats.is_some() {
                    this.stats = stats;
                    this.stats_answered = request;
                    cx.notify();
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during selection statistics");
            }
        })
        .detach();
    }

    fn notify(
        &mut self,
        severity: Severity,
        text: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let id = self.post(severity, text.into(), None, Lifetime::UntilReplaced);
        self.expire_warning_later(severity, id, cx);
        cx.notify();
    }

    fn notify_failure(&mut self, failure: Failure, cx: &mut Context<Self>) {
        self.post(
            Severity::Error,
            failure.text.into(),
            Some(failure.detail.into()),
            Lifetime::UntilReplaced,
        );
        cx.notify();
    }

    fn notify_until_open(
        &mut self,
        severity: Severity,
        text: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let id = self.post(severity, text.into(), None, Lifetime::UntilOpen);
        self.expire_warning_later(severity, id, cx);
        cx.notify();
    }

    fn post(
        &mut self,
        severity: Severity,
        text: SharedString,
        detail: Option<SharedString>,
        lifetime: Lifetime,
    ) -> u64 {
        let time = chrono::Local::now().format("%H:%M:%S").to_string();
        self.notices
            .post(severity, text, detail, lifetime, time.into())
    }

    fn on_grid_event(
        &mut self,
        _: &Entity<Grid>,
        event: &GridEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            GridEvent::SelectionChanged => {
                self.visible_mark.clear();
                self.dismiss_note_hover(cx);
                self.sync_active_note_description(cx);
                self.dismiss_error_menu(window, cx);
                self.refresh_error_state(cx);
                self.refresh_stats(cx);
                self.follow_review(cx);
            }
            GridEvent::ViewportChanged => {
                self.dismiss_note_hover_on_viewport(window, cx);
                self.dismiss_error_menu(window, cx);
                self.schedule_cell_refresh(window, cx)
            }
            GridEvent::ZoomChanged => {
                self.dismiss_note_hover(cx);
                let zoom = SheetZoom::from_factor(self.grid.read(cx).zoom());
                if let Some(document) = self.documents.active_mut() {
                    document.set_zoom(zoom);
                }
                cx.notify();
            }
            GridEvent::EditChanged => {
                self.dismiss_note_hover(cx);
                let read_only = self.documents.active().is_some_and(|d| d.read_only);
                if read_only && self.grid.read(cx).editor().is_some() {
                    self.grid.update(cx, |grid, cx| grid.take_edit(cx));
                    self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
                } else if self.editing_blocked() && self.grid.read(cx).editor().is_some() {
                    self.grid.update(cx, |grid, cx| grid.take_edit(cx));
                } else if self.grid.read(cx).editor().is_some() {
                    self.disarm_format_painter(crate::format_painter::Input::EditStarted, cx);
                }
                cx.notify();
            }
            GridEvent::EditRequested(_) if self.documents.active().is_some_and(|d| d.read_only) => {
                self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            }
            GridEvent::EditRequested(_) if self.editing_blocked() => {}
            GridEvent::EditRequested(pos) => {
                self.disarm_format_painter(crate::format_painter::Input::EditStarted, cx);
                // Unknown while a recalculation holds the workbook: editing an empty
                // text would clear the cell on Enter.
                let Some((text, filled)) = self
                    .documents
                    .active()
                    .and_then(|document| Some((document.workbook()?, document.sheet)))
                    .map(|(wb, sheet)| {
                        let text = wb.edit_text(sheet, *pos, zenkai_i18n::active().language());
                        (text, wb.is_spilled_over(sheet, *pos))
                    })
                else {
                    self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
                    return;
                };
                self.edit_in_cell(*pos, text, cx);
                if filled {
                    self.grid.update(cx, |grid, _| grid.enter_only_if_changed());
                }
            }
            GridEvent::Commit { pos, text } => {
                if let Some(sheet) = self.active_sheet() {
                    self.commit_text(sheet, *pos, text.clone(), window, cx);
                }
            }
            GridEvent::EntryRefused(entry) => {
                if let Some(error) = self.refusal_of(entry) {
                    self.notify_edit_error(&error, cx);
                }
            }
            GridEvent::CommitToSelection { pos, text, ranges } => {
                let Some(sheet) = self.active_sheet() else {
                    return;
                };
                let (pos, text, ranges) = (*pos, text.clone(), ranges.clone());
                let refused = self.refused_texts.clone();
                let previewed = total_cells(&ranges, Budget::Filled) <= MAX_TYPED_PREVIEW_CELLS;
                if previewed {
                    for range in &ranges {
                        self.show_typed(*range, &text, cx);
                    }
                }
                let dates = yearless_dates();
                self.edit_over(sheet, window, cx, move |wb, sheet| {
                    refused.keep_if_refused(&text, wb, |wb| {
                        in_every_area(wb, &ranges, Budget::Filled, |wb, range| {
                            wb.fill_typed(sheet, pos, &text, range, dates)
                        })
                    })?;
                    wb.areas_around_skipped(sheet, &ranges)
                });
            }
            GridEvent::ClearRequested(ranges) => {
                let Some(sheet) = self.active_sheet() else {
                    return;
                };
                let ranges = ranges.clone();
                self.edit_over(sheet, window, cx, move |wb, sheet| {
                    in_every_area(wb, &ranges, Budget::Unlimited, |wb, range| {
                        wb.clear(sheet, range)
                    })?;
                    wb.areas_around_skipped(sheet, &ranges)
                });
            }
            GridEvent::Jump { direction, extend } => self.jump(*direction, *extend, cx),
            GridEvent::LinesResized { resize, areas } => {
                self.resize_lines(*resize, areas, window, cx)
            }
            GridEvent::FillRequested {
                source,
                target,
                gesture,
            } => {
                let Some(sheet) = self.active_sheet() else {
                    return;
                };
                let (source, target, gesture) = (*source, *target, *gesture);
                self.edit_on(sheet, window, cx, move |wb, sheet| {
                    let direction = FillDirection::between(source, target);
                    let mode = fill_handle::mode_for(wb, sheet, source, direction, gesture);
                    wb.extend(sheet, source, target, mode)
                });
            }
            GridEvent::FillDownRequested { source, gesture } => {
                self.fill_down_to_data(*source, *gesture, window, cx)
            }
            GridEvent::FillFeedbackChanged => self.update_fill_hint(cx),
            GridEvent::AutoFitRequested { axis, areas } => self.auto_fit(*axis, areas, window, cx),
            GridEvent::FilterButton(col) => {
                self.dismiss_note_hover(cx);
                self.open_filter_list(*col, window, cx);
            }
            GridEvent::EndRequested { extend } => {
                let Some(end) = self
                    .documents
                    .active()
                    .and_then(|document| Some((document.workbook()?, document.sheet)))
                    .map(|(wb, sheet)| wb.used_end(sheet))
                else {
                    return;
                };
                let extend = *extend;
                self.grid.update(cx, |grid, cx| {
                    let active = if extend { grid.selection().active } else { end };
                    grid.select(active, end, cx);
                });
            }
            GridEvent::FormatPainterPaint(target) => {
                self.paint_format_range(*target, window, cx);
            }
            GridEvent::FormatPainterCancelled => {
                self.handle_format_painter_esc(cx);
            }
            GridEvent::NoteHoverChanged(cell) => {
                self.on_note_hover_cell(*cell, cx);
            }
            GridEvent::NoteHoverDismissed => {
                self.dismiss_note_hover(cx);
            }
        }
    }

    fn jump(&mut self, direction: Direction, extend: bool, cx: &mut Context<Self>) {
        let Some(document) = self.documents.active() else {
            return;
        };
        let Some(workbook) = document.workbook() else {
            return;
        };
        let sheet = document.sheet;
        let selection = self.grid.read(cx).selection();
        let from = if extend {
            selection.corner
        } else {
            selection.active
        };
        let used_end = workbook.used_end(sheet);
        let Some(contents) = document::contents_of(&workbook, sheet) else {
            return;
        };
        let target = jump_target(from, direction, used_end, |pos| contents(pos).is_filled());
        self.grid.update(cx, |grid, cx| {
            let active = if extend { selection.active } else { target };
            grid.select(active, target, cx);
        });
    }

    fn edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Workbook) -> Result<(), EngineError> + Send + 'static,
    ) -> bool {
        if self.prompts.blocks_input() || self.editing_blocked() {
            return false;
        }
        self.disarm_format_painter(crate::format_painter::Input::OtherEdit, cx);
        self.edit_keeping_format_painter(window, cx, edit)
    }

    // `edit` is given the place its sheet has when it runs.
    fn edit_on(
        &mut self,
        sheet: SheetId,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Workbook, SheetId) -> Result<(), EngineError> + Send + 'static,
    ) -> bool {
        let Some(document) = self.documents.active() else {
            return false;
        };
        let place = document.place_of(sheet);
        self.edit(window, cx, move |workbook| {
            let sheet = place.now(workbook)?;
            edit(workbook, sheet)
        })
    }

    fn edit_keeping_format_painter(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Workbook) -> Result<(), EngineError> + Send + 'static,
    ) -> bool {
        if self.prompts.blocks_input() || self.editing_blocked() {
            return false;
        }
        if self.refuse_read_only(cx) {
            return false;
        }
        self.cancel_filter_for_edit(cx);
        self.end_copy_mode(cx);
        let Some(id) = self.documents.active_id() else {
            return false;
        };
        self.edit_document(id, window, cx, edit)
    }

    // Any edit ends copy mode, as in Excel, so a later paste never reads cells or sheets that
    // changed since the copy. `edit_document` does not: it may write to a workbook off screen.
    fn end_copy_mode(&mut self, cx: &mut Context<Self>) {
        if self.clipboard_source.take().is_some() {
            self.grid.update(cx, |grid, cx| grid.set_marquee(&[], cx));
        }
    }

    fn edit_document(
        &mut self,
        id: WorkbookId,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Workbook) -> Result<(), EngineError> + Send + 'static,
    ) -> bool {
        if self.goal_seek_previews(id) {
            return false;
        }
        self.inserted_lines = None;
        let shown = self.documents.active_id() == Some(id);
        let Some(document) = self.documents.get_mut(id) else {
            return false;
        };
        if document.queue_user_edit(Box::new(edit)).is_err() {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return false;
        }
        if shown {
            window.set_window_title(&self.documents.shown_title());
        }
        self.cancel_copy_of(id, cx);
        self.flush_edits(id, cx);
        true
    }

    fn show_typed(&mut self, range: Range, text: &str, cx: &mut Context<Self>) {
        if let Some(document) = self.documents.active() {
            self.previews.add(
                document.generation(),
                document.sheet,
                range,
                text.to_string().into(),
            );
        }
        self.grid
            .update(cx, |grid, cx| grid.show_typed(range, text, cx));
    }

    fn flush_edits(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let quiet = std::mem::take(&mut self.quiet_next_batch);
        let shown = self.documents.active_id() == Some(id);
        let Some(document) = self.documents.get_mut(id) else {
            return;
        };
        let quiet = quiet || !document.has_queued_edits();
        let Some((shared, edits)) = document.take_batch() else {
            return;
        };
        if shown {
            // The totals would mix values from before and after the edit.
            self.stats_jobs.cancel();
        }
        let mut layouts = document.take_layouts_before_batch();
        let sheet_to_show = document.sheet_to_show();
        let generation = document.generation();
        let stale = StaleRequest {
            slot: document.stale_slot(),
            sheet: document.sheet,
            formulas: self.show_formulas,
            viewport: self.grid.read(cx).cached_ranges(),
        };
        self.previews.batch_started(generation);
        if !quiet {
            self.busy = Some(t!("busy.calculating").into());
            self.start_long_job(LongJob::Calculating, cx);
        }
        let started = Instant::now();
        cx.spawn(async move |this, cx| {
            let (errors, layouts, wrote_nothing, sheet_after_batch, rules_left_out) = cx
                .background_executor()
                .spawn(async move {
                    let count = edits.len();
                    let before = EditTrace::of(&document::read_shared(&shared));
                    let errors = document::run_batch_serving(&shared, edits, Some(stale));
                    let workbook = document::read_shared(&shared);
                    let wrote_nothing = before.nothing_written(&workbook, count, &errors);
                    layouts.follow(&workbook);
                    let sheet_after_batch = sheet_to_show.take(&workbook);
                    let rules_left_out = workbook.conditional_formatting_rules_left_out() != 0;
                    (
                        errors,
                        layouts,
                        wrote_nothing,
                        sheet_after_batch,
                        rules_left_out,
                    )
                })
                .await;
            let update = this.update(cx, |this, cx| {
                this.previews.batch_finished(generation);
                let shown = this.documents.active_id() == Some(id);
                this.finish_filter_job(id, cx);
                this.finish_rotation_job(id, cx);
                let typed_on = this.sheet_typed_on(id, cx);
                let Some(document) = this.documents.get_mut(id) else {
                    this.show_texts_refused_by_the_batch(cx);
                    this.abandon_removal(id, cx);
                    this.abandon_paste_special(id, cx);
                    this.abandon_rotation_job(id, cx);
                    this.abandon_fill_down(id, cx);
                    this.abandon_lines_inserting(id);
                    this.abandon_condfmt(id, cx);
                    this.abandon_text_split(id, cx);
                    this.abandon_fill_series(id, cx);
                    this.abandon_conversion(id, cx);
                    this.abandon_note_deletes(id);
                    this.clear_calculating(quiet, cx);
                    return;
                };
                let sheets_before = document.sheets.len();
                let sheet_before = document.sheet;
                let lossy_state = |document: &Document| {
                    document
                        .csv
                        .as_ref()
                        .map(|binding| (binding.introduced, binding.log.clone()))
                };
                let lossy_before = lossy_state(document);
                if !document.finish_batch(generation) {
                    this.show_texts_refused_by_the_batch(cx);
                    this.abandon_find_replace(id);
                    this.abandon_removal(id, cx);
                    this.abandon_paste_special(id, cx);
                    this.abandon_rotation_job(id, cx);
                    this.abandon_fill_down(id, cx);
                    this.abandon_lines_inserting(id);
                    this.abandon_condfmt(id, cx);
                    this.abandon_text_split(id, cx);
                    this.abandon_fill_series(id, cx);
                    this.abandon_conversion(id, cx);
                    this.abandon_note_deletes(id);
                    this.clear_calculating(quiet, cx);
                    return;
                }
                document.keep_layouts(layouts);
                if wrote_nothing && document.forget_refused_batch() {
                    this.retitle = true;
                }
                let lossy_changed = lossy_state(document) != lossy_before;
                let sheets_version = document.sheets_version();
                let left_hidden = document.take_left_hidden();
                let review = document.finish_review();
                let typing = Typing::after_change(typed_on, document);
                if let Some(target) = sheet_after_batch
                    && errors.is_empty()
                    && typing != Typing::OnItsSheet
                {
                    document.sheet = target;
                    document.keep_sheet_shown();
                }
                let sheet_changed =
                    document.sheet != sheet_before || document.sheets.len() != sheets_before;
                if document.sheets_stale() {
                    this.wait_for_workbook(id, cx);
                }
                this.last_recalc = Some(started.elapsed());
                this.close_sheet_dialogs_gone_stale(generation, sheets_version);
                // Before the error of an edit, which takes the card.
                this.follow_rules_left_out(id, rules_left_out, cx);
                if let Some(name) = left_hidden {
                    this.notify(
                        Severity::Info,
                        t!("notice.hidden_sheet_left", name = name),
                        cx,
                    );
                }
                if let Some(error) = errors.first() {
                    this.notify_edit_error(error, cx);
                }
                this.show_texts_refused_by_the_batch(cx);
                let marks_changed = review.as_ref().is_some_and(|review| review.marks_changed);
                if let Some(caught_up) = review {
                    this.review_caught_up(caught_up, cx);
                }
                if shown {
                    if sheet_changed || typing == Typing::SheetGone {
                        this.check_format_painter_source_sheet(cx);
                        this.show_changed_sheets(typing, cx);
                    } else {
                        // Edits can insert rows, resize, merge or freeze; refresh the
                        // layout without moving the selection.
                        let view = this.shown_sheet_view(cx);
                        this.grid.update(cx, |grid, cx| grid.update_view(view, cx));
                        this.sync_active_note_description(cx);
                    }
                    this.finish_pending_paints(id, generation, true, cx);
                    if marks_changed {
                        this.sync_review_marks(cx);
                    }
                    this.refresh_cells(cx);
                    this.refresh_stats(cx);
                    this.refresh_chart();
                } else {
                    this.finish_pending_paints(id, generation, false, cx);
                }
                this.forget_find_results_of(id);
                this.clear_calculating(quiet, cx);
                this.finish_removal(id, cx);
                this.finish_paste_special(id, cx);
                this.finish_text_split(id, cx);
                this.finish_fill_down(id, cx);
                this.finish_lines_inserting(id, cx);
                this.finish_insert_undo(id, cx);
                this.finish_condfmt(id, cx);
                this.finish_find_replace(id, cx);
                this.finish_fill_series(id, cx);
                this.finish_conversion(id, cx);
                this.finish_note_deletes(id, cx);
                this.finish_undo_transient(id, cx);
                this.flush_edits(id, cx);
                if lossy_changed {
                    // A crash must not drop that the CSV's formatting changed while its recovery
                    // copy keeps it.
                    this.persist_session(cx);
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during recalc");
            }
        })
        .detach();
    }

    // Another document may still be recalculating; the label stays until all are done.
    fn clear_calculating(&mut self, quiet: bool, cx: &mut Context<Self>) {
        if !quiet {
            self.job_pill.end(LongJob::Calculating);
        }
        if !self.documents.iter().any(Document::has_pending) {
            self.clear_busy(t!("busy.calculating"), cx);
        }
    }

    pub(crate) fn start_long_job(&mut self, job: LongJob, cx: &mut Context<Self>) {
        self.job_pill.start(job, Instant::now());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOW_AFTER).await;
            if let Err(error) = this.update(cx, |_, cx| cx.notify()) {
                tracing::debug!(%error, "workspace closed before the progress pill");
            }
        })
        .detach();
    }

    pub(crate) fn end_long_job(&mut self, job: LongJob, cx: &mut Context<Self>) {
        self.job_pill.end(job);
        cx.notify();
    }

    fn busy_label(&self) -> Option<SharedString> {
        match self.open_loads.newest_label() {
            Some(label) => Some(label.to_owned().into()),
            None => self.busy.clone(),
        }
    }

    fn clear_busy(&mut self, label: &str, cx: &mut Context<Self>) {
        if self
            .busy
            .as_ref()
            .is_some_and(|busy| busy.as_ref() == label)
        {
            self.busy = None;
            cx.notify();
        }
    }

    fn announce_interface_size(&mut self, cx: &mut Context<Self>) {
        self.notify(
            Severity::Info,
            t!(
                "notice.interface_size",
                percent = interface_scale::shown(cx).percent()
            ),
            cx,
        );
    }

    fn export_csv(
        &mut self,
        id: WorkbookId,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_to_save_a_preview(id, window, cx) {
            return;
        }
        let Some(document) = self.documents.get_mut(id) else {
            self.save_ended(id, false, window, cx);
            return;
        };
        let (sheet, sheets) = (document.sheet, document.sheets.len());
        let Some(shared) = document.begin_file_job(FileJob::Saving) else {
            let reason = file_job_refusal(document.file_job());
            self.notify(Severity::Warning, reason, cx);
            self.save_ended(id, false, window, cx);
            return;
        };
        let generation = document.generation();
        self.busy = Some(t!("busy.saving").into());
        self.start_long_job(LongJob::Saving, cx);
        cx.spawn_in(window, async move |this, cx| {
            let gathered = cx
                .background_executor()
                .spawn(async move {
                    let shown = csv_io::gather_export(&shared, sheet)?;
                    let size = ExportSize::of(&shown);
                    Ok::<_, EngineError>((shown, size))
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.clear_busy(t!("busy.saving"), cx);
                this.end_long_job(LongJob::Saving, cx);
                let export = CsvExport {
                    id,
                    path,
                    sheets,
                    generation,
                };
                match gathered {
                    Err(error) => this.export_ended(export, Err(error), window, cx),
                    Ok((shown, size)) if size.needs_confirmation() => {
                        this.confirm_large_export(export, shown, size, window, cx)
                    }
                    Ok((shown, _)) => this.write_export(export, shown, window, cx),
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during export");
            }
        })
        .detach();
    }

    fn confirm_large_export(
        &mut self,
        export: CsvExport,
        shown: ShownCells,
        size: ExportSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let detail = t!(
            "export.large_detail",
            rows = size.rows,
            columns = size.columns,
            size = human_size(size.bytes),
            cells = size.cells
        );
        let answer = self.ask(
            PromptLevel::Warning,
            t!("export.large_title"),
            Some(&detail),
            &[t!("button.cancel"), t!("button.export")],
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let choice = answer.await;
            let update = this.update_in(cx, |this, window, cx| {
                if choice == Some(1) {
                    this.write_export(export, shown, window, cx)
                } else {
                    cx.background_executor()
                        .spawn(async move { drop(shown) })
                        .detach();
                    this.export_ended(export, Err(EngineError::Cancelled), window, cx)
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during export prompt");
            }
        })
        .detach();
    }

    fn write_export(
        &mut self,
        export: CsvExport,
        shown: ShownCells,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.export_cancels.insert(export.id, Arc::clone(&cancel));
        self.busy = Some(t!("busy.saving").into());
        self.start_long_job(LongJob::Saving, cx);
        cx.spawn_in(window, async move |this, cx| {
            let target = export.path.clone();
            let written = cx
                .background_executor()
                .spawn(async move { csv_io::write_csv_file(&target, &shown, &cancel) })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.export_cancels.remove(&export.id);
                this.clear_busy(t!("busy.saving"), cx);
                this.end_long_job(LongJob::Saving, cx);
                this.export_ended(export, written, window, cx);
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during export");
            }
        })
        .detach();
    }

    fn export_ended(
        &mut self,
        export: CsvExport,
        written: Result<(), EngineError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let CsvExport {
            id,
            path,
            sheets,
            generation,
        } = export;
        let mut follow_up = AfterJob::Nothing;
        if let Some(document) = self.documents.get_mut(id) {
            document.end_file_job(generation);
            // A save pressed meanwhile still owes the workbook file: a CSV is not it.
            follow_up = document.settle_save(generation, JobEnd::Autosaved);
        }
        self.csv_export_ended(id, &path, sheets, written, window, cx);
        if follow_up == AfterJob::SaveAgain {
            self.save_again(id, window, cx);
        }
    }

    fn cancel_export(&mut self, _: &CancelExport, _: &mut Window, _: &mut Context<Self>) {
        for cancel in self.export_cancels.values() {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    // The list is read and written off the UI thread; a failure only loses the list.
    fn load_recent(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let recent = cx
                .background_executor()
                .spawn(async { recent::load() })
                .await;
            if let Err(error) = this.update(cx, |this, cx| {
                // Files opened while the list was loading stay in front.
                let opened_meanwhile = !this.recent.is_empty();
                this.recent = this
                    .recent
                    .iter()
                    .rev()
                    .fold(recent, |list, path| recent::with(&list, path));
                if opened_meanwhile {
                    this.save_recent(cx);
                }
                cx.notify();
            }) {
                tracing::debug!(%error, "workspace closed while loading recent files");
            }
        })
        .detach();
    }

    fn remember_recent(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.recent = recent::with(&self.recent, path);
        self.save_recent(cx);
    }

    // Saves can finish out of order; each carries a generation and only the newest
    // one is written.
    fn save_recent(&mut self, cx: &mut Context<Self>) {
        if self.persistence == Persistence::Off {
            return;
        }
        let generation = self.recent_saves.fetch_add(1, Ordering::SeqCst) + 1;
        let latest = self.recent_saves.clone();
        let list = self.recent.clone();
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = recent::save(&list, generation, &latest) {
                    tracing::warn!(%error, "could not save the recent files list");
                }
            })
            .detach();
    }

    fn open_recent(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.recent.get(index).cloned() else {
            return;
        };
        self.open_path(path, window, cx);
    }

    fn open(&mut self, _: &Open, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_and_open(window, cx);
    }

    fn pick_and_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("dialog.open_button").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = match paths.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                Ok(Err(error)) => {
                    tracing::warn!(%error, "open dialog failed");
                    None
                }
                Err(error) => {
                    tracing::warn!(%error, "open dialog dropped");
                    None
                }
            };
            if let Some(path) = chosen
                && let Err(error) =
                    this.update_in(cx, |this, window, cx| this.open_path(path, window, cx))
            {
                tracing::debug!(%error, "workspace closed during open dialog");
            }
        })
        .detach();
    }

    fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_during_goal_seek_preview(cx) {
            return;
        }
        // Text typed in a cell or in the formula bar is entered before saving, as in Excel. What
        // cannot be entered now would be missing from the file, so then nothing is saved.
        if !self.enter_typed_text(window, cx) {
            return;
        }
        if let Some(id) = self.documents.shown_text().map(|text| text.id) {
            self.save_text(id, window, cx);
            return;
        }
        let Some(id) = self.documents.active_id() else {
            return;
        };
        let Some(document) = self.documents.get_mut(id) else {
            return;
        };
        if document.is_following_up() {
            return;
        }
        if document.file_job() != FileJob::Idle {
            document.request_save();
        } else if document.has_pending() {
            self.save_again(id, window, cx);
        } else {
            self.save_document(id, window, cx);
        }
    }

    // After an edit batch or another file job the save cannot start yet; it waits for them,
    // and gives up after a while so a stuck job never leaves a wait running forever.
    fn save_again(&mut self, id: WorkbookId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get_mut(id) else {
            return;
        };
        if !document.begin_follow_up() {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let started = Instant::now();
            loop {
                let waiting = this.update_in(cx, |this, window, cx| {
                    let Some(document) = this.documents.get_mut(id) else {
                        return false;
                    };
                    if this.lifecycle == Lifecycle::Closing {
                        document.clear_pending_save();
                        return false;
                    }
                    if document.has_pending() || document.file_job() != FileJob::Idle {
                        if started.elapsed() < SAVE_AGAIN_LIMIT {
                            return true;
                        }
                        let reason = file_job_refusal(document.file_job());
                        document.clear_pending_save();
                        this.notify(Severity::Warning, reason, cx);
                        return false;
                    }
                    document.clear_pending_save();
                    this.save_document(id, window, cx);
                    false
                });
                match waiting {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(error) => {
                        tracing::debug!(%error, "workspace closed while a save waited");
                        break;
                    }
                }
                cx.background_executor().timer(SAVE_AGAIN_POLL).await;
            }
        })
        .detach();
    }

    fn save_document(&mut self, id: WorkbookId, window: &mut Window, cx: &mut Context<Self>) {
        if self.documents.text(id).is_some() {
            self.save_text(id, window, cx);
            return;
        }
        if self.refuse_during_save_as(id, cx) {
            return;
        }
        if self.refuse_to_save_a_preview(id, window, cx) {
            return;
        }
        let Some(document) = self.documents.get(id) else {
            self.save_ended(id, false, window, cx);
            return;
        };
        let must_rename =
            document.may_lose_unseen_content() || document.is_macro_enabled() || document.read_only;
        match (document.path.clone(), document.csv.clone()) {
            (Some(path), Some(binding)) if !must_rename => {
                self.save_csv(id, path, binding, ChangedFile::Ask, window, cx)
            }
            (Some(path), None) if !must_rename => self.save_to(
                id,
                path,
                Some(Overwrite::InPlace),
                ChangedFile::Ask,
                window,
                cx,
            ),
            (Some(path), _) if document.is_macro_enabled() && !document.read_only => {
                self.offer_save_without_macros(id, path, window, cx)
            }
            (Some(_), _) => {
                let detail = if document.read_only {
                    t!("save.read_only_detail").to_string()
                } else {
                    let lost = document::labels(document.unseen_losses());
                    t!("save.loses_detail", list = lost)
                };
                self.offer_save_as(id, &detail, window, cx);
            }
            (None, _) => self.save_as_dialog(id, window, cx),
        }
    }

    fn offer_save_as(
        &mut self,
        id: WorkbookId,
        detail: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = self.ask(
            PromptLevel::Warning,
            t!("save.cannot_save_title"),
            Some(detail),
            &[t!("button.save_as"), t!("button.cancel")],
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let choice = answer.await;
            let update = this.update_in(cx, |this, window, cx| {
                if choice == Some(0) {
                    this.save_as_dialog(id, window, cx)
                } else {
                    this.save_ended(id, false, window, cx)
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during save prompt");
            }
        })
        .detach();
    }

    fn save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_during_goal_seek_preview(cx) {
            return;
        }
        if !self.enter_typed_text(window, cx) {
            return;
        }
        if let Some(id) = self.documents.shown_text().map(|text| text.id) {
            self.save_text_as(id, window, cx);
        } else if let Some(id) = self.documents.active_id() {
            self.save_as_dialog(id, window, cx);
        }
    }

    fn save_as_dialog(&mut self, id: WorkbookId, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_to_save_a_preview(id, window, cx) {
            return;
        }
        if !self.begin_save_as(id, cx) {
            return;
        }
        let Some(document) = self.documents.get(id) else {
            self.save_as_flows.finish(id);
            self.save_ended(id, false, window, cx);
            return;
        };
        let directory = document
            .path
            .as_ref()
            .and_then(|p| p.parent().map(PathBuf::from))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        let suggested = document
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map_or_else(
                || {
                    document
                        .name_with_marker()
                        .trim_start_matches("• ")
                        .to_string()
                },
                |stem| {
                    // A CSV saved as .xlsx is a new file of its own, not a copy of the CSV.
                    if document.csv.is_some() {
                        stem.to_string_lossy().into_owned()
                    } else {
                        files::copy_stem(&stem.to_string_lossy())
                    }
                },
            );
        let path = cx.prompt_for_new_path(&directory, Some(&format!("{suggested}.xlsx")));
        cx.spawn_in(window, async move |this, cx| {
            let chosen = match path.await {
                Ok(Ok(Some(path))) => Some(path),
                Ok(Ok(None)) => None,
                Ok(Err(error)) => {
                    tracing::warn!(%error, "save dialog failed");
                    None
                }
                Err(error) => {
                    tracing::warn!(%error, "save dialog dropped");
                    None
                }
            };
            let update = this.update_in(cx, |this, window, cx| match chosen {
                Some(path) => this.confirm_target(id, path, window, cx),
                None => {
                    this.save_as_flows.finish(id);
                    this.save_ended(id, false, window, cx);
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during save dialog");
            }
        })
        .detach();
    }

    fn confirm_target(
        &mut self,
        id: WorkbookId,
        chosen: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = match self.documents.get(id) {
            Some(document) => document.path.clone(),
            None => {
                self.save_as_flows.finish(id);
                self.save_ended(id, false, window, cx);
                return;
            }
        };
        self.save_as_flows.start_checking(id);
        let delimited = files::is_delimited_text(&chosen);
        let path = if delimited {
            chosen.clone()
        } else {
            files::xlsx_target(&chosen)
        };
        let renamed = path != chosen;
        cx.spawn_in(window, async move |this, cx| {
            let target = path.clone();
            let probed = source.clone();
            let probe = cx
                .background_executor()
                .spawn(async move { files::probe_target(probed.as_deref(), &target) })
                .await;
            let checked = save_flow::CheckedTarget {
                path,
                source,
                probe,
            };
            let update = this.update_in(cx, |this, window, cx| {
                if delimited {
                    this.decide_export(id, checked, window, cx)
                } else {
                    this.decide_target(id, renamed, checked, window, cx)
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while checking the save target");
            }
        })
        .detach();
    }

    fn decide_export(
        &mut self,
        id: WorkbookId,
        checked: save_flow::CheckedTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let save_flow::CheckedTarget {
            path,
            source,
            probe,
        } = checked;
        self.save_as_flows.finish(id);
        let Some(document) = self.documents.get(id) else {
            self.save_ended(id, false, window, cx);
            return;
        };
        if source != document.path {
            self.notify(Severity::Warning, t!("save.target_stale"), cx);
            self.save_ended(id, false, window, cx);
            return;
        }
        let protected = document.read_only || document.may_lose_unseen_content();
        match (delimited_action(&probe), document.csv.clone()) {
            (DelimitedAction::SaveInPlace, Some(_)) if protected => {
                self.notify(Severity::Error, t!("save.original_protected"), cx);
                self.save_ended(id, false, window, cx);
            }
            (DelimitedAction::SaveInPlace, Some(binding)) => {
                self.save_csv(id, path, binding, ChangedFile::Ask, window, cx)
            }
            _ => self.export_csv(id, path, window, cx),
        }
    }

    fn decide_target(
        &mut self,
        id: WorkbookId,
        renamed: bool,
        checked: save_flow::CheckedTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let save_flow::CheckedTarget {
            path,
            source,
            probe,
        } = checked;
        self.save_as_flows.finish(id);
        let Some(document) = self.documents.get(id) else {
            self.save_ended(id, false, window, cx);
            return;
        };
        if source != document.path {
            self.notify(Severity::Warning, t!("save.target_stale"), cx);
            self.save_ended(id, false, window, cx);
            return;
        }
        let action = target_action(
            &probe,
            renamed,
            document.is_macro_enabled() || document.read_only,
            document.may_lose_unseen_content(),
        );
        match action {
            TargetAction::RefuseOriginal => {
                self.notify(Severity::Error, t!("save.original_protected"), cx);
                self.save_ended(id, false, window, cx);
            }
            TargetAction::ConfirmReplacingOriginal => {
                let lost = document.unseen_losses().to_vec();
                self.confirm_replace(id, path, Replacing::Original(lost), window, cx);
            }
            TargetAction::SaveOverOriginal => self.save_to(
                id,
                path,
                Some(Overwrite::Original),
                ChangedFile::Ask,
                window,
                cx,
            ),
            TargetAction::ConfirmReplacingExisting => {
                self.confirm_replace(id, path, Replacing::Existing, window, cx);
            }
            TargetAction::SaveNew => self.save_to(id, path, None, ChangedFile::Ask, window, cx),
        }
    }

    fn confirm_replace(
        &mut self,
        id: WorkbookId,
        path: PathBuf,
        replacing: Replacing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, detail, overwrite) = match replacing {
            Replacing::Existing => (
                t!("save.replace_existing_title"),
                t!("save.replace_existing_detail", path = path.display()),
                None,
            ),
            Replacing::Original(lost) => (
                t!("save.replace_original_title"),
                t!(
                    "save.replace_original_detail",
                    list = document::labels(&lost)
                ),
                Some(Overwrite::Confirmed(lost)),
            ),
        };
        let answer = self.ask(
            PromptLevel::Critical,
            title,
            Some(&detail),
            &[t!("button.cancel"), t!("button.replace")],
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let choice = answer.await;
            let update = this.update_in(cx, |this, window, cx| {
                if choice == Some(1) {
                    this.save_to(id, path, overwrite, ChangedFile::Ask, window, cx)
                } else {
                    this.save_ended(id, false, window, cx)
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during replace prompt");
            }
        })
        .detach();
    }

    fn confirm_changed_file(
        &mut self,
        id: WorkbookId,
        path: PathBuf,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self
            .documents
            .get(id)
            .map(Document::name)
            .unwrap_or_default();
        let answer = self.ask(
            PromptLevel::Warning,
            &t!("save.changed_on_disk_title", name = name),
            Some(t!("save.changed_on_disk_detail")),
            &changed_file_answers(),
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let choice = answer.await;
            let update = this.update_in(cx, |this, window, cx| match choice {
                Some(CHANGED_FILE_REPLACE) => match this
                    .documents
                    .get(id)
                    .and_then(|d| d.csv.clone())
                {
                    Some(binding) => {
                        this.save_csv(id, path, binding, ChangedFile::Replace, window, cx)
                    }
                    None => {
                        this.save_to(id, path, Some(overwrite), ChangedFile::Replace, window, cx)
                    }
                },
                Some(CHANGED_FILE_SAVE_AS) => this.save_as_dialog(id, window, cx),
                _ => this.save_ended(id, false, window, cx),
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during changed file prompt");
            }
        })
        .detach();
    }

    fn save_to(
        &mut self,
        id: WorkbookId,
        path: PathBuf,
        // None for a file Save As gave a name of its own.
        overwrite: Option<Overwrite>,
        changed: ChangedFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_to_save_a_preview(id, window, cx) {
            return;
        }
        let Some(document) = self.documents.get_mut(id) else {
            self.save_ended(id, false, window, cx);
            return;
        };
        let Some(shared) = document.begin_file_job(FileJob::Saving) else {
            let reason = file_job_refusal(document.file_job());
            self.notify(Severity::Warning, reason, cx);
            self.save_ended(id, false, window, cx);
            return;
        };
        let chosen = document.chosen_in_window();
        let edits_at_start = document.edit_count();
        let generation = document.generation();
        let guard = document.file_guard();
        let obsolete_copy = self
            .recovery_dir
            .as_deref()
            .map(|directory| recovery::document_file(directory, id));
        self.busy = Some(t!("busy.saving").into());
        self.start_long_job(LongJob::Saving, cx);
        cx.spawn_in(window, async move |this, cx| {
            let target = path.clone();
            let result =
                cx.background_executor()
                    .spawn(async move {
                        chosen.settle(&shared);
                        let saved = match overwrite {
                            None => document::write_document_copy(&shared, &target, save_xlsx).map(
                                |copy| Saved::Written {
                                    kept: copy.kept,
                                    lacks: copy.lacks,
                                },
                            ),
                            Some(overwrite) => document::save_document_file(
                                &shared,
                                &target,
                                overwrite.accepted(),
                                changed,
                                guard,
                                save_xlsx,
                            )
                            .map(|saved| match saved {
                                DocumentSave::Written { kept } => Saved::Written {
                                    kept,
                                    lacks: Vec::new(),
                                },
                                DocumentSave::Refused { dropped } => {
                                    Saved::Refused { dropped, overwrite }
                                }
                                DocumentSave::BaseChanged => Saved::BaseChanged { overwrite },
                            }),
                        };
                        if let (Ok(Saved::Written { .. }), Some(copy)) = (&saved, &obsolete_copy) {
                            recovery::remove(copy);
                        }
                        saved
                    })
                    .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.clear_busy(t!("busy.saving"), cx);
                this.end_long_job(LongJob::Saving, cx);
                let shown = this.documents.active_id() == Some(id);
                let wrote = matches!(result, Ok(Saved::Written { .. }));
                let mut follow_up = AfterJob::Nothing;
                let current = this.documents.get_mut(id).is_some_and(|document| {
                    document.end_file_job(generation);
                    let current = document.is_current(generation);
                    if current {
                        let end = if wrote {
                            JobEnd::Saved {
                                edited_meanwhile: document.edit_count() != edits_at_start,
                            }
                        } else {
                            JobEnd::Failed
                        };
                        follow_up = document.settle_save(generation, end);
                    }
                    current
                });
                let Some(document) = this.documents.get_mut(id).filter(|_| current) else {
                    if let Err(error) = result {
                        this.notify_failure(save_failure(&path, &error), cx);
                    }
                    this.save_ended(id, false, window, cx);
                    return;
                };
                let fully_saved;
                match result {
                    Ok(Saved::Written { kept, lacks }) => {
                        document.saved_over_file(kept);
                        document.path = Some(path);
                        // Save As an .xlsx makes the document that file, no longer the CSV.
                        document.csv = None;
                        let edited_meanwhile = document.edit_count() != edits_at_start;
                        document.dirty = edited_meanwhile;
                        fully_saved = !edited_meanwhile;
                        if shown {
                            window.set_window_title(&this.documents.shown_title());
                        }
                        match document::copy_lacks_notice(&lacks) {
                            Some(notice) => this.notify(Severity::Warning, notice, cx),
                            None => this.notify(Severity::Info, t!("notice.saved"), cx),
                        }
                    }
                    // Nothing was written; the file on disk is as it was.
                    Ok(Saved::Refused { dropped, overwrite }) => {
                        this.flush_edits(id, cx);
                        match overwrite {
                            Overwrite::InPlace => {
                                let list = document::labels(&dropped);
                                let detail = t!("save.loses_detail", list = list);
                                this.offer_save_as(id, &detail, window, cx);
                            }
                            Overwrite::Original | Overwrite::Confirmed(_) => {
                                let replacing = Replacing::Original(dropped);
                                this.confirm_replace(id, path, replacing, window, cx);
                            }
                        }
                        return;
                    }
                    Ok(Saved::BaseChanged { overwrite }) => {
                        this.flush_edits(id, cx);
                        this.confirm_changed_file(id, path, overwrite, window, cx);
                        return;
                    }
                    Err(error) => {
                        let elsewhere = offers_another_location(&error);
                        let asks_again = elsewhere && document.path.as_ref() == Some(&path);
                        let failure = save_failure(&path, &error);
                        this.notify_failure(
                            match elsewhere {
                                true => offer_another_location(failure),
                                false => failure,
                            },
                            cx,
                        );
                        this.flush_edits(id, cx);
                        // Locked by another program or read-only: offer Save As right away,
                        // unless this already was a new location picked in Save As.
                        if asks_again && shown {
                            this.save_as_dialog(id, window, cx);
                        } else {
                            this.save_ended(id, false, window, cx);
                        }
                        return;
                    }
                }
                this.retire_recovery_copy(id, cx);
                this.flush_edits(id, cx);
                this.save_ended(id, fully_saved, window, cx);
                if follow_up == AfterJob::SaveAgain {
                    this.save_again(id, window, cx);
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during save");
            }
        })
        .detach();
    }

    fn new_workbook(&mut self, _: &NewWorkbook, window: &mut Window, cx: &mut Context<Self>) {
        self.create_document(window, cx);
    }

    fn style(&mut self, change: StyleChange, window: &mut Window, cx: &mut Context<Self>) {
        self.last_style = Some(change.clone());
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let areas = self.selected_areas(cx);
        let widens = matches!(change, StyleChange::NumberFormat(_));
        let grows = matches!(change, StyleChange::Wrap(true) | StyleChange::Rotation(_));
        self.edit_on(sheet, window, cx, move |wb, sheet| {
            in_areas_step(wb, &areas, Budget::Styled, |wb| {
                for range in &areas {
                    wb.apply_style(sheet, *range, change.clone())?;
                }
                if widens {
                    widen_for_numbers(wb, sheet, &areas)?;
                }
                if grows {
                    grow_rows(wb, sheet, &areas)?;
                }
                Ok(())
            })
        });
    }

    fn toggle_flag(
        &mut self,
        read: fn(&CellStyle) -> bool,
        make: fn(bool) -> StyleChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = self.grid.read(cx).selection().active;
        let current = self
            .documents
            .active()
            .and_then(|document| Some((document.workbook()?, document.sheet)))
            .is_some_and(|(wb, sheet)| read(&wb.cell(sheet, active).style));
        self.style(make(!current), window, cx);
    }

    // Ctrl+Shift+> and < move through Excel's font size list from the active cell's size.
    fn step_font_size(&mut self, grow: bool, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.grid.read(cx).selection().active;
        let current = self
            .documents
            .active()
            .and_then(|document| Some((document.workbook()?, document.sheet)))
            .and_then(|(wb, sheet)| wb.cell(sheet, active).style.font_size)
            .unwrap_or(11.0);
        let next = if grow {
            STANDARD_SIZES
                .iter()
                .find(|size| f32::from(**size) > current)
        } else {
            STANDARD_SIZES
                .iter()
                .rev()
                .find(|size| f32::from(**size) < current)
        };
        if let Some(size) = next {
            self.style(
                StyleChange::FontSize(FontSize::from_whole_points(*size)),
                window,
                cx,
            );
        }
    }

    // Checked before anything changes, so a refused command keeps the copy frames and the
    // selection as they were.
    fn refuse_read_only(&mut self, cx: &mut Context<Self>) -> bool {
        let read_only = self
            .documents
            .sheet_on_screen()
            .is_some_and(|document| document.read_only);
        if read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
        }
        read_only
    }

    fn copy(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        if cut && self.refuse_read_only(cx) {
            return;
        }
        let lines = if cut {
            None
        } else {
            line_edit::copyable_lines(&self.selected_areas(cx))
        };
        let (range, marquee) = match &lines {
            Some(lines) => (
                lines.hull,
                lines.runs.iter().map(|run| run.range()).collect::<Vec<_>>(),
            ),
            None => {
                let Some(range) = self.single_area(cx) else {
                    return;
                };
                (range, vec![range])
            }
        };
        self.disarm_format_painter(crate::format_painter::Input::CopyOrCut, cx);
        // A copy still running in the background must not land over this newer one.
        self.running_copy.supersede();
        self.drop_waiting_paste(cx);
        let Some(document) = self.documents.active() else {
            return;
        };
        let sheet = document.sheet;
        let Some(end) = document.workbook().map(|workbook| workbook.used_end(sheet)) else {
            self.finish_copy(None, sheet, &marquee, cx);
            return;
        };
        let scope = self.visible_mark.copy_scope();
        let layout = self.grid.read(cx).layout();
        let hidden_rows = filtered_out(self.filter_view());
        let selected = match &lines {
            Some(lines) => CopyShape::of_lines(lines.axis, &lines.runs, CopyScope::Plain, layout),
            None => CopyShape::whole(range),
        };
        // A filter can leave a run for every other row: too many are refused before any is
        // collected.
        let areas = selected
            .within(end)
            .shown_block_count(scope, layout, hidden_rows);
        if let Some(refused) = refused_for_areas(areas, cut) {
            self.finish_copy(Some(Ok(refused)), sheet, &marquee, cx);
            return;
        }
        let shape = match &lines {
            Some(lines) => CopyShape::of_lines(lines.axis, &lines.runs, scope, layout),
            None => CopyShape::of(range, scope, layout),
        }
        .leaving_out_rows(hidden_rows);
        // Several rectangles are several engine copies: they run off the UI thread, as a large
        // one does.
        let cells = shape.within(end).cell_count();
        if shape.block_count() > 1 || cells > clipboard::MAX_CELLS_COPIED_AT_ONCE {
            self.copy_in_background(range, marquee, shape, cut, window, cx);
            return;
        }
        let never = AtomicBool::new(false);
        let outcome = document
            .workbook()
            .map(|workbook| InternalClip::copy(&workbook, sheet, range, shape, cut, &never));
        self.finish_copy(outcome, sheet, &marquee, cx);
    }

    // The frames are drawn only on the sheet copied from: a switch while a copy runs keeps
    // the clip, as a switch after a copy does, but its frames belong to the other sheet.
    fn finish_copy(
        &mut self,
        outcome: Option<Result<CopyOutcome, EngineError>>,
        sheet: SheetId,
        marquee: &[Range],
        cx: &mut Context<Self>,
    ) {
        match outcome {
            None => self.notify(Severity::Warning, t!("notice.still_calculating"), cx),
            Some(Ok(CopyOutcome::NoCells)) => {
                self.notify(Severity::Info, t!("notice.no_cells_found"), cx);
            }
            Some(Ok(CopyOutcome::TooLarge)) => {
                self.notify(
                    Severity::Warning,
                    t!("notice.selection_too_large_to_copy"),
                    cx,
                );
            }
            Some(Ok(CopyOutcome::TooManyAreas)) => {
                self.notify(Severity::Warning, t!("notice.copy_too_many_areas"), cx);
            }
            Some(Ok(CopyOutcome::CutNeedsOneArea)) => {
                self.notify(Severity::Warning, t!("notice.cut_needs_one_area"), cx);
            }
            Some(Ok(CopyOutcome::Copied(clip))) => {
                cx.write_to_clipboard(ClipboardItem::new_string(clip.text.clone()));
                self.clipboard_source = Some(Arc::new(clip));
                self.left_copy = None;
                if self.active_sheet() == Some(sheet) {
                    self.grid
                        .update(cx, |grid, cx| grid.set_marquee(marquee, cx));
                }
            }
            Some(Err(error)) => self.notify_edit_error(&error, cx),
        }
    }

    fn select_visible_cells(&mut self, cx: &mut Context<Self>) {
        let Some(selection) = self.single_area(cx) else {
            return;
        };
        let shape = CopyShape::of(
            selection,
            CopyScope::VisibleOnly,
            self.grid.read(cx).layout(),
        );
        if shape.is_empty() {
            self.notify(Severity::Info, t!("notice.no_cells_found"), cx);
            return;
        }
        self.visible_mark.set();
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.paste_waits(waiting_paste::PasteCommand::Paste, window, cx) {
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        if self.refuse_read_only(cx) {
            return;
        }
        let Some(selection) = self.single_area(cx) else {
            return;
        };
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let origin = self.grid.read(cx).selection().active;
        let internal = self.clipboard_source.take_if(|clip| clip.text == text);
        let external = internal
            .is_none()
            .then(|| clipboard::fields(&text, self.left_copy.as_ref()));
        let outside_value = external.as_deref().and_then(paste_tiled::one_value);
        let tiled = match &internal {
            Some(clip) => self.tiled_target(clip, selection),
            None => outside_value.and_then(|value| self.one_value_target(value, selection)),
        };
        if tiled.is_none()
            && internal
                .as_ref()
                .is_some_and(|clip| clip.runs_past_the_edge_at(origin))
        {
            self.clipboard_source = internal;
            self.notify(Severity::Warning, t!("notice.paste_past_sheet_edge"), cx);
            return;
        }
        let (height, width) = match (&internal, &external) {
            (Some(clip), _) => (clip.shape.row_count(), clip.shape.col_count()),
            (None, rows) => {
                let rows = rows.as_deref().unwrap_or_default();
                let height = u32::try_from(rows.len()).unwrap_or(u32::MAX);
                let width =
                    u16::try_from(rows.iter().map(Vec::len).max().unwrap_or(0)).unwrap_or(u16::MAX);
                (height, width)
            }
        };
        let (rows, cols) = internal
            .as_ref()
            .map_or((height, width), |clip| clip.pasted_extent());
        let end = CellPos::new(
            origin.row.offset(i64::from(rows.saturating_sub(1))),
            origin.col.offset(i64::from(cols.saturating_sub(1))),
        );
        let cut = internal.as_ref().is_some_and(|clip| clip.cut);
        let action = if cut {
            PasteAction::Cut
        } else {
            PasteAction::Copy
        };
        let route = paste_route(
            self.filter_view(),
            self.grid.read(cx).layout(),
            selection,
            (height, width),
            tiled.unwrap_or_else(|| Range::new(origin, end)),
            action,
        );
        match route {
            PasteRoute::Refuse => {
                self.clipboard_source = internal;
                self.notify(Severity::Warning, t!("filter.paste_refused"), cx);
                return;
            }
            PasteRoute::FillSelection => {
                let filled = tiled.unwrap_or(selection);
                self.fill_filtered_selection(internal, external, filled, window, cx);
                return;
            }
            PasteRoute::Plain => {}
        }
        if let (Some(clip), Some(target)) = (internal.clone(), tiled) {
            self.paste_tiled(clip, target, window, cx);
            return;
        }
        if let (Some(value), Some(target)) = (outside_value, tiled) {
            let value = value.clone();
            self.fill_with_outside_value(sheet, value, target, window, cx);
            return;
        }
        let covered = vec![Range::new(origin, end)];
        let written = match (internal, external) {
            (Some(clip), _) => {
                let kept = Arc::clone(&clip);
                let written = self.edit_over(sheet, window, cx, move |wb, sheet| {
                    clip.paste(wb, sheet, origin)
                });
                // Pasting a copy keeps copy mode, so the same cells can be pasted again; a
                // paste that was refused keeps a cut too.
                self.clipboard_source = (!written || !kept.cut).then_some(kept);
                written
            }
            (None, Some(rows)) => self.edit_over(sheet, window, cx, move |wb, sheet| {
                clipboard::enter_values(wb, sheet, origin, rows).map(|()| covered)
            }),
            (None, None) => false,
        };
        if !written {
            return;
        }
        self.grid.update(cx, |grid, cx| {
            grid.set_marquee(&[], cx);
            grid.select(origin, end, cx);
        });
    }

    // One value pasted over a selection that holds rows a filter hides fills the visible
    // rows only, as Excel does. A copy made here is pasted cell by cell so its formats come
    // along; a selection too large for that gets the values only.
    fn fill_filtered_selection(
        &mut self,
        internal: Option<Arc<InternalClip>>,
        external: Option<Vec<Vec<PastedValue>>>,
        selection: Range,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let origin = self.grid.read(cx).selection().active;
        let visible = CopyShape::of(
            selection,
            CopyScope::VisibleOnly,
            self.grid.read(cx).layout(),
        );
        let targets: Option<Vec<CellPos>> =
            (visible.cell_count() <= MAX_FORMATTED_FILL).then(|| {
                let cols: Vec<ColIdx> = visible.cols().collect();
                visible
                    .rows()
                    .flat_map(|row| cols.iter().map(move |col| CellPos::new(row, *col)))
                    .collect()
            });
        let keep = internal.clone();
        let queued = self.edit_over(sheet, window, cx, move |wb, sheet| {
            match (internal, external) {
                (Some(clip), _) => match targets {
                    Some(targets) => {
                        return wb.as_one_undo_step_or_nothing(|wb| {
                            let mut written = Vec::new();
                            for at in targets {
                                written.extend(clip.paste(wb, sheet, at)?);
                            }
                            Ok(written)
                        });
                    }
                    None => {
                        let at = clip.shape.first_cell().unwrap_or(clip.range.start);
                        let value = match wb.constant_text(clip.sheet, at) {
                            Some(text) => PastedValue::Text(text),
                            None => PastedValue::Typed(wb.input(clip.sheet, at)),
                        };
                        value.fill(wb, sheet, at, selection)?;
                    }
                },
                (None, Some(rows)) => {
                    first_value(rows).fill(wb, sheet, origin, selection)?;
                }
                (None, None) => return Ok(Vec::new()),
            }
            wb.areas_around_skipped(sheet, &[selection])
        });
        self.clipboard_source = keep;
        if !queued {
            return;
        }
        self.grid.update(cx, |grid, cx| grid.set_marquee(&[], cx));
    }

    // Excel's Paste Values: the values shown in the copied cells, without formulas or
    // formats; works for copies from Zenkai and from other programs alike.
    fn paste_values(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.paste_waits(waiting_paste::PasteCommand::Values, window, cx) {
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        if self.refuse_read_only(cx) {
            return;
        }
        let Some(selection) = self.single_area(cx) else {
            return;
        };
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let origin = self.grid.read(cx).selection().active;
        // A copy made here pastes the cells' own values (full precision, dates as serial
        // numbers, as Excel does); text from other programs is pasted as shown.
        let source = self
            .clipboard_source
            .as_ref()
            .filter(|clip| clip.text == text)
            .cloned();
        let external = match &source {
            Some(_) => Vec::new(),
            None => clipboard::values_only(&text, self.left_copy.as_ref()),
        };
        let (height, width) = match &source {
            Some(clip) => (
                i64::from(clip.cells.row_count()),
                i64::from(clip.cells.col_count()),
            ),
            None => {
                let rows = &external;
                (
                    i64::try_from(rows.len()).unwrap_or(i64::MAX),
                    i64::try_from(rows.iter().map(Vec::len).max().unwrap_or(0)).unwrap_or(i64::MAX),
                )
            }
        };
        let end = CellPos::new(
            origin.row.offset(height.saturating_sub(1)),
            origin.col.offset(width.saturating_sub(1)),
        );
        let payload = (
            u32::try_from(height).unwrap_or(u32::MAX),
            u16::try_from(width).unwrap_or(u16::MAX),
        );
        let route = paste_route(
            self.filter_view(),
            self.grid.read(cx).layout(),
            selection,
            payload,
            Range::new(origin, end),
            PasteAction::Copy,
        );
        if route == PasteRoute::Refuse {
            self.notify(Severity::Warning, t!("filter.paste_refused"), cx);
            return;
        }
        // A cut ends with its first paste, as in Excel; a copy stays ready.
        let keep = self.clipboard_source.clone().filter(|clip| !clip.cut);
        if route == PasteRoute::FillSelection {
            let written = self.edit_over(sheet, window, cx, move |wb, sheet| {
                let rows = match source {
                    Some(clip) => clipboard::cell_values(wb, clip.sheet, &clip.cells),
                    None => external,
                };
                first_value(rows).fill(wb, sheet, origin, selection)?;
                wb.areas_around_skipped(sheet, &[selection])
            });
            if !written {
                return;
            }
            self.clipboard_source = keep;
            self.grid.update(cx, |grid, cx| grid.set_marquee(&[], cx));
            return;
        }
        let covered = vec![Range::new(origin, end)];
        let written = self.edit_over(sheet, window, cx, move |wb, sheet| {
            let mut written = covered;
            match source {
                Some(clip) => {
                    written.extend(clip.paste_values(wb, sheet, origin, Orientation::AsCopied)?);
                }
                None => clipboard::enter_values(wb, sheet, origin, external)?,
            }
            Ok(written)
        });
        if !written {
            return;
        }
        self.clipboard_source = keep;
        self.grid.update(cx, |grid, cx| {
            grid.set_marquee(&[], cx);
            grid.select(origin, end, cx);
        });
    }

    fn switch_sheet(&mut self, sheet: SheetId, window: &mut Window, cx: &mut Context<Self>) {
        if self.condfmt_sheet_locked() {
            return;
        }
        let Some(document) = self.documents.active() else {
            return;
        };
        if sheet == document.sheet || !document.is_shown(sheet) {
            return;
        }
        if !self.enter_typed_text(window, cx) {
            return;
        }
        let Some(document) = self.documents.active_mut() else {
            return;
        };
        document.sheet = sheet;
        self.drop_waiting_paste(cx);
        self.tab_color = None;
        self.unhide = None;
        self.move_copy = None;
        self.drop_paste_special_windows();
        self.duplicates = remove_duplicates::Duplicates::Idle;
        self.reset_text_columns();
        self.reset_goal_seek(window, cx);
        self.reset_grid(window, cx);
    }

    // With the bar hidden this is only Go To's Name Box, in a row of its own.
    fn render_formula_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar_shown = display::formula_bar_shown(cx);
        let calm = Calm::of(cx);
        let name_ring = focus_ring::keyboard_focus(&self.panes.name_box, window, cx);
        let input_ring = focus_ring::keyboard_focus(&self.panes.formula_input, window, cx);
        let theme = cx.theme();
        let grid = self.grid.read(cx);
        let selection = grid.selection();
        let name = selection.active.to_string();
        let content: SharedString = match grid.editor() {
            Some(editor) => editor.text.clone().into(),
            None => self.active_input.clone(),
        };
        let shown = StyledText::new(content.clone());
        let layout = shown.layout().clone();
        h_flex()
            .h(rem_px(32.0))
            .px_2()
            .gap_2()
            .items_center()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(match &self.go_to {
                Some((input, _)) => div()
                    .key_context("NameBox")
                    .w(rem_px(120.0))
                    .child(Input::new(input))
                    .into_any_element(),
                None => div()
                    .id("name-box")
                    .key_context("PaneStop")
                    .track_focus(&self.panes.name_box)
                    .role(Role::Button)
                    .aria_label(t!("grid.name_box_label", name = name))
                    .w(rem_px(96.0))
                    .h(rem_px(24.0))
                    .px_2()
                    .flex()
                    .items_center()
                    .border_1()
                    .border_color(theme.border)
                    .rounded_sm()
                    .text_sm()
                    .cursor_text()
                    .when(name_ring, |name_box| {
                        name_box
                            .bg(calm.field_bg)
                            .border_color(calm.focus_border)
                            .shadow(calm.flush_focus())
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.open_go_to(window, cx)))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if activates_button(event) {
                            this.open_go_to(window, cx);
                        }
                    }))
                    .child(name)
                    .into_any_element(),
            })
            .when(bar_shown, |row| {
                row.child(
                    div()
                        .text_sm()
                        .italic()
                        .text_color(theme.muted_foreground)
                        .px_1()
                        .child("fx"),
                )
            })
            .children(self.formula_bar.as_ref().filter(|_| bar_shown).map(|bar| {
                div()
                    .id("formula-bar-edit")
                    .key_context("FormulaBar")
                    .role(Role::Group)
                    .aria_label(t!("grid.formula_bar_label"))
                    .flex_1()
                    .child(Input::new(&bar.input))
            }))
            .when(bar_shown && self.formula_bar.is_none(), |row| {
                row.child(
                    div()
                        .id("formula-content")
                        .debug_selector(|| "formula-content".into())
                        .key_context("PaneStop")
                        .track_focus(&self.panes.formula_input)
                        .role(Role::TextInput)
                        .aria_label(t!("grid.formula_bar_label"))
                        .aria_value(content.clone())
                        .flex_1()
                        .h(rem_px(24.0))
                        .px_2()
                        .flex()
                        .items_center()
                        .border_1()
                        .border_color(theme.border)
                        .rounded_sm()
                        .text_sm()
                        .overflow_hidden()
                        .cursor_text()
                        .when(input_ring, |input| {
                            input
                                .bg(calm.field_bg)
                                .border_color(calm.focus_border)
                                .shadow(calm.flush_focus())
                        })
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                            this.formula_stop_key(event, window, cx)
                        }))
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            let caret = formula_bar_click::caret_at(&layout, event);
                            this.click_formula_bar(caret, window, cx);
                        }))
                        .child(shown),
                )
            })
    }

    fn render_tabs(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let calm = Calm::of(cx);
        let strip_ring = focus_ring::keyboard_focus(&self.panes.sheet_tabs, window, cx);
        let add_ring = focus_ring::keyboard_focus(&self.panes.add_sheet, window, cx);
        let theme = cx.theme();
        let entity = cx.entity().downgrade();
        let active = self.documents.active();
        let strip: &[StripTab] = active.map_or(&[][..], |document| document.strip());
        let (can_hide, can_unhide) = active.map_or((false, false), |document| {
            (document.can_hide(), document.has_hidden_sheets())
        });
        let bar_edge = theme.muted_foreground;
        let menu_entity = entity.clone();
        let tabs = strip.iter().map(|shown| {
            let entity = entity.clone();
            let id = shown.id;
            // Excel activates a tab on right click, so its menu acts on that sheet. A cell
            // being edited is committed first, as clicking another cell commits it.
            let tab = Tab::new()
                .label(shown.label.clone())
                .aria_label(shown.description.clone())
                .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                    if let Err(error) = entity.update(cx, |this, cx| {
                        if this.enter_typed_text(window, cx) {
                            this.switch_sheet(id, window, cx);
                        }
                    }) {
                        tracing::debug!(%error, "workspace dropped");
                    }
                })
                .when_some(shown.tooltip.clone(), |tab, tooltip| {
                    tab.italic()
                        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                })
                .when(
                    strip_ring && active.is_some_and(|document| document.sheet == id),
                    |tab| tab.shadow(calm.inset_focus()),
                );
            match shown.color {
                Some(color) => tab.child(color_bar(color, bar_edge)),
                None => tab,
            }
        });
        h_flex()
            .h(rem_px(32.0))
            .items_center()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.tab_bar)
            .child(
                div()
                    .id("sheet-tabs")
                    .key_context("PaneStop SheetTabs")
                    .track_focus(&self.panes.sheet_tabs)
                    .child(
                        TabBar::new("sheets")
                            .track_scroll(&self.panes.tabs_scroll)
                            .children(tabs)
                            .selected_index(
                                active
                                    .and_then(|document| {
                                        strip.iter().position(|tab| tab.id == document.sheet)
                                    })
                                    .unwrap_or(0),
                            )
                            .on_click(move |index, window, cx| {
                                let index = *index;
                                if let Err(error) = entity.update(cx, |this, cx| {
                                    let Some(sheet) =
                                        this.documents.active().and_then(|document| {
                                            document.strip_ids().get(index).copied()
                                        })
                                    else {
                                        return;
                                    };
                                    // A second click on the active tab within the double-click time renames it.
                                    let now = Instant::now();
                                    let double = this.last_tab_click.is_some_and(|(at, tab)| {
                                        tab == sheet
                                            && now.duration_since(at) < Duration::from_millis(450)
                                    });
                                    this.last_tab_click = Some((now, sheet));
                                    if double && this.active_sheet() == Some(sheet) {
                                        this.open_rename(window, cx);
                                    } else {
                                        this.switch_sheet(sheet, window, cx);
                                    }
                                }) {
                                    tracing::debug!(%error, "workspace dropped");
                                }
                            }),
                    )
                    .context_menu({
                        let grid_focus = self.grid.focus_handle(cx);
                        move |menu, _, cx| {
                            // A refused cell commit keeps the edit open, and then the menu
                            // stays closed.
                            let suppressed = menu_entity.upgrade().is_some_and(|workspace| {
                                workspace.read(cx).tab_menu_suppressed(cx)
                            });
                            if suppressed {
                                menu
                            } else {
                                sheet_menu(menu, grid_focus.clone(), can_hide, can_unhide)
                            }
                        }
                    }),
            )
            .child(
                div()
                    .id("add-sheet")
                    .debug_selector(|| "add-sheet".into())
                    .role(Role::Button)
                    .aria_label(t!("sheet.add"))
                    .key_context("PaneStop")
                    .track_focus(&self.panes.add_sheet)
                    .px_3()
                    .border_1()
                    .border_color(gpui_kit::transparent_black())
                    .text_color(theme.muted_foreground)
                    .cursor_pointer()
                    .when(add_ring, |add| {
                        add.bg(calm.field_bg)
                            .border_color(calm.focus_border)
                            .shadow(calm.flush_focus())
                    })
                    .child("+")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.add_sheet(window, cx);
                        // The press gave the button the focus, and Enter would press it again.
                        this.leave_pane(window, cx);
                    })),
            )
    }

    fn structure_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: StructureEdit,
    ) {
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let active = self.grid.read(cx).selection().active;
        let selection = match action {
            StructureEdit::FreezePanes => self.primary_area(cx),
            StructureEdit::Lines(axis, change) => {
                if self.refuse_read_only(cx) {
                    return;
                }
                let areas = self.selected_areas(cx);
                if areas.len() > 1 && self.documents.sheet_on_screen().is_some() {
                    self.edit_lines_of_areas(axis, change, areas, window, cx);
                    return;
                }
                let Some(selection) = self.single_area(cx) else {
                    return;
                };
                selection
            }
        };
        let rows = selection.rows();
        let cols = selection.cols();
        let whole_sheet_rows = spans_all_rows(&selection);
        let whole_sheet_cols = spans_all_columns(&selection);
        let refused = match action {
            StructureEdit::Lines(LineAxis::Row, _) => whole_sheet_rows,
            StructureEdit::Lines(LineAxis::Column, _) => whole_sheet_cols,
            StructureEdit::FreezePanes => false,
        };
        if refused {
            self.notify(Severity::Warning, t!("notice.select_rows_or_columns"), cx);
            return;
        }
        match action {
            StructureEdit::Lines(LineAxis::Row, LineChange::Insert) => {
                self.edit_on(sheet, window, cx, move |wb, sheet| {
                    wb.insert_rows(sheet, selection.start.row, rows)
                });
            }
            StructureEdit::Lines(LineAxis::Row, LineChange::Delete) => {
                self.edit_on(sheet, window, cx, move |wb, sheet| {
                    wb.delete_rows(sheet, selection.start.row, rows)
                });
            }
            StructureEdit::Lines(LineAxis::Column, LineChange::Insert) => {
                self.edit_on(sheet, window, cx, move |wb, sheet| {
                    wb.insert_columns(sheet, selection.start.col, cols)
                });
            }
            StructureEdit::Lines(LineAxis::Column, LineChange::Delete) => {
                self.edit_on(sheet, window, cx, move |wb, sheet| {
                    wb.delete_columns(sheet, selection.start.col, cols)
                });
            }
            StructureEdit::FreezePanes => {
                let frozen = self
                    .documents
                    .active()
                    .and_then(Document::workbook)
                    .map(|wb| wb.frozen(sheet))
                    .unwrap_or_default();
                let (rows, cols) = if frozen == (0, 0) {
                    (active.row.get(), active.col.get())
                } else {
                    (0, 0)
                };
                if (rows, cols) != (0, 0) && !self.grid.read(cx).is_on_screen(active) {
                    self.notify(
                        Severity::Warning,
                        t!("notice.freeze_needs_visible_cell"),
                        cx,
                    );
                    return;
                }
                self.edit_on(sheet, window, cx, move |wb, sheet| {
                    wb.set_frozen(sheet, rows, cols)
                });
            }
        }
    }

    // Ctrl+- and Ctrl++ reach the grid while a cell is being typed in; they must not edit the sheet.
    fn insert_or_delete_selection(
        &mut self,
        change: LineChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.grid.read(cx).editor().is_some() || self.refuse_read_only(cx) {
            return;
        }
        let areas = self.selected_areas(cx);
        if let Some(axis) = line_edit::whole_lines_axis(&areas).filter(|_| areas.len() > 1) {
            self.structure_edit(window, cx, StructureEdit::Lines(axis, change));
            return;
        }
        let Some(selection) = self.single_area(cx) else {
            return;
        };
        match selection_edit(change, selection) {
            Some(edit) => self.structure_edit(window, cx, edit),
            None => self.notify(Severity::Warning, t!("notice.select_rows_or_columns"), cx),
        }
    }

    // With a single cell selected, Excel sorts its current region, leaves the cell selected and
    // scrolls back to it when it is out of view.
    fn sort(&mut self, descending: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let key = self.grid.read(cx).selection().active.col;
        let Some(range) = self.single_area(cx) else {
            return;
        };
        if range.cell_count() == 1 {
            self.find_current_region_then(
                window,
                cx,
                sort_verdict,
                move |this, region, window, cx| {
                    // First, as the edit keeps the rows in view to draw them while it runs.
                    this.grid.update(cx, |grid, cx| grid.scroll_to_active(cx));
                    this.sort_range(sheet, region, key, descending, window, cx)
                },
            );
        } else {
            let sort = SelectionSort {
                sheet,
                range,
                key,
                descending,
            };
            self.sort_selection(sort, window, cx);
        }
    }

    fn sort_range(
        &mut self,
        sheet: SheetId,
        range: Range,
        key: ColIdx,
        descending: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if range.rows() < 2 {
            self.notify(Severity::Info, t!("notice.nothing_to_sort"), cx);
            return;
        }
        self.edit_on(sheet, window, cx, move |wb, sheet| {
            wb.sort(sheet, range, key, descending)
        });
    }

    // The new format comes from the active cell, as in Excel, and applies to the selection.
    fn step_decimals(&mut self, more: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Not expressible as a repeatable StyleChange; F4 must not repeat an older one.
        self.last_style = None;
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let areas = self.selected_areas(cx);
        let active = self.grid.read(cx).selection().active;
        let Some(view) = self
            .documents
            .active()
            .and_then(Document::workbook)
            .map(|workbook| workbook.cell(sheet, active))
        else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let Some(code) = decimals::step_decimals(
            &view.style.num_fmt,
            (view.kind == zenkai_types::ValueKind::Number).then_some(view.text.as_str()),
            more,
        ) else {
            return;
        };
        self.edit_on(sheet, window, cx, move |wb, sheet| {
            in_areas_step(wb, &areas, Budget::Styled, |wb| {
                for range in &areas {
                    wb.set_number_format(sheet, *range, &code)?;
                }
                widen_for_numbers(wb, sheet, &areas)
            })
        });
    }

    fn toggle_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let active = self.grid.read(cx).selection().active;
        let Some(wrapped) = self
            .documents
            .active()
            .and_then(Document::workbook)
            .map(|wb| wb.cell(sheet, active).style.wrap)
        else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        self.style(StyleChange::Wrap(!wrapped), window, cx);
    }

    fn toggle_shrink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let active = self.grid.read(cx).selection().active;
        let Some(shrunk) = self
            .documents
            .active()
            .and_then(Document::workbook)
            .map(|wb| wb.cell(sheet, active).style.shrink)
        else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        self.style(StyleChange::ShrinkToFit(!shrunk), window, cx);
    }

    // Selecting the selected vertical alignment changes nothing and adds no undo step.
    // The rows (or columns) the selection touches, as Excel's Hide and Unhide.
    fn hide(&mut self, rows: bool, hidden: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        if self.refuse_read_only(cx) {
            return;
        }
        let areas = self.selected_areas(cx);
        let axis = if rows {
            LineAxis::Row
        } else {
            LineAxis::Column
        };
        let whole_sheet = Lines::union_of(axis, &areas).iter().any(|run| run.is_all());
        if hidden && whole_sheet {
            self.notify(Severity::Warning, t!("notice.cannot_hide_everything"), cx);
            return;
        }
        self.edit_on(sheet, window, cx, move |wb, sheet| {
            in_every_area(wb, &areas, Budget::Unlimited, |wb, range| {
                if rows {
                    wb.set_rows_hidden(sheet, range, hidden)
                } else {
                    wb.set_columns_hidden(sheet, range, hidden)
                }
            })
        });
    }

    // What Enter does with typed text, from the cell or the formula bar.
    fn commit_text(
        &mut self,
        sheet: SheetId,
        pos: CellPos,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.give_back_refused(sheet, pos, &text, window, cx) {
            return false;
        }
        if self.active_sheet() == Some(sheet) {
            self.show_typed(Range::single(pos), &text, cx);
        }
        let dates = yearless_dates();
        let refused = self.refused_texts.clone();
        self.edit_over(sheet, window, cx, move |wb, sheet| {
            refused
                .keep_if_refused(&text, wb, |wb| enter_text(wb, sheet, pos, &text, dates))
                .map(|()| vec![Range::single(pos)])
        })
    }

    fn edit_in_cell(&mut self, pos: CellPos, text: String, cx: &mut Context<Self>) {
        self.grid.update(cx, |grid, cx| {
            let caret = text.len();
            grid.begin_edit(pos, text, caret, EditMode::Edit, cx);
            grid.opened_on_the_cell_text();
        });
    }

    // Editing in the formula bar: Enter or leaving the bar enters the text in the
    // cell, Esc leaves it unchanged (Excel's behaviour without point mode).
    fn open_formula_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // While the cell is being edited the bar shows that text; using it then keeps
        // editing in the cell.
        if self.grid.read(cx).editor().is_some() {
            let focus = self.grid.focus_handle(cx);
            window.focus(&focus, cx);
            return;
        }
        let Some(document) = self.documents.active() else {
            return;
        };
        if self.formula_bar.is_some() || document.read_only || self.editing_blocked() {
            return;
        }
        let pos = self.grid.read(cx).selection().active;
        // While a recalculation has the workbook the cell's text is unknown; opening
        // with an empty bar would then clear the cell on Enter.
        let Some(text) = document
            .workbook()
            .map(|wb| wb.edit_text(document.sheet, pos, zenkai_i18n::active().language()))
        else {
            return;
        };
        // The bar is an input of one line, which would join those of the cell.
        if text.contains(['\n', '\r']) {
            self.grid.update(cx, |grid, cx| grid.scroll_to_active(cx));
            self.edit_in_cell(pos, text, cx);
            self.grid.update(cx, |grid, _| grid.enter_only_if_changed());
            let focus = self.grid.focus_handle(cx);
            window.focus(&focus, cx);
            return;
        }
        let (sheet, generation) = (document.sheet, document.generation());
        let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
        let original = input.read(cx).value();
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } | InputEvent::Blur => {
                this.close_formula_bar(true, window, cx)
            }
            _ => {}
        });
        let focus = input.focus_handle(cx);
        window.focus(&focus, cx);
        self.formula_bar = Some(FormulaBarEdit {
            input,
            pos,
            sheet,
            generation,
            original,
            _events: events,
        });
        cx.notify();
    }

    fn close_formula_bar(&mut self, commit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.formula_bar.take() else {
            return;
        };
        // Switching sheets still enters the text in the sheet it was typed for, as in
        // Excel; a different document never receives it.
        let same_document = self
            .documents
            .active()
            .is_some_and(|document| document.generation() == bar.generation);
        if commit && same_document {
            let text = bar.input.read(cx).value();
            if text != bar.original {
                self.commit_text(bar.sheet, bar.pos, text.to_string(), window, cx);
            }
        }
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn freeze(&mut self, rows: u32, cols: u16, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        self.edit_on(sheet, window, cx, move |wb, sheet| {
            wb.set_frozen(sheet, rows, cols)
        });
    }

    fn fill(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let Some(range) = self.single_area(cx) else {
            return;
        };
        self.edit_on(sheet, window, cx, move |wb, sheet| {
            wb.fill(sheet, range, down)
        });
    }

    // Alt+= proposes =SUM over the numbers right above (or to the left), in edit mode.
    // With a range selected it writes the totals directly, in one undo step. The other
    // functions of the AutoSum menu follow the same path.
    fn auto_sum(
        &mut self,
        aggregate: auto_sum::Aggregate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(selection) = self.single_area(cx) else {
            return;
        };
        let filter = if filtered_out(self.filter_view()).is_empty() {
            auto_sum::FilterState::Unfiltered
        } else {
            auto_sum::FilterState::Filtered
        };
        let Some(workbook) = self.documents.active().and_then(Document::workbook) else {
            return;
        };
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let active = self.grid.read(cx).selection().active;
        let Some(contents) = document::contents_of(&workbook, sheet) else {
            return;
        };
        let is_number = |pos: CellPos| matches!(contents(pos), Contents::Number(_));
        if selection.start != selection.end {
            let found = auto_sum::totals(
                selection,
                workbook.used_end(sheet),
                |pos| contents(pos).is_filled(),
                is_number,
            );
            drop(contents);
            drop(workbook);
            match found {
                Ok(totals) if totals.is_empty() => {}
                Ok(totals) => {
                    self.edit_over(sheet, window, cx, move |wb, sheet| {
                        auto_sum::write_totals(wb, sheet, aggregate, filter, &totals)?;
                        let targets = totals.iter().map(|total| Range::single(total.target));
                        Ok(targets.collect())
                    });
                }
                Err(auto_sum::TooLarge) => {
                    self.notify(Severity::Warning, t!("notice.autosum_too_large"), cx);
                }
            }
        } else {
            let source = auto_sum::inferred_source(active, is_number, MAX_AUTOSUM_SCAN);
            let proposal = aggregate.proposal(source, filter);
            self.grid.update(cx, |grid, cx| {
                grid.begin_edit(active, proposal.text, proposal.caret, EditMode::Enter, cx)
            });
        }
        let grid_focus = self.grid.focus_handle(cx);
        window.focus(&grid_focus, cx);
        window.refresh();
    }

    fn insert_now(&mut self, time: bool, window: &mut Window, cx: &mut Context<Self>) {
        let now = chrono::Local::now().naive_local();
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let active = self.grid.read(cx).selection().active;
        if !time {
            // An ISO date is recognised and formatted by the engine in one undo step.
            let text = now.format("%Y-%m-%d").to_string();
            let dates = yearless_dates();
            self.edit_over(sheet, window, cx, move |wb, sheet| {
                enter_text(wb, sheet, active, &text, dates).map(|()| vec![Range::single(active)])
            });
            return;
        }
        let midnight = now.date().and_hms_opt(0, 0, 0).unwrap_or(now);
        // Excel stores a time of day as the fraction of a day.
        let fraction = (now - midnight).num_milliseconds() as f64 / 86_400_000.0;
        let text = fraction.to_string();
        self.edit_over(sheet, window, cx, move |wb, sheet| {
            let cell = Range::single(active);
            wb.as_one_undo_step(|wb| {
                wb.set_input(sheet, active, &text)?;
                wb.apply_style(sheet, cell, StyleChange::NumberFormat(NumberFormat::Time))
            })?;
            Ok(vec![cell])
        });
    }

    fn duplicate_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.enter_typed_text(window, cx) {
            return;
        }
        let Some(document) = self.documents.active() else {
            return;
        };
        let (sheet, to_show) = (document.sheet, document.sheet_to_show());
        self.edit_on(sheet, window, cx, move |wb, sheet| {
            wb.duplicate_sheet(sheet)?;
            to_show.note(wb, SheetId(sheet.0 + 1));
            Ok(())
        });
    }

    fn add_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.enter_typed_text(window, cx) {
            return;
        }
        let Some(document) = self.documents.active() else {
            return;
        };
        let to_show = document.sheet_to_show();
        self.edit(window, cx, move |wb| {
            let added = wb.add_sheet()?;
            to_show.note(wb, added);
            Ok(())
        });
    }

    fn open_go_to(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.revert_theme_preview(cx);
        if self.forward_to_pdf(window, cx, |view, window, cx| {
            view.focus_page_input(window, cx)
        }) {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t!("goto.placeholder")));
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                |this, input, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        let target = input.read(cx).value().to_string();
                        this.close_go_to(window, cx);
                        this.go_to_target(&target, window, cx);
                    }
                    InputEvent::Blur => this.close_go_to(window, cx),
                    _ => {}
                },
            );
        let focus = input.focus_handle(cx);
        window.focus(&focus, cx);
        self.go_to = Some((input, subscription));
        cx.notify();
    }

    fn go_to_target(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.documents.active() else {
            return;
        };
        let (current, sheets) = (document.sheet, document.sheets.clone());
        let separator = go_to::list_separator(zenkai_i18n::active().language());
        let names = if go_to::needs_names(target, separator) {
            let read = document.workbook().map(|workbook| workbook.defined_names());
            let Some(names) = read else {
                self.notify(Severity::Warning, t!("notice.go_to_busy"), cx);
                return;
            };
            names
        } else {
            Vec::new()
        };
        match go_to::resolve_areas(target, separator, current, &sheets, &names) {
            Ok((sheet, ranges)) => {
                self.switch_sheet(sheet, window, cx);
                if self.active_sheet() != Some(sheet) {
                    return;
                }
                self.grid
                    .update(cx, |grid, cx| grid.select_ranges(&ranges, cx));
            }
            Err(error) => {
                let message = match error {
                    GoToError::NotAReference => t!("notice.not_a_reference", target = target),
                    GoToError::UnknownSheet(sheet) => t!("notice.unknown_sheet", sheet = sheet),
                    GoToError::UnknownName(name) => t!("notice.unknown_name", name = name),
                };
                self.notify(Severity::Warning, message, cx);
            }
        }
    }

    fn close_go_to(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.go_to.take().is_none() {
            return;
        }
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn open_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.revert_theme_preview(cx);
        let Some(document) = self.documents.active() else {
            return;
        };
        let current = document
            .sheets
            .get(document.sheet.0 as usize)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(t!("rename.placeholder"));
            state.set_value(current, window, cx);
            state
        });
        let subscription = cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                let name = input.read(cx).value().trim().to_string();
                this.close_rename(window, cx);
                if !name.is_empty()
                    && let Some(sheet) = this.active_sheet()
                {
                    this.edit_on(sheet, window, cx, move |wb, sheet| {
                        wb.rename_sheet(sheet, &name)
                    });
                }
            }
        });
        let focus = input.focus_handle(cx);
        window.focus(&focus, cx);
        self.rename = Some((input, subscription));
        cx.notify();
    }

    fn close_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rename = None;
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn render_rename(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (input, _) = self.rename.as_ref()?;
        let calm = Calm::of(cx);
        let field = text_field(
            "rename-input",
            t!("rename.label"),
            input,
            (BAR_FIELD_HEIGHT, FieldState::Editable),
            window,
            cx,
        );
        Some(
            calm.band(h_flex(), Rule::Top)
                .key_context("RenameBar")
                .h(rem_px(36.0))
                .px_2()
                .gap_2()
                .items_center()
                .child(div().text_sm().child(t!("rename.label")))
                .child(div().w(rem_px(260.0)).child(field))
                .child(
                    div()
                        .text_xs()
                        .text_color(calm.muted_text)
                        .child(t!("rename.hint")),
                ),
        )
    }

    fn delete_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.documents.active() else {
            return;
        };
        if document.sheets.len() < 2 {
            self.notify(Severity::Warning, t!("notice.last_sheet"), cx);
            return;
        }
        if self.deleting_last_visible_sheet() {
            self.notify(Severity::Warning, t!("notice.last_visible_sheet"), cx);
            return;
        }
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let asked = document.id;
        let name = document
            .sheets
            .get(sheet.0 as usize)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        if !self.enter_typed_text(window, cx) {
            return;
        }
        let answer = self.ask(
            PromptLevel::Warning,
            &t!("sheet.delete_title", name = name),
            Some(t!("sheet.delete_detail")),
            &[t!("button.cancel"), t!("button.delete")],
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Some(1)
                && let Err(error) = this.update_in(cx, |this, window, cx| {
                    this.delete_confirmed_sheet(asked, name, window, cx)
                })
            {
                tracing::debug!(%error, "workspace closed during delete prompt");
            }
        })
        .detach();
    }

    fn move_sheet(&mut self, left: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.enter_typed_text(window, cx) {
            return;
        }
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        let Some(target) = sheet_tabs::move_target(&document.sheets, sheet, left) else {
            return;
        };
        let to_show = document.sheet_to_show();
        self.edit_on(sheet, window, cx, move |wb, sheet| {
            wb.move_sheet(sheet, target)?;
            to_show.note(wb, SheetId(target));
            Ok(())
        });
    }

    // Opening a large file takes seconds; the status bar text alone went unnoticed.
    // Recalculations and saves reach the pill through the job pill, after a delay, so
    // short ones never flash it.
    fn render_busy(
        &self,
        busy_label: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let shown_job = self.job_pill.shown(Instant::now());
        let long_job = shown_job.map(|job| match job {
            LongJob::Saving => t!("busy.saving"),
            LongJob::SplittingColumns => t!("busy.splitting_columns"),
            LongJob::Calculating => t!("busy.calculating"),
            LongJob::Copying => t!("busy.copying"),
            LongJob::RemovingDuplicates => t!("busy.removing_duplicates"),
            LongJob::PastingSpecial => self.paste_special_busy_label(),
            LongJob::CondFmt => t!("busy.condfmt"),
            LongJob::ClearingRules => t!("busy.clearing_condfmt"),
            LongJob::ConvertingNumbers => t!("busy.converting_numbers"),
            LongJob::Filtering => t!("busy.filtering"),
            LongJob::FindingData => t!("busy.finding_data"),
            LongJob::Rotating => t!("busy.rotating"),
            LongJob::Autosaving => t!("busy.autosaving"),
        });
        let filtering = shown_job == Some(LongJob::Filtering) && self.filter_job.is_some();
        let busy = busy_label
            .filter(|busy| ![t!("busy.calculating"), t!("busy.saving")].contains(&busy.as_ref()))
            .or_else(|| long_job.map(SharedString::from))?;
        let theme = cx.theme();
        let indicator = if cx.reduce_motion() {
            div().child("…").into_any_element()
        } else {
            Spinner::new().color(theme.primary).into_any_element()
        };
        Some(
            div()
                .absolute()
                .top(rem_px(96.0))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .px_4()
                        .py_2()
                        .rounded_md()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.popover)
                        .text_color(theme.popover_foreground)
                        .shadow_md()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(indicator)
                        .child(busy)
                        .when(self.open_loads.newest_cancellable(), |pill| {
                            pill.child(
                                pill_tip(
                                    "cancel-open",
                                    keymap::labeled(cx, t!("palette.cancel_open"), &CancelOpen),
                                )
                                .child(
                                    Button::new("cancel-open")
                                        .small()
                                        .label(t!("button.cancel"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.cancel_open(window, cx);
                                        })),
                                ),
                            )
                        })
                        .when(filtering, |pill| {
                            pill.child(
                                pill_tip(
                                    "cancel-filter",
                                    keymap::labeled(cx, t!("palette.cancel_filter"), &CancelFilter),
                                )
                                .child(
                                    Button::new("cancel-filter")
                                        .small()
                                        .label(t!("button.cancel"))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.cancel_filter(cx)),
                                        ),
                                ),
                            )
                        }),
                ),
        )
    }

    fn render_status(
        &self,
        busy: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let access_chip = self.render_access_chip(cx);
        let theme = cx.theme();
        let mut left = h_flex()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .gap_3()
            .items_center();
        if let Some(busy) = busy {
            left = left.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.primary)
                    .child(busy),
            );
        } else if let Some(hint) = self.fill_hint() {
            left = left.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.foreground)
                    .child(hint.clone()),
            );
        } else if let Some(notice) = self.notices.status() {
            let calm = Calm::of(cx);
            let (icon, color) = severity_icon(notice.severity, &calm);
            let summary = notice.text.replace('\n', " ");
            let label = format!("{}: {summary}", severity_title(notice.severity));
            left = left.child(
                h_flex()
                    .id("status-notice")
                    .role(Role::Button)
                    .aria_label(label)
                    .min_w_0()
                    .gap_1()
                    .items_center()
                    .cursor_pointer()
                    .text_color(calm.ink)
                    .tooltip(move |window, cx| {
                        Tooltip::new(keymap::labeled(
                            cx,
                            t!("palette.show_messages"),
                            &ShowMessages,
                        ))
                        .build(window, cx)
                    })
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ShowMessages), cx))
                    .child(Icon::new(icon).size_3().flex_none().text_color(color))
                    .child(div().min_w_0().truncate().child(summary)),
            );
        } else if let Some(found) = self.filter_view().and_then(records_found) {
            left = left.child(div().text_color(theme.foreground).child(found));
        } else {
            left = left.child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(t!("status.ready")),
            );
        }
        let automatic =
            cx.global::<AgentConfig>().state.current.agents.permission == PermissionMode::Automatic;
        let mut right = h_flex()
            .flex_none()
            .whitespace_nowrap()
            .gap_4()
            .items_center()
            .text_color(theme.muted_foreground)
            .when(automatic, |this| {
                this.child(
                    div()
                        .text_color(theme.warning)
                        .child(t!("status.agents_automatic")),
                )
            })
            .children(access_chip);
        #[cfg(windows)]
        {
            right = right.children(update_cards::download_status(cx));
        }
        if let Some(text) = self.documents.shown_text() {
            let (line, column) = self
                .shown_pane()
                .map_or((1, 1), |entry| entry.pane.read(cx).caret(cx));
            let saved = if text.dirty {
                t!("markdown.status.unsaved")
            } else {
                t!("markdown.status.saved")
            };
            right = right
                .child(t!("markdown.status.name"))
                .child(t!("markdown.status.position", line = line, column = column))
                .child(t!("markdown.status.encoding"))
                .child(saved);
        }
        if let Some(view) = self
            .shown_pdf_view()
            .filter(|view| view.read(cx).is_ready())
        {
            let view = view.read(cx);
            right = right
                .child(t!("pdf.status.name"))
                .child(t!(
                    "pdf.status.page",
                    page = view.current_page().0 + 1,
                    total = view.page_count()
                ))
                .child(view.zoom_label())
                .child(t!("status.read_only"));
        }
        if self.documents.shown_notes().is_some() {
            right = right
                .child(t!("whats_new.name"))
                .child(t!("status.read_only"));
        }
        if let Some(stats) = self.stats.filter(|stats| stats.count > 1)
            && self.documents.active().is_some()
        {
            let chosen = &cx.global::<AgentConfig>().settings().general.status_summary;
            for item in chosen.items() {
                if let Some(value) = stats.value(*item) {
                    right = right.child(format!(
                        "{}: {}",
                        summary_label(*item),
                        format_number(value)
                    ));
                }
            }
        }
        // Modes that change what the sheet shows or allows are named, never only implied.
        if self.show_formulas {
            right = right.child(t!("status.showing_formulas"));
        }
        if self
            .documents
            .active()
            .is_some_and(|document| document.read_only)
        {
            right = right.child(t!("status.read_only"));
        }
        if let Some(flag) = self.error_status(cx) {
            right = right.child(flag);
        }
        if self.documents.shown_text().is_none()
            && self.documents.shown_pdf().is_none()
            && self.documents.shown_notes().is_none()
        {
            let zoom = self.grid.read(cx).zoom();
            right = right.child(format!("{:.0}%", zoom * 100.0));
        }
        if self.diagnostics {
            let recalc = self
                .last_recalc
                .map_or("-".to_string(), |d| format!("{} ms", d.as_millis()));
            let frame = self.grid.read(cx).last_paint();
            right = right
                .child(t!("status.memory", mb = self.memory_mb))
                .child(t!(
                    "status.grid_paint",
                    ms = format!("{:.1}", frame.as_secs_f64() * 1000.0)
                ))
                .child(t!("status.last_recalc", value = recalc));
        }
        h_flex()
            .h(rem_px(STATUS_BAR_HEIGHT))
            .px_3()
            .gap_4()
            .justify_between()
            .items_center()
            .text_xs()
            .bg(theme.status_bar)
            .border_t_1()
            .border_color(theme.status_bar_border)
            .child(left)
            .child(right.id("status-summary").context_menu({
                let chosen = cx
                    .global::<AgentConfig>()
                    .settings()
                    .general
                    .status_summary
                    .clone();
                let grid_focus = self.grid.focus_handle(cx);
                move |menu, _, _| summary_menu(menu, &chosen, grid_focus.clone())
            }))
    }
}

fn file_job_refusal(job: FileJob) -> &'static str {
    match job {
        FileJob::Idle => t!("notice.still_calculating"),
        FileJob::Saving | FileJob::Autosaving => t!("notice.still_saving"),
        FileJob::Hibernating => t!("notice.still_hibernating"),
    }
}

fn changed_file_answers() -> [PromptButton; 3] {
    [
        PromptButton::cancel(t!("button.cancel")),
        PromptButton::new(t!("button.replace")),
        PromptButton::new(t!("button.save_as")),
    ]
}

fn empty_workbook() -> Workbook {
    Workbook::new_empty().unwrap_or_else(|error| {
        tracing::error!(%error, "could not create an empty workbook");
        std::process::exit(1)
    })
}

fn summary_label(item: SummaryItem) -> &'static str {
    match item {
        SummaryItem::Average => t!("status.summary.average"),
        SummaryItem::Count => t!("status.summary.count"),
        SummaryItem::NumericalCount => t!("status.summary.numerical_count"),
        SummaryItem::Min => t!("status.summary.min"),
        SummaryItem::Max => t!("status.summary.max"),
        SummaryItem::Sum => t!("status.summary.sum"),
    }
}

// Excel's status bar menu: the checked figures are the ones shown.
fn summary_menu(menu: PopupMenu, chosen: &StatusSummary, grid_focus: FocusHandle) -> PopupMenu {
    let entry = |menu: PopupMenu, item: SummaryItem, action: Box<dyn Action>| {
        menu.menu_with_check(summary_label(item), chosen.contains(item), action)
    };
    let menu = menu.action_context(grid_focus);
    let menu = entry(menu, SummaryItem::Average, Box::new(ToggleSummaryAverage));
    let menu = entry(menu, SummaryItem::Count, Box::new(ToggleSummaryCount));
    let menu = entry(
        menu,
        SummaryItem::NumericalCount,
        Box::new(ToggleSummaryNumericalCount),
    );
    let menu = entry(menu, SummaryItem::Min, Box::new(ToggleSummaryMin));
    let menu = entry(menu, SummaryItem::Max, Box::new(ToggleSummaryMax));
    entry(menu, SummaryItem::Sum, Box::new(ToggleSummarySum))
}

fn toggle_summary_item(item: SummaryItem, cx: &mut App) {
    agent_settings::change(cx, move |settings| {
        settings.general.status_summary = settings.general.status_summary.toggled(item);
    });
}

fn format_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.0}")
    } else {
        let text = format!("{n:.4}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

impl Workspace {
    fn render_workbook(
        &self,
        busy: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let painter = self.format_painter_button(cx);
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(toolbar::render(
                toolbar::BarState {
                    style: &self.active_style,
                    steps_left: self.steps_left(),
                    filtered: self.filter_view().is_some(),
                    painter,
                    side_panels_px: self
                        .toolbar_side_panels_px(crate::interface_scale::shown(cx).factor(), window),
                    focus: &self.panes.toolbar,
                },
                &self.colors,
                toolbar::format_painter_button(
                    painter,
                    cx.listener(|this, count: &u8, window, cx| {
                        this.format_painter_click(*count, window, cx)
                    }),
                    cx,
                ),
                window,
                cx,
            ))
            .children(
                (display::formula_bar_shown(cx) || self.go_to.is_some())
                    .then(|| self.render_formula_bar(window, cx)),
            )
            .children(self.render_agent_review(window, cx))
            .children(self.render_held_settings(window, cx))
            .children(self.render_find(window, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("grid-area")
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.grid.clone())
                            .children(
                                self.find_bar()
                                    .and_then(|bar| bar.results.as_ref())
                                    .filter(|results| results.list.is_some())
                                    .map(|_| self.measure_find_room(cx)),
                            )
                            .children(self.render_review_popover(cx))
                            .children(self.render_error_tag(cx))
                            .children(self.render_error_menu(cx))
                            .children(self.render_note_card(window, cx))
                            .children(self.render_note_editor(window, cx))
                            .context_menu({
                                let grid = self.grid.clone();
                                let grid_focus = grid.focus_handle(cx);
                                let workspace = cx.weak_entity();
                                move |menu, window, cx| {
                                    let refused = workspace.upgrade().is_some_and(|workspace| {
                                        workspace.read(cx).keeps_refused_text(cx)
                                    });
                                    if refused {
                                        return menu;
                                    }
                                    let grid = grid.read(cx);
                                    let target = grid.menu_target();
                                    let show_errors = error_convert::error_tag_at(grid).is_some();
                                    let notes = workspace
                                        .upgrade()
                                        .filter(|_| target == MenuTarget::Cells)
                                        .map(|workspace| {
                                            let workspace = workspace.read(cx);
                                            selection_menu::NoteMenu {
                                                entry: workspace.active_cell_note_menu(cx),
                                                delete: workspace.selection_has_deletable_note(cx),
                                            }
                                        })
                                        .unwrap_or_default();
                                    selection_menu::build(
                                        menu,
                                        grid_focus.clone(),
                                        target,
                                        show_errors,
                                        notes,
                                        window,
                                    )
                                }
                            }),
                    )
                    .children(
                        self.chart
                            .as_ref()
                            .map(|panel| chart_panel::render(panel, cx)),
                    ),
            )
            .children(self.render_rename(window, cx))
            .child(self.render_tabs(window, cx))
            .child(self.render_status(busy, cx))
    }

    fn render_empty(
        &self,
        busy: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .children(self.render_held_settings(window, cx))
            .child(div().flex_1().min_h_0().child(start_view::render(
                &self.recent,
                &self.focus,
                cx,
            )))
            .child(self.render_status(busy, cx))
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        interface_scale::apply(window, cx);
        if std::mem::take(&mut self.refocus_grid) {
            let focus = self.grid.focus_handle(cx);
            window.focus(&focus, cx);
        }
        self.focus_pending_paste_alert(window, cx);
        self.focus_pending_note_dialog(window, cx);
        self.give_held_command(window, cx);
        self.release_review_focus(window, cx);
        self.close_overlay_under_dialog(window, cx);
        self.dismiss_note_hover_if_blocked(cx);
        self.release_note_card_focus(window, cx);
        self.close_lost_note_card(window, cx);
        if std::mem::take(&mut self.retitle) {
            window.set_window_title(&self.window_title());
        }
        self.rest_hidden_pdfs(window, cx);
        let busy_label = self.busy_label();
        let root = Self::keep_commands_in_the_dialog(v_flex(), cx);
        let root = Self::leave_full_window_for_sheet_commands(root, cx);
        let root = Self::with_tab_color_actions(root, cx);
        let root = Self::with_unhide_actions(root, cx);
        let root = Self::with_move_copy_actions(root, cx);
        let root = Self::with_duplicates_actions(root, cx);
        let root = Self::with_condfmt_actions(root, cx);
        let root = Self::with_text_columns_actions(root, cx);
        let root = Self::with_error_actions(root, cx);
        let root = Self::with_goal_seek_actions(root, cx);
        let root = Self::with_fill_series_actions(root, cx);
        let root = Self::with_paste_special_actions(root, cx);
        let root = Self::with_waiting_paste_actions(root, cx);
        let root = Self::with_find_actions(root, cx);
        let theme = cx.theme();
        root.relative()
            .map(|root| pdfs::pdf_actions(root, cx))
            .key_context({
                let mut context = KeyContext::default();
                context.add("Workspace");
                if self.prompts.blocks_input() {
                    context.add(PROMPT_OPEN_CONTEXT);
                }
                if self.chart.is_some() {
                    context.add("ChartOpen");
                }
                if self.open_loads.newest_cancellable() {
                    context.add("Opening");
                }
                if self.filter_job.is_some() {
                    context.add("Filtering");
                }
                if self.paste_special_running() {
                    context.add("PastingSpecial");
                }
                if self.rotation_job.is_some() {
                    context.add("Rotating");
                }
                if self.fill_series_running() {
                    context.add("FillingSeries");
                }
                if self
                    .conversion
                    .as_ref()
                    .is_some_and(error_convert::Conversion::cancellable)
                {
                    context.add("Converting");
                }
                context
            })
            // A file dropped on the window opens like File > Open.
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(path) = paths.paths().first().cloned() {
                    this.open_path(path, window, cx);
                }
            }))
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_as))
            .on_action(cx.listener(Self::cancel_export))
            .on_action(cx.listener(Self::new_workbook))
            .on_action(cx.listener(|this, _: &CycleMarkdownView, window, cx| {
                this.cycle_markdown_view(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ReloadMarkdown, window, cx| {
                this.reload_shown_text(window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &KeepMarkdownChanges, _, cx| {
                    this.keep_shown_text_changes(cx)
                }),
            )
            .on_action(cx.listener(|this, _: &Quit, window, cx| {
                this.request_close(CloseGoal::Quit, window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| {
                let goal = main_window::close_goal(cx);
                this.request_close(goal, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextDocument, window, cx| {
                this.step_document(Step::Next, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousDocument, window, cx| {
                this.step_document(Step::Previous, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &CloseDocument, window, cx| this.close_active(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ReopenClosedDocument, window, cx| {
                this.reopen_closed(window, cx)
            }))
            .on_action(cx.listener(|this, _: &Undo, window, cx| {
                this.undo_or_redo(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Redo, window, cx| {
                this.undo_or_redo(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FormatPainter, window, cx| {
                this.format_painter_click(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &LockFormatPainter, window, cx| {
                this.format_painter_lock(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PaintFormat, window, cx| {
                this.paint_format_selection(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Copy, window, cx| {
                if !this.forward_to_pdf(window, cx, |view, _, cx| view.copy_selection(cx)) {
                    this.copy(false, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Cut, window, cx| this.copy(true, window, cx)))
            .on_action(cx.listener(|this, _: &Paste, window, cx| this.paste(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleBold, window, cx| {
                this.toggle_flag(|s| s.bold, StyleChange::Bold, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleItalic, window, cx| {
                this.toggle_flag(|s| s.italic, StyleChange::Italic, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleStrikethrough, window, cx| {
                this.toggle_flag(|s| s.strike, StyleChange::Strike, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &GrowFont, window, cx| this.step_font_size(true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &ShrinkFont, window, cx| {
                this.step_font_size(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleUnderline, window, cx| {
                this.toggle_flag(
                    |s| s.underline != Underline::None,
                    StyleChange::Underline,
                    window,
                    cx,
                )
            }))
            .on_action(cx.listener(|this, _: &AlignLeft, window, cx| {
                this.style(StyleChange::Align(HAlign::Left), window, cx)
            }))
            .on_action(cx.listener(|this, _: &AlignCenter, window, cx| {
                this.style(StyleChange::Align(HAlign::Center), window, cx)
            }))
            .on_action(cx.listener(|this, _: &AlignRight, window, cx| {
                this.style(StyleChange::Align(HAlign::Right), window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &AlignCenterAcrossSelection, window, cx| {
                    this.style(StyleChange::Align(HAlign::CenterContinuous), window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &AlignTop, window, cx| {
                this.style(StyleChange::VAlign(VAlign::Top), window, cx)
            }))
            .on_action(cx.listener(|this, _: &AlignMiddle, window, cx| {
                this.style(StyleChange::VAlign(VAlign::Center), window, cx)
            }))
            .on_action(cx.listener(|this, _: &AlignBottom, window, cx| {
                this.style(StyleChange::VAlign(VAlign::Bottom), window, cx)
            }))
            .on_action(cx.listener(|this, _: &RotateCCW, window, cx| {
                this.rotate_preset(Rotation::Degrees(45), window, cx)
            }))
            .on_action(cx.listener(|this, _: &RotateCW, window, cx| {
                this.rotate_preset(Rotation::Degrees(-45), window, cx)
            }))
            .on_action(cx.listener(|this, _: &RotateVerticalText, window, cx| {
                this.rotate_preset(Rotation::Stacked, window, cx)
            }))
            .on_action(cx.listener(|this, _: &RotateUp, window, cx| {
                this.rotate_preset(Rotation::Degrees(90), window, cx)
            }))
            .on_action(cx.listener(|this, _: &RotateDown, window, cx| {
                this.rotate_preset(Rotation::Degrees(-90), window, cx)
            }))
            .on_action(cx.listener(|this, _: &FormatCellsAlignment, window, cx| {
                this.open_format_dialog(Some(FormatTab::Alignment), window, cx)
            }))
            .on_action(cx.listener(|this, _: &FormatGeneral, window, cx| {
                this.style(StyleChange::NumberFormat(NumberFormat::General), window, cx)
            }))
            .on_action(cx.listener(|this, _: &BordersAll, window, cx| {
                this.style(StyleChange::Borders(BorderPreset::All), window, cx)
            }))
            .on_action(cx.listener(|this, _: &BordersOutside, window, cx| {
                this.style(StyleChange::Borders(BorderPreset::Outside), window, cx)
            }))
            .on_action(cx.listener(|this, _: &BorderBottom, window, cx| {
                this.style(StyleChange::Borders(BorderPreset::Bottom), window, cx)
            }))
            .on_action(cx.listener(|this, _: &BordersNone, window, cx| {
                this.style(StyleChange::Borders(BorderPreset::None), window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectCurrentRegion, window, cx| {
                this.find_current_region_then(window, cx, any_time, |this, region, _, cx| {
                    this.grid
                        .update(cx, |grid, cx| grid.select(region.start, region.end, cx));
                });
            }))
            // The palette is a sibling of the grid, so its commands reach the workspace, not the grid.
            .on_action(cx.listener(|this, _: &ScrollToActive, _, cx| {
                this.forward_to_grid(cx, |grid, cx| grid.scroll_to_active(cx));
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.forward_to_grid(cx, |grid, cx| grid.select_all(cx));
            }))
            .on_action(cx.listener(|this, _: &SelectColumn, _, cx| {
                this.forward_to_grid(cx, |grid, cx| grid.select_column(cx));
            }))
            .on_action(cx.listener(|this, _: &SelectRow, _, cx| {
                this.forward_to_grid(cx, |grid, cx| grid.select_row(cx));
            }))
            .on_action(cx.listener(|this, _: &EditCell, _, cx| {
                this.forward_to_grid(cx, |grid, cx| grid.edit_cell(cx));
            }))
            .on_action(cx.listener(|this, _: &InsertLineBreak, _, cx| {
                this.forward_to_grid(cx, |grid, cx| grid.insert_line_break(cx));
            }))
            .on_action(cx.listener(|this, _: &SelectVisibleCells, _, cx| {
                this.select_visible_cells(cx);
            }))
            .on_action(cx.listener(|this, _: &SelectPrecedents, window, cx| {
                this.select_precedents(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectDependents, window, cx| {
                this.select_dependents(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleAutoFilter, window, cx| {
                this.toggle_auto_filter(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ClearAllFilters, window, cx| {
                this.clear_all_filters(window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenFilterList, window, cx| {
                this.open_filter_list_at_active(window, cx)
            }))
            .on_action(cx.listener(|this, _: &CancelFilter, _, cx| this.cancel_filter(cx)))
            .on_action(cx.listener(|this, _: &CancelRotation, _, cx| this.cancel_rotation(cx)))
            .on_action(
                cx.listener(|this, _: &FreezeTopRow, window, cx| this.freeze(1, 0, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &FreezeFirstColumn, window, cx| {
                    this.freeze(0, 1, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &SortAscending, window, cx| this.sort(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SortDescending, window, cx| this.sort(true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &IncreaseDecimal, window, cx| {
                this.step_decimals(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &DecreaseDecimal, window, cx| {
                this.step_decimals(false, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ToggleWrapText, window, cx| this.toggle_wrap(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleShrinkToFit, window, cx| {
                    this.toggle_shrink(window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &HideRows, window, cx| this.hide(true, true, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &UnhideRows, window, cx| this.hide(true, false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &HideColumns, window, cx| this.hide(false, true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &UnhideColumns, window, cx| {
                this.hide(false, false, window, cx)
            }))
            .on_action(cx.listener(|_, _: &ToggleSummaryAverage, _, cx| {
                toggle_summary_item(SummaryItem::Average, cx)
            }))
            .on_action(cx.listener(|_, _: &ToggleSummaryCount, _, cx| {
                toggle_summary_item(SummaryItem::Count, cx)
            }))
            .on_action(cx.listener(|_, _: &ToggleSummaryNumericalCount, _, cx| {
                toggle_summary_item(SummaryItem::NumericalCount, cx)
            }))
            .on_action(cx.listener(|_, _: &ToggleSummaryMin, _, cx| {
                toggle_summary_item(SummaryItem::Min, cx)
            }))
            .on_action(cx.listener(|_, _: &ToggleSummaryMax, _, cx| {
                toggle_summary_item(SummaryItem::Max, cx)
            }))
            .on_action(cx.listener(|_, _: &ToggleSummarySum, _, cx| {
                toggle_summary_item(SummaryItem::Sum, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleGridlines, window, cx| {
                this.toggle_gridlines(window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ToggleHeadings, window, cx| {
                    this.toggle_headings(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleFormulaBar, window, cx| {
                this.toggle_formula_bar(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleFormulas, _, cx| {
                this.show_formulas = !this.show_formulas;
                let message = if this.show_formulas {
                    t!("notice.showing_formulas")
                } else {
                    t!("notice.showing_values")
                };
                this.notify(Severity::Info, message, cx);
                this.fetch_cells(CellsRefresh::Replace, cx);
            }))
            .on_action(
                cx.listener(|this, _: &PasteValues, window, cx| this.paste_values(window, cx)),
            )
            .on_action(cx.listener(|this, _: &FormatCells, window, cx| {
                this.open_format_dialog(None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FormatCellsFont, window, cx| {
                this.open_format_dialog(Some(FormatTab::Font), window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &GenerateData, window, cx| this.open_generate(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ApplyNumberFormat, window, cx| {
                this.apply_format_dialog(window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseFormatDialog, window, cx| {
                this.close_format_dialog(window, cx)
            }))
            .on_action(cx.listener(|this, _: &RowHeight, window, cx| {
                this.open_size_dialog(LineAxis::Row, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ColumnWidth, window, cx| {
                this.open_size_dialog(LineAxis::Column, window, cx)
            }))
            .on_action(cx.listener(|this, _: &AutoFitRowHeight, window, cx| {
                this.auto_fit_selection(LineAxis::Row, window, cx)
            }))
            .on_action(cx.listener(|this, _: &AutoFitColumnWidth, window, cx| {
                this.auto_fit_selection(LineAxis::Column, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ApplyLineSize, window, cx| {
                    this.apply_size_dialog(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &CloseLineSizeDialog, window, cx| {
                this.close_size_dialog(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ConfirmCloseDialog, window, cx| {
                this.confirm_close_dialog(window, cx)
            }))
            .on_action(cx.listener(|this, _: &DiscardCloseDialog, window, cx| {
                this.discard_close_dialog(window, cx)
            }))
            .on_action(cx.listener(|this, _: &CancelCloseDialog, window, cx| {
                this.cancel_close_dialog(window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &OpenRecent1, window, cx| this.open_recent(0, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &OpenRecent2, window, cx| this.open_recent(1, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &OpenRecent3, window, cx| this.open_recent(2, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &OpenRecent4, window, cx| this.open_recent(3, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &OpenRecent5, window, cx| this.open_recent(4, window, cx)),
            )
            .on_action(cx.listener(|this, _: &CycleReference, window, cx| {
                let mut cycled = false;
                this.forward_to_grid(cx, |grid, cx| cycled = grid.cycle_reference(cx));
                if cycled {
                    return;
                }
                if let Some(change) = this.last_style.clone() {
                    this.style(change, window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &DuplicateSheet, window, cx| {
                    this.duplicate_sheet(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ClearFormats, window, cx| {
                if let Some(sheet) = this.active_sheet() {
                    let areas = this.selected_areas(cx);
                    this.edit_on(sheet, window, cx, move |wb, sheet| {
                        in_every_area(wb, &areas, Budget::Styled, |wb, range| {
                            wb.clear_formats(sheet, range)
                        })
                    });
                }
            }))
            .on_action(cx.listener(|this, _: &ClearAll, window, cx| {
                if let Some(sheet) = this.active_sheet() {
                    let areas = this.selected_areas(cx);
                    this.edit_on(sheet, window, cx, move |wb, sheet| {
                        within_budget(&areas, Budget::Styled)?;
                        wb.clear_all_areas(sheet, &areas)
                    });
                }
            }))
            .on_action(cx.listener(|this, _: &EditNote, window, cx| {
                this.open_note_editor(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseNoteEditor, window, cx| {
                this.close_note_editor(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseNoteDialog, window, cx| {
                this.close_note_dialog(window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteNote, window, cx| {
                this.delete_notes(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CancelFormulaBar, window, cx| {
                this.close_formula_bar(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NoFill, window, cx| {
                this.style(StyleChange::Fill(None), window, cx)
            }))
            .on_action(cx.listener(|this, _: &AutomaticFontColor, window, cx| {
                this.style(StyleChange::FontColor(None), window, cx)
            }))
            .on_action(cx.listener(|this, _: &FormatNumber, window, cx| {
                this.style(StyleChange::NumberFormat(NumberFormat::Number), window, cx)
            }))
            .on_action(cx.listener(|this, _: &FormatCurrency, window, cx| {
                this.style(
                    StyleChange::NumberFormat(NumberFormat::Currency),
                    window,
                    cx,
                )
            }))
            .on_action(cx.listener(|this, _: &FormatPercent, window, cx| {
                this.style(StyleChange::NumberFormat(NumberFormat::Percent), window, cx)
            }))
            .on_action(cx.listener(|this, _: &FormatDate, window, cx| {
                this.style(StyleChange::NumberFormat(NumberFormat::Date), window, cx)
            }))
            .on_action(cx.listener(|this, _: &InterfaceLarger, _, cx| {
                interface_scale::larger(cx);
                this.announce_interface_size(cx);
            }))
            .on_action(cx.listener(|this, _: &InterfaceSmaller, _, cx| {
                interface_scale::smaller(cx);
                this.announce_interface_size(cx);
            }))
            .on_action(cx.listener(|this, _: &InterfaceReset, _, cx| {
                interface_scale::reset(cx);
                this.announce_interface_size(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleReduceMotion, _, cx| {
                let reduce = !cx.reduce_motion();
                cx.set_reduce_motion(reduce);
                let message = if reduce {
                    t!("notice.reduce_motion_on")
                } else {
                    t!("notice.reduce_motion_off")
                };
                this.notify(Severity::Info, message, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomIn, window, cx| {
                if this.forward_to_pdf(window, cx, |view, _, cx| view.step_zoom(true, cx))
                    || this.forward_to_text(cx, |pane, cx| pane.zoom_in(cx))
                    || this.forward_to_notes(cx, |view, cx| view.zoom_in(cx))
                {
                    return;
                }
                this.grid.update(cx, |g, cx| g.set_zoom(g.zoom() + 0.1, cx));
                this.refresh_cells(cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomOut, window, cx| {
                if this.forward_to_pdf(window, cx, |view, _, cx| view.step_zoom(false, cx))
                    || this.forward_to_text(cx, |pane, cx| pane.zoom_out(cx))
                    || this.forward_to_notes(cx, |view, cx| view.zoom_out(cx))
                {
                    return;
                }
                this.grid.update(cx, |g, cx| g.set_zoom(g.zoom() - 0.1, cx));
                this.refresh_cells(cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomReset, window, cx| {
                if this.forward_to_pdf(window, cx, |view, _, cx| view.actual_size(cx))
                    || this.forward_to_text(cx, |pane, cx| pane.zoom_reset(cx))
                    || this.forward_to_notes(cx, |view, cx| view.zoom_reset(cx))
                {
                    return;
                }
                this.grid.update(cx, |g, cx| g.set_zoom(1.0, cx));
                this.refresh_cells(cx);
            }))
            .on_action(cx.listener(|this, _: &ResetDocumentZoom, window, cx| {
                if !this.forward_to_pdf(window, cx, |view, _, cx| view.actual_size(cx))
                    && !this.forward_to_text(cx, |pane, cx| pane.zoom_reset(cx))
                {
                    this.forward_to_notes(cx, |view, cx| view.zoom_reset(cx));
                }
            }))
            .on_action(
                cx.listener(|this, _: &NextSheet, window, cx| this.step_sheet(true, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PreviousSheet, window, cx| {
                    this.step_sheet(false, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &TabColor, window, cx| this.open_tab_color(window, cx)),
            )
            .on_action(cx.listener(|this, _: &HideSheet, window, cx| this.hide_sheet(window, cx)))
            .on_action(
                cx.listener(|this, _: &UnhideSheet, window, cx| this.open_unhide(window, cx)),
            )
            .on_action(cx.listener(|this, _: &MoveOrCopySheet, window, cx| {
                this.open_move_or_copy(window, cx)
            }))
            .on_action(cx.listener(|this, _: &NewSheet, window, cx| this.add_sheet(window, cx)))
            .on_action(cx.listener(|this, _: &InsertChart, _, cx| this.insert_chart(cx)))
            .on_action(
                cx.listener(|this, _: &RenameSheet, window, cx| this.open_rename(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ConfirmCsvImport, window, cx| {
                this.confirm_csv_import(window, cx)
            }))
            .on_action(cx.listener(|this, _: &CancelCsvImport, window, cx| {
                this.cancel_csv_import(window, cx)
            }))
            .on_action(cx.listener(|this, _: &SetColumnGeneral, _, cx| {
                this.change_csv_preview(cx, |preview, cx| {
                    preview.set_format(ColumnFormat::General, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &SetColumnText, _, cx| {
                this.change_csv_preview(cx, |preview, cx| {
                    preview.set_format(ColumnFormat::Text, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &ToggleKeepAllAsText, _, cx| {
                this.change_csv_preview(cx, |preview, cx| preview.toggle_keep_all(cx))
            }))
            .on_action(cx.listener(|this, _: &GoTo, window, cx| this.open_go_to(window, cx)))
            .on_action(cx.listener(|this, _: &FillDown, window, cx| this.fill(true, window, cx)))
            .on_action(cx.listener(|this, _: &FillDownToData, window, cx| {
                if let Some(source) = this.single_area(cx) {
                    this.fill_down_to_data(source, FillGesture::Plain, window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &FillRight, window, cx| this.fill(false, window, cx)))
            .on_action(cx.listener(|this, _: &AutoSum, window, cx| {
                this.auto_sum(auto_sum::Aggregate::Sum, window, cx)
            }))
            .on_action(cx.listener(|this, _: &AutoSumAverage, window, cx| {
                this.auto_sum(auto_sum::Aggregate::Average, window, cx)
            }))
            .on_action(cx.listener(|this, _: &AutoSumCountNumbers, window, cx| {
                this.auto_sum(auto_sum::Aggregate::CountNumbers, window, cx)
            }))
            .on_action(cx.listener(|this, _: &AutoSumMax, window, cx| {
                this.auto_sum(auto_sum::Aggregate::Max, window, cx)
            }))
            .on_action(cx.listener(|this, _: &AutoSumMin, window, cx| {
                this.auto_sum(auto_sum::Aggregate::Min, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &InsertDate, window, cx| this.insert_now(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &InsertTime, window, cx| this.insert_now(true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &InsertRows, window, cx| {
                this.structure_edit(
                    window,
                    cx,
                    StructureEdit::Lines(LineAxis::Row, LineChange::Insert),
                )
            }))
            .on_action(cx.listener(|this, _: &DeleteRows, window, cx| {
                this.structure_edit(
                    window,
                    cx,
                    StructureEdit::Lines(LineAxis::Row, LineChange::Delete),
                )
            }))
            .on_action(cx.listener(|this, _: &InsertColumns, window, cx| {
                this.structure_edit(
                    window,
                    cx,
                    StructureEdit::Lines(LineAxis::Column, LineChange::Insert),
                )
            }))
            .on_action(cx.listener(|this, _: &DeleteColumns, window, cx| {
                this.structure_edit(
                    window,
                    cx,
                    StructureEdit::Lines(LineAxis::Column, LineChange::Delete),
                )
            }))
            .on_action(cx.listener(|this, _: &InsertSelection, window, cx| {
                this.insert_or_delete_selection(LineChange::Insert, window, cx)
            }))
            .on_action(cx.listener(|this, _: &DeleteSelection, window, cx| {
                this.insert_or_delete_selection(LineChange::Delete, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FreezePanes, window, cx| {
                this.structure_edit(window, cx, StructureEdit::FreezePanes)
            }))
            .on_action(cx.listener(|this, _: &CloseGoTo, window, cx| this.close_go_to(window, cx)))
            .on_action(
                cx.listener(|this, _: &CloseRename, window, cx| this.close_rename(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &DeleteSheet, window, cx| this.delete_sheet(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &MoveSheetLeft, window, cx| {
                    this.move_sheet(true, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &MoveSheetRight, window, cx| {
                this.move_sheet(false, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &TogglePalette, window, cx| this.toggle_palette(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ClosePalette, window, cx| this.close_palette(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SearchFiles, window, cx| this.toggle_search(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &CloseSearch, window, cx| this.close_search(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ChartColumn, _, cx| {
                this.set_chart_kind(ChartKind::Column, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ChartLine, _, cx| this.set_chart_kind(ChartKind::Line, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ChartPie, _, cx| this.set_chart_kind(ChartKind::Pie, cx)),
            )
            .on_action(cx.listener(|this, _: &CopyChartMermaid, _, cx| this.copy_chart_mermaid(cx)))
            .on_action(
                cx.listener(|this, _: &ExportChartSvg, window, cx| {
                    this.export_chart_svg(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &CloseChart, window, cx| this.close_chart(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleDiagnostics, _, cx| {
                this.diagnostics = !this.diagnostics;
                cx.notify();
            }))
            .on_action(|_: &ToggleTheme, _, cx| theme::cycle(cx))
            .on_action(
                cx.listener(|this, _: &SelectTheme, window, cx| {
                    this.toggle_theme_picker(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &CancelThemePicker, window, cx| {
                this.cancel_theme_picker(window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ToggleSidebar, window, cx| this.toggle_sidebar(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleAgentChat, window, cx| this.toggle_chat(window, cx)),
            )
            .on_action(cx.listener(|this, _: &FocusAgentChat, window, cx| {
                this.open_chat(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CycleChatLayout, window, cx| {
                this.change_chat_layout(ChatLayoutState::cycled, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleChatFullWindow, window, cx| {
                this.change_chat_layout(ChatLayoutState::toggled_full_window, window, cx)
            }))
            .on_action(cx.listener(|this, _: &DockChat, window, cx| {
                this.change_chat_layout(|state| state.set(ChatLayout::Docked), window, cx)
            }))
            .on_action(cx.listener(|this, _: &SplitChatBesideSheet, window, cx| {
                this.change_chat_layout(|state| state.set(ChatLayout::SideBySide), window, cx)
            }))
            .on_action(cx.listener(|this, _: &FillWindowWithChat, window, cx| {
                this.change_chat_layout(|state| state.set(ChatLayout::FullWindow), window, cx)
            }))
            .on_action(cx.listener(|this, _: &AddSelectionToChat, window, cx| {
                this.add_selection_to_chat(window, cx)
            }))
            .on_action(cx.listener(|this, _: &NewAgentConversation, window, cx| {
                this.new_agent_conversation(window, cx)
            }))
            .on_action(cx.listener(|this, _: &AllowChatPermission, _, cx| {
                this.answer_chat_permission(true, cx)
            }))
            .on_action(cx.listener(|this, _: &DenyChatPermission, _, cx| {
                this.answer_chat_permission(false, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusNextPane, window, cx| {
                this.step_pane(pane_cycle::Step::Next, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousPane, window, cx| {
                this.step_pane(pane_cycle::Step::Previous, window, cx)
            }))
            .on_action(cx.listener(|this, _: &LeavePane, window, cx| this.leave_pane(window, cx)))
            .on_action(cx.listener(|this, _: &NextPaneControl, window, cx| {
                this.step_pane_control(pane_cycle::Step::Next, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousPaneControl, window, cx| {
                this.step_pane_control(pane_cycle::Step::Previous, window, cx)
            }))
            .on_action(cx.listener(|this, _: &WidenSidebar, window, cx| {
                this.step_panel(Panel::Sidebar, Resize::Wider, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NarrowSidebar, window, cx| {
                this.step_panel(Panel::Sidebar, Resize::Narrower, window, cx)
            }))
            .on_action(cx.listener(|this, _: &WidenChat, window, cx| {
                this.step_panel(Panel::Chat, Resize::Wider, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NarrowChat, window, cx| {
                this.step_panel(Panel::Chat, Resize::Narrower, window, cx)
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.drag_panel(event, window, cx)
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_panel_drag(cx)),
            )
            .when(self.panels_dragging(), |root| root.cursor_col_resize())
            .on_action(cx.listener(|this, _: &NewSpace, window, cx| this.new_space(window, cx)))
            .on_action(
                cx.listener(|this, _: &RenameSpace, window, cx| this.rename_space(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &DeleteSpace, window, cx| this.delete_space(window, cx)),
            )
            .on_action(cx.listener(|this, _: &CycleSpaceColor, _, cx| this.cycle_space_color(cx)))
            .on_action(
                cx.listener(|this, _: &CustomizeSpace, window, cx| {
                    this.customize_space(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ResetSpaceAppearance, window, cx| {
                this.reset_space_appearance(window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseSpacePanel, window, cx| {
                this.close_space_panel(window, cx)
            }))
            .on_action(cx.listener(|this, _: &DeleteFile, window, cx| this.delete_file(window, cx)))
            .on_action(cx.listener(|this, _: &CloseSpaceRename, window, cx| {
                this.close_space_rename(window, cx)
            }))
            .on_action(cx.listener(|this, _: &MoveToPreviousSpace, _, cx| {
                this.shift_document(Neighbour::Previous, cx)
            }))
            .on_action(cx.listener(|this, _: &MoveToNextSpace, _, cx| {
                this.shift_document(Neighbour::Next, cx)
            }))
            .on_action(cx.listener(|this, _: &ApplyHeldSettings, _, cx| {
                this.decide_held_settings(HeldDecision::Apply, cx)
            }))
            .on_action(cx.listener(|this, _: &KeepCurrentSettings, _, cx| {
                this.decide_held_settings(HeldDecision::Keep, cx)
            }))
            .on_action(cx.listener(|this, _: &LetAgentsEdit, _, cx| this.toggle_agent_editing(cx)))
            .capture_action(cx.listener(|this, _: &zenkai_grid::Cancel, _, cx| {
                if this.dismiss_note_card_on_escape(cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &DismissNotice, _, cx| {
                if this.dismiss_note_card_on_escape(cx) {
                    cx.stop_propagation();
                }
            }))
            .on_action(
                cx.listener(|this, _: &DismissNotice, window, cx| this.dismiss_notice(window, cx)),
            )
            .on_action(cx.listener(|this, _: &CancelOpen, window, cx| {
                if !this.cancel_open(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &zenkai_grid::Cancel, window, cx| {
                if this.cancel_text_split(cx) {
                    return;
                }
                if this.condfmt_is_busy() {
                    this.cancel_condfmt(window, cx);
                    return;
                }
                if this.notices.card().is_none() && !this.escape_cancelled_open {
                    this.escape_cancelled_open = this.cancel_open(window, cx);
                    if this.escape_cancelled_open {
                        return;
                    }
                }
                this.dismiss_notice(window, cx)
            }))
            .on_key_up(cx.listener(|this, _: &KeyUpEvent, _, _| {
                this.escape_cancelled_open = false;
            }))
            .on_action(cx.listener(|this, _: &CopyNotice, _, cx| this.copy_notice(cx)))
            .on_action(cx.listener(|this, _: &UpdateNow, window, cx| this.update_now(window, cx)))
            .on_action(
                cx.listener(|this, _: &CancelUpdate, window, cx| this.cancel_update(window, cx)),
            )
            .on_action(cx.listener(|this, _: &RestartToUpdate, window, cx| {
                this.restart_to_update(window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &OpenReleases, window, cx| this.open_releases(window, cx)),
            )
            .on_action(cx.listener(|this, _: &OpenInstallPage, window, cx| {
                this.open_install_page(window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ShowWhatsNew, window, cx| this.show_whats_new(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowMessages, window, cx| this.toggle_messages(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &CloseMessages, window, cx| this.close_messages(window, cx)),
            )
            .on_action(cx.listener(|this, _: &NextMessage, _, cx| this.step_message(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousMessage, _, cx| this.step_message(false, cx)))
            .on_action(
                cx.listener(|this, _: &FocusNotice, window, cx| this.focus_notice(window, cx)),
            )
            .on_action(cx.listener(|this, _: &AllowAgentChange, window, cx| {
                this.decide_agent_change(Decision::Allow, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextAgentChange, window, cx| {
                this.step_review(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousAgentChange, window, cx| {
                this.step_review(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &KeepAgentChange, window, cx| {
                this.keep_review_cell(window, cx)
            }))
            .on_action(cx.listener(|this, _: &RejectAgentChange, window, cx| {
                this.reject_review_cell(window, cx)
            }))
            .on_action(cx.listener(|this, _: &KeepAllAgentChanges, window, cx| {
                this.keep_all_review(window, cx)
            }))
            .on_action(cx.listener(|this, _: &RejectAllAgentChanges, window, cx| {
                this.reject_all_review(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowAgentChange, window, cx| {
                this.show_agent_change(window, cx)
            }))
            .on_action(cx.listener(|this, _: &DenyAgentChange, window, cx| {
                this.decide_agent_change(Decision::Deny, window, cx)
            }))
            .child(focus_ring::pointer_listener())
            .child(self.render_title_bar(window, cx))
            .children(self.render_agent_approval(window, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .children(
                        self.render_sidebar(window, cx)
                            .filter(|_| !self.chat_fills_window()),
                    )
                    .children((!self.chat_fills_window()).then(|| {
                        if self.documents.active().is_some() {
                            self.render_workbook(busy_label.clone(), window, cx)
                                .into_any_element()
                        } else if let Some(entry) = self.shown_pane() {
                            self.render_text(entry.pane.clone(), busy_label.clone(), window, cx)
                                .into_any_element()
                        } else if let Some(view) = self.shown_pdf_view() {
                            self.render_pdf(view, busy_label.clone(), window, cx)
                                .into_any_element()
                        } else if let Some(view) = self.shown_notes_view() {
                            self.render_notes(view, busy_label.clone(), window, cx)
                                .into_any_element()
                        } else {
                            self.render_empty(busy_label.clone(), window, cx)
                                .into_any_element()
                        }
                    }))
                    .children(self.render_chat(window, cx)),
            )
            .children(self.filter_list.as_ref().map(|open| open.list().clone()))
            .children(self.render_busy(busy_label, cx))
            .children(self.render_toast(cx))
            .children(self.render_notice_card(window, cx))
            .children(self.render_messages(window, cx))
            .children(self.render_dialog_cover())
            .children(self.render_csv_preview())
            .children(self.render_format_dialog(window, cx))
            .children(self.render_tab_color(window, cx))
            .children(self.render_unhide(window, cx))
            .children(self.render_move_copy(window, cx))
            .children(self.render_size_dialog(window, cx))
            .children(self.render_paste_special(window, cx))
            .children(self.render_paste_warning(window, cx))
            .children(self.render_note_dialog(window, cx))
            .children(self.render_duplicates(window, cx))
            .children(self.render_condfmt(window, cx))
            .children(self.render_text_columns(window, cx))
            .children(self.render_goal_seek(window, cx))
            .children(self.render_fill_series(window, cx))
            .children(self.render_close_dialog(window, cx))
            .children(self.render_generate())
            .children(self.render_space_panel(window, cx))
            // Last, so they open over the dialogs that leave the title bar in reach.
            .children(self.render_palette(window, cx))
            .children(self.render_theme_picker(window, cx))
            .children(self.render_search(window, cx))
    }
}

#[derive(Clone, Copy)]
enum OverlayAlign {
    Center,
    // The distance from the right edge of the window.
    Right(Pixels),
}

struct OverlayPlace {
    label: &'static str,
    top: f32,
    width: f32,
    list_height: f32,
    align: OverlayAlign,
    scrim: Option<Hsla>,
}

impl OverlayPlace {
    fn floating(label: &'static str, window: &Window) -> OverlayPlace {
        let place = PalettePlace::in_window(title_bar::interface_size(window));
        OverlayPlace {
            label,
            top: title_bar::PALETTE_TOP,
            width: place.width,
            list_height: place.list_height,
            align: OverlayAlign::Center,
            scrim: None,
        }
    }
}

// The component has this text in English only.
fn nothing_matches(text: &'static str, cx: &App) -> Div {
    div()
        .w_full()
        .py(rem_px(22.0))
        .text_center()
        .text_sm()
        .text_color(Calm::of(cx).muted_text)
        .child(text)
}

// The scrim covers the window: a click outside the panel closes it, and Esc does too.
fn command_overlay(
    command: Command,
    context: &'static str,
    place: OverlayPlace,
    focus: &FocusHandle,
    cx: &App,
    close: fn() -> Box<dyn Action>,
) -> Div {
    div()
        .key_context(context)
        .track_focus(focus)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .when_some(place.scrim, |overlay, scrim| overlay.bg(scrim))
        .on_any_mouse_down(|_, window, _| window.prevent_default())
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            window.dispatch_action(close(), cx)
        })
        .child(
            div()
                .absolute()
                .top(rem_px(place.top))
                .left_0()
                .right_0()
                .flex()
                .map(|row| match place.align {
                    OverlayAlign::Center => row.justify_center(),
                    OverlayAlign::Right(edge) => row.justify_end().pr(edge),
                })
                .child(
                    div()
                        .id("command-overlay")
                        .debug_selector(|| "command-overlay".into())
                        .role(Role::Dialog)
                        .aria_label(place.label)
                        .w(rem_px(place.width))
                        .rounded(rem_px(SHELL_RADIUS))
                        .shadow(Calm::of(cx).lift())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(command.bordered(true).max_h(rem_px(place.list_height))),
                ),
        )
}

fn file_label(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

// Excel's sheet tab menu; it acts on the active sheet.
fn sheet_menu(
    menu: PopupMenu,
    grid_focus: FocusHandle,
    can_hide: bool,
    can_unhide: bool,
) -> PopupMenu {
    menu.action_context(grid_focus)
        .menu(t!("menu.insert_sheet"), Box::new(NewSheet))
        .menu(t!("menu.rename"), Box::new(RenameSheet))
        .menu(t!("menu.move_or_copy"), Box::new(MoveOrCopySheet))
        .menu(t!("menu.duplicate"), Box::new(DuplicateSheet))
        .menu(t!("menu.delete"), Box::new(DeleteSheet))
        .separator()
        .menu(t!("menu.move_left"), Box::new(MoveSheetLeft))
        .menu(t!("menu.move_right"), Box::new(MoveSheetRight))
        .separator()
        .menu(t!("menu.tab_color"), Box::new(TabColor))
        .separator()
        .menu_with_disabled(t!("menu.hide"), Box::new(HideSheet), !can_hide)
        .menu_with_disabled(t!("menu.unhide"), Box::new(UnhideSheet), !can_unhide)
}

// A 4px bar along the bottom edge of the tab under a 1px line, so a color equal to the
// tab's own background still shows. The label never sits on the color.
fn color_bar(color: Rgb, edge: Hsla) -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(5.0))
        .bg(Hsla::from(rgb(color.0)))
        .border_t_1()
        .border_color(edge)
}

fn rgb_of(color: Hsla) -> Rgb {
    let rgba = color.to_rgb();
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    Rgb(channel(rgba.r) << 16 | channel(rgba.g) << 8 | channel(rgba.b))
}

// The clock is read here, when text is entered, so the engine never reads it.
fn yearless_dates() -> YearlessDates {
    YearlessDates {
        language: zenkai_i18n::active().language(),
        this_year: chrono::Datelike::year(&chrono::Local::now()),
    }
}

// Typed text with the wrap and widening it brings, as one undo step like Excel.
fn enter_text(
    wb: &mut Workbook,
    sheet: SheetId,
    pos: CellPos,
    text: &str,
    dates: YearlessDates,
) -> Result<(), EngineError> {
    wb.without_counting(|wb| {
        wb.as_one_undo_step_or_nothing(|wb| {
            // Excel turns on wrap text for a cell typed with a line break.
            let wraps = text.contains('\n') && !text.starts_with('=');
            wb.enter_typed(sheet, pos, text, dates)?;
            if wraps {
                wb.apply_style(sheet, Range::single(pos), StyleChange::Wrap(true))?;
                grow_rows(wb, sheet, &[Range::single(pos)])?;
            }
            widen_for_numbers(wb, sheet, &[Range::single(pos)])
        })
    })
}

// Excel widens a column that still has the default width when a formatted number or date
// typed into it would only show as ####. General numbers are shortened when painted
// instead, and text keeps overflowing.
// Each default-width column of the areas grows to its widest formatted number, once.
// All the areas are measured together, so a column two of them share is widened once, to
// the widest number of either, and the first MAX_AUTOFIT_CELLS cells are read in all.
fn widen_for_numbers(
    wb: &mut Workbook,
    sheet: SheetId,
    areas: &[Range],
) -> Result<(), EngineError> {
    let mut cells: Vec<CellPos> = Vec::new();
    for range in areas {
        let room = MAX_AUTOFIT_CELLS - cells.len();
        if room == 0 {
            break;
        }
        cells.extend(cells_to_widen(wb, sheet, *range, room));
    }
    // Only the columns the cells are in are measured, once each.
    let cols: Vec<ColIdx> = cells
        .iter()
        .map(|pos| pos.col)
        .collect::<std::collections::BTreeSet<ColIdx>>()
        .into_iter()
        .collect();
    let columns: std::collections::HashMap<ColIdx, LineSize> = cols
        .iter()
        .copied()
        .zip(wb.column_sizes(sheet, &cols))
        .collect();
    let mut needed: std::collections::BTreeMap<ColIdx, f32> = Default::default();
    for pos in cells {
        let view = wb.cell(sheet, pos);
        if columns[&pos.col].own || view.number.is_none() || view.style.shows_numbers_as_general() {
            continue;
        }
        let width = view.text.chars().count() as f32 * AUTOFIT_CHAR_WIDTH + 12.0;
        let entry = needed.entry(pos.col).or_insert(0.0);
        *entry = entry.max(width);
    }
    let widened: Vec<(ColIdx, ColIdx, f32)> = needed
        .into_iter()
        .filter(|(col, width)| *width > columns[col].pixels)
        .map(|(col, width)| (col, col, width))
        .collect();
    wb.set_column_widths(sheet, &widened)
}

// Small ranges are read cell by cell, and so is the used part of a large one when it is
// small; otherwise only where the sheet has content. At most `room` cells.
fn cells_to_widen(wb: &Workbook, sheet: SheetId, range: Range, room: usize) -> Vec<CellPos> {
    if range.cell_count() <= room as u64 {
        return range.positions().collect();
    }
    match range.clip_to(wb.used_end(sheet)) {
        None => Vec::new(),
        Some(used) if used.cell_count() <= room as u64 => used
            .positions()
            .filter(|pos| !wb.input(sheet, *pos).is_empty())
            .collect(),
        Some(_) => wb.filled_cells_within(sheet, range, room),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AUTOFIT_CHAR_WIDTH, CHANGED_FILE_REPLACE, CHANGED_FILE_SAVE_AS, DelimitedAction,
        MAX_AUTOFIT_CELLS, StructureEdit, TargetAction, changed_file_answers, delimited_action,
        enter_text, grow_rows, selection_edit, target_action, widen_for_numbers,
    };
    use crate::files::TargetProbe;
    use zenkai_engine::{Engine, Workbook, YearlessDates};
    use zenkai_i18n::t;
    use zenkai_types::{
        CellPos, ColIdx, DEFAULT_COL_WIDTH, Language, LineAxis, LineChange, Range, RowIdx, SheetId,
        StyleChange,
    };

    const IN_2026: YearlessDates = YearlessDates {
        language: Language::English,
        this_year: 2026,
    };

    #[test]
    fn save_as_target_follows_the_probe_in_the_order_excel_asks() {
        let same = TargetProbe {
            same_as_source: true,
            exists: false,
        };
        let taken = TargetProbe {
            same_as_source: false,
            exists: true,
        };
        let free = TargetProbe {
            same_as_source: false,
            exists: false,
        };
        assert_eq!(
            target_action(&same, false, true, true),
            TargetAction::RefuseOriginal
        );
        assert_eq!(
            target_action(&same, false, false, true),
            TargetAction::ConfirmReplacingOriginal
        );
        assert_eq!(
            target_action(&same, true, false, false),
            TargetAction::SaveOverOriginal
        );
        assert_eq!(
            target_action(&taken, true, false, false),
            TargetAction::ConfirmReplacingExisting
        );
        assert_eq!(
            target_action(&taken, false, true, true),
            TargetAction::SaveNew
        );
        assert_eq!(
            target_action(&free, true, false, false),
            TargetAction::SaveNew
        );
    }

    #[test]
    fn delimited_save_as_to_the_open_csv_saves_it_and_any_other_name_exports() {
        let probe = |same_as_source, exists| TargetProbe {
            same_as_source,
            exists,
        };
        assert_eq!(
            delimited_action(&probe(false, true)),
            DelimitedAction::Export
        );
        assert_eq!(
            delimited_action(&probe(true, false)),
            DelimitedAction::SaveInPlace
        );
        assert_eq!(
            delimited_action(&probe(false, false)),
            DelimitedAction::Export
        );
    }

    #[test]
    fn insert_and_delete_follow_the_shape_of_the_selection() {
        let at = |row, col| CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col));
        let max_row = i64::from(zenkai_types::MAX_ROWS) - 1;
        let max_col = i64::from(zenkai_types::MAX_COLS) - 1;
        let column = Range::new(at(0, 2), at(max_row, 3));
        let row = Range::new(at(4, 0), at(5, max_col));
        let cells = Range::new(at(1, 1), at(2, 2));
        assert!(matches!(
            selection_edit(LineChange::Delete, column),
            Some(StructureEdit::Lines(LineAxis::Column, LineChange::Delete))
        ));
        assert!(matches!(
            selection_edit(LineChange::Insert, column),
            Some(StructureEdit::Lines(LineAxis::Column, LineChange::Insert))
        ));
        assert!(matches!(
            selection_edit(LineChange::Delete, row),
            Some(StructureEdit::Lines(LineAxis::Row, LineChange::Delete))
        ));
        assert!(matches!(
            selection_edit(LineChange::Insert, row),
            Some(StructureEdit::Lines(LineAxis::Row, LineChange::Insert))
        ));
        let sheet = Range::new(at(0, 0), at(max_row, max_col));
        for change in [LineChange::Insert, LineChange::Delete] {
            assert!(selection_edit(change, cells).is_none());
            assert!(selection_edit(change, sheet).is_none());
        }
    }

    #[test]
    fn changed_file_prompt_defaults_to_cancel() {
        let answers = changed_file_answers();
        assert!(answers[0].is_cancel());
        assert_eq!(
            answers.iter().filter(|answer| answer.is_cancel()).count(),
            1
        );
        assert_eq!(
            answers[CHANGED_FILE_REPLACE].label().as_ref(),
            t!("button.replace")
        );
        assert_eq!(
            answers[CHANGED_FILE_SAVE_AS].label().as_ref(),
            t!("button.save_as")
        );
    }

    const SHEET: SheetId = SheetId(0);

    fn a1() -> CellPos {
        CellPos::default()
    }

    fn wrapped_grow(wb: &mut Workbook, areas: &[Range]) {
        for area in areas {
            wb.apply_style(SHEET, *area, StyleChange::Wrap(true))
                .unwrap();
        }
        grow_rows(wb, SHEET, areas).unwrap();
    }

    fn row_height(wb: &Workbook, row: RowIdx) -> Option<f32> {
        wb.sizes(SHEET)
            .rows
            .iter()
            .find(|(candidate, _)| *candidate == row)
            .map(|(_, height)| *height)
    }

    fn column_is_widened(wb: &Workbook) -> bool {
        wb.sizes(SHEET)
            .columns
            .iter()
            .any(|span| span.first == a1().col && span.width > DEFAULT_COL_WIDTH)
    }

    fn priced_number(wb: &mut Workbook, format: &str) {
        wb.set_input(SHEET, a1(), "1234.5").unwrap();
        wb.set_number_format(SHEET, Range::single(a1()), format)
            .unwrap();
    }

    #[test]
    fn one_undo_takes_back_a_typed_date_and_the_widening_it_caused() {
        for date in ["1/2/2024", "2024-01-02"] {
            let mut wb = Workbook::new_empty().unwrap();
            let before = wb.cell(SHEET, a1());
            enter_text(&mut wb, SHEET, a1(), date, IN_2026).unwrap();
            assert!(column_is_widened(&wb), "{date}");
            let entered = wb.cell(SHEET, a1());
            let widened = wb.sizes(SHEET);

            let mut control = Workbook::new_empty().unwrap();
            control
                .set_column_width(SHEET, a1().col, widened.columns[0].width)
                .unwrap();
            control.undo().unwrap();

            wb.undo().unwrap();
            assert_eq!(wb.cell(SHEET, a1()), before, "{date}");
            assert_eq!(wb.sizes(SHEET), control.sizes(SHEET), "{date}");

            wb.redo().unwrap();
            assert_eq!(wb.cell(SHEET, a1()), entered, "{date}");
            assert_eq!(wb.sizes(SHEET), widened, "{date}");

            wb.undo().unwrap();
            enter_text(&mut wb, SHEET, a1(), "7", IN_2026).unwrap();
            assert_eq!(wb.cell(SHEET, a1()).text, "7", "{date}");
        }
    }

    // Issue 441: Excel reads a day and month without a year as that day of this year.
    #[test]
    fn a_typed_day_and_month_becomes_a_date_of_the_current_year() {
        let mut wb = Workbook::new_empty().unwrap();
        enter_text(&mut wb, SHEET, a1(), "1-2", IN_2026).unwrap();
        let cell = wb.cell(SHEET, a1());
        assert_eq!(cell.text, "2-Jan");
        assert_eq!(cell.style.num_fmt, "d-mmm");
        wb.undo().unwrap();
        assert_eq!(wb.input(SHEET, a1()), "");
        assert_eq!(wb.cell(SHEET, a1()).style.num_fmt, "general");
    }

    #[test]
    fn a_typed_formula_is_computed_before_its_column_is_widened() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.set_number_format(SHEET, Range::single(a1()), "$#,##0.00")
            .unwrap();
        enter_text(&mut wb, SHEET, a1(), "=1234.5*1", IN_2026).unwrap();
        assert!(column_is_widened(&wb));
    }

    #[test]
    fn formatting_a_number_that_no_longer_fits_widens_its_column() {
        let mut wb = Workbook::new_empty().unwrap();
        priced_number(&mut wb, "$#,##0.00");
        widen_for_numbers(&mut wb, SHEET, &[Range::single(a1())]).unwrap();
        assert!(column_is_widened(&wb));
    }

    #[test]
    fn a_number_in_general_format_does_not_widen_its_column() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.set_input(SHEET, a1(), "123456789012345").unwrap();
        widen_for_numbers(&mut wb, SHEET, &[Range::single(a1())]).unwrap();
        assert!(!column_is_widened(&wb));
    }

    #[test]
    fn a_formatted_number_that_fits_leaves_the_column_alone() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.set_input(SHEET, a1(), "5").unwrap();
        wb.set_number_format(SHEET, Range::single(a1()), "0.0")
            .unwrap();
        widen_for_numbers(&mut wb, SHEET, &[Range::single(a1())]).unwrap();
        assert!(!column_is_widened(&wb));
    }

    #[test]
    fn a_number_under_text_does_not_widen_its_column() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.set_input(SHEET, a1(), "123456.789123456").unwrap();
        wb.set_number_format(SHEET, Range::single(a1()), "@")
            .unwrap();
        widen_for_numbers(&mut wb, SHEET, &[Range::single(a1())]).unwrap();
        assert!(!column_is_widened(&wb));
    }

    #[test]
    fn a_column_with_a_custom_width_is_never_widened() {
        let mut wb = Workbook::new_empty().unwrap();
        priced_number(&mut wb, "$#,##0.00");
        wb.set_column_width(SHEET, a1().col, 40.0).unwrap();
        widen_for_numbers(&mut wb, SHEET, &[Range::single(a1())]).unwrap();
        let widths: Vec<f32> = wb
            .sizes(SHEET)
            .columns
            .iter()
            .map(|span| span.width)
            .collect();
        assert_eq!(widths.len(), 1);
        assert!(widths[0] < DEFAULT_COL_WIDTH);
    }

    #[test]
    fn a_whole_column_widens_for_the_numbers_in_its_used_part() {
        let mut wb = Workbook::new_empty().unwrap();
        priced_number(&mut wb, "$#,##0.00");
        widen_for_numbers(&mut wb, SHEET, &[Range::parse_a1("A1:A1048576").unwrap()]).unwrap();
        assert!(column_is_widened(&wb));
    }

    #[test]
    fn cells_outside_the_range_do_not_widen_their_column() {
        let mut wb = Workbook::new_empty().unwrap();
        priced_number(&mut wb, "$#,##0.00");
        let elsewhere = Range::parse_a1("C3:D4").unwrap();
        widen_for_numbers(&mut wb, SHEET, &[elsewhere]).unwrap();
        assert!(!column_is_widened(&wb));
    }

    #[test]
    fn long_wrapped_text_grows_a_default_height_row() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.set_input(SHEET, a1(), &"word ".repeat(40)).unwrap();
        wrapped_grow(&mut wb, &[Range::single(a1())]);
        let height = row_height(&wb, a1().row).unwrap();
        assert!(height > 2.0 * 19.0, "{height}");
    }

    #[test]
    fn growing_rows_over_ninety_thousand_cells_with_fifty_thousand_sizes_of_their_own_is_linear() {
        let mut wb = Workbook::new_empty().unwrap();
        let own: Vec<(RowIdx, f32)> = (0..50_000)
            .map(|row| (RowIdx::clamped(row * 2), 30.0))
            .collect();
        wb.set_row_heights(SHEET, &own).unwrap();
        let rows: Vec<Vec<String>> = (0..90_000).map(|n| vec![format!("text {n}")]).collect();
        wb.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        wrapped_grow(&mut wb, &[Range::parse_a1("A1:A90000").unwrap()]);
        assert!(row_height(&wb, RowIdx::clamped(1)).is_some_and(|height| height > 20.0));
        assert_eq!(row_height(&wb, RowIdx::clamped(0)), Some(30.0));
    }

    #[test]
    fn text_wrapping_to_two_lines_sets_a_two_line_row_height() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.set_input(SHEET, a1(), &"x".repeat(10)).unwrap();
        wrapped_grow(&mut wb, &[Range::single(a1())]);
        let height = row_height(&wb, a1().row).unwrap();
        assert!((height - (2.0 * 19.0 + 4.0)).abs() < 1.0, "{height}");
    }

    #[test]
    fn text_that_fits_on_one_line_leaves_the_row_alone() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.set_input(SHEET, a1(), "short").unwrap();
        wrapped_grow(&mut wb, &[Range::single(a1())]);
        assert_eq!(row_height(&wb, a1().row), None);
    }

    #[test]
    fn numbers_never_grow_a_row() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.set_input(SHEET, a1(), "123456789012345678").unwrap();
        wrapped_grow(&mut wb, &[Range::single(a1())]);
        assert_eq!(row_height(&wb, a1().row), None);
    }

    #[test]
    fn a_row_with_a_custom_height_keeps_it() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.set_input(SHEET, a1(), &"word ".repeat(40)).unwrap();
        wb.set_row_height(SHEET, a1().row, 30.0).unwrap();
        let before = row_height(&wb, a1().row);
        wrapped_grow(&mut wb, &[Range::single(a1())]);
        assert_eq!(row_height(&wb, a1().row), before);
    }

    #[test]
    fn wrapped_text_outside_the_range_does_not_grow_its_row() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.set_input(SHEET, a1(), &"word ".repeat(40)).unwrap();
        wrapped_grow(&mut wb, &[Range::parse_a1("C3:D4").unwrap()]);
        assert_eq!(row_height(&wb, a1().row), None);
    }

    #[test]
    fn a_range_holding_more_cells_than_the_autofit_cap_keeps_its_row_heights() {
        let mut wb = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = (0..MAX_AUTOFIT_CELLS + 1)
            .map(|_| vec!["word ".repeat(40)])
            .collect();
        wb.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        let whole_sheet = Range::parse_a1("A1:XFD1048576").unwrap();
        grow_rows(&mut wb, SHEET, &[whole_sheet]).unwrap();
        assert_eq!(row_height(&wb, a1().row), None);
    }

    #[test]
    fn a_whole_sheet_with_few_cells_grows_their_rows() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.set_input(SHEET, a1(), &"word ".repeat(40)).unwrap();
        wb.apply_style(SHEET, Range::single(a1()), StyleChange::Wrap(true))
            .unwrap();
        let whole_sheet = Range::parse_a1("A1:XFD1048576").unwrap();
        grow_rows(&mut wb, SHEET, &[whole_sheet]).unwrap();
        assert!(row_height(&wb, a1().row).is_some());
    }

    #[test]
    fn only_the_rows_of_the_range_grow() {
        let mut wb = Workbook::new_empty().unwrap();
        let a3 = CellPos::parse_a1("A3").unwrap();
        wb.set_input(SHEET, a1(), &"word ".repeat(40)).unwrap();
        wb.set_input(SHEET, a3, &"word ".repeat(40)).unwrap();
        wrapped_grow(&mut wb, &[Range::parse_a1("A1:XFD1").unwrap()]);
        assert!(row_height(&wb, a1().row).is_some());
        assert_eq!(row_height(&wb, a3.row), None);
    }

    #[test]
    fn the_tallest_wrapped_cell_sets_the_row_height() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.set_input(SHEET, a1(), &"word ".repeat(10)).unwrap();
        let b1 = CellPos::parse_a1("B1").unwrap();
        wb.set_input(SHEET, b1, &"word ".repeat(20)).unwrap();
        wrapped_grow(&mut wb, &[Range::parse_a1("A1:B1").unwrap()]);
        let height = row_height(&wb, a1().row).unwrap();
        assert!((height - (19.0 * 19.0 + 4.0)).abs() < 1.0, "{height}");
    }

    #[test]
    fn a_row_shared_by_two_areas_grows_to_the_tallest_cell_of_either() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.set_input(SHEET, a1(), &"word ".repeat(10)).unwrap();
        let b1 = CellPos::parse_a1("B1").unwrap();
        wb.set_input(SHEET, b1, &"word ".repeat(20)).unwrap();
        let areas = [Range::single(a1()), Range::single(b1)];
        wrapped_grow(&mut wb, &areas);
        let height = row_height(&wb, a1().row).unwrap();
        assert!((height - (19.0 * 19.0 + 4.0)).abs() < 1.0, "{height}");
    }

    #[test]
    fn a_column_shared_by_two_areas_widens_for_the_wider_number_of_either() {
        let mut wb = Workbook::new_empty().unwrap();
        let a3 = CellPos::parse_a1("A3").unwrap();
        wb.set_input(SHEET, a1(), "1234.5").unwrap();
        wb.set_input(SHEET, a3, "123456789012.5").unwrap();
        for pos in [a1(), a3] {
            wb.set_number_format(SHEET, Range::single(pos), "$#,##0.00")
                .unwrap();
        }
        widen_for_numbers(&mut wb, SHEET, &[Range::single(a1()), Range::single(a3)]).unwrap();
        let widths: Vec<f32> = wb
            .sizes(SHEET)
            .columns
            .iter()
            .map(|span| span.width)
            .collect();
        assert_eq!(widths.len(), 1);
        let needed = "$123,456,789,012.50".len() as f32 * AUTOFIT_CHAR_WIDTH + 12.0;
        assert!(widths[0] >= needed - 1.0, "{} < {needed}", widths[0]);
    }

    #[test]
    fn a_very_long_text_stops_growing_at_twenty_lines() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.set_input(SHEET, a1(), &"x".repeat(20_000)).unwrap();
        wrapped_grow(&mut wb, &[Range::single(a1())]);
        let height = row_height(&wb, a1().row).unwrap();
        assert!((height - (20.0 * 19.0 + 4.0)).abs() < 1.0, "{height}");
    }

    #[test]
    fn a_three_line_entry_grows_its_row_to_three_lines_and_saves_it_as_automatic() {
        let mut wb = Workbook::new_empty().unwrap();
        enter_text(&mut wb, SHEET, a1(), "uno\ndos\ntres", IN_2026).unwrap();
        let height = row_height(&wb, a1().row).unwrap();
        let three_lines = crate::autofit::height_of_lines(3.0);
        assert!(
            (height - three_lines).abs() <= 1.0,
            "{height} vs {three_lines}"
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lines.xlsx");
        let snapshot = wb
            .save_snapshot(&path, zenkai_engine::SaveTarget::Document)
            .unwrap();
        zenkai_engine::save_xlsx(snapshot).unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/worksheets/sheet1.xml").unwrap(),
            &mut xml,
        )
        .unwrap();
        let start = xml.find("<row ").unwrap();
        let row = &xml[start..xml[start..].find('>').unwrap() + start];
        let points: f32 = row
            .split("ht=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap()
            .parse()
            .unwrap();
        assert!((points - three_lines * 0.75).abs() <= 1.0, "{row}");
        assert!(!row.contains("customHeight=\"1\""), "{row}");
    }
}
