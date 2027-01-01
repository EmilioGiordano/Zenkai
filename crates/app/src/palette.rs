use gpui_kit::base::Disableable;
use gpui_kit::component::command::{CommandGroup, CommandItem};
use gpui_kit::*;
use zenkai_i18n::t;

use zenkai_grid::{
    CycleReference, EditCell, InsertLineBreak, ScrollToActive, SelectAll, SelectColumn, SelectRow,
};

use crate::accents::Query;
use crate::actions::*;
use crate::document::StepsLeft;

pub struct Entry {
    pub label: &'static str,
    pub action: Box<dyn Action>,
    pub availability: Availability,
    pub keywords: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Always,
    Toggle(Toggle),
    FormatPainterActive,
    PasteSpecialRunning,
    Undo,
    Redo,
    Filter(Applies),
    Rotation,
    CancelFill,
    Converting,
}

// The rotation command that only makes sense while a background rotation runs;
// the palette shows it disabled the rest of the time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RotationCommands {
    pub cancel: bool,
}

// The filter commands that only make sense in some states; the palette shows them disabled
// the rest of the time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applies {
    ClearFilters,
    OpenFilterList,
    CancelFilter,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FilterCommands {
    pub clear_all: bool,
    pub open_list: bool,
    pub cancel: bool,
}

impl FilterCommands {
    pub fn enabled(self, command: Applies) -> bool {
        match command {
            Applies::ClearFilters => self.clear_all,
            Applies::OpenFilterList => self.open_list,
            Applies::CancelFilter => self.cancel,
        }
    }
}

// The View commands that show or hide part of the screen; the palette checks the ones shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    Gridlines,
    FormulaBar,
    Headings,
}

// Read when the palette opens. Gridlines and Headings belong to the sheet on screen, so
// they are `None` while no workbook is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Toggles {
    pub gridlines: Option<bool>,
    pub headings: Option<bool>,
    pub formula_bar: bool,
    pub format_painter_active: bool,
    pub paste_special_running: bool,
    pub steps_left: StepsLeft,
    pub filter: FilterCommands,
    pub rotation: RotationCommands,
    pub cancel_fill: bool,
    pub converting: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleRow {
    pub checked: bool,
    pub enabled: bool,
}

impl Toggles {
    pub fn row(self, toggle: Toggle) -> ToggleRow {
        let sheet_flag = |shown: Option<bool>| ToggleRow {
            checked: shown == Some(true),
            enabled: shown.is_some(),
        };
        match toggle {
            Toggle::Gridlines => sheet_flag(self.gridlines),
            Toggle::Headings => sheet_flag(self.headings),
            Toggle::FormulaBar => ToggleRow {
                checked: self.formula_bar,
                enabled: true,
            },
        }
    }

    pub fn enabled(self, availability: Availability) -> bool {
        match availability {
            Availability::Always => true,
            Availability::Toggle(toggle) => self.row(toggle).enabled,
            Availability::FormatPainterActive => self.format_painter_active,
            Availability::PasteSpecialRunning => self.paste_special_running,
            Availability::Undo => self.steps_left.undo,
            Availability::Redo => self.steps_left.redo,
            Availability::Filter(applies) => self.filter.enabled(applies),
            Availability::Rotation => self.rotation.cancel,
            Availability::CancelFill => self.cancel_fill,
            Availability::Converting => self.converting,
        }
    }
}

impl Toggle {
    fn keywords(self) -> &'static str {
        match self {
            Toggle::Gridlines => t!("palette.keywords.gridlines"),
            Toggle::FormulaBar => t!("palette.keywords.formula_bar"),
            Toggle::Headings => t!("palette.keywords.headings"),
        }
    }
}

pub struct Group {
    pub label: &'static str,
    pub entries: Vec<Entry>,
}

fn item(label: &'static str, action: impl Action) -> Entry {
    Entry {
        label,
        action: Box::new(action),
        availability: Availability::Always,
        keywords: None,
    }
}

fn keyword_item(label: &'static str, action: impl Action, keywords: &'static str) -> Entry {
    Entry {
        keywords: Some(keywords),
        ..item(label, action)
    }
}

fn applies_item(label: &'static str, action: impl Action, applies: Applies) -> Entry {
    Entry {
        availability: Availability::Filter(applies),
        ..item(label, action)
    }
}

fn cancel_fill_item(label: &'static str, action: impl Action) -> Entry {
    Entry {
        availability: Availability::CancelFill,
        ..item(label, action)
    }
}

fn toggle_item(label: &'static str, action: impl Action, toggle: Toggle) -> Entry {
    Entry {
        availability: Availability::Toggle(toggle),
        ..item(label, action)
    }
}

fn painter_active_item(label: &'static str, action: impl Action) -> Entry {
    Entry {
        availability: Availability::FormatPainterActive,
        ..item(label, action)
    }
}

fn rotation_item(label: &'static str, action: impl Action) -> Entry {
    Entry {
        availability: Availability::Rotation,
        ..item(label, action)
    }
}

fn converting_item(label: &'static str, action: impl Action) -> Entry {
    Entry {
        availability: Availability::Converting,
        ..item(label, action)
    }
}

fn group(label: &'static str, entries: impl IntoIterator<Item = Entry>) -> Group {
    Group {
        label,
        entries: entries.into_iter().collect(),
    }
}

pub fn groups(
    recent: &[std::path::PathBuf],
    toggles: Toggles,
    query: &Query,
    mut cut: impl FnMut(&str, &dyn Action) -> Option<SharedString>,
) -> Vec<CommandGroup> {
    let open_recent: [Box<dyn Action>; crate::recent::MAX_RECENT] = [
        Box::new(OpenRecent1),
        Box::new(OpenRecent2),
        Box::new(OpenRecent3),
        Box::new(OpenRecent4),
        Box::new(OpenRecent5),
    ];
    let recent_items = recent.iter().zip(open_recent).map(|(path, action)| {
        let name = t!("palette.open_recent", name = crate::recent::label(path));
        let shortened = cut(&name, action.as_ref());
        let keywords = query.keywords([name.as_str()]);
        named(name, shortened).keywords(keywords).action(action)
    });
    let recent_group = CommandGroup::new()
        .label(t!("palette.group.recent"))
        .items(recent_items);
    let mut groups = vec![recent_group];
    for group in table() {
        let items = group.entries.into_iter().map(|entry| {
            let shortened = cut(entry.label, entry.action.as_ref());
            command_item(entry, shortened, toggles, query)
        });
        groups.push(CommandGroup::new().label(group.label).items(items));
    }
    groups
}

// The whole name is still searched when only its start is shown.
fn named(name: impl Into<SharedString>, shortened: Option<SharedString>) -> CommandItem {
    let name = name.into();
    match shortened {
        Some(shortened) => CommandItem::new().label(shortened).keywords([name]),
        None => CommandItem::new().label(name),
    }
}

fn keywords_of(entry: &Entry) -> impl Iterator<Item = &'static str> {
    let of_toggle = match entry.availability {
        Availability::Toggle(toggle) => Some(toggle.keywords()),
        _ => None,
    };
    entry
        .keywords
        .into_iter()
        .chain(of_toggle)
        .flat_map(|keywords| keywords.split(',').map(str::trim))
}

fn command_item(
    entry: Entry,
    shortened: Option<SharedString>,
    toggles: Toggles,
    query: &Query,
) -> CommandItem {
    let command = named(entry.label, shortened)
        .keywords(keywords_of(&entry))
        .keywords(query.keywords(keywords_of(&entry).chain([entry.label])));
    let enabled = toggles.enabled(entry.availability);
    let command = match entry.availability {
        Availability::Toggle(toggle) => {
            let row = toggles.row(toggle);
            command.checked(row.checked).disabled(!enabled)
        }
        Availability::FormatPainterActive
        | Availability::PasteSpecialRunning
        | Availability::Undo
        | Availability::Redo
        | Availability::Filter(_)
        | Availability::Rotation
        | Availability::CancelFill
        | Availability::Converting => command.disabled(!enabled),
        Availability::Always => command,
    };
    command.action(entry.action)
}

pub fn table() -> Vec<Group> {
    vec![
        group(
            t!("palette.group.file"),
            [
                item(t!("palette.new_workbook"), NewWorkbook),
                item(t!("palette.open"), Open),
                item(t!("palette.close_workbook"), CloseDocument),
                item(t!("palette.reopen_workbook"), ReopenClosedDocument),
                item(t!("palette.search_files"), SearchFiles),
                item(t!("palette.new_space"), NewSpace),
                item(t!("palette.rename_space"), RenameSpace),
                item(t!("palette.delete_space"), DeleteSpace),
                item(t!("palette.move_previous_space"), MoveToPreviousSpace),
                item(t!("palette.move_next_space"), MoveToNextSpace),
                item(t!("palette.next_workbook"), NextDocument),
                item(t!("palette.previous_workbook"), PreviousDocument),
                item(t!("palette.save"), Save),
                item(t!("palette.save_as"), SaveAs),
                item(t!("palette.csv_general"), SetColumnGeneral),
                item(t!("palette.csv_text"), SetColumnText),
                item(t!("palette.csv_keep_all"), ToggleKeepAllAsText),
                item(t!("palette.cancel_export"), CancelExport),
                item(t!("palette.close_window"), CloseWindow),
                item(t!("palette.quit"), Quit),
                item(t!("palette.check_for_updates"), CheckForUpdates),
                item(t!("palette.whats_new"), ShowWhatsNew),
            ],
        ),
        group(
            t!("palette.group.edit"),
            [
                Entry {
                    availability: Availability::Undo,
                    ..item(t!("palette.undo"), Undo)
                },
                Entry {
                    availability: Availability::Redo,
                    ..item(t!("palette.redo"), Redo)
                },
                item(t!("palette.copy"), Copy),
                item(t!("palette.cut"), Cut),
                item(t!("palette.paste"), Paste),
                item(t!("palette.paste_values"), PasteValues),
                item(t!("palette.paste_special"), PasteSpecial),
                Entry {
                    availability: Availability::PasteSpecialRunning,
                    ..item(t!("palette.cancel_paste_special"), CancelPasteSpecial)
                },
                item(t!("palette.find"), Find),
                item(t!("palette.replace"), Replace),
                item(t!("palette.fill_down"), FillDown),
                item(t!("palette.fill_right"), FillRight),
                item(t!("palette.fill_series"), FillSeries),
                item(t!("palette.fill_down_to_data"), FillDownToData),
                cancel_fill_item(t!("palette.cancel_fill"), CancelFillSeries),
                item(t!("palette.clear_formats"), ClearFormats),
                item(t!("palette.clear_all"), ClearAll),
                item(t!("palette.edit_note"), EditNote),
                item(t!("palette.delete_note"), DeleteNote),
                item(t!("palette.sort_ascending"), SortAscending),
                item(t!("palette.sort_descending"), SortDescending),
                item(t!("palette.autosum"), AutoSum),
                item(t!("palette.autosum_average"), AutoSumAverage),
                item(t!("palette.autosum_count"), AutoSumCountNumbers),
                item(t!("palette.autosum_max"), AutoSumMax),
                item(t!("palette.autosum_min"), AutoSumMin),
                item(t!("palette.open_error_options"), OpenErrorOptions),
                item(t!("palette.convert_to_number"), ConvertToNumber),
                item(t!("palette.ignore_error"), IgnoreError),
                converting_item(t!("palette.cancel_convert"), CancelConvert),
                item(t!("palette.insert_date"), InsertDate),
                item(t!("palette.insert_time"), InsertTime),
                item(t!("palette.go_to"), GoTo),
                item(t!("palette.select_all"), SelectAll),
                item(t!("palette.select_column"), SelectColumn),
                item(t!("palette.select_row"), SelectRow),
                item(t!("palette.edit_cell"), EditCell),
                item(t!("palette.scroll_to_active"), ScrollToActive),
                item(t!("palette.cycle_reference"), CycleReference),
                item(t!("palette.insert_line_break"), InsertLineBreak),
                item(t!("palette.select_region"), SelectCurrentRegion),
                item(t!("palette.select_visible_cells"), SelectVisibleCells),
                item(t!("palette.select_precedents"), SelectPrecedents),
                item(t!("palette.select_dependents"), SelectDependents),
                item(t!("palette.pdf_select_page"), SelectPdfPage),
            ],
        ),
        group(
            t!("palette.group.format"),
            [
                item(t!("palette.format_painter"), FormatPainter),
                item(t!("palette.format_painter_lock"), LockFormatPainter),
                painter_active_item(t!("palette.paint_format"), PaintFormat),
                item(t!("palette.bold"), ToggleBold),
                item(t!("palette.italic"), ToggleItalic),
                item(t!("palette.underline"), ToggleUnderline),
                item(t!("palette.strikethrough"), ToggleStrikethrough),
                item(t!("palette.grow_font"), GrowFont),
                item(t!("palette.shrink_font"), ShrinkFont),
                item(t!("palette.no_fill"), NoFill),
                item(t!("palette.borders_all"), BordersAll),
                item(t!("palette.borders_outside"), BordersOutside),
                item(t!("palette.border_bottom"), BorderBottom),
                item(t!("palette.borders_none"), BordersNone),
                item(t!("palette.automatic_font_color"), AutomaticFontColor),
                item(t!("palette.align_left"), AlignLeft),
                item(t!("palette.align_center"), AlignCenter),
                item(t!("palette.align_right"), AlignRight),
                item(
                    t!("palette.align_center_across_selection"),
                    AlignCenterAcrossSelection,
                ),
                item(t!("palette.align_top"), AlignTop),
                item(t!("palette.align_middle"), AlignMiddle),
                item(t!("palette.align_bottom"), AlignBottom),
                item(t!("palette.wrap_text"), ToggleWrapText),
                item(t!("palette.shrink_to_fit"), ToggleShrinkToFit),
                item(t!("palette.rotate_ccw"), RotateCCW),
                item(t!("palette.rotate_cw"), RotateCW),
                item(t!("palette.rotate_vertical"), RotateVerticalText),
                item(t!("palette.rotate_up"), RotateUp),
                item(t!("palette.rotate_down"), RotateDown),
                item(t!("palette.format_cells_alignment"), FormatCellsAlignment),
                rotation_item(t!("palette.cancel_rotation"), CancelRotation),
                item(t!("palette.format_general"), FormatGeneral),
                item(t!("palette.format_number"), FormatNumber),
                item(t!("palette.format_currency"), FormatCurrency),
                item(t!("palette.format_percent"), FormatPercent),
                item(t!("palette.format_date"), FormatDate),
                item(t!("palette.format_cells"), FormatCells),
                item(t!("palette.format_cells_font"), FormatCellsFont),
                keyword_item(
                    t!("palette.cond_greater"),
                    CondGreaterThan,
                    t!("palette.keywords.cond"),
                ),
                keyword_item(
                    t!("palette.cond_less"),
                    CondLessThan,
                    t!("palette.keywords.cond"),
                ),
                keyword_item(
                    t!("palette.cond_between"),
                    CondBetween,
                    t!("palette.keywords.cond"),
                ),
                keyword_item(
                    t!("palette.cond_equal"),
                    CondEqual,
                    t!("palette.keywords.cond"),
                ),
                keyword_item(
                    t!("palette.cond_text"),
                    CondTextContains,
                    t!("palette.keywords.cond"),
                ),
                keyword_item(
                    t!("palette.cond_duplicates"),
                    CondDuplicates,
                    t!("palette.keywords.cond"),
                ),
                keyword_item(
                    t!("palette.clear_cond_rules"),
                    ClearCondRules,
                    t!("palette.keywords.cond"),
                ),
                keyword_item(
                    t!("palette.cancel_cond"),
                    CancelCondFmt,
                    t!("palette.keywords.cond"),
                ),
                item(t!("palette.row_height"), RowHeight),
                item(t!("palette.column_width"), ColumnWidth),
                item(t!("palette.autofit_row_height"), AutoFitRowHeight),
                item(t!("palette.autofit_column_width"), AutoFitColumnWidth),
                item(t!("palette.increase_decimal"), IncreaseDecimal),
                item(t!("palette.decrease_decimal"), DecreaseDecimal),
            ],
        ),
        group(
            t!("palette.group.insert"),
            [
                item(t!("palette.generate_data"), GenerateData),
                item(t!("palette.insert_chart"), InsertChart),
                item(t!("palette.chart_column"), ChartColumn),
                item(t!("palette.chart_line"), ChartLine),
                item(t!("palette.chart_pie"), ChartPie),
                item(t!("palette.export_chart_svg"), ExportChartSvg),
                item(t!("palette.copy_chart_mermaid"), CopyChartMermaid),
                item(t!("palette.close_chart"), CloseChart),
                item(t!("palette.insert_selection"), InsertSelection),
                item(t!("palette.delete_selection"), DeleteSelection),
                item(t!("palette.insert_rows"), InsertRows),
                item(t!("palette.hide_rows"), HideRows),
                item(t!("palette.unhide_rows"), UnhideRows),
                item(t!("palette.hide_columns"), HideColumns),
                item(t!("palette.unhide_columns"), UnhideColumns),
                item(t!("palette.insert_columns"), InsertColumns),
                item(t!("palette.delete_rows"), DeleteRows),
                item(t!("palette.delete_columns"), DeleteColumns),
                item(t!("palette.new_sheet"), NewSheet),
                item(t!("palette.rename_sheet"), RenameSheet),
                item(t!("palette.delete_sheet"), DeleteSheet),
                item(t!("palette.move_sheet_left"), MoveSheetLeft),
                item(t!("palette.move_sheet_right"), MoveSheetRight),
                item(t!("palette.duplicate_sheet"), DuplicateSheet),
                item(t!("palette.move_or_copy_sheet"), MoveOrCopySheet),
                item(t!("palette.tab_color"), TabColor),
                item(t!("palette.hide_sheet"), HideSheet),
                item(t!("palette.unhide_sheet"), UnhideSheet),
            ],
        ),
        group(
            t!("palette.group.data"),
            [
                item(t!("palette.filter_toggle"), ToggleAutoFilter),
                applies_item(
                    t!("palette.clear_filters"),
                    ClearAllFilters,
                    Applies::ClearFilters,
                ),
                applies_item(
                    t!("palette.open_filter_list"),
                    OpenFilterList,
                    Applies::OpenFilterList,
                ),
                applies_item(
                    t!("palette.cancel_filter"),
                    CancelFilter,
                    Applies::CancelFilter,
                ),
                item(t!("palette.remove_duplicates"), RemoveDuplicates),
                item(t!("palette.text_to_columns"), TextToColumns),
                item(t!("palette.cancel_text_to_columns"), CancelTextToColumns),
                item(t!("palette.goal_seek"), GoalSeek),
            ],
        ),
        group(
            t!("palette.group.view"),
            [
                item(t!("palette.zoom_in"), ZoomIn),
                item(t!("palette.zoom_out"), ZoomOut),
                item(t!("palette.zoom_reset"), ZoomReset),
                item(t!("palette.reset_document_zoom"), ResetDocumentZoom),
                item(t!("palette.toggle_formulas"), ToggleFormulas),
                toggle_item(t!("palette.gridlines"), ToggleGridlines, Toggle::Gridlines),
                toggle_item(
                    t!("palette.formula_bar"),
                    ToggleFormulaBar,
                    Toggle::FormulaBar,
                ),
                toggle_item(t!("palette.headings"), ToggleHeadings, Toggle::Headings),
                item(t!("palette.summary_average"), ToggleSummaryAverage),
                item(t!("palette.summary_count"), ToggleSummaryCount),
                item(
                    t!("palette.summary_numerical_count"),
                    ToggleSummaryNumericalCount,
                ),
                item(t!("palette.summary_min"), ToggleSummaryMin),
                item(t!("palette.summary_max"), ToggleSummaryMax),
                item(t!("palette.summary_sum"), ToggleSummarySum),
                item(t!("palette.cycle_markdown_view"), CycleMarkdownView),
                item(t!("palette.reload_markdown"), ReloadMarkdown),
                item(t!("palette.keep_markdown_changes"), KeepMarkdownChanges),
                item(t!("palette.pdf_previous_page"), PdfPreviousPage),
                item(t!("palette.pdf_next_page"), PdfNextPage),
                item(t!("palette.pdf_first_page"), PdfFirstPage),
                item(t!("palette.pdf_last_page"), PdfLastPage),
                item(t!("palette.pdf_fit_page"), PdfFitPage),
                item(t!("palette.pdf_fit_width"), PdfFitWidth),
                item(t!("palette.pdf_actual_size"), PdfActualSize),
                item(t!("palette.pdf_toggle_outline"), TogglePdfOutline),
                item(t!("palette.pdf_widen_pages"), WidenPdfPages),
                item(t!("palette.pdf_narrow_pages"), NarrowPdfPages),
                item(t!("palette.interface_larger"), InterfaceLarger),
                item(t!("palette.interface_smaller"), InterfaceSmaller),
                item(t!("palette.interface_reset"), InterfaceReset),
                item(t!("palette.toggle_reduce_motion"), ToggleReduceMotion),
                item(t!("palette.freeze_panes"), FreezePanes),
                item(t!("palette.freeze_top_row"), FreezeTopRow),
                item(t!("palette.freeze_first_column"), FreezeFirstColumn),
                item(t!("palette.next_sheet"), NextSheet),
                item(t!("palette.previous_sheet"), PreviousSheet),
                keyword_item(
                    t!("palette.select_theme"),
                    SelectTheme,
                    t!("palette.keywords.select_theme"),
                ),
                item(t!("palette.toggle_theme"), ToggleTheme),
                item(t!("palette.toggle_diagnostics"), ToggleDiagnostics),
                item(t!("palette.show_messages"), ShowMessages),
                item(t!("palette.focus_notice"), FocusNotice),
                item(t!("palette.dismiss_notice"), DismissNotice),
                item(t!("palette.cancel_open"), CancelOpen),
                item(t!("palette.copy_notice"), CopyNotice),
                item(t!("update.now"), UpdateNow),
                item(t!("palette.cancel_update"), CancelUpdate),
                item(t!("palette.restart_to_update"), RestartToUpdate),
                item(t!("palette.open_releases"), OpenReleases),
                item(t!("palette.open_install_page"), OpenInstallPage),
                item(t!("palette.toggle_sidebar"), ToggleSidebar),
                item(t!("palette.cycle_space_color"), CycleSpaceColor),
                item(t!("palette.customize_space"), CustomizeSpace),
                item(t!("palette.reset_space_appearance"), ResetSpaceAppearance),
                item(t!("palette.delete_file"), DeleteFile),
                item(t!("palette.focus_next_pane"), FocusNextPane),
                item(t!("palette.focus_previous_pane"), FocusPreviousPane),
                item(t!("palette.widen_sidebar"), WidenSidebar),
                item(t!("palette.narrow_sidebar"), NarrowSidebar),
            ],
        ),
        group(
            t!("palette.group.agents"),
            [
                item(t!("palette.settings"), OpenSettings),
                item(t!("palette.show_agent_change"), ShowAgentChange),
                item(t!("palette.next_agent_change"), NextAgentChange),
                item(t!("palette.previous_agent_change"), PreviousAgentChange),
                item(t!("palette.keep_agent_change"), KeepAgentChange),
                item(t!("palette.reject_agent_change"), RejectAgentChange),
                item(t!("palette.keep_all_agent_changes"), KeepAllAgentChanges),
                item(
                    t!("palette.reject_all_agent_changes"),
                    RejectAllAgentChanges,
                ),
                item(t!("palette.detect_agents"), DetectAgents),
                item(t!("palette.add_claude"), AddClaudeAgent),
                item(t!("palette.add_gemini"), AddGeminiAgent),
                item(t!("palette.add_codex"), AddCodexAgent),
                item(t!("palette.permission_read_only"), PermissionReadOnly),
                item(t!("palette.permission_ask"), PermissionAskBeforeWrite),
                item(t!("palette.permission_automatic"), PermissionAutomatic),
                item(t!("palette.toggle_external_agents"), ToggleExternalAgents),
                item(t!("palette.chat.toggle"), ToggleAgentChat),
                item(t!("palette.chat.focus"), FocusAgentChat),
                item(t!("palette.chat.cycle_layout"), CycleChatLayout),
                item(t!("palette.chat.toggle_full_window"), ToggleChatFullWindow),
                item(t!("palette.chat.dock"), DockChat),
                item(t!("palette.chat.side_by_side"), SplitChatBesideSheet),
                item(t!("palette.chat.full_window"), FillWindowWithChat),
                item(t!("palette.chat.widen"), WidenChat),
                item(t!("palette.chat.narrow"), NarrowChat),
                item(t!("palette.chat.add_selection"), AddSelectionToChat),
                item(t!("palette.chat.new_conversation"), NewAgentConversation),
                item(t!("palette.chat.send"), SendChatMessage),
                item(t!("palette.chat.stop"), StopAgentTurn),
                item(t!("palette.chat.retry"), RetryAgentTurn),
                item(t!("palette.chat.restart_agent"), RestartAgent),
                item(t!("palette.chat.switch_agent"), CycleChatAgent),
                item(t!("palette.chat.change_permission"), CycleChatPermission),
                item(t!("palette.chat.close_menu"), CloseChatMenu),
                item(t!("palette.chat.menu_next"), ChatMenuNext),
                item(t!("palette.chat.menu_previous"), ChatMenuPrevious),
                item(t!("palette.chat.slash_next"), SlashNext),
                item(t!("palette.chat.slash_previous"), SlashPrevious),
                item(t!("palette.chat.slash_accept"), SlashAccept),
                item(t!("palette.chat.slash_close"), SlashClose),
                item(t!("palette.chat.sessions_next"), SessionsNext),
                item(t!("palette.chat.sessions_previous"), SessionsPrevious),
                item(t!("palette.chat.sessions_accept"), SessionsAccept),
                item(t!("palette.chat.sessions_escape"), SessionsEscape),
                item(t!("palette.chat.allow"), AllowChatPermission),
                item(t!("palette.chat.deny"), DenyChatPermission),
                item(t!("palette.chat.copy_login"), CopyLoginCommand),
                item(t!("palette.chat.sessions"), ShowChatSessions),
                item(t!("palette.chat.model"), PickChatModel),
                item(t!("palette.chat.permissions_menu"), PickChatPermission),
                item(t!("palette.chat.tool_calls"), CycleToolCallDisplay),
                item(t!("palette.chat.focus_tool_calls"), FocusToolCalls),
                item(t!("palette.chat.toggle_tool_call"), ToggleToolCall),
                item(t!("palette.chat.copy_tool_result"), CopyToolResult),
                item(t!("palette.chat.next_tool_call"), FocusNextToolCall),
                item(t!("palette.chat.previous_tool_call"), FocusPreviousToolCall),
                item(t!("palette.chat.confirm_launch"), ConfirmAgentLaunch),
                item(t!("palette.chat.decline_launch"), DeclineAgentLaunch),
                item(t!("palette.chat.leave"), LeaveAgentChat),
                item(t!("palette.copy_claude_command"), CopyClaudeCommand),
                item(t!("palette.cycle_default_agent"), CycleDefaultAgent),
                item(t!("palette.apply_held_settings"), ApplyHeldSettings),
                item(t!("palette.keep_current_settings"), KeepCurrentSettings),
                item(t!("palette.allow_agent_change"), AllowAgentChange),
                item(t!("palette.deny_agent_change"), DenyAgentChange),
                item(t!("palette.let_agents_edit"), LetAgentsEdit),
                item(t!("palette.record_shortcut_keys"), RecordShortcutKeys),
                item(t!("palette.reset_all_shortcuts"), ResetAllShortcuts),
                item(
                    t!("palette.restart_to_apply_language"),
                    RestartToApplyLanguage,
                ),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    // Not `super::*`: with gpui_kit's glob, `#[test]` would resolve to gpui's own `test`
    // macro, which expands to itself.
    use gpui_kit::Action;
    use zenkai_i18n::t;

    use super::{
        Applies, Availability, Entry, FilterCommands, RotationCommands, StepsLeft, Toggle, Toggles,
        keywords_of, table,
    };
    use crate::actions::{
        AlignCenterAcrossSelection, AlignRight, AutoSum, AutoSumAverage, AutoSumCountNumbers,
        AutoSumMax, AutoSumMin, CancelFilter, CancelTextToColumns, ClearAllFilters, DeleteNote,
        DeleteSheet, DuplicateSheet, EditNote, FormatPainter, GoalSeek, HideSheet,
        LockFormatPainter, OpenFilterList, PaintFormat, PasteSpecial, PasteValues,
        RemoveDuplicates, RenameSheet, RotateCCW, RotateCW, RotateDown, RotateUp,
        RotateVerticalText, SelectDependents, SelectPrecedents, TabColor, TextToColumns,
        ToggleAutoFilter, ToggleFormulaBar, ToggleFormulas, ToggleGridlines, ToggleHeadings,
        ToggleShrinkToFit, UnhideSheet,
    };

    fn group_of(name: &str) -> Option<&'static str> {
        table()
            .into_iter()
            .find(|group| {
                group
                    .entries
                    .iter()
                    .any(|entry| entry.action.name() == name)
            })
            .map(|group| group.label)
    }

    #[test]
    fn the_tab_commands_are_listed_with_the_other_sheet_commands() {
        let sheet_group = group_of(<RenameSheet as Action>::name_for_type());
        assert!(sheet_group.is_some());
        for name in [
            <DeleteSheet as Action>::name_for_type(),
            <DuplicateSheet as Action>::name_for_type(),
            <TabColor as Action>::name_for_type(),
            <HideSheet as Action>::name_for_type(),
            <UnhideSheet as Action>::name_for_type(),
        ] {
            assert_eq!(group_of(name), sheet_group, "{name}");
        }
    }

    const SHOWN: Toggles = Toggles {
        gridlines: Some(true),
        headings: Some(true),
        formula_bar: true,
        format_painter_active: false,
        paste_special_running: false,
        steps_left: StepsLeft {
            undo: true,
            redo: false,
        },
        filter: FilterCommands {
            clear_all: false,
            open_list: false,
            cancel: false,
        },
        rotation: RotationCommands { cancel: false },
        cancel_fill: false,
        converting: false,
    };

    #[test]
    fn undo_and_redo_follow_the_steps_left() {
        assert!(SHOWN.enabled(Availability::Undo));
        assert!(!SHOWN.enabled(Availability::Redo));
    }

    #[test]
    fn what_is_shown_is_checked_and_what_is_hidden_is_not() {
        let mixed = Toggles {
            gridlines: Some(false),
            headings: Some(true),
            formula_bar: false,
            format_painter_active: false,
            paste_special_running: false,
            steps_left: StepsLeft::default(),
            filter: FilterCommands::default(),
            rotation: RotationCommands::default(),
            cancel_fill: false,
            converting: false,
        };
        assert!(!mixed.row(Toggle::Gridlines).checked);
        assert!(mixed.row(Toggle::Headings).checked);
        assert!(!mixed.row(Toggle::FormulaBar).checked);
        assert!(SHOWN.row(Toggle::FormulaBar).checked);
        for toggle in [Toggle::Gridlines, Toggle::Headings, Toggle::FormulaBar] {
            assert!(mixed.row(toggle).enabled && SHOWN.row(toggle).enabled);
        }
    }

    #[test]
    fn center_across_selection_sits_in_format_after_align_right() {
        let format = table()
            .into_iter()
            .find(|group| {
                group
                    .entries
                    .iter()
                    .any(|entry| entry.action.name() == <AlignRight as Action>::name_for_type())
            })
            .expect("align right marks the format group");
        let names: Vec<&str> = format
            .entries
            .iter()
            .map(|entry| entry.action.name())
            .collect();
        let at = names
            .iter()
            .position(|name| *name == <AlignRight as Action>::name_for_type())
            .unwrap();
        assert_eq!(
            names[at + 1],
            <AlignCenterAcrossSelection as Action>::name_for_type()
        );
        assert_eq!(format.entries[at + 1].label, "Center Across Selection");
    }

    #[test]
    fn the_rotation_presets_sit_in_format_after_shrink_to_fit() {
        let format = table()
            .into_iter()
            .find(|group| group.label == t!("palette.group.format"))
            .expect("rotation presets sit in the format group");
        let names: Vec<&str> = format
            .entries
            .iter()
            .map(|entry| entry.action.name())
            .collect();
        let at = names
            .iter()
            .position(|name| *name == <ToggleShrinkToFit as Action>::name_for_type())
            .unwrap();
        assert_eq!(
            names[at + 1..at + 6],
            [
                <RotateCCW as Action>::name_for_type(),
                <RotateCW as Action>::name_for_type(),
                <RotateVerticalText as Action>::name_for_type(),
                <RotateUp as Action>::name_for_type(),
                <RotateDown as Action>::name_for_type(),
            ]
        );
        assert_eq!(format.entries[at + 6].label, "Format cells: Alignment…");
        assert_eq!(format.entries[at + 7].label, "Cancel background rotation");
    }

    #[test]
    fn cancel_rotation_is_enabled_only_while_a_rotation_runs() {
        let idle = RotationCommands { cancel: false };
        let running = RotationCommands { cancel: true };
        let toggles = |rotation| Toggles { rotation, ..SHOWN };
        assert!(!toggles(idle).enabled(Availability::Rotation));
        assert!(toggles(running).enabled(Availability::Rotation));
    }

    #[test]
    fn the_tab_commands_are_labelled_as_the_board_names_them() {
        let label_of = |name: &str| {
            table()
                .into_iter()
                .flat_map(|group| group.entries)
                .find(|entry| entry.action.name() == name)
                .map(|entry| entry.label)
        };
        assert_eq!(
            label_of(<TabColor as Action>::name_for_type()),
            Some("Tab color…")
        );
        assert_eq!(
            label_of(<HideSheet as Action>::name_for_type()),
            Some("Hide sheet")
        );
        assert_eq!(
            label_of(<UnhideSheet as Action>::name_for_type()),
            Some("Unhide sheet…")
        );
    }

    #[test]
    fn with_no_workbook_gridlines_and_headings_are_disabled_and_unchecked() {
        let none = Toggles {
            gridlines: None,
            headings: None,
            formula_bar: false,
            format_painter_active: false,
            paste_special_running: false,
            steps_left: StepsLeft::default(),
            filter: FilterCommands::default(),
            rotation: RotationCommands::default(),
            cancel_fill: false,
            converting: false,
        };
        for toggle in [Toggle::Gridlines, Toggle::Headings] {
            let row = none.row(toggle);
            assert!(!row.checked && !row.enabled, "{toggle:?}");
        }
        let row = none.row(Toggle::FormulaBar);
        assert!(row.enabled && !row.checked);
    }

    #[test]
    fn paste_special_follows_paste_values_in_the_edit_group() {
        let table = table();
        let edit = table
            .iter()
            .find(|group| group.label == t!("palette.group.edit"))
            .unwrap();
        let names: Vec<&str> = edit
            .entries
            .iter()
            .map(|entry| entry.action.name())
            .collect();
        let values = names
            .iter()
            .position(|name| *name == PasteValues.name())
            .unwrap();
        assert_eq!(names[values + 1], PasteSpecial.name());
        assert_eq!(edit.entries[values + 1].label, "Paste special…");
    }

    #[test]
    fn the_view_group_has_the_three_after_show_formulas_in_excels_order() {
        let table = table();
        let view = table
            .iter()
            .find(|group| group.label == t!("palette.group.view"))
            .unwrap();
        let names: Vec<&str> = view
            .entries
            .iter()
            .map(|entry| entry.action.name())
            .collect();
        let formulas = names
            .iter()
            .position(|name| *name == ToggleFormulas.name())
            .unwrap();
        assert_eq!(
            names[formulas + 1..formulas + 4],
            [
                ToggleGridlines.name(),
                ToggleFormulaBar.name(),
                ToggleHeadings.name()
            ]
        );
    }

    #[test]
    fn the_filter_commands_that_need_a_state_are_enabled_only_in_it() {
        let none = FilterCommands::default();
        let all = FilterCommands {
            clear_all: true,
            open_list: true,
            cancel: true,
        };
        for command in [
            Applies::ClearFilters,
            Applies::OpenFilterList,
            Applies::CancelFilter,
        ] {
            assert!(!none.enabled(command), "{command:?}");
            assert!(all.enabled(command), "{command:?}");
        }
        let filtering = FilterCommands {
            cancel: true,
            ..none
        };
        assert!(filtering.enabled(Applies::CancelFilter));
        assert!(!filtering.enabled(Applies::ClearFilters));
    }

    #[test]
    fn the_keys_inside_the_filter_list_are_not_palette_commands() {
        let names: Vec<&str> = table()
            .iter()
            .flat_map(|group| group.entries.iter().map(|entry| entry.action.name()))
            .collect();
        for action in [
            crate::actions::FilterListUp.name(),
            crate::actions::FilterListConfirm.name(),
            crate::actions::CloseFilterList.name(),
            crate::actions::DismissFilterList.name(),
        ] {
            assert!(!names.contains(&action), "{action}");
        }
    }

    #[test]
    fn the_data_group_holds_the_filter_commands_and_follows_insert() {
        let table = table();
        let labels: Vec<&str> = table.iter().map(|group| group.label).collect();
        let data = labels
            .iter()
            .position(|label| *label == t!("palette.group.data"))
            .unwrap();
        assert_eq!(labels[data - 1], t!("palette.group.insert"));
        let names: Vec<&str> = table[data]
            .entries
            .iter()
            .map(|entry| entry.action.name())
            .collect();
        for action in [
            ToggleAutoFilter.name(),
            ClearAllFilters.name(),
            OpenFilterList.name(),
            CancelFilter.name(),
        ] {
            assert!(names.contains(&action), "{action}");
        }
    }

    #[test]
    fn the_edit_group_lists_the_five_autosum_commands_in_a_row() {
        let table = table();
        let edit = table
            .iter()
            .find(|group| group.label == t!("palette.group.edit"))
            .unwrap();
        let names: Vec<&str> = edit
            .entries
            .iter()
            .map(|entry| entry.action.name())
            .collect();
        let first = names
            .iter()
            .position(|name| *name == AutoSum.name())
            .unwrap();
        assert_eq!(
            names[first..first + 5],
            [
                AutoSum.name(),
                AutoSumAverage.name(),
                AutoSumCountNumbers.name(),
                AutoSumMax.name(),
                AutoSumMin.name()
            ]
        );
    }

    #[test]
    fn error_options_follow_autosum_in_the_edit_group() {
        use crate::actions::{CancelConvert, ConvertToNumber, IgnoreError, OpenErrorOptions};
        let table = table();
        let edit = table
            .iter()
            .find(|group| group.label == t!("palette.group.edit"))
            .unwrap();
        let names: Vec<&str> = edit
            .entries
            .iter()
            .map(|entry| entry.action.name())
            .collect();
        let at = names
            .iter()
            .position(|name| *name == AutoSumMin.name())
            .unwrap();
        assert_eq!(
            names[at + 1..at + 5],
            [
                OpenErrorOptions.name(),
                ConvertToNumber.name(),
                IgnoreError.name(),
                CancelConvert.name(),
            ]
        );
        let converting = Toggles {
            converting: true,
            ..SHOWN
        };
        let idle = Toggles {
            converting: false,
            ..SHOWN
        };
        let cancel = edit
            .entries
            .iter()
            .find(|entry| entry.action.name() == CancelConvert.name())
            .unwrap();
        assert_eq!(cancel.availability, Availability::Converting);
        assert!(converting.enabled(cancel.availability));
        assert!(!idle.enabled(cancel.availability));
    }

    #[test]
    fn the_autosum_commands_are_found_by_their_function_names() {
        let label_of = |name: &str| {
            table()
                .into_iter()
                .flat_map(|group| group.entries)
                .find(|entry| entry.action.name() == name)
                .map(|entry| entry.label.to_lowercase())
                .unwrap()
        };
        for (name, word) in [
            (AutoSum.name(), "autosum"),
            (AutoSumAverage.name(), "average"),
            (AutoSumCountNumbers.name(), "count"),
            (AutoSumMax.name(), "max"),
            (AutoSumMin.name(), "min"),
        ] {
            assert!(label_of(name).contains(word), "{name}");
        }
    }

    #[test]
    fn the_search_finds_each_command_by_the_whole_phrases_people_type() {
        let found = |toggle: Toggle, phrase: &str| {
            toggle
                .keywords()
                .split(',')
                .map(str::trim)
                .any(|keyword| keyword.contains(phrase))
        };
        assert!(found(Toggle::Gridlines, "hide gridlines"));
        assert!(found(Toggle::Gridlines, "show gridlines"));
        assert!(found(Toggle::Headings, "hide row and column headings"));
        assert!(found(Toggle::Headings, "show row and column headings"));
        assert!(found(Toggle::Headings, "column letters"));
        assert!(found(Toggle::Headings, "row numbers"));
        assert!(found(Toggle::FormulaBar, "hide formula bar"));
        assert!(found(Toggle::FormulaBar, "name box"));
    }

    #[test]
    fn a_command_is_found_by_its_own_keywords_and_by_those_of_its_toggle() {
        let entries: Vec<Entry> = table()
            .into_iter()
            .flat_map(|group| group.entries)
            .collect();
        let found = |keyword: &str| {
            entries
                .iter()
                .filter(|entry| keywords_of(entry).any(|held| held == keyword))
                .count()
        };
        assert_eq!(found("show gridlines"), 1);
        assert_eq!(found("dark mode"), 1);
    }

    #[test]
    fn the_format_group_ends_the_cell_formats_with_the_line_size_commands_in_order() {
        let groups = table();
        let format = groups.iter().find(|group| group.label == "Format").unwrap();
        let entries: Vec<(&str, &str)> = format
            .entries
            .iter()
            .map(|entry| (entry.label, entry.action.name()))
            .collect();
        let at = entries
            .iter()
            .position(|(_, name)| *name == "zenkai::FormatCells")
            .unwrap();
        assert_eq!(
            entries[at + 1..at + 10],
            [
                ("Format cells: Font…", "zenkai::FormatCellsFont"),
                (
                    "Conditional formatting: Greater than…",
                    "zenkai::CondGreaterThan"
                ),
                ("Conditional formatting: Less than…", "zenkai::CondLessThan"),
                ("Conditional formatting: Between…", "zenkai::CondBetween"),
                ("Conditional formatting: Equal to…", "zenkai::CondEqual"),
                (
                    "Conditional formatting: Text contains…",
                    "zenkai::CondTextContains"
                ),
                (
                    "Conditional formatting: Duplicate values…",
                    "zenkai::CondDuplicates"
                ),
                (
                    "Clear conditional formatting from selected cells",
                    "zenkai::ClearCondRules"
                ),
                ("Cancel conditional formatting", "zenkai::CancelCondFmt"),
            ]
        );
        assert_eq!(
            entries[at + 10..at + 14],
            [
                ("Row height…", "zenkai::RowHeight"),
                ("Column width…", "zenkai::ColumnWidth"),
                ("AutoFit row height", "zenkai::AutoFitRowHeight"),
                ("AutoFit column width", "zenkai::AutoFitColumnWidth"),
            ]
        );
    }

    #[test]
    fn the_line_size_commands_have_no_default_shortcut() {
        let names = [
            "zenkai::RowHeight",
            "zenkai::ColumnWidth",
            "zenkai::AutoFitRowHeight",
            "zenkai::AutoFitColumnWidth",
        ];
        let model = crate::keymap::Model::build();
        for name in names {
            let command = model.command(name).unwrap();
            assert!(model.default_keys(command).is_empty(), "{name}");
            assert!(command.home().is_some(), "{name} can be bound in Settings");
        }
    }

    #[test]
    fn format_painter_commands_are_in_format_group_and_paint_format_tracks_active_state() {
        let groups = table();
        let format = groups
            .iter()
            .find(|group| group.label == t!("palette.group.format"))
            .unwrap();
        let find = |action: &dyn Action| {
            format
                .entries
                .iter()
                .find(|entry| entry.action.name() == action.name())
        };
        let painter = find(&FormatPainter).unwrap();
        let lock = find(&LockFormatPainter).unwrap();
        let paint = find(&PaintFormat).unwrap();

        assert_eq!(painter.availability, Availability::Always);
        assert_eq!(lock.availability, Availability::Always);
        assert_eq!(paint.availability, Availability::FormatPainterActive);

        let off = Toggles {
            format_painter_active: false,
            paste_special_running: false,
            ..SHOWN
        };
        let on = Toggles {
            format_painter_active: true,
            paste_special_running: false,
            ..SHOWN
        };
        assert!(!off.enabled(paint.availability));
        assert!(on.enabled(paint.availability));
        assert!(off.enabled(painter.availability));
        assert!(off.enabled(lock.availability));
    }

    #[test]
    fn clear_all_filters_has_no_default_shortcut_because_excel_has_none() {
        let model = crate::keymap::Model::build();
        let name = ClearAllFilters.name();
        let command = model.command(name).unwrap();
        assert!(model.default_keys(command).is_empty());
        assert!(command.home().is_some(), "it can be bound in Settings");
    }

    #[test]
    fn the_data_group_ends_with_remove_duplicates_and_goal_seek_after_the_filter_commands_and_before_view()
     {
        let groups = table();
        let labels: Vec<&str> = groups.iter().map(|group| group.label).collect();
        let at = |label: &str| labels.iter().position(|found| *found == label).unwrap();
        assert_eq!(
            at(t!("palette.group.view")),
            at(t!("palette.group.data")) + 1
        );
        assert_eq!(
            labels
                .iter()
                .filter(|label| **label == t!("palette.group.data"))
                .count(),
            1
        );
        let data = &groups[at(t!("palette.group.data"))];
        let names: Vec<&str> = data
            .entries
            .iter()
            .map(|entry| entry.action.name())
            .collect();
        let last = names.len() - 1;
        assert_eq!(names[last - 3], RemoveDuplicates.name());
        assert_eq!(names[last - 2], TextToColumns.name());
        assert_eq!(names[last - 1], CancelTextToColumns.name());
        assert_eq!(names[last], GoalSeek.name());
        assert_eq!(names[0], ToggleAutoFilter.name());
        assert_eq!(data.entries[last - 3].label, "Remove duplicates…");
        assert_eq!(data.entries[last - 2].label, "Text to columns…");
        assert_eq!(data.entries[last].label, "Goal Seek…");
        assert_eq!(data.entries[last].availability, Availability::Always);
    }

    #[test]
    fn goal_seek_has_no_default_shortcut_and_can_be_bound_in_settings() {
        let model = crate::keymap::Model::build();
        let command = model.command(GoalSeek.name()).unwrap();
        assert!(model.default_keys(command).is_empty());
        assert!(command.home().is_some());
    }

    #[test]
    fn remove_duplicates_has_no_default_shortcut_and_can_be_bound_in_settings() {
        let model = crate::keymap::Model::build();
        let command = model.command(RemoveDuplicates.name()).unwrap();
        assert!(model.default_keys(command).is_empty());
        assert!(command.home().is_some());
    }

    #[test]
    fn text_to_columns_has_no_default_shortcut_and_can_be_bound_in_settings() {
        let model = crate::keymap::Model::build();
        for name in [TextToColumns.name(), CancelTextToColumns.name()] {
            let command = model.command(name).unwrap();
            assert!(model.default_keys(command).is_empty());
            assert!(command.home().is_some());
        }
    }

    #[test]
    fn trace_jumps_appear_in_the_edit_group_with_their_default_shortcuts() {
        let groups = table();
        let edit = groups
            .iter()
            .find(|group| group.label == t!("palette.group.edit"))
            .unwrap();
        let names: Vec<&str> = edit
            .entries
            .iter()
            .map(|entry| entry.action.name())
            .collect();
        assert!(names.contains(&SelectPrecedents.name()));
        assert!(names.contains(&SelectDependents.name()));
        let model = crate::keymap::Model::build();
        let precedents = model.command(SelectPrecedents.name()).unwrap();
        let dependents = model.command(SelectDependents.name()).unwrap();
        let precedent_keys: Vec<String> = model
            .default_keys(precedents)
            .into_iter()
            .map(|chord| chord.as_str().to_string())
            .collect();
        let dependent_keys: Vec<String> = model
            .default_keys(dependents)
            .into_iter()
            .map(|chord| chord.as_str().to_string())
            .collect();
        assert_eq!(precedent_keys, ["ctrl-["]);
        assert_eq!(dependent_keys, ["ctrl-]"]);
    }

    #[test]
    fn edit_note_sits_above_delete_note_in_edit_with_shift_f2() {
        let groups = table();
        let edit = groups
            .iter()
            .find(|group| group.label == t!("palette.group.edit"))
            .unwrap();
        let names: Vec<&str> = edit
            .entries
            .iter()
            .map(|entry| entry.action.name())
            .collect();
        let edit_at = names
            .iter()
            .position(|name| *name == EditNote.name())
            .unwrap();
        let delete_at = names
            .iter()
            .position(|name| *name == DeleteNote.name())
            .unwrap();
        assert_eq!(edit_at + 1, delete_at);
        let model = crate::keymap::Model::build();
        let command = model.command(EditNote.name()).unwrap();
        let keys: Vec<String> = model
            .default_keys(command)
            .into_iter()
            .map(|chord| chord.as_str().to_string())
            .collect();
        assert_eq!(keys, ["shift-f2"]);
        assert!(command.home().is_some());
    }
}
