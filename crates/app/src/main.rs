#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accents;
mod actions;
mod agent_folder;
mod agent_mark;
mod agent_review;
mod agent_routing;
mod agent_settings;
mod assets;
mod auto_sum;
#[cfg(test)]
mod autocomplete_functions;
mod autofit;
mod autosave;
mod calm;
mod center_runs;
mod chart;
mod chart_panel;
mod chat;
mod chat_layout;
mod clipboard;
mod close_prompt;
mod condfmt;
mod contrast;
mod csv_export_size;
mod csv_io;
mod csv_options;
mod csv_preview;
mod csv_save;
mod decimals;
mod dedupe;
mod dialog_focus;
mod document;
mod documents;
mod edit_log;
mod entry;
mod failure;
mod file_search;
mod files;
mod fill_series;
mod filter;
mod find;
mod focus_ring;
mod font_draft;
mod font_names;
mod format_alignment;
mod format_category;
mod format_dialog;
mod format_font;
mod format_painter;
mod generate_dialog;
mod go_to;
mod goal_seek;
mod installation;
mod interface_scale;
mod internal_clip;
mod job_pill;
mod jump;
mod keymap;
mod language;
mod line_size;
mod line_size_apply;
mod line_size_text;
mod logging;
mod markdown_depth;
#[cfg(test)]
mod markdown_fuzz;
mod markdown_highlight;
mod markdown_images;
mod markdown_links;
mod markdown_pane;
mod markdown_restricted;
mod memory;
mod move_copy_dialog;
mod note_card;
mod notes_tab;
mod open_loads;
mod palette;
mod pane_cycle;
mod panel_edge;
mod panel_width;
mod paste_special;
mod pdf;
mod pdf_places;
mod pdf_tab;
mod pending_save;
mod previews;
mod prompt_gate;
mod recent;
mod recovery;
mod refresh;
mod region;
mod restart;
mod scroll_thumb;
mod selection_menu;
mod session;
mod settings_window;
mod sheet_layouts;
mod sheet_place;
mod sheet_tabs;
mod sheet_zooms;
mod sidebar_item;
mod sidebar_rows;
mod space_appearance;
mod space_controls;
mod space_parts;
mod space_settings;
mod spaces;
mod stale_view;
mod start_view;
mod stats;
mod stats_jobs;
mod tab_color_card;
mod tab_colors;
mod tab_wrap;
mod text_disk;
mod text_document;
mod text_file;
mod text_zoom;
mod theme;
mod theme_list;
mod theme_palettes;
mod toolbar;
mod trace_jump;
#[cfg(windows)]
mod tray;
mod unhide_dialog;
mod updates;
mod version;
mod view;
mod visible_cells;
mod whats_new;
#[cfg(test)]
mod whole_history;

use std::path::PathBuf;
use std::process::ExitCode;

use gpui_kit::*;

fn main() -> ExitCode {
    if version::requested(std::env::args_os().skip(1)) {
        return version::print();
    }
    run();
    ExitCode::SUCCESS
}

fn run() {
    restart::wait_for_previous_instance();
    let initial: Option<PathBuf> = restart::file_argument();
    // Before the log starts: a launch that only hands over must not truncate the log of the
    // Zenkai that keeps running.
    #[cfg(windows)]
    let claim = match tray::claim(initial.as_deref()) {
        tray::Claim::HandedOff => return,
        tray::Claim::Unreachable => {
            zenkai_i18n::init(language::startup());
            tray::warn_another_zenkai_unreachable();
            return;
        }
        claim => claim,
    };
    logging::init();
    logging::log_panics();
    #[cfg(windows)]
    if matches!(claim, tray::Claim::Standalone) {
        tracing::warn!(
            "the single instance pipe or its token could not be set up; running without single instance protection"
        );
    }
    zenkai_i18n::init(language::startup());
    #[cfg(windows)]
    installation::identify_process();

    gpui_kit::application()
        .with_assets(assets::ZenkaiAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            keymap::init(cx);
            theme::init(cx);
            interface_scale::init(cx);
            focus_ring::init(cx);
            agent_settings::init(cx);
            updates::init(cx);
            settings_window::register_agent_actions(cx);
            cx.on_action(|_: &actions::OpenSettings, cx| settings_window::open(cx));
            cx.on_action(|_: &actions::CheckForUpdates, cx| {
                updates::check(cx, updates::Source::Palette)
            });
            cx.on_action(|_: &actions::InterfaceLarger, cx| interface_scale::larger(cx));
            cx.on_action(|_: &actions::InterfaceSmaller, cx| interface_scale::smaller(cx));
            cx.on_action(|_: &actions::InterfaceReset, cx| interface_scale::reset(cx));
            cx.on_action(|_: &actions::RecordShortcutKeys, cx| {
                settings_window::open_to_find_shortcut(cx)
            });
            cx.on_action(|_: &actions::RestartToApplyLanguage, cx| restart::request(cx));
            cx.on_action(|_: &actions::ResetAllShortcuts, cx| {
                if keymap::request_reset_all(cx) {
                    settings_window::open_to_keyboard(cx);
                }
            });

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(size(px(1280.0), px(800.0)), cx)),
                ..gpui_kit::component::TitleBar::window_options()
            };
            let opened = gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| view::Workspace::new(initial, window, cx))
            });
            match opened {
                #[cfg(windows)]
                Ok((window, workspace)) => {
                    restart::register(window, &workspace, cx);
                    tray::install(window, &workspace, claim, cx);
                    installation::after_first_window(window, &workspace, cx);
                    cx.activate(true)
                }
                #[cfg(not(windows))]
                Ok((window, workspace)) => {
                    restart::register(window, &workspace, cx);
                    installation::after_first_window(window, &workspace, cx);
                    cx.activate(true)
                }
                Err(error) => {
                    tracing::error!(%error, "could not open the main window");
                    cx.quit();
                }
            }
        });
}
