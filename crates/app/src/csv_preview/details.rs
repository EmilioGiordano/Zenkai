use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{ActiveTheme, Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::CsvPreview;
use super::columns::Format;
use super::controls::{focus_ring, labelled};
use super::render::TEXT_LINE;
use super::words::{self, Note};
use crate::calm::Calm;
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;
use crate::view::dialog_controls::{
    OPTION_GAP, announce_disabled, option_row, radio_circle, toggled, unavailable_option_row,
};

const NOTE_MIN_HEIGHT: f32 = 54.0;
const PANEL_MIN_HEIGHT: f32 = 90.0;
const NOTE_ENTRY_GAP: f32 = 16.0;
const OPTION_COLUMN_WIDTH: f32 = 240.0;

#[derive(Clone, Copy)]
enum Jump {
    Column(usize),
    NextFlagged,
}

impl CsvPreview {
    pub(super) fn render_note(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let calm = Calm::of(cx);
        let note = words::note(&self.columns, &self.formats, self.keep_all);
        let intro = words::note_intro(&note);
        let stops: Vec<(String, Jump)> = match note {
            Note::Sentence(_) => Vec::new(),
            Note::Flagged { entries, more } => entries
                .into_iter()
                .map(|entry| (entry.text, Jump::Column(entry.column)))
                .chain((more > 0).then(|| (t!("csv.note.more", number = more), Jump::NextFlagged)))
                .collect(),
        };
        let entries = (!stops.is_empty()).then(|| {
            h_flex()
                .debug_selector(|| "csv-note-entries".into())
                .flex_wrap()
                .line_height(rem_px(TEXT_LINE))
                .gap_x(rem_px(NOTE_ENTRY_GAP))
                .children(stops.into_iter().enumerate().map(|(stop, (text, jump))| {
                    let focused = keyboard_focus(&self.note_stops[stop], window, cx);
                    div()
                        .id(("csv-note-entry", stop))
                        .debug_selector(move || format!("csv-note-entry-{stop}"))
                        .key_context("CsvControl")
                        .role(Role::Button)
                        .aria_label(text.clone())
                        .track_focus(&self.note_stops[stop])
                        .relative()
                        .max_w_full()
                        .cursor_pointer()
                        .underline()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(calm.ink)
                        .on_click(cx.listener(move |this, _, window, cx| match jump {
                            Jump::Column(column) => {
                                this.select(column, cx);
                                this.focus_strip(window, cx);
                            }
                            Jump::NextFlagged => this.select_next_flagged(cx),
                        }))
                        .child(text)
                        .when(focused, |entry| entry.child(focus_ring(&calm)))
                }))
        });
        h_flex()
            .id("csv-note")
            .role(Role::Status)
            .min_h(rem_px(NOTE_MIN_HEIGHT))
            .w_full()
            .flex_none()
            .items_start()
            .gap(px(10.0))
            .px(px(12.0))
            .py(px(8.0))
            .border_1()
            .border_color(calm.hairline)
            .rounded_lg()
            .bg(calm.field_bg)
            .overflow_hidden()
            .child(
                Icon::new(IconName::Info)
                    .size_4()
                    .flex_shrink_0()
                    .text_color(calm.muted_text),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .debug_selector(|| "csv-note-intro".into())
                            .line_height(rem_px(TEXT_LINE))
                            .text_color(calm.ink)
                            .child(intro),
                    )
                    .children(entries),
            )
    }

    fn render_radios(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let calm = Calm::of(cx);
        let open = self.formats_are_open();
        let tone = if open { calm } else { calm.unavailable_tone() };
        let focused = open && keyboard_focus(&self.radios, window, cx);
        let current = self.format_of(self.selected);
        let row = |format: Format, label: &'static str, key: &'static str| {
            let selected = current == format;
            let ring = focused && selected;
            let line = h_flex()
                .id(match format {
                    Format::General => "csv-format-general",
                    Format::Text => "csv-format-text",
                })
                .role(Role::RadioButton)
                .aria_label(label)
                .aria_toggled(toggled(selected))
                .h(rem_px(24.0))
                .gap(rem_px(OPTION_GAP))
                .items_center()
                .text_color(tone.ink);
            let line = if open {
                option_row(line, ring, &calm)
            } else {
                unavailable_option_row(line)
            };
            line.when(open, |row| {
                row.cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_format(format, cx);
                        if this.formats_are_open() {
                            window.focus(&this.radios, cx);
                        }
                    }))
            })
            .child(radio_circle(selected, ring, &tone))
            .child(labelled(label, key, self.alt_held))
        };
        let group = v_flex()
            .id("csv-radios")
            .debug_selector(|| "csv-panel-radios".into())
            .key_context("CsvRadios")
            .role(Role::RadioGroup)
            .aria_label(t!("csv.format.group"))
            .when(open, |group| group.track_focus(&self.radios))
            .child(row(
                Format::General,
                t!("csv.format.general"),
                t!("csv.mnemonic.general"),
            ))
            .child(row(
                Format::Text,
                t!("csv.format.text"),
                t!("csv.mnemonic.text"),
            ));
        if open {
            group
        } else {
            announce_disabled(calm.unavailable(group))
        }
    }

    pub(super) fn render_panel(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let calm = Calm::of(cx);
        let words::Panel {
            title,
            reason,
            warns,
        } = words::panel(
            self.columns.get(self.selected),
            self.format_of(self.selected),
            self.keep_all,
        );
        let radios = self.render_radios(window, cx);
        panel_shell(&calm)
            .child(panel_options(t!("csv.format.group"), radios, &calm))
            .child(panel_text(title, reason, warns, cx.theme().warning, &calm))
    }
}

pub(super) fn panel_shell(calm: &Calm) -> Div {
    h_flex()
        .min_h(rem_px(PANEL_MIN_HEIGHT))
        .w_full()
        .flex_none()
        .gap(rem_px(16.0))
        .px(px(12.0))
        .py(px(8.0))
        .border_1()
        .border_color(calm.hairline)
        .rounded_md()
        .bg(calm.field_bg)
}

pub(super) fn panel_options(
    label: impl Into<SharedString>,
    radios: impl IntoElement,
    calm: &Calm,
) -> Div {
    v_flex()
        .debug_selector(|| "csv-panel-options".into())
        .w(rem_px(OPTION_COLUMN_WIDTH))
        .flex_none()
        .child(
            div()
                .debug_selector(|| "csv-panel-label".into())
                .line_height(rem_px(TEXT_LINE))
                .text_color(calm.muted_text)
                .child(label.into()),
        )
        .child(radios)
}

pub(super) fn panel_text(
    title: impl Into<SharedString>,
    reason: impl Into<SharedString>,
    warns: bool,
    warning: Hsla,
    calm: &Calm,
) -> Div {
    v_flex()
        .debug_selector(|| "csv-panel-text".into())
        .flex_1()
        .min_w_0()
        .child(
            div()
                .debug_selector(|| "csv-panel-title".into())
                .line_height(rem_px(TEXT_LINE))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(calm.ink)
                .child(title.into()),
        )
        .child(
            h_flex()
                .debug_selector(|| "csv-panel-reason".into())
                .line_height(rem_px(TEXT_LINE))
                .gap_1p5()
                .items_start()
                .text_color(if warns { calm.ink } else { calm.muted_text })
                .when(warns, |line| {
                    line.child(
                        div().flex_none().mt(px(2.0)).child(
                            Icon::new(IconName::TriangleAlert)
                                .size_3p5()
                                .text_color(warning),
                        ),
                    )
                })
                .child(
                    div()
                        .debug_selector(|| "csv-panel-reason-text".into())
                        .flex_1()
                        .min_w_0()
                        .child(reason.into()),
                ),
        )
}
