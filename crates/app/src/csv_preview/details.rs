use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{ActiveTheme, Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::CsvPreview;
use super::columns::Format;
use super::controls::{focus_ring, labelled, radio_box};
use super::words::{self, Note};
use crate::calm::Calm;
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;
use crate::view::dialog_controls::announce_disabled;

pub(super) const NOTE_HEIGHT: f32 = 54.0;
pub(super) const PANEL_HEIGHT: f32 = 90.0;

#[derive(Clone, Copy)]
enum Jump {
    Column(usize),
    NextFlagged,
}

impl CsvPreview {
    pub(super) fn render_note(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let calm = Calm::of(cx);
        let theme = cx.theme();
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
        let line = h_flex()
            .h(rem_px(18.0))
            .line_height(rem_px(18.0))
            .items_center()
            .gap(px(14.0))
            .children(stops.into_iter().enumerate().map(|(stop, (text, jump))| {
                let focused = keyboard_focus(&self.note_stops[stop], window, cx);
                h_flex()
                    .when(stop > 0, |wrapper| {
                        wrapper
                            .pl(px(14.0))
                            .border_l_1()
                            .border_color(calm.hairline)
                    })
                    .child(
                        div()
                            .id(("csv-note-entry", stop))
                            .key_context("CsvControl")
                            .role(Role::Button)
                            .aria_label(text.clone())
                            .track_focus(&self.note_stops[stop])
                            .relative()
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
                            .when(focused, |entry| entry.child(focus_ring(theme))),
                    )
            }));
        h_flex()
            .id("csv-note")
            .role(Role::Status)
            .h(rem_px(NOTE_HEIGHT))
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
                            .h(rem_px(18.0))
                            .line_height(rem_px(18.0))
                            .truncate()
                            .text_color(calm.ink)
                            .child(intro),
                    )
                    .child(line),
            )
    }

    fn render_radios(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let calm = Calm::of(cx);
        let theme = cx.theme();
        let open = self.formats_are_open();
        let tone = if open { calm } else { calm.unavailable_tone() };
        let focused = open && keyboard_focus(&self.radios, window, cx);
        let current = self.format_of(self.selected);
        let row = |format: Format, label: &'static str, key: &'static str| {
            let selected = current == format;
            h_flex()
                .id(match format {
                    Format::General => "csv-format-general",
                    Format::Text => "csv-format-text",
                })
                .role(Role::RadioButton)
                .aria_label(label)
                .aria_toggled(if selected {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .relative()
                .w_full()
                .h(rem_px(24.0))
                .gap_2()
                .items_center()
                .text_color(tone.ink)
                .when(open, |row| {
                    row.cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_format(format, cx);
                            if this.formats_are_open() {
                                window.focus(&this.radios, cx);
                            }
                        }))
                })
                .child(radio_box(selected, &tone))
                .child(labelled(label, key, self.alt_held))
                .when(focused && selected, |line| line.child(focus_ring(theme)))
        };
        let group = v_flex()
            .id("csv-radios")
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
        let theme = cx.theme();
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
        h_flex()
            .h(rem_px(PANEL_HEIGHT))
            .w_full()
            .flex_none()
            .gap(rem_px(16.0))
            .px(px(12.0))
            .py(px(8.0))
            .border_1()
            .border_color(calm.hairline)
            .rounded_md()
            .bg(calm.field_bg)
            .child(
                v_flex()
                    .w(rem_px(200.0))
                    .flex_none()
                    .child(
                        div()
                            .h(rem_px(18.0))
                            .text_color(calm.muted_text)
                            .child(t!("csv.format.group")),
                    )
                    .child(radios),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .h(rem_px(36.0))
                            .line_height(rem_px(18.0))
                            .overflow_hidden()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(calm.ink)
                            .line_clamp(2)
                            .child(title),
                    )
                    .child(
                        h_flex()
                            .h(rem_px(36.0))
                            .line_height(rem_px(18.0))
                            .overflow_hidden()
                            .gap_1p5()
                            .items_start()
                            .text_color(if warns { calm.ink } else { calm.muted_text })
                            .when(warns, |line| {
                                line.child(
                                    div().flex_none().mt(px(2.0)).child(
                                        Icon::new(IconName::TriangleAlert)
                                            .size_3p5()
                                            .text_color(theme.warning),
                                    ),
                                )
                            })
                            .child(div().flex_1().min_w_0().line_clamp(2).child(reason)),
                    ),
            )
    }
}
