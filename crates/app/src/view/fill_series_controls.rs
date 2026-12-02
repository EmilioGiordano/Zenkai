use gpui_kit::*;

use super::Workspace;
use super::fill_series::{Dialog, Session};
use crate::actions::{
    ApplyFillSeries, CancelFillSeries, CloseFillSeries, ConfirmFillSeries, FillSeries,
    FillSeriesAxisNext, FillSeriesAxisPrevious, FillSeriesKindNext, FillSeriesKindPrevious,
    FillSeriesUnitNext, FillSeriesUnitPrevious,
};
use crate::fill_series::{Axis, Kind, Unit, stepped};

const WARNING_STOPS: usize = 2;

fn fill_stops(dialog: &Dialog) -> usize {
    match dialog.kind {
        Kind::AutoFill => 4,
        Kind::Date => 7,
        Kind::Linear | Kind::Growth => 6,
    }
}

impl Workspace {
    pub(super) fn pick_fill_axis(
        &mut self,
        axis: Axis,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Session::Entry(dialog) = &mut self.fill_series {
            dialog.axis = axis;
            window.focus(&dialog.axis_focus, cx);
            cx.notify();
        }
    }

    pub(super) fn pick_fill_kind(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Session::Entry(dialog) = &mut self.fill_series {
            dialog.kind = kind;
            window.focus(&dialog.kind_focus, cx);
            cx.notify();
        }
    }

    pub(super) fn pick_fill_unit(&mut self, unit: Unit, cx: &mut Context<Self>) {
        if let Session::Entry(dialog) = &mut self.fill_series
            && dialog.kind == Kind::Date
        {
            dialog.unit = unit;
            cx.notify();
        }
    }

    // Arrow keys move and select together, as in the Paste Special group.
    pub(super) fn toggle_fill_axis(&mut self, cx: &mut Context<Self>) {
        if let Session::Entry(dialog) = &mut self.fill_series {
            dialog.axis = match dialog.axis {
                Axis::Rows => Axis::Columns,
                Axis::Columns => Axis::Rows,
            };
            cx.notify();
        }
    }

    pub(super) fn step_fill_kind(&mut self, delta: i8, cx: &mut Context<Self>) {
        if let Session::Entry(dialog) = &mut self.fill_series {
            let order = [Kind::Linear, Kind::Growth, Kind::Date, Kind::AutoFill];
            dialog.kind = stepped(&order, dialog.kind, delta);
            cx.notify();
        }
    }

    pub(super) fn step_fill_unit(&mut self, delta: i8, cx: &mut Context<Self>) {
        if let Session::Entry(dialog) = &mut self.fill_series
            && dialog.kind == Kind::Date
        {
            let order = [Unit::Day, Unit::Weekday, Unit::Month, Unit::Year];
            dialog.unit = stepped(&order, dialog.unit, delta);
            cx.notify();
        }
    }

    pub(super) fn cycle_fill_series_focus(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (focus, stops) = match &self.fill_series {
            Session::Entry(dialog) => (dialog.focus.clone(), fill_stops(dialog)),
            Session::Warning(warning) => (warning.focus.clone(), WARNING_STOPS),
            Session::Idle | Session::Inspecting(_) | Session::Planning(_) | Session::Running(_) => {
                return;
            }
        };
        crate::dialog_focus::cycle(&focus, stops, forward, window, cx);
    }

    pub(super) fn with_fill_series_actions<E: InteractiveElement>(
        root: E,
        cx: &mut Context<Self>,
    ) -> E {
        root.on_action(
            cx.listener(|this, _: &FillSeries, window, cx| this.open_fill_series(window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &ApplyFillSeries, window, cx| this.apply_fill_series(window, cx)),
        )
        .on_action(cx.listener(|this, _: &ConfirmFillSeries, window, cx| {
            this.confirm_fill_series(window, cx)
        }))
        .on_action(
            cx.listener(|this, _: &CloseFillSeries, window, cx| this.close_fill_series(window, cx)),
        )
        .on_action(cx.listener(|this, _: &CancelFillSeries, _, cx| this.cancel_fill_series(cx)))
        .on_action(cx.listener(|this, _: &FillSeriesAxisPrevious, _, cx| this.toggle_fill_axis(cx)))
        .on_action(cx.listener(|this, _: &FillSeriesAxisNext, _, cx| this.toggle_fill_axis(cx)))
        .on_action(
            cx.listener(|this, _: &FillSeriesKindPrevious, _, cx| this.step_fill_kind(-1, cx)),
        )
        .on_action(cx.listener(|this, _: &FillSeriesKindNext, _, cx| this.step_fill_kind(1, cx)))
        .on_action(
            cx.listener(|this, _: &FillSeriesUnitPrevious, _, cx| this.step_fill_unit(-1, cx)),
        )
        .on_action(cx.listener(|this, _: &FillSeriesUnitNext, _, cx| this.step_fill_unit(1, cx)))
    }
}
