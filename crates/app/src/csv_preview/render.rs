use std::rc::Rc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_formats::{DateOrder, DecimalMark, Delimiter};
use zenkai_i18n::t;

use super::columns::Format;
use super::controls::{RING_REACH, labelled};
use super::measure::measure_listener;
use super::resize::Choice;
use super::words;
use super::{
    CANCEL_STOP, CsvPreview, DATE_STOPS, DECIMAL_STOPS, OPEN_STOP, SEPARATOR_STOPS, delimiter_label,
};
use crate::actions::*;
use crate::calm::Calm;
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;
use crate::view::dialog_button::{
    ButtonLook, choice_button, dialog_button, pressing, unavailable_choice,
};
use crate::view::dialog_controls::{OPTION_GAP, announce_disabled, check_box, option_row, toggled};

const DELIMITERS: [Delimiter; 4] = [
    Delimiter::Comma,
    Delimiter::Semicolon,
    Delimiter::Tab,
    Delimiter::Pipe,
];
const TITLE_HEIGHT: f32 = 28.0;
const ROW_HEIGHT: f32 = 30.0;
const SETTINGS_ROW_GAP: f32 = 8.0;
const SETTINGS_COLUMN_GAP: f32 = 12.0;
const FOOTER_HEIGHT: f32 = 34.0;
const HINT_SIZE: f32 = 12.0;
const HINT_LINE: f32 = 16.0;
pub(super) const TEXT_LINE: f32 = 18.0;
const KEEP_ALL_HINT_TOP: f32 = 6.0;
// The section clips what is drawn past its edge, and the wash of an option row bleeds 8px past
// its content and its focus ring 5px: the section is that much larger on every side, and its
// content stays where it was.
pub(super) const RING_ROOM: f32 = 8.0;

#[derive(Clone, Copy, Debug)]
struct Span {
    top: f32,
    bottom: f32,
}

// Least vertical scroll offset (`<= 0`) that puts `block` inside `view` when `block` is in
// unscrolled coordinates and `offset` is the current scroll offset; a block taller than `view`
// shows from its top. Returns `None` when the block is already wholly in view.
fn reveal_offset(block: Span, view: Span, offset: f32, max_offset: f32) -> Option<f32> {
    let shown_top = block.top + offset;
    let shown_bottom = block.bottom + offset;
    let target = if shown_top < view.top {
        view.top - block.top
    } else if shown_bottom > view.bottom {
        if block.bottom - block.top > view.bottom - view.top {
            view.top - block.top
        } else {
            view.bottom - block.bottom
        }
    } else {
        return None;
    };
    let furthest = -max_offset.max(0.0);
    Some(target.clamp(furthest, 0.0))
}

type Activation = Rc<dyn Fn(&mut CsvPreview, &mut Window, &mut Context<CsvPreview>)>;

fn activation(
    run: impl Fn(&mut CsvPreview, &mut Window, &mut Context<CsvPreview>) + 'static,
) -> Activation {
    Rc::new(run)
}

impl Render for CsvPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (frame, scale) = Self::window_frame(window);
        self.choice = Choice::at_scale(self.choice, scale);
        let shown = frame.size(self.choice, scale);
        self.fit_to_measure(scale);
        self.keep_focus(window, cx);
        self.follow_focus(window, cx);
        let table = self.render_table(window, cx).into_any_element();
        let settings = self.render_settings(window, cx).into_any_element();
        let keep_all = self.render_keep_all(window, cx).into_any_element();
        let note = self.render_note(window, cx).into_any_element();
        let panel = self.render_panel(window, cx).into_any_element();
        let title = self.render_title(cx);
        let footer = self.render_footer(window, cx);
        let calm = Calm::of(cx);
        let edges = self.render_edges(&frame, &calm, cx);
        let measure = measure_listener(cx.entity());
        let section = v_flex()
            .id("csv-section")
            .track_scroll(&self.section_scroll)
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .gap_3()
            .mx(px(-RING_ROOM))
            .my(px(-RING_ROOM))
            .px(px(RING_ROOM))
            .py(px(RING_ROOM))
            .child(self.block(0, settings))
            .child(self.block(1, keep_all))
            .child(self.block(2, note))
            .child(self.block(3, table))
            .child(self.block(4, panel));
        let dialog = calm
            .shell(v_flex())
            .key_context("CsvPreview")
            .debug_selector(|| "csv-dialog".into())
            .track_focus(&self.focus)
            .relative()
            .occlude()
            .on_action(cx.listener(|this, _: &CancelCsvImport, _, cx| {
                if !this.cancel_drag(cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &CsvColumnLeft, _, cx| this.select_offset(-1, cx)))
            .on_action(cx.listener(|this, _: &CsvColumnRight, _, cx| this.select_offset(1, cx)))
            .on_action(cx.listener(|this, _: &CsvColumnFirst, _, cx| this.select(0, cx)))
            .on_action(cx.listener(|this, _: &CsvColumnLast, _, cx| {
                this.select(this.columns.len().saturating_sub(1), cx)
            }))
            .on_action(
                cx.listener(|this, _: &CsvColumnPageBack, _, cx| this.select_page(false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &CsvColumnPageForward, _, cx| this.select_page(true, cx)),
            )
            .on_action(cx.listener(|this, _: &SwitchColumnFormat, _, cx| this.switch_format(cx)))
            .on_action(
                cx.listener(|this, _: &SetColumnGeneral, _, cx| {
                    this.set_format(Format::General, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &SetColumnText, _, cx| this.set_format(Format::Text, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleKeepAllAsText, _, cx| this.toggle_keep_all(cx)))
            .on_action(
                cx.listener(|this, _: &ScrollCsvPreviewUp, _, cx| this.scroll_section(false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ScrollCsvPreviewDown, _, cx| this.scroll_section(true, cx)),
            )
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_focus(false, window, cx)
            }))
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| {
                let alt = cfg!(not(target_os = "macos")) && event.modifiers.alt;
                if this.alt_held != alt {
                    this.alt_held = alt;
                    cx.notify();
                }
            }))
            .w(px(shown.width))
            .h(px(shown.height))
            .p_4()
            .text_sm()
            .gap_3()
            .child(title)
            .child(section)
            .child(footer)
            .child(measure)
            .children(edges);
        div()
            .absolute()
            .top(px(frame.top))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(dialog)
    }
}

impl CsvPreview {
    // Scrolls the part between the title and the footer so the block that took focus is fully
    // in view, which only matters when the window is too short for all of it.
    fn follow_focus(&mut self, window: &Window, cx: &App) {
        let focused = self
            .blocks
            .iter()
            .position(|block| block.contains_focused(window, cx));
        if focused != self.shown_block {
            if let Some(block) = focused {
                self.reveal_block(block);
            }
            self.shown_block = focused;
        }
    }

    // Moves the section the least that shows the block with the ring of its stops, which reach
    // past it; a block taller than the section shows from its top.
    fn reveal_block(&self, index: usize) {
        let Some(block) = self.section_scroll.bounds_for_item(index) else {
            return;
        };
        let view = self.section_scroll.bounds();
        let offset = self.section_scroll.offset();
        let block_span = Span {
            top: f32::from(block.origin.y) - RING_REACH,
            bottom: f32::from(block.origin.y + block.size.height) + RING_REACH,
        };
        let view_top = f32::from(view.origin.y);
        let view_span = Span {
            top: view_top,
            bottom: view_top + f32::from(view.size.height),
        };
        if let Some(target) = reveal_offset(
            block_span,
            view_span,
            f32::from(offset.y),
            f32::from(self.section_scroll.max_offset().y),
        ) {
            self.section_scroll.set_offset(point(offset.x, px(target)));
        }
    }

    fn block(&self, index: usize, content: AnyElement) -> impl IntoElement {
        div()
            .track_focus(&self.blocks[index])
            .debug_selector(move || format!("csv-block-{index}"))
            .flex_none()
            .child(content)
    }

    fn render_title(&self, cx: &App) -> impl IntoElement {
        let calm = Calm::of(cx);
        let name = self
            .path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        div()
            .min_h(rem_px(TITLE_HEIGHT))
            .flex_none()
            .truncate()
            .text_lg()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(calm.ink)
            .child(t!("csv.title", name = name))
    }

    fn render_settings(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let calm = Calm::of(cx);
        let reading_open = !self.keep_all;
        let choice = |stop: usize,
                      label: &'static str,
                      selected: bool,
                      enabled: bool,
                      activate: Activation| {
            let id = ("csv-choice", stop);
            if !enabled {
                return unavailable_choice(id, label, selected, &calm);
            }
            let press = pressing(cx, move |this, window, cx| activate(this, window, cx));
            choice_button(
                id,
                label,
                selected,
                &self.button_stops[stop],
                (window, cx),
                press,
            )
        };
        let group =
            |id: &'static str, name: &'static str, enabled: bool, buttons: Vec<Stateful<Div>>| {
                let tone = if enabled {
                    calm
                } else {
                    calm.unavailable_tone()
                };
                let label = div()
                    .whitespace_nowrap()
                    .text_color(tone.muted_text)
                    .child(name);
                let label = if enabled {
                    label
                } else {
                    calm.unavailable(label)
                };
                h_flex()
                    .id(id)
                    .debug_selector(move || id.to_string())
                    .role(Role::Group)
                    .aria_label(name)
                    .key_context("CsvControl")
                    .flex_none()
                    .gap_2()
                    .items_center()
                    .child(label)
                    .children(buttons)
            };
        let separators: Vec<Stateful<Div>> = DELIMITERS
            .into_iter()
            .enumerate()
            .map(|(index, delimiter)| {
                choice(
                    SEPARATOR_STOPS + index,
                    delimiter_label(delimiter),
                    self.parsed.delimiter == delimiter,
                    true,
                    activation(move |this, _, cx| this.choose_separator(delimiter, cx)),
                )
            })
            .collect();
        let decimals: Vec<Stateful<Div>> = [(DecimalMark::Dot, "1.5"), (DecimalMark::Comma, "1,5")]
            .into_iter()
            .enumerate()
            .map(|(index, (mark, label))| {
                choice(
                    DECIMAL_STOPS + index,
                    label,
                    self.guess.decimal_mark == mark,
                    reading_open,
                    activation(move |this, _, cx| this.choose_decimal_mark(mark, cx)),
                )
            })
            .collect();
        let dates: Vec<Stateful<Div>> = [
            (DateOrder::DayFirst, t!("csv.date_day_first")),
            (DateOrder::MonthFirst, t!("csv.date_month_first")),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (order, label))| {
            choice(
                DATE_STOPS + index,
                label,
                self.guess.date_order == order,
                reading_open,
                activation(move |this, _, cx| this.choose_date_order(order, cx)),
            )
        })
        .collect();
        let summary = div()
            .debug_selector(|| "csv-settings-summary".into())
            .flex_none()
            .ml_auto()
            .whitespace_nowrap()
            .text_color(calm.muted_text)
            .child(t!(
                "csv.summary",
                encoding = self.parsed.encoding.label(),
                rows = t!("csv.rows", count = self.parsed.rows.len()),
                columns = t!("csv.columns", count = self.columns.len())
            ));
        h_flex()
            .min_h(rem_px(ROW_HEIGHT))
            .w_full()
            .flex_none()
            .flex_wrap()
            .gap_x(rem_px(SETTINGS_COLUMN_GAP))
            .gap_y(rem_px(SETTINGS_ROW_GAP))
            .items_center()
            .child(group(
                "csv-separator-group",
                t!("csv.separator"),
                true,
                separators,
            ))
            .child(group(
                "csv-decimal-group",
                t!("csv.decimal"),
                reading_open,
                decimals,
            ))
            .child(group(
                "csv-dates-group",
                t!("csv.dates"),
                reading_open,
                dates,
            ))
            .child(summary)
    }

    fn render_keep_all(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let calm = Calm::of(cx);
        let enabled = self.has_columns();
        let tone = if enabled {
            calm
        } else {
            calm.unavailable_tone()
        };
        let focused = enabled && keyboard_focus(&self.keep_all_stop, window, cx);
        let label = t!("csv.keep_all");
        let check = option_row(
            h_flex()
                .id("csv-keep-all")
                .debug_selector(|| "csv-keep-all-check".into())
                .key_context("CsvControl")
                .role(Role::CheckBox)
                .aria_label(label)
                .aria_toggled(toggled(self.keep_all))
                .flex_none()
                .h(rem_px(ROW_HEIGHT))
                .gap(rem_px(OPTION_GAP))
                .items_center()
                .text_color(tone.ink),
            focused,
            &calm,
        )
        .when(enabled, |stop| {
            stop.track_focus(&self.keep_all_stop)
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| this.toggle_keep_all(cx)))
        })
        .child(check_box(self.keep_all, focused, &tone))
        .child(labelled(label, t!("csv.mnemonic.keep_all"), self.alt_held));
        let check = if enabled {
            check
        } else {
            announce_disabled(calm.unavailable(check))
        };
        h_flex()
            .min_h(rem_px(ROW_HEIGHT))
            .w_full()
            .flex_none()
            .gap(rem_px(OPTION_GAP))
            .items_start()
            .child(check)
            .child(
                div()
                    .debug_selector(|| "csv-keep-all-hint".into())
                    .flex_1()
                    .min_w_0()
                    .pt(rem_px(KEEP_ALL_HINT_TOP))
                    .line_height(rem_px(TEXT_LINE))
                    .text_color(calm.muted_text)
                    .child(words::keep_all_hint(self.keep_all)),
            )
    }

    fn render_footer(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let calm = Calm::of(cx);
        let cancel = dialog_button(
            "csv-cancel",
            t!("button.cancel"),
            &self.button_stops[CANCEL_STOP],
            ButtonLook::Standard,
            (window, cx),
            || Box::new(CancelCsvImport),
        );
        let open = dialog_button(
            "csv-import",
            t!("csv.import"),
            &self.button_stops[OPEN_STOP],
            ButtonLook::Primary,
            (window, cx),
            || Box::new(ConfirmCsvImport),
        );
        h_flex()
            .min_h(rem_px(FOOTER_HEIGHT))
            .flex_none()
            .gap_2()
            .items_center()
            .child(
                div()
                    .debug_selector(|| "csv-footer-hint".into())
                    .flex_1()
                    .min_w_0()
                    .text_size(rem_px(HINT_SIZE))
                    .line_height(rem_px(HINT_LINE))
                    .text_color(calm.muted_text)
                    .child(words::footer_hint(self.keep_all, self.has_columns())),
            )
            .child(
                div()
                    .debug_selector(|| "csv-footer-cancel".into())
                    .key_context("CsvControl")
                    .flex_none()
                    .child(cancel),
            )
            .child(
                div()
                    .debug_selector(|| "csv-footer-open".into())
                    .key_context("CsvControl")
                    .flex_none()
                    .child(open),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AnyWindowHandle, AppContext, Bounds, Context, Entity, Focusable as _, IntoElement,
        Modifiers, MouseButton, ParentElement as _, Pixels, Point, Render, Styled as _,
        TestAppContext, VisualTestContext, Window, WindowBounds, WindowOptions, div, point, px,
        size,
    };

    use super::super::Reading;
    use super::super::columns::Format;
    use super::super::controls::RING_REACH;
    use super::{CsvPreview, RING_ROOM, Span, reveal_offset};
    use crate::entry::FileSeen;
    use crate::focus_ring::{InputMode, input_mode, pointer_listener, switch_to, take_rings_drawn};

    #[test]
    fn the_section_leaves_room_for_the_thin_ring() {
        assert_eq!(RING_REACH, 2.0);
        assert_eq!(RING_ROOM, 8.0);
        const { assert!(RING_ROOM > RING_REACH) };
    }

    struct Host {
        preview: Entity<CsvPreview>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .relative()
                .size_full()
                .child(pointer_listener())
                .child(self.preview.clone())
        }
    }

    fn open_preview(
        cx: &mut TestAppContext,
        csv: &str,
        window_size: (f32, f32),
        rem: f32,
    ) -> (AnyWindowHandle, Entity<Host>) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::keymap::init(cx);
            crate::theme::init(cx);
            crate::interface_scale::init_default(cx);
            crate::focus_ring::init(cx);
        });
        let bytes = Arc::new(csv.as_bytes().to_vec());
        let parsed = zenkai_formats::parse_csv(&bytes, None).expect("sample csv parses");
        let reading = Reading::of(parsed);
        let (window, host) = cx
            .update(|cx| {
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Default::default(),
                        size: size(px(window_size.0), px(window_size.1)),
                    })),
                    ..Default::default()
                };
                gpui_kit::open_window(options, cx, |window, cx| {
                    window.set_rem_size(px(rem));
                    let preview = cx.new(|cx| {
                        CsvPreview::new(
                            PathBuf::from("sample.csv"),
                            bytes,
                            reading,
                            FileSeen::unknown(),
                            cx,
                        )
                    });
                    let focus = preview.read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                    cx.new(|_| Host { preview })
                })
            })
            .expect("the test window opens");
        (window, host)
    }

    fn settle_window(cx: &mut TestAppContext, window: AnyWindowHandle) {
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .expect("the test window is open");
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn a_csv_preview_control_rings_only_in_keyboard_mode(cx: &mut TestAppContext) {
        let (window, host) = open_preview(
            cx,
            "Product,Amount,Code\nPen,12.50,007\n",
            (1280.0, 800.0),
            16.0,
        );
        let settle = |cx: &mut TestAppContext| settle_window(cx, window);

        let rings_drawn = |cx: &mut TestAppContext| -> usize {
            take_rings_drawn();
            settle(cx);
            take_rings_drawn()
        };

        let set_input_mode = |cx: &mut TestAppContext, mode: InputMode| {
            cx.update_window(window, |_, window, cx| switch_to(mode, window, cx))
                .expect("the test window is open");
        };

        settle(cx);

        assert_eq!(cx.update(|cx| input_mode(cx)), InputMode::Pointer);
        assert_eq!(
            rings_drawn(cx),
            0,
            "a dialog opened with no key draws no ring"
        );

        let preview = host.read_with(cx, |host, _| host.preview.clone());
        let stops = preview.read_with(cx, |preview, _| preview.tab_stops());
        assert!(stops > 0);
        for stop in 0..stops {
            cx.update_window(window, |_, window, cx| window.press("tab", cx))
                .expect("the test window is open");
            settle(cx);
            assert_eq!(cx.update(|cx| input_mode(cx)), InputMode::Keyboard);
            assert!(
                rings_drawn(cx) >= 1,
                "stop {stop} drew no ring in Keyboard mode"
            );

            set_input_mode(cx, InputMode::Pointer);
            assert_eq!(
                rings_drawn(cx),
                0,
                "stop {stop} drew a ring in Pointer mode"
            );
        }

        cx.update_window(window, |_, window, cx| window.press("tab", cx))
            .expect("the test window is open");
        settle(cx);
        assert_eq!(cx.update(|cx| input_mode(cx)), InputMode::Keyboard);
        assert!(
            rings_drawn(cx) >= 1,
            "Tab brings the ring back in Keyboard mode"
        );

        VisualTestContext::from_window(window, cx)
            .simulate_click(point(px(640.0), px(75.0)), Modifiers::default());
        settle(cx);
        assert_eq!(cx.update(|cx| input_mode(cx)), InputMode::Pointer);
        assert_eq!(rings_drawn(cx), 0, "a click hides the ring");
    }

    const SIBLINGS: [&[&str]; 8] = [
        &[
            "csv-separator-group",
            "csv-decimal-group",
            "csv-dates-group",
            "csv-settings-summary",
        ],
        &["csv-keep-all-check", "csv-keep-all-hint"],
        &["csv-note-intro", "csv-note-entries"],
        &["csv-panel-options", "csv-panel-text"],
        &["csv-panel-label", "csv-panel-radios"],
        &["csv-panel-title", "csv-panel-reason"],
        &["csv-footer-hint", "csv-footer-cancel", "csv-footer-open"],
        &[
            "csv-block-0",
            "csv-block-1",
            "csv-block-2",
            "csv-block-3",
            "csv-block-4",
        ],
    ];

    fn overlap(first: Bounds<Pixels>, second: Bounds<Pixels>) -> bool {
        let across = f32::from(first.right().min(second.right()))
            - f32::from(first.left().max(second.left()));
        let down = f32::from(first.bottom().min(second.bottom()))
            - f32::from(first.top().max(second.top()));
        across > 0.5 && down > 0.5
    }

    fn assert_no_overlap(cx: &mut TestAppContext, window: AnyWindowHandle, case: &str) {
        let mut visual = VisualTestContext::from_window(window, cx);
        for group in SIBLINGS {
            let found: Vec<(&str, Bounds<Pixels>)> = group
                .iter()
                .filter_map(|name| visual.debug_bounds(name).map(|bounds| (*name, bounds)))
                .collect();
            assert!(
                found.first().is_some_and(|(name, _)| name == &group[0]),
                "{case}: {} was not drawn",
                group[0]
            );
            for (index, (first_name, first)) in found.iter().enumerate() {
                for (second_name, second) in &found[index + 1..] {
                    assert!(
                        !overlap(*first, *second),
                        "{case}: {first_name} {first:?} overlaps {second_name} {second:?}"
                    );
                }
            }
        }
    }

    const LONGEST_WARNING: &str = "Code,Amount\n0012,1\n12345678901234567890,2\n";

    #[gpui_kit::test]
    fn no_block_of_the_dialog_overlaps_a_sibling_at_any_width_or_scale(cx: &mut TestAppContext) {
        for (window_size, rem) in [
            ((1000.0, 800.0), 16.0),
            ((1280.0, 800.0), 16.0),
            ((1600.0, 900.0), 16.0),
            ((1600.0, 1000.0), 24.0),
        ] {
            let (window, host) = open_preview(cx, LONGEST_WARNING, window_size, rem);
            let preview = host.read_with(cx, |host, _| host.preview.clone());
            for keep_all in [false, true] {
                preview.update(cx, |preview, cx| {
                    preview.set_format(Format::General, cx);
                    if preview.keep_all != keep_all {
                        preview.toggle_keep_all(cx);
                    }
                });
                settle_window(cx, window);
                settle_window(cx, window);
                let case = format!("window {window_size:?} rem {rem} keep_all {keep_all}");
                assert_no_overlap(cx, window, &case);
            }
        }
    }

    fn dialog_width(cx: &mut TestAppContext, window: AnyWindowHandle) -> f32 {
        let dialog = VisualTestContext::from_window(window, cx)
            .debug_bounds("csv-dialog")
            .expect("the dialog is drawn");
        f32::from(dialog.size.width)
    }

    fn right_edge(cx: &mut TestAppContext, window: AnyWindowHandle) -> Point<Pixels> {
        VisualTestContext::from_window(window, cx)
            .debug_bounds("csv-resize-right")
            .expect("the right edge is drawn")
            .center()
    }

    fn press_left(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
        VisualTestContext::from_window(window, cx).simulate_mouse_down(
            at,
            MouseButton::Left,
            Modifiers::default(),
        );
        settle_window(cx, window);
    }

    fn move_pointer(
        cx: &mut TestAppContext,
        window: AnyWindowHandle,
        to: Point<Pixels>,
        held: Option<MouseButton>,
    ) {
        VisualTestContext::from_window(window, cx).simulate_mouse_move(
            to,
            held,
            Modifiers::default(),
        );
        settle_window(cx, window);
    }

    #[gpui_kit::test]
    fn dragging_the_right_edge_widens_the_dialog_until_the_button_is_released(
        cx: &mut TestAppContext,
    ) {
        let (window, _host) = open_preview(cx, LONGEST_WARNING, (1600.0, 900.0), 16.0);
        settle_window(cx, window);
        assert_eq!(dialog_width(cx, window), 920.0);
        let grip = right_edge(cx, window);
        press_left(cx, window, grip);
        move_pointer(
            cx,
            window,
            point(grip.x + px(50.0), grip.y),
            Some(MouseButton::Left),
        );
        assert_eq!(dialog_width(cx, window), 1020.0);
        VisualTestContext::from_window(window, cx).simulate_mouse_up(
            point(grip.x + px(50.0), grip.y),
            MouseButton::Left,
            Modifiers::default(),
        );
        settle_window(cx, window);
        move_pointer(cx, window, point(grip.x + px(300.0), grip.y), None);
        assert_eq!(dialog_width(cx, window), 1020.0);
    }

    #[gpui_kit::test]
    fn escape_during_a_drag_puts_the_size_back_and_keeps_the_dialog_open(cx: &mut TestAppContext) {
        let (window, host) = open_preview(cx, LONGEST_WARNING, (1600.0, 900.0), 16.0);
        settle_window(cx, window);
        let grip = right_edge(cx, window);
        press_left(cx, window, grip);
        move_pointer(
            cx,
            window,
            point(grip.x + px(50.0), grip.y),
            Some(MouseButton::Left),
        );
        assert_eq!(dialog_width(cx, window), 1020.0);
        cx.update_window(window, |_, window, cx| window.press("escape", cx))
            .expect("the test window is open");
        settle_window(cx, window);
        assert_eq!(dialog_width(cx, window), 920.0);
        let preview = host.read_with(cx, |host, _| host.preview.clone());
        assert!(preview.read_with(cx, |preview, _| preview.drag.is_none()));
    }

    fn rows_shown(cx: &mut TestAppContext, host: &Entity<Host>) -> usize {
        let preview = host.read_with(cx, |host, _| host.preview.clone());
        preview.read_with(cx, |preview, _| preview.rows_shown)
    }

    fn table_height(cx: &mut TestAppContext, window: AnyWindowHandle) -> f32 {
        let table = VisualTestContext::from_window(window, cx)
            .debug_bounds("csv-table")
            .expect("the table is drawn");
        f32::from(table.size.height)
    }

    fn many_rows() -> String {
        let mut csv = String::from(
            "Code,Amount
",
        );
        for row in 0..60 {
            csv.push_str(&format!(
                "{row},{row}
"
            ));
        }
        csv
    }

    #[gpui_kit::test]
    fn a_taller_dialog_shows_more_rows_from_the_height_the_blocks_leave_free(
        cx: &mut TestAppContext,
    ) {
        let (window, host) = open_preview(cx, &many_rows(), (1600.0, 1000.0), 16.0);
        settle_window(cx, window);
        settle_window(cx, window);
        let default_rows = rows_shown(cx, &host);
        assert!((10..=14).contains(&default_rows));
        let bottom = VisualTestContext::from_window(window, cx)
            .debug_bounds("csv-resize-bottom")
            .expect("the bottom edge is drawn")
            .center();
        press_left(cx, window, bottom);
        move_pointer(
            cx,
            window,
            point(bottom.x, bottom.y + px(176.0)),
            Some(MouseButton::Left),
        );
        settle_window(cx, window);
        assert_eq!(rows_shown(cx, &host), default_rows + 8);
        assert_eq!(
            table_height(cx, window),
            super::super::fit::frame_height(default_rows + 8, 1.0)
        );
    }

    #[gpui_kit::test]
    fn an_empty_file_draws_the_preview_frame_at_the_height_of_its_rows(cx: &mut TestAppContext) {
        let (window, host) = open_preview(cx, &many_rows(), (1600.0, 1000.0), 16.0);
        settle_window(cx, window);
        settle_window(cx, window);
        let rows = rows_shown(cx, &host);
        assert_eq!(
            table_height(cx, window),
            super::super::fit::frame_height(rows, 1.0)
        );

        let (window, host) = open_preview(cx, "", (1600.0, 1000.0), 16.0);
        settle_window(cx, window);
        settle_window(cx, window);
        let empty_rows = rows_shown(cx, &host);
        assert_eq!(
            table_height(cx, window),
            super::super::fit::frame_height(empty_rows, 1.0)
        );
    }

    #[gpui_kit::test]
    fn the_format_label_stays_on_one_line_inside_its_column(cx: &mut TestAppContext) {
        let (window, _host) = open_preview(cx, LONGEST_WARNING, (1280.0, 800.0), 16.0);
        settle_window(cx, window);
        settle_window(cx, window);
        let mut visual = VisualTestContext::from_window(window, cx);
        let label = visual
            .debug_bounds("csv-panel-label")
            .expect("the panel label is drawn");
        let options = visual
            .debug_bounds("csv-panel-options")
            .expect("the option column is drawn");
        assert_eq!(f32::from(options.size.width), 240.0);
        assert!(f32::from(label.size.height) <= 18.5);
        assert!(f32::from(label.size.width) <= 240.0);
    }

    #[test]
    fn reveal_offset_accounts_for_scroll_position_in_the_same_coordinate_space() {
        let view = Span {
            top: 100.0,
            bottom: 400.0,
        };
        let span = |top, bottom| Span { top, bottom };

        assert_eq!(reveal_offset(span(110.0, 150.0), view, 0.0, 300.0), None);
        assert_eq!(reveal_offset(span(350.0, 450.0), view, -200.0, 300.0), None);
        assert_eq!(
            reveal_offset(span(100.0, 140.0), view, -200.0, 300.0),
            Some(0.0)
        );
        assert_eq!(
            reveal_offset(span(450.0, 520.0), view, 0.0, 300.0),
            Some(-120.0)
        );
        assert_eq!(
            reveal_offset(span(450.0, 520.0), view, -50.0, 300.0),
            Some(-120.0)
        );
        assert_eq!(
            reveal_offset(span(200.0, 600.0), view, 0.0, 400.0),
            Some(-100.0)
        );
        assert_eq!(
            reveal_offset(span(95.0, 130.0), view, -50.0, 300.0),
            Some(0.0)
        );
        assert_eq!(
            reveal_offset(span(650.0, 750.0), view, 0.0, 300.0),
            Some(-300.0)
        );
    }
}
