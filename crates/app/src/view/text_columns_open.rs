use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::component::input::InputEvent;
use gpui_kit::*;
use zenkai_engine::{NumberMarks, Qualifier};

use super::Workspace;
use super::text_columns::{Phase, Session, Step, Wizard, absolute, field_text, input_state};
use super::text_columns_checks::{Source, check_selection};
use super::text_columns_model::{Kind, Preview, Separators, first_control, picks_destination};

impl Workspace {
    pub(super) fn text_columns_is_running(&self) -> bool {
        match &self.text_columns {
            Session::Open(wizard) => {
                (wizard.phase == Phase::Scanning || wizard.phase == Phase::Confirming)
                    && self.documents.active_id() == Some(wizard.origin.document)
            }
            Session::Idle => false,
        }
    }

    pub(super) fn text_columns_open(&self) -> bool {
        matches!(self.text_columns, Session::Open(_))
    }

    // The workbook or the sheet on screen changed: a scan in flight stops and the wizard goes.
    pub(super) fn reset_text_columns(&mut self) {
        if let Session::Open(wizard) = &self.text_columns {
            wizard.cancel.store(true, Ordering::Relaxed);
        }
        self.text_columns = Session::Idle;
    }

    pub(super) fn open_text_to_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.text_columns, Session::Idle) {
            self.focus_text_wizard(window, cx);
            return;
        }
        if self.format_dialog.is_some()
            || self.size_dialog.is_some()
            || self.paste_special.is_some()
            || self.unhide.is_some()
            || self.tab_color.is_some()
            || self.move_copy.is_some()
            || self.generate.is_some()
            || !matches!(self.duplicates, super::remove_duplicates::Duplicates::Idle)
            || !matches!(self.goal_seek, super::goal_seek::Session::Idle)
            || self.condfmt_sheet_locked()
            || self.fill_series_is_open()
            || self.user_is_editing(cx)
        {
            return;
        }
        if self.refuse_several_areas(cx) {
            return;
        }
        let Some(document) = self.documents.sheet_on_screen() else {
            return;
        };
        let selection = self.grid.read(cx).selection();
        let checked = check_selection(document, selection);
        let Source {
            range: source,
            whole_column,
            origin,
        } = match checked {
            Ok(source) => source,
            Err(refusal) => {
                self.notify(refusal.severity, refusal.text, cx);
                return;
            }
        };
        let destination = absolute(source.start);
        let mut wizard = Wizard {
            origin,
            source,
            whole_column,
            step: Step::One,
            phase: Phase::Editing,
            kind: Kind::Delimited,
            separators: Separators::default(),
            other: input_state("", window, cx),
            delimiters_touched: false,
            consecutive: false,
            qualifier: Qualifier::DoubleQuote,
            breaks: Vec::new(),
            breaks_touched: false,
            caret: 0,
            selected_break: None,
            dragging: false,
            formats: Vec::new(),
            orders: Vec::new(),
            selected_column: 0,
            destination_text: input_state(&destination, window, cx),
            destination: source.start,
            destination_error: None,
            destination_valid: None,
            marks: NumberMarks::default(),
            dates: super::yearless_dates(),
            decimal_text: input_state(".", window, cx),
            thousands_text: input_state(",", window, cx),
            trailing_minus: true,
            advanced_open: false,
            advanced_error: None,
            preview: Preview::default(),
            preview_request: 0,
            scan_request: 0,
            examples: Vec::new(),
            delimiter_cursor: 0,
            plan: None,
            job: None,
            cancel: Arc::new(AtomicBool::new(false)),
            all_skipped: false,
            focus: cx.focus_handle(),
            cancel_focus: cx.focus_handle().tab_stop(true),
            back_focus: cx.focus_handle().tab_stop(true),
            next_focus: cx.focus_handle().tab_stop(true),
            finish_focus: cx.focus_handle().tab_stop(true),
            choice_focus: cx.focus_handle().tab_stop(true),
            fixed_focus: cx.focus_handle().tab_stop(true),
            preview_focus: cx.focus_handle().tab_stop(true),
            preview_scroll: ScrollHandle::new(),
            ruler_scroll: ScrollHandle::new(),
            columns_scroll: ScrollHandle::new(),
            open_list: None,
            tab_focus: cx.focus_handle().tab_stop(true),
            semicolon_focus: cx.focus_handle().tab_stop(true),
            comma_focus: cx.focus_handle().tab_stop(true),
            space_focus: cx.focus_handle().tab_stop(true),
            other_check_focus: cx.focus_handle().tab_stop(true),
            consecutive_focus: cx.focus_handle().tab_stop(true),
            qualifier_focus: cx.focus_handle().tab_stop(true),
            ruler_focus: cx.focus_handle().tab_stop(true),
            columns_focus: cx.focus_handle().tab_stop(true),
            format_focus: cx.focus_handle().tab_stop(true),
            date_order_focus: cx.focus_handle().tab_stop(true),
            advanced_focus: cx.focus_handle().tab_stop(true),
            trailing_focus: cx.focus_handle().tab_stop(true),
            advanced_ok_focus: cx.focus_handle().tab_stop(true),
            advanced_cancel_focus: cx.focus_handle().tab_stop(true),
            confirm_cancel_focus: cx.focus_handle().tab_stop(true),
            confirm_ok_focus: cx.focus_handle().tab_stop(true),
            _subscriptions: Vec::new(),
        };
        let other_entity = wizard.other.clone();
        let destination_entity = wizard.destination_text.clone();
        let decimal_entity = wizard.decimal_text.clone();
        let thousands_entity = wizard.thousands_text.clone();
        wizard._subscriptions.push(cx.subscribe_in(
            &other_entity,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if !matches!(this.text_columns, Session::Open(_)) {
                    return;
                }
                if matches!(event, InputEvent::Change) {
                    this.text_other_changed(cx);
                }
            },
        ));
        wizard._subscriptions.push(cx.subscribe_in(
            &destination_entity,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if !matches!(this.text_columns, Session::Open(_)) {
                    return;
                }
                match event {
                    InputEvent::Change => this.text_destination_changed(cx),
                    InputEvent::PressEnter { .. } => this.text_finish(window, cx),
                    _ => {}
                }
            },
        ));
        for entity in [decimal_entity, thousands_entity] {
            wizard._subscriptions.push(cx.subscribe_in(
                &entity,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !matches!(this.text_columns, Session::Open(_)) {
                        return;
                    }
                    match event {
                        InputEvent::Change => this.text_advanced_changed(cx),
                        InputEvent::PressEnter { .. } => this.apply_text_advanced(window, cx),
                        _ => {}
                    }
                },
            ));
        }
        self.text_columns = Session::Open(Box::new(wizard));
        self.refresh_text_destination(cx);
        self.refresh_text_preview(cx);
        self.focus_text_wizard(window, cx);
        cx.notify();
    }

    fn focus_text_wizard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        let focus = wizard.focus_for(first_control(wizard.step, wizard.kind));
        window.focus(&focus, cx);
    }

    pub(super) fn close_text_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        if wizard.advanced_open {
            self.set_text_advanced(false, window, cx);
            return;
        }
        if wizard.phase == Phase::Confirming {
            self.dismiss_text_confirm(window, cx);
            return;
        }
        if wizard.phase == Phase::Scanning {
            self.cancel_text_scan(cx);
            return;
        }
        self.reset_text_columns();
        self.focus_grid(window, cx);
    }

    // The palette command also reaches a split that runs after OK, when the wizard is gone.
    pub(super) fn cancel_text_to_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cancel_text_split(cx) {
            return;
        }
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        match wizard.phase {
            Phase::Scanning => self.cancel_text_scan(cx),
            Phase::Confirming => self.dismiss_text_confirm(window, cx),
            Phase::Editing => self.close_text_columns(window, cx),
        }
    }

    fn cancel_text_scan(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Scanning {
            return;
        }
        wizard.cancel.store(true, Ordering::Relaxed);
        cx.notify();
    }

    // Esc in the grid and the palette command roll a running split back; true when one ran.
    pub(super) fn cancel_text_split(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(splitting) = &self.text_splitting else {
            return false;
        };
        splitting.cancel.store(true, Ordering::Relaxed);
        cx.notify();
        true
    }

    fn text_other_changed(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        let text = field_text(&wizard.other, cx);
        wizard.separators.other = text.chars().next();
        wizard.separators.other_on = wizard.separators.other.is_some();
        if wizard.separators.other_on {
            wizard.delimiters_touched = true;
        }
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_pick_destination(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        let field = wizard.destination_text.clone();
        let focus = field.focus_handle(cx);
        if !picks_destination(
            wizard.step,
            wizard.phase,
            wizard.advanced_open,
            focus.is_focused(window),
        ) {
            return;
        }
        let Some(cell) = self.grid.read(cx).cell_at(position) else {
            return;
        };
        field.update(cx, |state, cx| state.set_value(absolute(cell), window, cx));
        focus.focus(window, cx);
        self.text_destination_changed(cx);
    }

    fn text_destination_changed(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        wizard.destination_error = None;
        wizard.all_skipped = false;
        self.refresh_text_destination(cx);
    }

    // The valid-address line is computed here, never while drawing.
    fn refresh_text_destination(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        let typed = field_text(&wizard.destination_text, cx);
        wizard.destination_valid = self.documents.active().and_then(|document| {
            let workbook = document.workbook()?;
            let pos = workbook
                .text_to_columns_destination(document.sheet, typed.trim())
                .ok()?;
            Some(absolute(pos))
        });
        cx.notify();
    }

    fn text_advanced_changed(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        wizard.advanced_error = None;
        cx.notify();
    }
}
