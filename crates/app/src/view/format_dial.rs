use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_controls::announce_disabled;
use crate::calm::Calm;
use crate::focus_ring::keyboard_focus;
use crate::format_alignment::{degrees_at, needle_rgb, parse_degrees, polar};
use crate::format_dialog::FormatDialog;
use crate::interface_scale::rem_px;

const DIAL_WIDTH: f32 = 120.0;
const DIAL_HEIGHT: f32 = 100.0;
const PIVOT: (f32, f32) = (30.0, 50.0);
const NEEDLE_RADIUS: f32 = 34.0;
const TICK_RADIUS: f32 = 42.0;
const SAMPLE_RADIUS: f32 = 50.0;
const TICK_STEP: usize = 15;
const BORDER: f32 = 1.0;

fn dot(at: (f32, f32), diameter: f32, color: Hsla) -> Div {
    div()
        .absolute()
        .left(px(at.0 - diameter / 2.0))
        .top(px(at.1 - diameter / 2.0))
        .size(px(diameter))
        .rounded_md()
        .bg(color)
}

impl Workspace {
    // The Excel dial: it pivots on the left, 0 points right, +90 straight up, -90 straight
    // down. The needle is a line of dots from the pivot, so it needs no rotated element.
    pub(super) fn dial(
        &self,
        dialog: &FormatDialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let calm = Calm::of(cx);
        let needle: Hsla = rgb(needle_rgb(cx.theme().is_dark(), calm.high_contrast)).into();
        let pane = &dialog.align;
        let stacked = pane.draft.stacked();
        let tone = if stacked {
            calm.unavailable_tone()
        } else {
            calm
        };
        let secondary = tone.muted_text;
        let degrees = if stacked {
            None
        } else {
            parse_degrees(&pane.degrees.read(cx).value())
        };
        let label = match degrees {
            Some(angle) => format!("{}: {angle}°", t!("format.align.dial")),
            None => t!("format.align.dial").to_string(),
        };
        let focused = !stacked && keyboard_focus(&pane.dial_focus, window, cx);
        let drawn_at = pane.dial_bounds.clone();
        let mut face = div()
            .id("format-dial")
            .key_context("FormatDial")
            .role(Role::Slider)
            .aria_label(label)
            .relative()
            .w(rem_px(DIAL_WIDTH))
            .h(rem_px(DIAL_HEIGHT))
            .flex_none()
            .border_1()
            .border_color(if focused {
                calm.keyboard_border()
            } else {
                tone.control_border
            })
            .rounded_lg()
            .bg(calm.field_bg)
            .when(focused, |dial| dial.shadow(calm.flush_focus()));
        if stacked {
            face = announce_disabled(calm.unavailable(face));
        } else {
            face = face
                .track_focus(&pane.dial_focus)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        this.press_dial(event.position, window, cx)
                    }),
                )
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                    if event.dragging() {
                        this.drag_dial(event.position, window, cx)
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.release_dial(cx)),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.release_dial(cx)),
                );
        }
        face.child(
            canvas(
                move |bounds, _, _| drawn_at.set(Some(bounds)),
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .children(
            (-90..=90)
                .step_by(TICK_STEP)
                .map(|angle| {
                    let major = angle % 90 == 0;
                    let at = polar(PIVOT, TICK_RADIUS, angle as f32);
                    dot(at, if major { 4.0 } else { 2.0 }, secondary)
                })
                .collect::<Vec<_>>(),
        )
        .child(
            div()
                .absolute()
                .top(px(2.0))
                .left(px(50.0))
                .text_xs()
                .text_color(secondary)
                .child("+90"),
        )
        .child(
            div()
                .absolute()
                .top(px(42.0))
                .right(px(6.0))
                .text_xs()
                .text_color(secondary)
                .child("0"),
        )
        .child(
            div()
                .absolute()
                .bottom(px(2.0))
                .left(px(50.0))
                .text_xs()
                .text_color(secondary)
                .child("−90"),
        )
        .child(dot(PIVOT, 8.0, secondary))
        .children(degrees.into_iter().flat_map(|angle| {
            let shaft = (1..=8).map(move |step| {
                let radius = NEEDLE_RADIUS * step as f32 / 9.0;
                dot(polar(PIVOT, radius, f32::from(angle)), 3.0, needle)
            });
            let tip = dot(polar(PIVOT, NEEDLE_RADIUS, f32::from(angle)), 10.0, needle);
            let (x, y) = polar(PIVOT, SAMPLE_RADIUS, f32::from(angle));
            let sample = div()
                .absolute()
                .left(px(x.clamp(2.0, DIAL_WIDTH - 36.0)))
                .top(px(y.clamp(2.0, DIAL_HEIGHT - 14.0)))
                .text_sm()
                .text_color(calm.ink)
                .child(t!("format.align.dial_sample"));
            shaft.chain([tip, sample])
        }))
        .children(stacked.then(|| {
            div()
                .absolute()
                .left(px(44.0))
                .top(px(40.0))
                .text_sm()
                .text_color(secondary)
                .child(t!("format.align.dial_sample"))
        }))
    }

    pub(super) fn press_dial(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        if dialog.align.draft.stacked() {
            return;
        }
        dialog.align.dial_dragging = true;
        let focus = dialog.align.dial_focus.clone();
        window.focus(&focus, cx);
        self.turn_dial_to(position, window, cx);
    }

    pub(super) fn drag_dial(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .format_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.align.dial_dragging)
        {
            self.turn_dial_to(position, window, cx);
        }
    }

    pub(super) fn release_dial(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.format_dialog.as_mut() {
            dialog.align.dial_dragging = false;
            cx.notify();
        }
    }

    // The needle points at the mouse; the Degrees field follows, as when it is typed.
    fn turn_dial_to(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bounds) = self
            .format_dialog
            .as_ref()
            .and_then(|dialog| dialog.align.dial_bounds.get())
        else {
            return;
        };
        let pivot = (
            f32::from(bounds.origin.x) + BORDER + PIVOT.0,
            f32::from(bounds.origin.y) + BORDER + PIVOT.1,
        );
        let degrees = degrees_at(pivot, (f32::from(position.x), f32::from(position.y)));
        self.set_dialog_degrees(degrees, window, cx);
    }
}
