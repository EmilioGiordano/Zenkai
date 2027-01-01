use super::*;
use crate::interface_scale::rem_px;
use crate::view::dialog_controls::toggled;
use zenkai_i18n::t;

const MENU_ROW_HEIGHT: f32 = 26.0;

// The closed state of a dropdown: a calm field with what it holds and, when it picks from a
// list, the chevron. The keyboard opens it with Enter, Space or Down.
struct Trigger {
    id: (&'static str, usize),
    aria: SharedString,
    shown: SharedString,
    open: bool,
    caret: bool,
}

fn trigger(
    spec: Trigger,
    window: &mut Window,
    cx: &mut Context<GenerateDialog>,
    open_panel: impl Fn(&mut GenerateDialog, &FocusHandle, &mut Window, &mut Context<GenerateDialog>)
    + 'static,
) -> Stateful<Div> {
    let calm = Calm::of(cx);
    let focus = stop_of(spec.id, window, cx);
    let ring = keyboard_focus(&focus, window, cx);
    let opener = focus.clone();
    let press = std::rc::Rc::new(pressing(cx, move |this, window, cx| {
        open_panel(this, &opener, window, cx)
    }));
    let on_down = press.clone();
    pressable(
        field_surface(
            h_flex().id(spec.id),
            &calm,
            if ring {
                FieldMode::KeyboardFocused
            } else {
                FieldMode::Rest
            },
        ),
        &focus,
        move |window, cx| press(window, cx),
    )
    .role(Role::ComboBox)
    .aria_label(spec.aria)
    .aria_value(spec.shown.clone())
    .aria_expanded(spec.open)
    .w_full()
    .h(rem_px(FIELD_HEIGHT))
    .px(rem_px(10.0))
    .gap_2()
    .items_center()
    .justify_between()
    .text_sm()
    .text_color(calm.ink)
    .cursor_pointer()
    .debug_selector(move || format!("{}-{}", spec.id.0, spec.id.1))
    .on_key_down(move |event: &KeyDownEvent, window, cx| {
        if event.keystroke.key.as_str() == "down" {
            on_down(window, cx);
            cx.stop_propagation();
        }
    })
    .child(div().min_w_0().truncate().child(spec.shown))
    .when(spec.caret, |field| {
        field.child(
            Icon::new(IconName::ChevronDown)
                .size_3p5()
                .flex_none()
                .text_color(calm.muted_text),
        )
    })
}

// A row of a dropdown list: the keyboard row gets the list highlight, the chosen one is bold
// and carries a check mark.
fn menu_row(
    id: (&'static str, usize),
    label: &str,
    chosen: bool,
    window: &mut Window,
    cx: &mut Context<GenerateDialog>,
    pick: impl Fn(&mut GenerateDialog, &mut Window, &mut Context<GenerateDialog>) + 'static,
) -> Stateful<Div> {
    let calm = Calm::of(cx);
    let focus = stop_of(id, window, cx);
    let highlighted = keyboard_focus(&focus, window, cx);
    pressable(
        list_option(
            h_flex()
                .id(id)
                .role(Role::ListBoxOption)
                .aria_label(label.to_string())
                .aria_selected(chosen)
                .h(rem_px(MENU_ROW_HEIGHT))
                .px(rem_px(8.0))
                .gap_3()
                .items_center()
                .justify_between()
                .text_sm()
                .cursor_pointer()
                .when(chosen, |row| row.font_weight(FontWeight::SEMIBOLD)),
            highlighted,
            &calm,
        ),
        &focus,
        pressing(cx, pick),
    )
    .debug_selector(move || format!("{}-{}", id.0, id.1))
    .child(label.to_string())
    .child(
        div()
            .w(rem_px(14.0))
            .flex_none()
            .children(chosen.then(|| Icon::new(IconName::Check).size_3p5())),
    )
}

impl GenerateDialog {
    pub(super) fn render_column(
        &self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let calm = Calm::of(cx);
        let warning = cx.theme().warning;
        let column = &self.draft.columns()[index];
        let letter =
            ColIdx::clamped(i64::from(self.draft.layout().first_col().get()) + index as i64)
                .letters();
        let inputs = &self.columns[index];
        let kind_label = KindChoice::of(&column.kind).label();
        let type_open = matches!(self.panel, Some(Panel::Type { column, .. }) if column == index);
        let options_open =
            matches!(&self.panel, Some(Panel::Options(open)) if open.column == index);
        let type_field = trigger(
            Trigger {
                id: ("type", index),
                aria: t!("gen.aria_type", letter = letter).into(),
                shown: kind_label.into(),
                open: type_open,
                caret: true,
            },
            window,
            cx,
            move |this, trigger, _, cx| this.open_type_menu(index, trigger, cx),
        );
        let type_menu = type_open.then(|| self.render_type_menu(index, window, cx));
        let type_cell = v_flex()
            .w(rem_px(220.0))
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(div().flex_1().min_w_0().child(type_field))
                    .when(column.kind_source == KindSource::Detected, |row| {
                        row.child(
                            div()
                                .px_1()
                                .rounded_sm()
                                .text_xs()
                                .bg(calm.secondary_active)
                                .text_color(calm.muted_on_fill())
                                .child(t!("gen.auto")),
                        )
                    }),
            )
            .children(type_menu.map(below_trigger));
        let options_field = trigger(
            Trigger {
                id: ("options", index),
                aria: t!("gen.aria_options", letter = letter).into(),
                shown: ellipsize(&options::summary(&column.kind), SUMMARY_CHARS).into(),
                open: options_open,
                caret: false,
            },
            window,
            cx,
            move |this, trigger, window, cx| this.open_options(index, trigger, window, cx),
        );
        let options_menu = options_open.then(|| self.render_options(index, window, cx));
        let options_cell = v_flex()
            .flex_1()
            .min_w_0()
            .child(options_field)
            .children(options_menu.map(below_trigger));
        let removable = self.draft.is_added(index) && index + 1 == self.draft.columns().len();
        let remove = removable.then(|| {
            let id = ("remove", index);
            let focus = stop_of(id, window, cx);
            press_button(
                id,
                "✕",
                &focus,
                ButtonLook::Square,
                (window, cx),
                pressing(cx, move |this, window, cx| {
                    this.remove_column(index, window, cx)
                }),
            )
            .aria_label(t!("gen.aria_remove", letter = letter))
            .debug_selector(move || format!("{}-{}", id.0, id.1))
        });
        let unique_ring = keyboard_focus(&inputs.unique_focus, window, cx);
        let unique_cell = h_flex()
            .w(rem_px(64.0))
            .gap_1()
            .items_center()
            .child(
                washed_row(
                    div()
                        .id(("unique", index))
                        .track_focus(&inputs.unique_focus)
                        .role(Role::CheckBox)
                        .aria_label(t!("gen.aria_unique", letter = letter))
                        .aria_toggled(toggled(column.unique))
                        .h(rem_px(OPTION_HEIGHT))
                        .px_1p5()
                        .rounded_sm()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer(),
                    unique_ring,
                    &calm,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_unique(index, cx)))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key.as_str() == "space" {
                        this.toggle_unique(index, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(check_box(column.unique, unique_ring, &calm)),
            )
            .children(remove);
        let discard = column.header_changed().then(|| {
            let id = ("discard", index);
            let focus = stop_of(id, window, cx);
            press_button(
                id,
                t!("button.discard"),
                &focus,
                ButtonLook::Compact,
                (window, cx),
                pressing(cx, move |this, window, cx| {
                    this.discard_header(index, window, cx)
                }),
            )
            .aria_label(t!("gen.aria_discard", letter = letter))
            .debug_selector(move || format!("{}-{}", id.0, id.1))
        });
        let header = text_field(
            ("generate-header", index),
            t!("gen.aria_header", letter = letter),
            &inputs.header,
            (FIELD_HEIGHT, FieldState::Editable),
            window,
            cx,
        );
        let blanks = text_field(
            ("generate-blanks", index),
            t!("gen.aria_blanks", letter = letter),
            &inputs.blanks,
            (FIELD_HEIGHT, FieldState::Editable),
            window,
            cx,
        );
        v_flex()
            .p_1()
            .rounded_md()
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        h_flex()
                            .w(rem_px(176.0))
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .w(rem_px(18.0))
                                    .text_sm()
                                    .text_color(calm.muted_text)
                                    .child(letter.clone()),
                            )
                            .child(div().flex_1().min_w_0().child(header)),
                    )
                    .child(type_cell)
                    .child(options_cell)
                    .child(div().w(rem_px(84.0)).child(blanks))
                    .child(unique_cell),
            )
            .children(discard.map(|discard| {
                h_flex()
                    .pl(rem_px(30.0))
                    .gap_2()
                    .items_center()
                    .child(div().size(rem_px(8.0)).rounded_full().bg(warning))
                    .child(
                        div()
                            .text_xs()
                            .text_color(warning)
                            .child(t!("gen.unsaved_header")),
                    )
                    .child(discard)
            }))
            .when_some(self.column_error(index), |row, message| {
                row.child(
                    div()
                        .pl(rem_px(30.0))
                        .text_xs()
                        .text_color(calm.danger_text)
                        .child(format!("⚠ {message}")),
                )
            })
            .into_any_element()
    }

    fn render_type_menu(
        &self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = KindChoice::of(&self.draft.columns()[index].kind);
        let rows: Vec<Stateful<Div>> = KindChoice::ALL
            .into_iter()
            .enumerate()
            .map(|(position, choice)| {
                menu_row(
                    ("kind", position),
                    choice.label(),
                    choice == current,
                    window,
                    cx,
                    move |this, window, cx| this.choose_kind(index, choice, window, cx),
                )
            })
            .collect();
        menu_surface(220.0, cx)
            .gap_0p5()
            .children(rows)
            .into_any_element()
    }

    fn render_options(
        &self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let calm = Calm::of(cx);
        let column = &self.draft.columns()[index];
        let Some(Panel::Options(panel)) = &self.panel else {
            return menu_surface(OPTIONS_WIDTH, cx).into_any_element();
        };
        let groups: Vec<Div> = options::choice_groups(&column.kind)
            .into_iter()
            .enumerate()
            .map(|(group_index, group)| {
                let buttons: Vec<Stateful<Div>> = group
                    .choices
                    .into_iter()
                    .enumerate()
                    .map(|(position, choice)| {
                        let kind = choice.kind;
                        let id = ("choice", group_index * 10 + position);
                        let focus = stop_of(id, window, cx);
                        let press = pressing(cx, move |this, _, cx| {
                            this.set_kind(index, kind.clone(), cx)
                        });
                        choice_button(
                            id,
                            choice.label,
                            choice.selected,
                            &focus,
                            (window, cx),
                            press,
                        )
                    })
                    .collect();
                labelled(
                    group.label,
                    h_flex().flex_wrap().gap_1().children(buttons),
                    cx,
                )
            })
            .collect();
        let sources = matches!(column.kind, ColumnKind::Email { .. }).then(|| {
            v_flex()
                .gap_2()
                .child(self.render_sources(
                    index,
                    NameRole::First,
                    t!("gen.first_name_from"),
                    window,
                    cx,
                ))
                .child(self.render_sources(
                    index,
                    NameRole::Last,
                    t!("gen.last_name_from"),
                    window,
                    cx,
                ))
        });
        let fields = options::fields(&column.kind);
        let inputs: Vec<Div> = fields
            .iter()
            .zip(&panel.inputs)
            .enumerate()
            .map(|(field_index, (field, input))| {
                labelled(
                    field.label,
                    text_field(
                        ("generate-option", field_index),
                        field.label,
                        input,
                        (FIELD_HEIGHT, FieldState::Editable),
                        window,
                        cx,
                    ),
                    cx,
                )
            })
            .collect();
        let accents = matches!(column.kind, ColumnKind::Email { .. }).then(|| {
            let tone = calm.unavailable_tone();
            calm.unavailable(
                unavailable_option_row(
                    div()
                        .id("strip-accents")
                        .role(Role::CheckBox)
                        .aria_label(t!("gen.strip_accents"))
                        .aria_toggled(Toggled::True)
                        .self_start()
                        .min_h(rem_px(OPTION_HEIGHT))
                        .flex()
                        .items_center()
                        .gap(rem_px(OPTION_GAP)),
                )
                .child(check_box(true, false, &tone))
                .child(
                    div()
                        .text_sm()
                        .text_color(tone.ink)
                        .child(t!("gen.strip_accents")),
                ),
            )
        });
        menu_surface(OPTIONS_WIDTH, cx)
            .p_3()
            .gap_3()
            .children(groups)
            .children(sources)
            .children(inputs)
            .children(accents)
            .when_some(column.options_issue.clone(), |surface, issue| {
                surface.child(
                    div()
                        .text_xs()
                        .text_color(calm.danger_text)
                        .child(format!("⚠ {issue}")),
                )
            })
            .into_any_element()
    }

    fn render_sources(
        &self,
        index: usize,
        role: NameRole,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let chosen = self.draft.resolved_source(index, role);
        let role_id = role as usize;
        let none_id = ("source-none", role_id);
        let none_focus = stop_of(none_id, window, cx);
        let none_press = pressing(cx, move |this, _, cx| {
            this.set_source(index, role, Source::NoColumn, cx)
        });
        let none = choice_button(
            none_id,
            t!("gen.none"),
            chosen.is_none(),
            &none_focus,
            (window, cx),
            none_press,
        );
        let candidates: Vec<Stateful<Div>> = self
            .draft
            .source_candidates(index, role)
            .into_iter()
            .map(|candidate| {
                let header = self.draft.columns()[candidate].header.clone();
                let name = if header.is_empty() {
                    t!("gen.no_header").to_string()
                } else {
                    header
                };
                let id = ("source", role_id * 1000 + candidate);
                let focus = stop_of(id, window, cx);
                let press = pressing(cx, move |this, _, cx| {
                    this.set_source(index, role, Source::Column(candidate), cx)
                });
                choice_button(
                    id,
                    &ellipsize(&name, 20),
                    chosen == Some(candidate),
                    &focus,
                    (window, cx),
                    press,
                )
            })
            .collect();
        labelled(
            label,
            h_flex()
                .flex_wrap()
                .gap_1()
                .child(none)
                .children(candidates),
            cx,
        )
    }
}
