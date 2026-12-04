use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_controls::{
    DESCRIBED_PADDING, OPTION_GAP, OPTION_HEIGHT, announce_disabled, option_row, radio_circle,
    unavailable_option_row,
};
use super::fill_series::Dialog;
use super::remove_duplicates_warning::toggled;
use crate::calm::{Calm, FieldMode, field_surface};
use crate::fill_series::{Axis, Kind, Unit};
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;

const FIELD_HEIGHT: f32 = 30.0;
const LABEL_WIDTH: f32 = 96.0;
const LABEL_LINE_HEIGHT: f32 = 20.0;
const EXAMPLE_LINE_HEIGHT: f32 = 16.0;

struct FillOption {
    id: (&'static str, usize),
    label: &'static str,
    example: Option<&'static str>,
    selected: bool,
    ring: bool,
    enabled: bool,
}

fn axis_label(axis: Axis) -> &'static str {
    match axis {
        Axis::Rows => t!("series.rows"),
        Axis::Columns => t!("series.columns"),
    }
}

fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Linear => t!("series.linear"),
        Kind::Growth => t!("series.growth"),
        Kind::Date => t!("series.date"),
        Kind::AutoFill => t!("series.autofill"),
    }
}

fn kind_example(kind: Kind) -> &'static str {
    match kind {
        Kind::Linear => t!("series.ex_linear"),
        Kind::Growth => t!("series.ex_growth"),
        Kind::Date => t!("series.ex_date"),
        Kind::AutoFill => t!("series.ex_autofill"),
    }
}

fn unit_label(unit: Unit) -> &'static str {
    match unit {
        Unit::Day => t!("series.day"),
        Unit::Weekday => t!("series.weekday"),
        Unit::Month => t!("series.month"),
        Unit::Year => t!("series.year"),
    }
}

impl Workspace {
    fn fill_series_option(
        &self,
        option: FillOption,
        cx: &Context<Self>,
        pick: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let calm = if option.enabled {
            Calm::of(cx)
        } else {
            Calm::of(cx).unavailable_tone()
        };
        let ring = option.ring && option.selected;
        let row = h_flex()
            .id(option.id)
            .role(Role::RadioButton)
            .aria_label(option.label)
            .aria_toggled(toggled(option.selected))
            .gap(rem_px(OPTION_GAP))
            .text_sm();
        let row = if option.enabled {
            option_row(row, ring, &calm)
        } else {
            unavailable_option_row(row)
        };
        let row = row.on_click(cx.listener(move |this, _, window, cx| pick(this, window, cx)));
        match option.example {
            Some(example) => {
                let text = v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .line_height(rem_px(LABEL_LINE_HEIGHT))
                            .child(option.label),
                    )
                    .child(
                        div()
                            .id(("fill-series-example", option.id.1))
                            .debug_selector(move || example.to_string())
                            .text_xs()
                            .line_height(rem_px(EXAMPLE_LINE_HEIGHT))
                            .text_color(calm.muted_text)
                            .child(example),
                    );
                row.aria_description(example)
                    .items_start()
                    .py(rem_px(DESCRIBED_PADDING))
                    .child(radio_circle(option.selected, ring, &calm).mt(rem_px(2.0)))
                    .child(text)
            }
            None => row
                .h(rem_px(OPTION_HEIGHT))
                .items_center()
                .child(radio_circle(option.selected, ring, &calm))
                .child(option.label),
        }
    }

    pub(super) fn fill_series_axis_options(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let ring = keyboard_focus(&dialog.axis_focus, window, cx);
        v_flex()
            .id("fill-series-axis-options")
            .key_context("FillSeriesAxis")
            .track_focus(&dialog.axis_focus)
            .role(Role::RadioGroup)
            .aria_label(t!("series.series_in"))
            .children(
                [Axis::Rows, Axis::Columns]
                    .into_iter()
                    .enumerate()
                    .map(|(index, axis)| {
                        let option = FillOption {
                            id: ("fill-series-axis", index),
                            label: axis_label(axis),
                            example: None,
                            selected: dialog.axis == axis,
                            ring,
                            enabled: true,
                        };
                        self.fill_series_option(option, cx, move |this, window, cx| {
                            this.pick_fill_axis(axis, window, cx)
                        })
                    }),
            )
    }

    pub(super) fn fill_series_kind_options(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let ring = keyboard_focus(&dialog.kind_focus, window, cx);
        v_flex()
            .id("fill-series-kind-options")
            .key_context("FillSeriesKind")
            .track_focus(&dialog.kind_focus)
            .role(Role::RadioGroup)
            .aria_label(t!("series.type"))
            .children(
                [Kind::Linear, Kind::Growth, Kind::Date, Kind::AutoFill]
                    .into_iter()
                    .enumerate()
                    .map(|(index, kind)| {
                        let option = FillOption {
                            id: ("fill-series-kind", index),
                            label: kind_label(kind),
                            example: Some(kind_example(kind)),
                            selected: dialog.kind == kind,
                            ring,
                            enabled: true,
                        };
                        self.fill_series_option(option, cx, move |this, window, cx| {
                            this.pick_fill_kind(kind, window, cx)
                        })
                    }),
            )
    }

    pub(super) fn fill_series_unit_options(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let enabled = dialog.kind == Kind::Date;
        let ring = enabled && keyboard_focus(&dialog.unit_focus, window, cx);
        v_flex()
            .id("fill-series-unit-options")
            .key_context("FillSeriesUnit")
            .when(enabled, |options| options.track_focus(&dialog.unit_focus))
            .when(!enabled, announce_disabled)
            .role(Role::RadioGroup)
            .aria_label(t!("series.date_unit"))
            .children(
                [Unit::Day, Unit::Weekday, Unit::Month, Unit::Year]
                    .into_iter()
                    .enumerate()
                    .map(|(index, unit)| {
                        let option = FillOption {
                            id: ("fill-series-unit", index),
                            label: unit_label(unit),
                            example: None,
                            selected: dialog.unit == unit,
                            ring,
                            enabled,
                        };
                        self.fill_series_option(option, cx, move |this, _, cx| {
                            this.pick_fill_unit(unit, cx)
                        })
                    }),
            )
    }

    pub(super) fn fill_series_text_row(
        &self,
        label: &'static str,
        input: &Entity<InputState>,
        enabled: bool,
        invalid: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        if !enabled {
            return h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(rem_px(LABEL_WIDTH))
                        .flex_none()
                        .text_sm()
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(rem_px(FIELD_HEIGHT))
                        .px(rem_px(8.0))
                        .flex()
                        .items_center()
                        .rounded_md()
                        .text_sm()
                        .text_color(Calm::of(cx).muted_text)
                        .child(t!("series.not_used")),
                )
                .into_any_element();
        }
        let focused = input.focus_handle(cx).is_focused(window);
        h_flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .w(rem_px(LABEL_WIDTH))
                    .flex_none()
                    .text_sm()
                    .child(label),
            )
            .child(
                field_surface(
                    div()
                        .id(label)
                        .flex_1()
                        .min_w_0()
                        .h(rem_px(FIELD_HEIGHT))
                        .px(rem_px(8.0))
                        .flex()
                        .items_center(),
                    &Calm::of(cx),
                    FieldMode::of(focused, invalid),
                )
                .child(
                    Input::new(input)
                        .px_0()
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .aria_label(label),
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{TestAppContext, px};
    use zenkai_engine::{Engine, Workbook};
    use zenkai_types::{CellPos, SheetId};

    use super::kind_example;
    use crate::actions;
    use crate::fill_series::Kind;
    use crate::view::harness::{Harness, window_area};

    const SHEET: SheetId = SheetId(0);

    #[test]
    fn every_series_type_shows_the_example_of_its_own_type() {
        assert_eq!(kind_example(Kind::Linear), "Adds: 1, 2, 3…");
        assert_eq!(kind_example(Kind::Growth), "Multiplies: 1, 2, 4, 8…");
        assert_eq!(kind_example(Kind::Date), "Dates: days, months…");
        assert_eq!(kind_example(Kind::AutoFill), "Pattern: Q1, Q2, Q3…");
    }

    #[gpui_kit::test]
    fn fill_series_dialog_draws_each_type_example_inside_the_dialog(cx: &mut TestAppContext) {
        let mut book = Workbook::new_empty().unwrap();
        book.set_inputs(
            SHEET,
            CellPos::default(),
            &[vec!["1".to_string()], vec![String::new()]],
        )
        .unwrap();
        let mut app = Harness::open(cx, book);
        app.select("A1:A2");
        app.dispatch(actions::FillSeries);
        let panel = app
            .drawn_bounds("fill-series-dialog")
            .expect("fill-series-dialog is drawn");
        assert!(panel.size.width > px(0.0) && panel.size.height > px(0.0));
        assert!(panel.is_contained_within(&window_area()));
        for kind in [Kind::Linear, Kind::Growth, Kind::Date, Kind::AutoFill] {
            let example = kind_example(kind);
            let bounds = app
                .drawn_bounds(example)
                .unwrap_or_else(|| panic!("{example} is not drawn"));
            assert!(bounds.size.width > px(0.0) && bounds.size.height > px(0.0));
            assert!(
                bounds.is_contained_within(&panel),
                "{example} at {bounds:?} extends past the dialog {panel:?}"
            );
        }
    }
}
