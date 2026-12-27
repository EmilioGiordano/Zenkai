use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState, ColorSelect};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::*;
use zenkai_i18n::t;

use super::dialog_button::{
    ButtonLook, choice_button, dialog_button, disabled_dialog_button, pressing, stop_of,
};
use super::dialog_controls::{SECTION_GAP, caption, section_divider};
use super::text_columns_widgets::footer;
use super::{Severity, Workspace};
use crate::actions::{CloseSpacePanel, ResetSpaceAppearance};
use crate::calm::Calm;
use crate::interface_scale::rem_px;
use crate::keymap;
use crate::panel_width::Panel;
use crate::space_appearance::{
    ApplyTo, Custom, Intensity, MAX_INTENSITY, Opacity, Resolved, Rgba, SpaceOverride, SpaceStyle,
    resolve,
};
use crate::space_controls::{self, apply_to_checkboxes, calm_style_cards, intensity_row};
use crate::space_settings;
use crate::spaces::{SpaceColor, SpaceId};

const PANEL_WIDTH: f32 = 640.0;

// What the controls show, so the render knows when the model moved under them.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Shown {
    intensity: Intensity,
    tint: Option<Rgba>,
}

pub(super) struct SpacePanel {
    space: SpaceId,
    focus: FocusHandle,
    apply_header_focus: FocusHandle,
    apply_workbooks_focus: FocusHandle,
    reset_focus: FocusHandle,
    done_focus: FocusHandle,
    picker: Entity<ColorPickerState>,
    slider: Entity<SliderState>,
    shown: Option<Shown>,
    _subscriptions: Vec<Subscription>,
}

fn within(
    entity: &WeakEntity<Workspace>,
    cx: &mut App,
    update: impl FnOnce(&mut Workspace, &mut Context<Workspace>),
) {
    if let Err(error) = entity.update(cx, update) {
        tracing::debug!(%error, "workspace dropped");
    }
}

fn hsla_of(rgba: Rgba) -> Hsla {
    Hsla::from(rgb(rgba.rgb())).opacity(f32::from(rgba.opacity.percent()) / 100.0)
}

fn rgba_of(color: Hsla) -> Rgba {
    let channels = color.to_rgb();
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    let rgb = byte(channels.r) << 16 | byte(channels.g) << 8 | byte(channels.b);
    Rgba::new(rgb, Opacity::from((color.a * 100.0).round() as i64))
}

impl Workspace {
    pub(super) fn customize_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self
            .sidebar_cursor_space()
            .unwrap_or_else(|| self.documents.current_space());
        if self.documents.spaces().get(target).is_none() {
            return;
        }
        self.sidebar.visible = true;
        let picker = cx.new(|cx| ColorPickerState::new(window, cx));
        let slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(f32::from(MAX_INTENSITY))
                .step(1.0)
        });
        let picked = cx.subscribe(&picker, move |this, _, event: &ColorPickerEvent, cx| {
            let ColorPickerEvent::Change(color) = event;
            let color = color.map(rgba_of);
            this.edit_custom(cx, |custom| custom.color = color);
        });
        let dragged = cx.subscribe(&slider, move |this, _, event: &SliderEvent, cx| {
            if let SliderEvent::Change(value) = event {
                let intensity = Intensity::from(value.start().round() as i64);
                this.edit_custom(cx, |custom| custom.look.intensity = intensity);
            }
        });
        let focus = cx.focus_handle();
        let apply_header_focus = cx.focus_handle().tab_stop(true);
        let apply_workbooks_focus = cx.focus_handle().tab_stop(true);
        let reset_focus = cx.focus_handle().tab_stop(true);
        let done_focus = cx.focus_handle().tab_stop(true);
        window.focus(&focus, cx);
        self.space_panel = Some(SpacePanel {
            space: target,
            focus,
            apply_header_focus,
            apply_workbooks_focus,
            reset_focus,
            done_focus,
            picker,
            slider,
            shown: None,
            _subscriptions: vec![picked, dragged],
        });
        cx.notify();
    }

    pub(super) fn close_space_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.space_panel.take().is_none() {
            return;
        }
        let focus = if self.sidebar.visible {
            self.sidebar.focus.clone()
        } else {
            self.grid.focus_handle(cx)
        };
        window.focus(&focus, cx);
        self.persist_session(cx);
        cx.notify();
    }

    pub(super) fn close_panel_of_space(
        &mut self,
        space: SpaceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .space_panel
            .as_ref()
            .is_some_and(|panel| panel.space == space)
        {
            self.close_space_panel(window, cx);
        }
    }

    pub(super) fn reset_space_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self
            .space_panel
            .as_ref()
            .map(|panel| panel.space)
            .or_else(|| self.sidebar_cursor_space())
            .unwrap_or_else(|| self.documents.current_space());
        self.documents
            .set_space_appearance(target, SpaceOverride::Default);
        // The Reset button turns into a disabled one that takes no focus; Escape needs the
        // focus to stay inside the panel to close it.
        if let Some(panel) = self.space_panel.as_ref() {
            window.focus(&panel.focus, cx);
        }
        self.notify(Severity::Info, t!("space.follows_default_notice"), cx);
    }

    fn panel_space(&self) -> Option<(SpaceId, SpaceColor, SpaceOverride)> {
        let id = self.space_panel.as_ref()?.space;
        let space = self.documents.spaces().get(id)?;
        Some((id, space.color, space.appearance))
    }

    fn resolved_in_panel(&self, cx: &App) -> Option<Resolved> {
        let (_, color, appearance) = self.panel_space()?;
        Some(resolve(&space_settings::current(cx), color, &appearance))
    }

    // Leaving the default for a custom look starts from the look the space had.
    fn edit_custom(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Custom)) {
        let Some((id, _, appearance)) = self.panel_space() else {
            return;
        };
        let mut custom = match appearance {
            SpaceOverride::Custom(custom) => custom,
            SpaceOverride::Default => Custom {
                look: space_settings::current(cx).look,
                color: None,
            },
        };
        change(&mut custom);
        self.documents
            .set_space_appearance(id, SpaceOverride::Custom(custom));
        cx.notify();
    }

    fn use_default_appearance(&mut self, cx: &mut Context<Self>) {
        if let Some((id, _, _)) = self.panel_space() {
            self.documents
                .set_space_appearance(id, SpaceOverride::Default);
            cx.notify();
        }
    }

    fn pick_palette(&mut self, color: SpaceColor, cx: &mut Context<Self>) {
        if let Some((id, _, _)) = self.panel_space() {
            self.documents.set_space_color(id, color);
            cx.notify();
        }
    }

    fn sync_space_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(resolved) = self.resolved_in_panel(cx) else {
            return;
        };
        let now = Shown {
            intensity: resolved.look.intensity,
            tint: resolved.tint,
        };
        let Some(panel) = self.space_panel.as_mut() else {
            return;
        };
        if panel.shown == Some(now) {
            return;
        }
        panel.shown = Some(now);
        let percent = f32::from(now.intensity.percent());
        panel
            .slider
            .update(cx, |slider, cx| slider.set_value(percent, window, cx));
        panel.picker.update(cx, |picker, cx| match now.tint {
            Some(tint) => picker.set_value(hsla_of(tint), window, cx),
            None => picker.clear_value(window, cx),
        });
    }

    pub(super) fn render_space_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        self.sync_space_panel(window, cx);
        let (_, color, appearance) = self.panel_space()?;
        let name = self
            .documents
            .spaces()
            .get(self.space_panel.as_ref()?.space)?
            .name
            .clone();
        let panel = self.space_panel.as_ref()?;
        let (focus, apply_header_focus, apply_workbooks_focus, reset_focus, done_focus) = (
            panel.focus.clone(),
            panel.apply_header_focus.clone(),
            panel.apply_workbooks_focus.clone(),
            panel.reset_focus.clone(),
            panel.done_focus.clone(),
        );
        let (picker, slider) = (panel.picker.clone(), panel.slider.clone());
        let custom = appearance.custom().copied();
        let calm = Calm::of(cx);
        let title_dot = div().size(rem_px(12.0)).rounded_full().bg(resolve(
            &space_settings::current(cx),
            color,
            &appearance,
        )
        .tint
        .map_or(calm.muted_text, hsla_of));
        let entity = cx.entity().downgrade();
        let (act_style, act_apply, act_step, act_palette) =
            (entity.clone(), entity.clone(), entity.clone(), entity);
        let featured: Vec<Hsla> = SpaceColor::ALL[1..]
            .iter()
            .filter_map(|color| color.rgb())
            .map(|value| rgb(value).into())
            .collect();
        let palette = h_flex()
            .flex_wrap()
            .gap_1()
            .children(SpaceColor::ALL.map(|option| {
                let selected =
                    custom.is_none_or(|custom| custom.color.is_none()) && color == option;
                let act = act_palette.clone();
                let id = ("space-color", option as usize);
                let focus = stop_of(id, window, cx);
                space_controls::swatch(
                    id,
                    option,
                    selected,
                    &focus,
                    move |_, cx| within(&act, cx, move |this, cx| this.pick_palette(option, cx)),
                    (window, cx),
                )
            }));
        let is_custom = custom.is_some();
        let default_focus = stop_of("space-mode-default", window, cx);
        let custom_focus = stop_of("space-mode-custom", window, cx);
        let mode = h_flex()
            .gap_1()
            .child(choice_button(
                "space-mode-default",
                t!("space.mode_default"),
                !is_custom,
                &default_focus,
                (window, cx),
                pressing(cx, |this, _, cx| this.use_default_appearance(cx)),
            ))
            .child(choice_button(
                "space-mode-custom",
                t!("space.mode_custom"),
                is_custom,
                &custom_focus,
                (window, cx),
                pressing(cx, |this, _, cx| this.edit_custom(cx, |_| {})),
            ));
        let custom_sections = custom.map(|custom| {
            let look = custom.look;
            let style_stops: Vec<FocusHandle> = SpaceStyle::ALL
                .map(|style| stop_of(("space-style", style as usize), window, cx))
                .to_vec();
            let intensity_stops = (
                stop_of("intensity-down", window, cx),
                stop_of("intensity-up", window, cx),
            );
            v_flex()
                .gap_4()
                .child(
                    v_flex()
                        .gap_2()
                        .child(caption(t!("space.style"), cx))
                        .child(calm_style_cards(
                            "space-style",
                            look,
                            &style_stops,
                            move |style, _, cx| {
                                within(&act_style, cx, move |this, cx| {
                                    this.edit_custom(cx, |custom| custom.look.style = style)
                                })
                            },
                            (window, cx),
                        )),
                )
                .child(
                    v_flex()
                        .gap_2()
                        .child(caption(t!("space.custom_color"), cx))
                        .child(
                            ColorSelect::new(&picker)
                                .featured_colors(featured)
                                .placeholder(t!("space.no_color"))
                                .accessibility_label(t!("space.custom_color")),
                        ),
                )
                .child(
                    h_flex()
                        .gap_6()
                        .items_start()
                        .child(div().flex_1().child(intensity_row(
                            &slider,
                            look.intensity,
                            (&intensity_stops.0, &intensity_stops.1),
                            move |up, _, cx| {
                                within(&act_step, cx, move |this, cx| {
                                    this.edit_custom(cx, |custom| {
                                        custom.look.intensity = custom.look.intensity.stepped(up)
                                    })
                                })
                            },
                            (window, cx),
                        )))
                        .child(div().flex_1().child(apply_to_checkboxes(
                            "space-apply",
                            look.apply_to,
                            (&apply_header_focus, &apply_workbooks_focus),
                            move |apply_to: ApplyTo, _, cx| {
                                within(&act_apply, cx, move |this, cx| {
                                    this.edit_custom(cx, |custom| custom.look.apply_to = apply_to)
                                })
                            },
                            window,
                            cx,
                        ))),
                )
        });
        let note = if is_custom {
            t!("space.note_custom", name = name)
        } else {
            t!("space.note_default", name = name)
        };
        let left = if self.sidebar.visible {
            self.panel_width(Panel::Sidebar, window) + 16.0
        } else {
            48.0
        };
        let reset_label = keymap::labeled(cx, t!("space.back_to_default"), &ResetSpaceAppearance);
        let reset_button = if is_custom {
            dialog_button(
                "space-reset",
                reset_label,
                &reset_focus,
                ButtonLook::Standard,
                (window, cx),
                || Box::new(ResetSpaceAppearance),
            )
        } else {
            disabled_dialog_button("space-reset", reset_label, ButtonLook::Standard, cx)
        };
        let close_focus = stop_of("space-panel-close", window, cx);
        let close = dialog_button(
            "space-panel-close",
            "✕",
            &close_focus,
            ButtonLook::Square,
            (window, cx),
            || Box::new(CloseSpacePanel),
        )
        .aria_label(t!("gen.close"));
        let done_button = dialog_button(
            "space-done",
            t!("button.done"),
            &done_focus,
            ButtonLook::Primary,
            (window, cx),
            || Box::new(CloseSpacePanel),
        );
        Some(
            div()
                .key_context("SpacePanel")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.dispatch_action(Box::new(CloseSpacePanel), cx)
                })
                .child(
                    calm.shell(v_flex())
                        .id("space-panel")
                        .track_focus(&focus)
                        .absolute()
                        .top(rem_px(72.0))
                        .left(rem_px(left))
                        .w(rem_px(PANEL_WIDTH))
                        .max_h(rem_px(640.0))
                        .overflow_y_scroll()
                        .gap(rem_px(SECTION_GAP))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(title_dot)
                                .child(
                                    div()
                                        .flex_1()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(calm.ink)
                                        .child(t!("space.customize_title", name = name)),
                                )
                                .child(close),
                        )
                        .child(v_flex().gap_2().child(mode).child(caption(note, cx)))
                        .children(custom_sections)
                        .children(section_divider(&calm))
                        .child(
                            v_flex()
                                .gap_2()
                                .child(caption(t!("space.palette"), cx))
                                .child(palette),
                        )
                        .child(
                            footer(&calm)
                                .child(reset_button)
                                .child(
                                    div()
                                        .flex_1()
                                        .text_xs()
                                        .text_color(calm.muted_text)
                                        .child(t!("space.live_note")),
                                )
                                .child(done_button),
                        ),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use zenkai_engine::Workbook;

    use crate::actions;
    use crate::space_appearance::{Intensity, MAX_INTENSITY};
    use crate::view::harness::Harness;

    #[gpui_kit::test]
    fn after_reset_the_focus_stays_in_the_panel_and_escape_still_closes_it(
        cx: &mut TestAppContext,
    ) {
        let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
        app.dispatch(actions::CustomizeSpace);
        app.update_in(|workspace, _, cx| workspace.edit_custom(cx, |_| {}));
        app.settle();
        let (panel, reset) = app.update(|workspace, _| {
            let panel = workspace.space_panel.as_ref().expect("the panel is open");
            (panel.focus.clone(), panel.reset_focus.clone())
        });
        app.update_in(|_, window, cx| window.focus(&reset, cx));
        assert!(app.is_focused(&reset));
        app.dispatch(actions::ResetSpaceAppearance);
        assert!(app.is_focused(&panel), "the focus moved to the panel");
        app.press("escape");
        assert!(app.update(|workspace, _| workspace.space_panel.is_none()));
    }

    #[gpui_kit::test]
    fn stepping_the_intensity_to_a_limit_keeps_the_focus_in_the_panel(cx: &mut TestAppContext) {
        let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
        app.dispatch(actions::CustomizeSpace);
        for (start, button) in [(5, "intensity-down"), (MAX_INTENSITY - 5, "intensity-up")] {
            app.update_in(|workspace, _, cx| {
                workspace.edit_custom(cx, |custom| {
                    custom.look.intensity = Intensity::from(i64::from(start))
                })
            });
            app.click_center(button);
            app.press("escape");
            assert!(
                app.update(|workspace, _| workspace.space_panel.is_none()),
                "Escape did not close the panel after {button} reached its limit"
            );
            app.dispatch(actions::CustomizeSpace);
        }
    }
}
