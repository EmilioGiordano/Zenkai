use gpui_kit::base::{Disableable, Selectable, h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_datagen::{ColumnKind, Locale};
use zenkai_i18n::t;
use zenkai_types::ColIdx;

use super::draft::{Counted, KindSource, NameRole, Placement, Source, count_label};
use super::options::{self, KindChoice};
use super::{GenerateDialog, Panel};
use crate::actions::{
    AddGenerateColumn, CancelGenerate, ConfirmGenerate, FocusNextControl, FocusPreviousControl,
    SaveGenerateHeaders,
};
use crate::calm::{Calm, FieldMode, field_surface};
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;
use crate::view::dialog_button::{ButtonLook, button_face, disabled_dialog_button};
use crate::view::dialog_controls::{
    OPTION_GAP, OPTION_HEIGHT, SECTION_GAP, announce_disabled, check_box, dialog_panel,
    unavailable_option_row, washed_row,
};

mod column;

const PANEL_WIDTH: f32 = 980.0;
const OPTIONS_WIDTH: f32 = 380.0;
const SUMMARY_CHARS: usize = 40;
const FIELD_HEIGHT: f32 = 30.0;

fn is_activate(event: &KeyDownEvent) -> bool {
    matches!(event.keystroke.key.as_str(), "enter" | "space")
        && !event.keystroke.modifiers.control
        && !event.keystroke.modifiers.alt
        && !event.keystroke.modifiers.platform
}

fn section_box(calm: &Calm) -> Div {
    if calm.high_contrast {
        v_flex()
            .p_3()
            .border_1()
            .border_color(calm.hairline)
            .rounded_md()
    } else {
        v_flex()
    }
}

fn section_divider(calm: &Calm) -> Option<Div> {
    (!calm.high_contrast).then(|| div().h(px(1.0)).w_full().flex_none().bg(calm.hairline))
}

fn text_field(
    id: impl Into<ElementId>,
    input: &Entity<InputState>,
    aria: impl Into<SharedString>,
    disabled: bool,
    window: &Window,
    cx: &App,
) -> Stateful<Div> {
    let calm = Calm::of(cx);
    let focused = !disabled && input.focus_handle(cx).is_focused(window);
    let mode = if disabled {
        FieldMode::Disabled
    } else {
        FieldMode::of(focused, false)
    };
    let field = field_surface(
        div()
            .id(id)
            .min_w_0()
            .h(rem_px(FIELD_HEIGHT))
            .px(rem_px(8.0))
            .flex()
            .items_center(),
        &calm,
        mode,
    )
    .child(
        Input::new(input)
            .px_0()
            .appearance(false)
            .bordered(false)
            .focus_bordered(false)
            .disabled(disabled)
            .aria_label(aria.into()),
    );
    if disabled {
        announce_disabled(field)
    } else {
        field
    }
}

fn choice_button(id: impl Into<ElementId>, label: &str, selected: bool) -> Button {
    let text = if selected {
        format!("✓ {label}")
    } else {
        label.to_string()
    };
    Button::new(id)
        .ghost()
        .compact()
        .label(text)
        .selected(selected)
}

fn ellipsize(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

fn caption(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(Calm::of(cx).muted_text)
        .child(text.into())
}

fn labelled(label: &'static str, field: impl IntoElement, cx: &App) -> Div {
    v_flex().gap_1().child(caption(label, cx)).child(field)
}

fn menu_surface(width: f32, cx: &Context<GenerateDialog>) -> Div {
    let calm = Calm::of(cx);
    calm.shell(v_flex())
        .occlude()
        .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_panel(cx)))
        .w(rem_px(width))
        .p_2()
        .gap_2()
}

// Drawn in the window's overlay layer, so the scrolling body cannot clip it.
fn below_trigger(menu: impl IntoElement) -> impl IntoElement {
    deferred(
        anchored()
            .anchor(Anchor::TopLeft)
            .offset(point(px(0.0), px(34.0)))
            .snap_to_window()
            .child(menu),
    )
}

impl Render for GenerateDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let height = window.viewport_size().height - px(48.0);
        let calm = Calm::of(cx);
        let panel = dialog_panel(&calm, PANEL_WIDTH)
            .p_0()
            .gap_0()
            .key_context("GenerateDialog")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ConfirmGenerate, _, cx| this.generate(cx)))
            .on_action(cx.listener(|this, _: &CancelGenerate, _, cx| this.cancel(cx)))
            .on_action(cx.listener(|this, _: &SaveGenerateHeaders, _, cx| this.save_headers(cx)))
            .on_action(
                cx.listener(|this, _: &AddGenerateColumn, window, cx| this.add_column(window, cx)),
            )
            .on_action(|_: &FocusNextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPreviousControl, window, cx| window.focus_prev(cx))
            .max_w_full()
            .max_h(height)
            .child(
                v_flex()
                    .id("generate-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap(rem_px(SECTION_GAP))
                    .p(rem_px(20.0))
                    .child(self.render_title(window, cx))
                    .children(section_divider(&calm))
                    .child(section_box(&calm).child(self.render_globals(window, cx)))
                    .children(section_divider(&calm))
                    .child(section_box(&calm).child(self.render_columns(window, cx)))
                    .children(section_divider(&calm))
                    .child(section_box(&calm).child(self.render_preview(cx))),
            )
            .child(self.render_footer(window, cx));
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .flex()
            .justify_center()
            .items_start()
            .pt(rem_px(24.0))
            .bg(cx.theme().overlay)
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(super::DialogEvent::Close)),
            )
            .child(panel)
    }
}

impl GenerateDialog {
    fn detected_note(&self) -> String {
        let columns = self.draft.columns();
        let detected = columns
            .iter()
            .filter(|column| column.kind_source == KindSource::Detected)
            .count();
        let total = count_label(columns.len() as u32, Counted::Column);
        if detected == columns.len() {
            t!("gen.note_all", total = total)
        } else if detected == 0 {
            t!("gen.note_none", total = total)
        } else {
            t!("gen.note_some", total = total, detected = detected)
        }
    }

    fn render_title(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let calm = Calm::of(cx);
        h_flex()
            .items_start()
            .justify_between()
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(calm.ink)
                            .child(t!("gen.title")),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(caption(t!("gen.range"), cx))
                            .child(div().w(rem_px(150.0)).child(text_field(
                                "generate-range",
                                &self.range,
                                t!("gen.range"),
                                false,
                                window,
                                cx,
                            )))
                            .child(caption(t!("gen.on_sheet", sheet = self.sheet_name), cx))
                            .child(caption(self.detected_note(), cx)),
                    ),
            )
            .child(
                Button::new("generate-close")
                    .ghost()
                    .compact()
                    .label("✕")
                    .accessibility_label(t!("gen.close"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(super::DialogEvent::Close))),
            )
    }

    fn render_globals(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let locale = self.draft.locale();
        let placement = self.draft.placement();
        let locales = [
            (Locale::SpanishArgentina, t!("gen.locale_es_ar")),
            (Locale::EnglishUnitedStates, t!("gen.locale_en_us")),
        ]
        .map(|(value, label)| {
            choice_button(("locale", value as usize), label, locale == value)
                .on_click(cx.listener(move |this, _, _, cx| this.set_locale(value, cx)))
        });
        let placements = [
            (Placement::BelowHeaders, t!("gen.placement_below")),
            (Placement::AfterData, t!("gen.placement_after")),
        ]
        .map(|(value, label)| {
            choice_button(("placement", value as usize), label, placement == value).on_click(
                cx.listener(move |this, _, window, cx| this.set_placement(value, window, cx)),
            )
        });
        h_flex()
            .flex_wrap()
            .items_start()
            .gap_4()
            .child(labelled(
                t!("gen.rows"),
                div().w(rem_px(110.0)).child(text_field(
                    "generate-rows",
                    &self.rows,
                    t!("gen.rows"),
                    self.draft.rows_locked(),
                    window,
                    cx,
                )),
                cx,
            ))
            .child(labelled(
                t!("gen.placement"),
                h_flex().gap_1().children(placements),
                cx,
            ))
            .child(labelled(
                t!("gen.language"),
                h_flex().gap_1().children(locales),
                cx,
            ))
            .child(labelled(
                t!("gen.seed_caption"),
                div().w(rem_px(110.0)).child(text_field(
                    "generate-seed",
                    &self.seed,
                    t!("gen.seed"),
                    false,
                    window,
                    cx,
                )),
                cx,
            ))
    }

    fn render_columns(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let rows =
            (0..self.draft.columns().len()).map(|index| self.render_column(index, window, cx));
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_3()
                    .px_2()
                    .child(div().w(rem_px(176.0)).child(caption(t!("gen.column"), cx)))
                    .child(div().w(rem_px(220.0)).child(caption(t!("gen.type"), cx)))
                    .child(div().flex_1().child(caption(t!("gen.options"), cx)))
                    .child(div().w(rem_px(84.0)).child(caption(t!("gen.blanks"), cx)))
                    .child(div().w(rem_px(64.0)).child(caption(t!("gen.unique"), cx))),
            )
            .children(rows)
            .child(
                h_flex().child(
                    Button::new("generate-add-column")
                        .ghost()
                        .compact()
                        .label(t!("gen.add_column"))
                        .disabled(!self.draft.can_add_column())
                        .on_click(cx.listener(|this, _, window, cx| this.add_column(window, cx))),
                ),
            )
    }

    fn render_preview(&self, cx: &Context<Self>) -> impl IntoElement {
        let calm = Calm::of(cx);
        let shown = self.draft.rows().min(super::draft::PREVIEW_ROWS as u32);
        let label = t!(
            "gen.preview",
            shown = shown,
            total = count_label(self.draft.rows(), Counted::Row)
        );
        let table = match self.current_ready().map(|ready| &ready.result) {
            Some(Ok(table)) => {
                let rows = self.draft.preview(table);
                let rows = rows.into_iter().enumerate().map(|(position, row)| {
                    h_flex()
                        .gap_3()
                        .px_3()
                        .py_1()
                        .when(position == 0, |line| line.bg(calm.table_head_bg))
                        .when(position > 0, |line| {
                            line.border_t_1().border_color(calm.hairline)
                        })
                        .children(row.into_iter().map(|cell| {
                            let empty = cell.is_empty() && position > 0;
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .text_color(calm.ink)
                                .when(position == 0, |text| {
                                    text.font_weight(FontWeight::MEDIUM)
                                        .text_color(calm.muted_text)
                                })
                                .when(empty, |text| text.italic().text_color(calm.muted_text))
                                .child(if empty {
                                    t!("gen.empty_cell").to_string()
                                } else {
                                    cell
                                })
                        }))
                });
                v_flex().children(rows).into_any_element()
            }
            _ => {
                let message = if self.working {
                    t!("gen.updating_preview")
                } else {
                    t!("gen.no_preview")
                };
                div()
                    .px_3()
                    .py_2()
                    .text_sm()
                    .text_color(calm.muted_text)
                    .child(message)
                    .into_any_element()
            }
        };
        v_flex().gap_1().child(caption(label, cx)).child(
            div()
                .border_1()
                .border_color(calm.hairline)
                .rounded_md()
                .bg(calm.field_bg)
                .overflow_hidden()
                .child(table),
        )
    }

    fn render_footer(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let calm = Calm::of(cx);
        let waiting = self.submit_when_ready;
        let cancel_ring = keyboard_focus(&self.cancel_focus, window, cx);
        let cancel = button_face(
            "generate-cancel",
            t!("button.cancel"),
            ButtonLook::Standard,
            cancel_ring,
            &calm,
        )
        .track_focus(&self.cancel_focus)
        .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
            if is_activate(event) {
                cx.emit(super::DialogEvent::Close);
                cx.stop_propagation();
            }
        }))
        .on_click(cx.listener(|_, _, _, cx| cx.emit(super::DialogEvent::Close)));
        let headers = (self.draft.changed_headers() > 0).then(|| {
            if self.draft.has_local_issue() {
                disabled_dialog_button("generate-headers", t!("gen.save_headers"), cx)
            } else {
                let ring = keyboard_focus(&self.headers_focus, window, cx);
                button_face(
                    "generate-headers",
                    t!("gen.save_headers"),
                    ButtonLook::Standard,
                    ring,
                    &calm,
                )
                .track_focus(&self.headers_focus)
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if is_activate(event) {
                        this.save_headers(cx);
                        cx.stop_propagation();
                    }
                }))
                .on_click(cx.listener(|this, _, _, cx| this.save_headers(cx)))
            }
        });
        let run_label = if waiting {
            t!("gen.generating").to_string()
        } else {
            self.draft.generate_label()
        };
        let run = if self.can_generate() {
            let ring = keyboard_focus(&self.run_focus, window, cx);
            button_face("generate-run", run_label, ButtonLook::Primary, ring, &calm)
                .track_focus(&self.run_focus)
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if is_activate(event) {
                        this.generate(cx);
                        cx.stop_propagation();
                    }
                }))
                .on_click(cx.listener(|this, _, _, cx| this.generate(cx)))
        } else {
            disabled_dialog_button("generate-run", run_label, cx)
        };
        h_flex()
            .items_center()
            .gap_3()
            .px(rem_px(20.0))
            .py(rem_px(14.0))
            .border_t_1()
            .border_color(calm.hairline)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .text_color(calm.ink)
                            .child(self.draft.summary()),
                    )
                    .child(caption(t!("gen.footer_note"), cx))
                    .when_some(self.footer_error(), |column, message| {
                        column.child(
                            div()
                                .text_xs()
                                .text_color(calm.danger_text)
                                .child(format!("⚠ {message}")),
                        )
                    }),
            )
            .child(cancel)
            .children(headers)
            .child(run)
    }
}
