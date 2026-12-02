use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::{
    ColumnFormat, Converted, Delimiter, Engine, ImportDateOrder, Qualifier, Spaces, SplitPlan,
};
use zenkai_i18n::t;

use super::Workspace;
use super::goal_seek_dialog::{dialog_panel, scrim};
use super::remove_duplicates_warning::{radio_circle, toggled};
use super::size_dialog::{ButtonLook, dialog_button};
use super::text_columns::{
    Phase, Session, Step, Wizard, absolute, confirm_lines, date_orders, field_text, order_label,
};
use crate::actions::{
    CloseTextToColumns, ConfirmTextToColumns, FocusNextControl, FocusPreviousControl,
    TextToColumnsAdvanced, TextToColumnsAdvancedOk, TextToColumnsBack, TextToColumnsFinish,
    TextToColumnsNext,
};
use crate::contrast::readable;
use crate::dialog_focus;
use crate::focus_ring::focus_ring;
use crate::interface_scale::rem_px;

const TEXT_CONTRAST: f32 = 4.5;
// The step previews and the step 3 column list never render more than this many pieces:
// a hostile row could split into thousands.
const MAX_SHOWN_COLUMNS: usize = 64;

fn muted(theme: &Theme) -> Hsla {
    readable(
        theme.muted_foreground,
        theme.popover,
        theme.foreground,
        TEXT_CONTRAST,
    )
}

fn field_row(
    label: &'static str,
    input: &Entity<InputState>,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let focused = input.focus_handle(cx).is_focused(window);
    h_flex()
        .items_center()
        .gap_2()
        .child(div().flex_none().text_sm().child(label))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h(rem_px(30.0))
                .px(rem_px(8.0))
                .flex()
                .items_center()
                .rounded_md()
                .border_1()
                .border_color(theme.muted_foreground)
                .bg(theme.popover)
                .when(focused, |field| field.shadow(focus_ring(theme)))
                .child(
                    Input::new(input)
                        .px_0()
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .aria_label(label),
                ),
        )
}

fn check_row(
    id: &'static str,
    focus: &FocusHandle,
    checked: bool,
    label: &'static str,
    window: &Window,
    cx: &mut Context<Workspace>,
    action: fn() -> Box<dyn Action>,
) -> Stateful<Div> {
    let theme = cx.theme();
    let focused = focus.is_focused(window);
    div()
        .id(id)
        .track_focus(focus)
        .flex()
        .items_center()
        .gap_2()
        .rounded_sm()
        .text_sm()
        .text_color(theme.foreground)
        .when(focused, |row| row.shadow(focus_ring(theme)))
        .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                window.dispatch_action(action(), cx);
                cx.stop_propagation();
            }
        })
        .child(
            Checkbox::new((id, "box"))
                .checked(checked)
                .tab_stop(false)
                .focus_ring(false)
                .accessibility_label(label),
        )
        .child(label)
}

fn radio_row(
    id: &'static str,
    focus: &FocusHandle,
    selected: bool,
    label: &'static str,
    description: Option<&'static str>,
    window: &Window,
    theme: &Theme,
    cx: &mut Context<Workspace>,
    action: fn() -> Box<dyn Action>,
) -> Stateful<Div> {
    let focused = focus.is_focused(window);
    div()
        .id(id)
        .track_focus(focus)
        .role(Role::RadioButton)
        .aria_toggled(toggled(selected))
        .flex()
        .items_start()
        .gap_2()
        .py(rem_px(3.0))
        .rounded_sm()
        .text_sm()
        .text_color(theme.foreground)
        .when(focused, |row| row.shadow(focus_ring(theme)))
        .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                window.dispatch_action(action(), cx);
                cx.stop_propagation();
            }
        })
        .child(radio_circle(selected, theme))
        .child(
            v_flex()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                .children(description.map(|text| div().text_color(muted(theme)).text_xs().child(text))),
        )
}

impl Workspace {
    pub(super) fn render_text_columns(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Session::Open(wizard) = &self.text_columns else {
            return None;
        };
        let mut root = div().child(self.render_text_wizard(wizard, window, cx));
        if wizard.advanced_open {
            root = root.child(self.render_text_advanced(wizard, window, cx));
        }
        if wizard.phase == Phase::Confirming {
            if let Some(plan) = &wizard.plan {
                root = root.child(self.render_text_confirm(wizard, plan, window, cx));
            }
        }
        Some(root.into_any_element())
    }

    fn render_text_wizard(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let inert = wizard.phase == Phase::Scanning
            || wizard.phase == Phase::Confirming
            || wizard.advanced_open;
        let body: AnyElement = match wizard.step {
            Step::One => self.render_text_step_one(wizard, window, cx),
            Step::Two => self.render_text_step_two(wizard, window, cx),
            Step::Three => self.render_text_step_three(wizard, window, cx),
        };
        let footer = self.render_text_footer(wizard, window, cx);
        let panel = dialog_panel(theme)
            .id("text-columns-dialog")
            .key_context("TextColumnsWizard")
            .track_focus(&wizard.focus)
            .role(Role::Dialog)
            .aria_label(wizard.title())
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_text_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_text_focus(false, window, cx)
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key.as_str() != "enter" {
                    return;
                }
                let Session::Open(wizard) = &this.text_columns else {
                    return;
                };
                if wizard.other.focus_handle(cx).is_focused(window)
                    || wizard.destination_text.focus_handle(cx).is_focused(window)
                {
                    return;
                }
                match wizard.step {
                    Step::One | Step::Two => this.text_next(window, cx),
                    Step::Three => this.text_finish(window, cx),
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(wizard.title()),
            )
            .child(body)
            .child(footer);
        let mut root = div().child(scrim(panel));
        if inert {
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation()),
            );
        }
        root.into_any_element()
    }

    fn cycle_text_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        dialog_focus::cycle(&wizard.focus, wizard.stops(), forward, window, cx);
    }

    fn render_text_footer(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let back_enabled = wizard.step != Step::One;
        let next_dimmed = wizard.step == Step::Three;
        h_flex()
            .items_center()
            .justify_end()
            .gap_2()
            .mt(rem_px(12.0))
            .child(dialog_button(
                ("ttc-cancel", "ttc-cancel-button"),
                t!("button.cancel"),
                &wizard.cancel_focus,
                ButtonLook::Standard,
                (window, theme),
                || Box::new(CloseTextToColumns),
            ))
            .child(
                div()
                    .id("ttc-back-wrap")
                    .when(back_enabled, |wrapper| {
                        wrapper.track_focus(&wizard.back_focus)
                    })
                    .rounded_md()
                    .when(wizard.back_focus.is_focused(window), |wrapper| {
                        wrapper.shadow(focus_ring(theme))
                    })
                    .when(!back_enabled, |wrapper| wrapper.opacity(0.45))
                    .on_click(move |_, window, cx| {
                        window.dispatch_action(Box::new(TextToColumnsBack), cx)
                    })
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        if back_enabled && activates(event) {
                            window.dispatch_action(Box::new(TextToColumnsBack), cx);
                            cx.stop_propagation();
                        }
                    })
                    .child(
                        Button::new("ttc-back-button")
                            .label(t!("ttc.back"))
                            .tab_stop(false)
                            .focus_ring(false),
                    ),
            )
            .child(
                div()
                    .id("ttc-next-wrap")
                    .when(!next_dimmed, |wrapper| {
                        wrapper.track_focus(&wizard.next_focus)
                    })
                    .rounded_md()
                    .when(wizard.next_focus.is_focused(window), |wrapper| {
                        wrapper.shadow(focus_ring(theme))
                    })
                    .when(next_dimmed, |wrapper| wrapper.opacity(0.45))
                    .on_click(move |_, window, cx| {
                        window.dispatch_action(Box::new(TextToColumnsNext), cx)
                    })
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        if !next_dimmed && activates(event) {
                            window.dispatch_action(Box::new(TextToColumnsNext), cx);
                            cx.stop_propagation();
                        }
                    })
                    .child(
                        Button::new("ttc-next-button")
                            .label(t!("ttc.next"))
                            .primary()
                            .tab_stop(false)
                            .focus_ring(false),
                    ),
            )
            .child(dialog_button(
                ("ttc-finish", "ttc-finish-button"),
                t!("ttc.finish"),
                &wizard.finish_focus,
                if wizard.step == Step::Three {
                    ButtonLook::Primary
                } else {
                    ButtonLook::Standard
                },
                (window, theme),
                || Box::new(TextToColumnsFinish),
            ))
            .into_any_element()
    }

    fn render_text_step_one(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        v_flex()
            .gap_2()
            .child(div().text_sm().child(t!("ttc.step1.question")))
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(t!("ttc.step1.original_type")),
            )
            .child(
                div()
                    .role(Role::RadioGroup)
                    .aria_label(t!("ttc.step1.original_type"))
                    .child(radio_row(
                        "ttc-delimited",
                        &wizard.choice_focus,
                        wizard.delimited,
                        t!("ttc.step1.delimited"),
                        Some(t!("ttc.step1.delimited.desc")),
                        window,
                        theme,
                        cx,
                        || Box::new(crate::actions::TextToColumnsDelimited),
                    ))
                    .child(self.render_text_fixed_choice(wizard, window, cx)),
            )
            .child(self.render_text_preview(wizard, false, window, cx))
            .into_any_element()
    }

    fn render_text_fixed_choice(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let focused = wizard.tab_focus.is_focused(window);
        div()
            .id("ttc-fixed")
            .track_focus(&wizard.tab_focus)
            .flex()
            .items_start()
            .gap_2()
            .py(rem_px(3.0))
            .rounded_sm()
            .text_sm()
            .text_color(theme.foreground)
            .when(focused, |row| row.shadow(focus_ring(theme)))
            .on_click(cx.listener(|this, _, window, cx| {
                this.text_toggle_delimited(false, window, cx)
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if activates(event) {
                    this.text_toggle_delimited(false, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(radio_circle(!wizard.delimited, theme))
            .child(
                v_flex()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t!("ttc.step1.fixed")),
                    )
                    .child(
                        div()
                            .text_color(muted(theme))
                            .text_xs()
                            .child(t!("ttc.step1.fixed.desc")),
                    ),
            )
            .into_any_element()
    }

    fn render_text_preview(
        &self,
        wizard: &Wizard,
        sideways: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let label = if !wizard.delimited && wizard.breaks.is_empty() {
            t!("ttc.preview.fixed_no_breaks")
        } else {
            t!("ttc.preview")
        };
        let mut rows = div()
            .flex()
            .flex_col()
            .gap_1()
            .font_family("monospace")
            .text_xs()
            .text_color(theme.foreground);
        for row in wizard.preview.iter() {
            if !row.is_text {
                rows = rows.child(
                    h_flex()
                        .gap_1()
                        .child(div().child(row.text.clone()))
                        .child(
                            div()
                                .text_color(muted(theme))
                                .child(t!("ttc.preview.not_text_kept")),
                        ),
                );
                continue;
            }
            let mut line = h_flex().items_center();
            for (index, piece) in row.pieces.iter().take(MAX_SHOWN_COLUMNS).enumerate() {
                if index > 0 {
                    line = line.child(
                        div()
                            .w(rem_px(1.0))
                            .flex_none()
                            .h_full()
                            .bg(muted(theme)),
                    );
                }
                line = line.child(div().child(piece.clone()));
            }
            if row.pieces.is_empty() {
                line = line.child(div().child(row.text.clone()));
            }
            rows = rows.child(line);
        }
        let has_kept = wizard.preview.iter().any(|row| !row.is_text);
        v_flex()
            .gap_1()
            .mt(rem_px(8.0))
            .p(rem_px(8.0))
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(label.to_string()),
            )
            .child(
                div()
                    .role(Role::Region)
                    .aria_label(t!("ttc.preview"))
                    .child(rows),
            )
            .when(has_kept, |preview| {
                preview.child(
                    div()
                        .text_xs()
                        .text_color(muted(theme))
                        .child(t!("ttc.preview.source_note")),
                )
            })
            .when(sideways, |preview| preview)
            .into_any_element()
    }
}

fn activates(event: &KeyDownEvent) -> bool {
    matches!(event.keystroke.key.as_str(), "enter" | "space")
}

impl Workspace {
    fn render_text_step_two(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if wizard.delimited {
            self.render_text_step_two_delimited(wizard, window, cx)
        } else {
            self.render_text_step_two_fixed(wizard, window, cx)
        }
    }

    fn render_text_step_two_delimited(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        v_flex()
            .gap_2()
            .child(div().text_sm().child(t!("ttc.step2.set_delims")))
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(t!("ttc.delimiters")),
            )
            .child(
                div()
                    .role(Role::Group)
                    .aria_label(t!("ttc.delimiters"))
                    .child(check_row(
                        "ttc-tab",
                        &wizard.tab_focus,
                        wizard.tab,
                        t!("ttc.delim.tab"),
                        window,
                        cx,
                        || Box::new(crate::actions::TextToColumnsTab),
                    ))
                    .child(check_row(
                        "ttc-semicolon",
                        &wizard.semicolon_focus,
                        wizard.semicolon,
                        t!("ttc.delim.semicolon"),
                        window,
                        cx,
                        || Box::new(crate::actions::TextToColumnsSemicolon),
                    ))
                    .child(check_row(
                        "ttc-comma",
                        &wizard.comma_focus,
                        wizard.comma,
                        t!("ttc.delim.comma"),
                        window,
                        cx,
                        || Box::new(crate::actions::TextToColumnsComma),
                    ))
                    .child(check_row(
                        "ttc-space",
                        &wizard.space_focus,
                        wizard.space,
                        t!("ttc.delim.space"),
                        window,
                        cx,
                        || Box::new(crate::actions::TextToColumnsSpace),
                    ))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(check_row(
                                "ttc-other-check",
                                &wizard.other_check_focus,
                                wizard.other_on,
                                t!("ttc.delim.other"),
                                window,
                                cx,
                                || Box::new(crate::actions::TextToColumnsOther),
                            ))
                            .child(field_row(
                                t!("ttc.delim.other"),
                                &wizard.other,
                                window,
                                cx,
                            )),
                    ),
            )
            .child(check_row(
                "ttc-consecutive",
                &wizard.consecutive_focus,
                wizard.consecutive,
                t!("ttc.consecutive"),
                window,
                cx,
                || Box::new(crate::actions::TextToColumnsConsecutive),
            ))
            .child(self.render_text_qualifier(wizard, window, cx))
            .child(self.render_text_preview(wizard, false, window, cx))
            .into_any_element()
    }

    fn render_text_qualifier(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let options = [
            (Qualifier::DoubleQuote, t!("ttc.qualifier.double")),
            (Qualifier::SingleQuote, t!("ttc.qualifier.single")),
            (Qualifier::None, t!("ttc.qualifier.none")),
        ];
        let order = [
            Qualifier::DoubleQuote,
            Qualifier::SingleQuote,
            Qualifier::None,
        ];
        let current = order
            .iter()
            .position(|option| *option == wizard.qualifier)
            .unwrap_or(0);
        let mut list = v_flex()
            .id("ttc-qualifier")
            .key_context("TextColumnsQualifier")
            .track_focus(&wizard.qualifier_focus)
            .role(Role::ListBox)
            .aria_label(t!("ttc.qualifier"))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let at = match event.keystroke.key.as_str() {
                    "up" | "left" => current.checked_sub(1),
                    "down" | "right" => (current + 1 < order.len()).then_some(current + 1),
                    _ => return,
                };
                if let Some(next) = at {
                    this.text_set_qualifier(order[next], cx);
                }
                cx.stop_propagation();
            }));
        for (qualifier, label) in options {
            let selected = wizard.qualifier == qualifier;
            let action: fn() -> Box<dyn Action> = match qualifier {
                Qualifier::DoubleQuote => || Box::new(crate::actions::TextToColumnsQualifierDouble),
                Qualifier::SingleQuote => || Box::new(crate::actions::TextToColumnsQualifierSingle),
                Qualifier::None => || Box::new(crate::actions::TextToColumnsQualifierNone),
            };
            list = list.child(
                div()
                    .id(match qualifier {
                        Qualifier::DoubleQuote => "ttc-qual-double",
                        Qualifier::SingleQuote => "ttc-qual-single",
                        Qualifier::None => "ttc-qual-none",
                    })
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(rem_px(8.0))
                    .rounded_sm()
                    .text_sm()
                    .role(Role::ListBoxOption)
                    .aria_selected(selected)
                    .when(
                        selected && wizard.qualifier_focus.is_focused(window),
                        |row| row.shadow(focus_ring(theme)),
                    )
                    .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
                    .child(radio_circle(selected, theme))
                    .child(label),
            );
        }
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(t!("ttc.qualifier")),
            )
            .child(list)
            .into_any_element()
    }

    fn render_text_step_two_fixed(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .gap_2()
            .child(div().text_sm().child(t!("ttc.step2.set_widths")))
            .child(self.render_text_ruler(wizard, window, cx))
            .child(self.render_text_preview(wizard, false, window, cx))
            .into_any_element()
    }

    fn render_text_ruler(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let longest = wizard
            .preview
            .iter()
            .filter(|row| row.is_text)
            .map(|row| row.text.chars().count())
            .max()
            .unwrap_or(0)
            .min(64);
        let line: String = wizard
            .preview
            .iter()
            .filter(|row| row.is_text)
            .map(|row| row.text.chars().count())
            .max()
            .and_then(|_| {
                wizard
                    .preview
                    .iter()
                    .filter(|row| row.is_text)
                    .find(|row| row.text.chars().count() >= longest)
                    .map(|row| row.text.clone())
            })
            .unwrap_or_default();
        let chars: Vec<char> = line.chars().take(longest).collect();
        let mut ruler = h_flex()
            .id("ttc-ruler")
            .key_context("TextColumnsRuler")
            .track_focus(&wizard.ruler_focus)
            .role(Role::Group)
            .aria_label(t!("ttc.step2.ruler_help"))
            .font_family("monospace")
            .text_xs()
            .pb(rem_px(2.0))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "left" => this.text_ruler_move(-1, cx),
                    "right" => this.text_ruler_move(1, cx),
                    "insert" | " " => this.text_ruler_insert(cx),
                    "delete" | "backspace" => this.text_ruler_remove(cx),
                    _ => return,
                }
                cx.stop_propagation();
            }));
        for (index, c) in chars.iter().enumerate() {
            let at = index as u32;
            let is_break = wizard.breaks.contains(&at);
            let selected = wizard.selected_break == Some(at);
            ruler = ruler.child(
                div()
                    .id(("ttc-break", index))
                    .flex()
                    .flex_col()
                    .items_center()
                    .w(rem_px(14.0))
                    .flex_none()
                    .rounded_sm()
                    .when(
                        wizard.caret == index && wizard.ruler_focus.is_focused(window),
                        |cell| cell.shadow(focus_ring(theme)),
                    )
                    .when(is_break, |cell| {
                        cell.child(
                            div()
                                .w(rem_px(2.0))
                                .h(rem_px(14.0))
                                .bg(if selected {
                                    theme.primary
                                } else {
                                    muted(theme)
                                }),
                        )
                    })
                    .child(
                        div()
                            .text_color(muted(theme))
                            .child(c.to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.text_ruler_click(index, cx)
                    })),
            );
        }
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(t!("ttc.step2.ruler_help")),
            )
            .child(ruler)
            .into_any_element()
    }

    fn render_text_step_three(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        v_flex()
            .gap_2()
            .child(div().text_sm().child(t!("ttc.step3.select")))
            .child(self.render_text_columns_list(wizard, window, cx))
            .child(self.render_text_format_group(wizard, window, cx))
            .child(self.render_text_destination(wizard, window, cx))
            .when(wizard.extra_columns(), |step| {
                step.child(
                    div()
                        .text_xs()
                        .text_color(muted(theme))
                        .child(t!("ttc.format.extra_columns")),
                )
            })
            .into_any_element()
    }

    fn render_text_columns_list(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let widest = wizard.widest().max(1).min(MAX_SHOWN_COLUMNS);
        let mut list = v_flex()
            .id("ttc-columns")
            .key_context("TextColumnsColumns")
            .track_focus(&wizard.columns_focus)
            .role(Role::ListBox)
            .aria_label(t!("ttc.step3.columns_name"))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "left" | "up" => this.text_step_column(-1, cx),
                    "right" | "down" => this.text_step_column(1, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }));
        for piece in 0..widest {
            let selected = wizard.selected_column == piece;
            let format = wizard.format(piece);
            let header: AnyElement = match format {
                ColumnFormat::General => div().child(t!("ttc.preview.header.general")).into_any_element(),
                ColumnFormat::Text => div().child(t!("ttc.preview.header.text")).into_any_element(),
                ColumnFormat::Date(order) => div()
                    .child(t!("ttc.preview.header.date", order = order_label(order)))
                    .into_any_element(),
                ColumnFormat::Skip => div().child(t!("ttc.preview.header.skip")).into_any_element(),
            };
            let dimmed = format == ColumnFormat::Skip;
            let mut values = h_flex().gap_2();
            for row in wizard.preview.iter() {
                let piece_text = row.pieces.get(piece).map(String::as_str).unwrap_or("");
                let stays_text = match wizard.format(piece) {
                    ColumnFormat::Date(order) => matches!(
                        zenkai_engine::convert(
                            piece_text,
                            ColumnFormat::Date(order),
                            wizard.marks,
                            Spaces::Kept
                        ),
                        Some(Converted::Text(_))
                    ),
                    _ => false,
                };
                let mut cell = div().child(piece_text.to_string());
                if stays_text {
                    cell = cell.child(
                        div()
                            .text_color(muted(theme))
                            .child(t!("ttc.preview.stays_text")),
                    );
                }
                values = values.child(h_flex().gap_1().child(cell));
            }
            let focused = selected && wizard.columns_focus.is_focused(window);
            list = list.child(
                div()
                    .id(("ttc-column", piece))
                    .p(rem_px(4.0))
                    .rounded_sm()
                    .border_1()
                    .border_color(theme.border)
                    .role(Role::ListBoxOption)
                    .aria_selected(selected)
                    .when(selected, |row| row.aria_active_descendant())
                    .when(focused, |row| row.shadow(focus_ring(theme)))
                    .when(dimmed, |row| row.opacity(0.6))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.text_select_column(piece, cx)
                    }))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted(theme))
                            .child(header),
                    )
                    .child(values),
            );
        }
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(t!("ttc.step3.columns_name")),
            )
            .child(list)
            .when(wizard.all_skipped, |columns| {
                columns.child(
                    div()
                        .text_sm()
                        .text_color(readable(
                            theme.danger,
                            theme.popover,
                            theme.foreground,
                            TEXT_CONTRAST,
                        ))
                        .role(Role::Alert)
                        .child(t!("ttc.format.all_skipped")),
                )
            })
            .into_any_element()
    }

    fn render_text_format_group(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let selected = wizard.selected_format();
        let order = wizard.order(wizard.selected_column);
        let date_enabled = selected == ColumnFormat::Date(order);
        let formats = [
            ColumnFormat::General,
            ColumnFormat::Text,
            ColumnFormat::Date(order),
            ColumnFormat::Skip,
        ];
        let current = formats
            .iter()
            .position(|format| *format == selected)
            .unwrap_or(0);
        let mut group = v_flex()
            .id("ttc-format")
            .key_context("TextColumnsFormat")
            .track_focus(&wizard.format_focus)
            .role(Role::RadioGroup)
            .aria_label(t!("ttc.format"))
            .gap_1()
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let at = match event.keystroke.key.as_str() {
                    "up" | "left" => current.checked_sub(1),
                    "down" | "right" => (current + 1 < formats.len()).then_some(current + 1),
                    _ => return,
                };
                if let Some(next) = at {
                    this.text_set_format(formats[next], cx);
                }
                cx.stop_propagation();
            }));
        for (format, label, action) in [
            (
                ColumnFormat::General,
                t!("ttc.format.general"),
                crate::actions::TextToColumnsFormatGeneral as fn() -> Box<dyn Action>,
            ),
            (
                ColumnFormat::Text,
                t!("ttc.format.text"),
                crate::actions::TextToColumnsFormatText as fn() -> Box<dyn Action>,
            ),
            (
                ColumnFormat::Date(order),
                t!("ttc.format.date"),
                crate::actions::TextToColumnsFormatDate as fn() -> Box<dyn Action>,
            ),
            (
                ColumnFormat::Skip,
                t!("ttc.format.skip"),
                crate::actions::TextToColumnsFormatSkip as fn() -> Box<dyn Action>,
            ),
        ] {
            let is_selected = selected == format;
            group = group.child(
                div()
                    .id(match format {
                        ColumnFormat::General => "ttc-format-general",
                        ColumnFormat::Text => "ttc-format-text",
                        ColumnFormat::Date(_) => "ttc-format-date",
                        ColumnFormat::Skip => "ttc-format-skip",
                    })
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_sm()
                    .text_sm()
                    .role(Role::RadioButton)
                    .aria_toggled(toggled(is_selected))
                    .on_click({
                        let action = action;
                        move |_, window, cx| window.dispatch_action(action(), cx)
                    })
                    .child(radio_circle(is_selected, theme))
                    .child(label),
            );
        }
        let mut date_row = h_flex().items_center().gap_2();
        let mut order_list = v_flex()
            .id("ttc-date-order")
            .role(Role::ListBox)
            .aria_label(t!("ttc.format.date_order.name"));
        for candidate in date_orders().iter() {
            let is_selected = *candidate == order;
            order_list = order_list.child(
                div()
                    .id(match candidate {
                        ImportDateOrder::Mdy => "ttc-order-mdy",
                        ImportDateOrder::Dmy => "ttc-order-dmy",
                        ImportDateOrder::Ymd => "ttc-order-ymd",
                        ImportDateOrder::Myd => "ttc-order-myd",
                        ImportDateOrder::Dym => "ttc-order-dym",
                        ImportDateOrder::Ydm => "ttc-order-ydm",
                    })
                    .px(rem_px(8.0))
                    .rounded_sm()
                    .text_sm()
                    .role(Role::ListBoxOption)
                    .aria_selected(is_selected)
                    .when(is_selected, |row| row.aria_active_descendant())
                    .when(!date_enabled, |row| row.opacity(0.45))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let order = *candidate;
                        this.text_set_order(order, cx)
                    }))
                    .child(order_label(*candidate).to_string()),
            );
        }
        if date_enabled {
            date_row = date_row.child(
                div()
                    .id("ttc-date-order-wrap")
                    .track_focus(&wizard.date_order_focus)
                    .rounded_sm()
                    .when(wizard.date_order_focus.is_focused(window), |wrapper| {
                        wrapper.shadow(focus_ring(theme))
                    })
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        match event.keystroke.key.as_str() {
                            "up" | "left" => {
                                this.text_step_order(-1, cx);
                            }
                            "down" | "right" => {
                                this.text_step_order(1, cx);
                            }
                            _ => return,
                        }
                        cx.stop_propagation();
                    }))
                    .child(order_list),
            );
        } else {
            date_row = date_row.child(order_list);
        }
        let examples = wizard.general_examples();
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(t!("ttc.format")),
            )
            .child(group)
            .child(date_row)
            .when(selected == ColumnFormat::General && !examples.is_empty(), |formats| {
                formats.child(
                    div()
                        .text_xs()
                        .text_color(muted(theme))
                        .child(
                            t!("ttc.format.general_note", examples = examples.join(", "))
                                .to_string(),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_text_destination(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        v_flex()
            .gap_1()
            .child(field_row(
                t!("ttc.destination"),
                &wizard.destination_text,
                window,
                cx,
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(t!("ttc.dest.default")),
            )
            .when(wizard.destination_error.is_some(), |destination| {
                destination.child(
                    div()
                        .text_sm()
                        .text_color(readable(
                            theme.danger,
                            theme.popover,
                            theme.foreground,
                            TEXT_CONTRAST,
                        ))
                        .role(Role::Alert)
                        .child(
                            wizard
                                .destination_error
                                .clone()
                                .unwrap_or_default(),
                        ),
                )
            })
            .when(wizard.destination_error.is_none(), |destination| {
                destination.child(self.render_text_dest_valid(wizard, cx))
            })
            .child(dialog_button(
                ("ttc-advanced", "ttc-advanced-button"),
                t!("ttc.advanced"),
                &wizard.advanced_focus,
                ButtonLook::Standard,
                (window, theme),
                || Box::new(TextToColumnsAdvanced),
            ))
            .into_any_element()
    }

    fn render_text_dest_valid(
        &self,
        wizard: &Wizard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = field_text(&wizard.destination_text, cx);
        let valid = self
            .documents
            .active()
            .and_then(|document| document.workbook())
            .and_then(|workbook| {
                let sheet = self.documents.active()?.sheet;
                let pos = workbook
                    .text_to_columns_destination(sheet, text.trim())
                    .ok()?;
                Some(absolute(pos))
            });
        match valid {
            Some(dest) => div()
                .text_xs()
                .text_color(muted(cx.theme()))
                .child(t!("ttc.dest.valid", dest = dest))
                .into_any_element(),
            None => div().into_any_element(),
        }
    }

    fn render_text_advanced(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let panel = dialog_panel(theme)
            .id("text-columns-advanced")
            .key_context("TextColumnsAdvanced")
            .track_focus(&wizard.focus)
            .role(Role::Dialog)
            .aria_label(t!("ttc.adv.title"))
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_text_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_text_focus(false, window, cx)
            }))
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(t!("ttc.adv.title")),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(t!("ttc.adv.separators")),
            )
            .child(field_row(
                t!("ttc.adv.decimal"),
                &wizard.decimal_text,
                window,
                cx,
            ))
            .child(field_row(
                t!("ttc.adv.thousands"),
                &wizard.thousands_text,
                window,
                cx,
            ))
            .child(check_row(
                "ttc-trailing",
                &wizard.trailing_focus,
                wizard.trailing_minus,
                t!("ttc.adv.trailing"),
                window,
                cx,
                || Box::new(crate::actions::TextToColumnsTrailing),
            ))
            .when(wizard.advanced_error.is_some(), |advanced| {
                advanced.child(
                    div()
                        .text_sm()
                        .text_color(readable(
                            theme.danger,
                            theme.popover,
                            theme.foreground,
                            TEXT_CONTRAST,
                        ))
                        .role(Role::Alert)
                        .child(wizard.advanced_error.clone().unwrap_or_default()),
                )
            })
            .child(
                h_flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .mt(rem_px(12.0))
                    .child(dialog_button(
                        ("ttc-adv-cancel", "ttc-adv-cancel-button"),
                        t!("button.cancel"),
                        &wizard.advanced_cancel_focus,
                        ButtonLook::Standard,
                        (window, theme),
                        || Box::new(CloseTextToColumns),
                    ))
                    .child(dialog_button(
                        ("ttc-adv-ok", "ttc-adv-ok-button"),
                        t!("button.ok"),
                        &wizard.advanced_ok_focus,
                        ButtonLook::Primary,
                        (window, theme),
                        || Box::new(TextToColumnsAdvancedOk),
                    )),
            );
        scrim(panel).into_any_element()
    }

    fn render_text_confirm(
        &self,
        wizard: &Wizard,
        plan: &SplitPlan,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let mut lines = v_flex().gap_1().text_sm();
        for line in confirm_lines(plan) {
            lines = lines.child(div().child(line));
        }
        let panel = dialog_panel(theme)
            .id("text-columns-confirm")
            .key_context("TextColumnsConfirm")
            .track_focus(&wizard.focus)
            .role(Role::AlertDialog)
            .aria_label(t!("ttc.replace.title"))
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_text_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_text_focus(false, window, cx)
            }))
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(t!("ttc.replace.title")),
            )
            .child(lines)
            .child(
                h_flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .mt(rem_px(12.0))
                    .child(dialog_button(
                        ("ttc-confirm-cancel", "ttc-confirm-cancel-button"),
                        t!("button.cancel"),
                        &wizard.confirm_cancel_focus,
                        ButtonLook::Standard,
                        (window, theme),
                        || Box::new(CloseTextToColumns),
                    ))
                    .child(dialog_button(
                        ("ttc-confirm-ok", "ttc-confirm-ok-button"),
                        t!("button.ok"),
                        &wizard.confirm_ok_focus,
                        ButtonLook::Primary,
                        (window, theme),
                        || Box::new(ConfirmTextToColumns),
                    )),
            );
        scrim(panel).into_any_element()
    }
}
