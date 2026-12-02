use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gpui_kit::component::input::InputEvent;
use gpui_kit::*;
use zenkai_engine::{NumberMarks, Qualifier};

use super::Workspace;
use super::text_columns::{Phase, Session, Step, Wizard, absolute, field_text, input_state};
use super::text_columns_checks::{Source, check_selection};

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

    // Clicking the grid while the destination field is focused picks the destination.
    pub(super) fn pick_text_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.step != Step::Three {
            return;
        }
        if !wizard.destination_text.focus_handle(cx).is_focused(window) {
            return;
        }
        let start = self.grid.read(cx).selection().range().start;
        let text = absolute(start);
        wizard.destination_valid = Some(text.clone());
        wizard.destination_text.update(cx, |state, cx| {
            state.set_value(text, window, cx);
        });
        wizard.destination = start;
        wizard.destination_error = None;
        cx.notify();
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
            || self.generate.is_some()
            || !matches!(self.duplicates, super::remove_duplicates::Duplicates::Idle)
            || !matches!(self.goal_seek, super::goal_seek::Session::Idle)
            || self.user_is_editing(cx)
        {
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
            delimited: true,
            tab: true,
            semicolon: false,
            comma: false,
            space: false,
            other_on: false,
            other: input_state("", window, cx),
            other_char: None,
            delimiters_touched: false,
            consecutive: false,
            qualifier: Qualifier::DoubleQuote,
            breaks: Vec::new(),
            breaks_touched: false,
            caret: 0,
            selected_break: None,
            formats: Vec::new(),
            orders: Vec::new(),
            selected_column: 0,
            destination_text: input_state(&destination, window, cx),
            destination: source.start,
            destination_error: None,
            destination_valid: None,
            marks: NumberMarks::default(),
            decimal_text: input_state(".", window, cx),
            thousands_text: input_state(",", window, cx),
            trailing_minus: true,
            advanced_open: false,
            advanced_error: None,
            preview: Vec::new(),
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
            decimal_focus: cx.focus_handle().tab_stop(true),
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
            |this, _, event: &InputEvent, window, cx| {
                if !matches!(this.text_columns, Session::Open(_)) {
                    return;
                }
                match event {
                    InputEvent::Change => this.text_other_changed(window, cx),
                    InputEvent::PressEnter { .. } => {}
                    _ => {}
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
        window.focus(&wizard.next_focus, cx);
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
        self.text_columns = Session::Idle;
        self.focus_grid(window, cx);
    }

    pub(super) fn cancel_text_to_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        if self.text_splitting.is_some() {
            self.cancel_text_split(cx);
            return;
        }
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
        wizard
            .cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
        cx.notify();
    }

    fn cancel_text_split(&mut self, cx: &mut Context<Self>) {
        if let Some(splitting) = &self.text_splitting {
            splitting
                .cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        cx.notify();
    }

    fn text_other_changed(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        let text = field_text(&wizard.other, cx);
        wizard.other_char = text.chars().next();
        wizard.other_on = wizard.other_char.is_some();
        if wizard.other_on {
            wizard.delimiters_touched = true;
        }
        cx.notify();
        self.refresh_text_preview(cx);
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
