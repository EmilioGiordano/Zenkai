use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::draw::{Look, draw_block};
use super::links::{MAX_LINKS, NoteLink, Target};
use super::plan::{Body, Line, SectionPlan};
use super::{CONTEXT, NotesEvent, NotesView};
use crate::actions::{CheckForUpdates, UpdateNow};
use crate::calm::{Calm, Rule};
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;
use crate::markdown_pane::READING_WIDTH;
use crate::updates::{RELEASES_PAGE, Version};
use crate::view::dialog_button::{
    ButtonLook, bar_button, in_place, press_button, pressable, pressing, shortcut_button, stop_of,
    with_shortcut_tip,
};

const TITLE_SIZE: f32 = 20.0;
const VERSION_SIZE: f32 = 15.0;
const SECTION_GAP: f32 = 16.0;
const LINK_PADDING: f32 = 4.0;

impl NotesView {
    fn render_banner(
        &self,
        version: Version,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let calm = Calm::of(cx);
        let github_focus = stop_of("whats-new-github", window, cx);
        let open = pressing(cx, |_, _, cx| {
            cx.emit(NotesEvent::OpenLink(RELEASES_PAGE.to_owned()))
        });
        let github = in_place(press_button(
            "whats-new-github",
            t!("whats_new.view_on_github"),
            &github_focus,
            ButtonLook::Compact,
            (&*window, &*cx),
            open,
        ));
        let update = shortcut_button(
            "whats-new-update",
            t!("update.now"),
            ButtonLook::CompactPrimaryOnWash,
            window,
            cx,
            || Box::new(UpdateNow),
        );
        calm.band(h_flex(), Rule::Bottom)
            .w_full()
            .px_4()
            .py_2()
            .gap_4()
            .items_center()
            .justify_between()
            .child(div().min_w_0().child(t!(
                "update.available",
                version = version,
                installed = env!("CARGO_PKG_VERSION")
            )))
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .items_center()
                    .child(github)
                    .child(update),
            )
    }

    fn render_line(&self, line: Line, cx: &mut Context<Self>) -> impl IntoElement {
        let calm = Calm::of(cx);
        let (mark, text) = match line {
            Line::Checking => (None, t!("whats_new.checking")),
            Line::CheckFailed => (Some("\u{26a0}"), t!("whats_new.check_failed")),
            Line::UpToDate => (None, t!("whats_new.up_to_date")),
        };
        h_flex()
            .gap_2()
            .items_start()
            .text_color(calm.muted_text)
            .children(mark.map(|mark| div().flex_none().text_color(calm.ink).child(mark)))
            .child(div().min_w_0().child(text))
    }

    fn render_message(
        &self,
        text: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let muted = Calm::of(cx).muted_text;
        let check = with_shortcut_tip(
            bar_button(
                "whats-new-check",
                t!("settings.update.check_button"),
                ButtonLook::Standard,
                window,
                cx,
                || Box::new(CheckForUpdates),
            ),
            t!("palette.check_for_updates"),
            &CheckForUpdates,
            cx,
        );
        v_flex()
            .gap_3()
            .items_center()
            .py_8()
            .child(div().text_color(muted).child(text))
            .child(check)
    }

    fn render_section(
        &self,
        index: usize,
        section: &SectionPlan,
        texts: &[SharedString],
        look: &Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let factor = self.zoom.factor();
        let calm = Calm::of(cx);
        let muted = calm.muted_text;
        let text = match &section.blocks {
            Some(blocks) => v_flex()
                .debug_selector(|| format!("whats-new-text-{index}"))
                .gap_1p5()
                .children(
                    blocks
                        .iter()
                        .zip(texts)
                        .map(|(block, text)| draw_block(block, text, look)),
                )
                .into_any_element(),
            None => div()
                .text_color(muted)
                .child(t!("whats_new.not_shown"))
                .into_any_element(),
        };
        v_flex()
            .gap_2()
            .when(index > 0, |section| {
                section
                    .border_t_1()
                    .border_color(calm.hairline)
                    .pt(rem_px(SECTION_GAP))
            })
            .child(
                h_flex()
                    .gap_2()
                    .items_baseline()
                    .child(
                        div()
                            .text_size(rem_px(VERSION_SIZE * factor))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(section.version.to_string()),
                    )
                    .children(section.published.map(|day| {
                        div()
                            .text_size(rem_px(VERSION_SIZE * factor))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(muted)
                            .child(day.to_string())
                    })),
            )
            .child(text)
            .child(self.render_links(index, section, window, cx))
    }

    // Every link of a version as an underlined link, so each one has a Tab stop and a focus ring.
    fn render_links(
        &self,
        index: usize,
        section: &SectionPlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let links: Vec<Stateful<Div>> = section
            .links
            .iter()
            .enumerate()
            .map(|(position, link)| {
                let address = link.url.clone();
                let open = pressing(cx, move |_, _, cx| {
                    cx.emit(NotesEvent::OpenLink(address.clone()))
                });
                link_button(
                    ("whats-new-link", index * MAX_LINKS + position),
                    label_of(link),
                    window,
                    cx,
                    open,
                )
            })
            .collect();
        h_flex()
            .id(("whats-new-links", index))
            .aria_label(t!("whats_new.links", version = section.version))
            .flex_wrap()
            .gap_x_2()
            .children(links)
    }

    fn render_older(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = Calm::of(cx).muted_text;
        let open = pressing(cx, |_, _, cx| {
            cx.emit(NotesEvent::OpenLink(RELEASES_PAGE.to_owned()))
        });
        let all = link_button(
            "whats-new-all",
            t!("whats_new.all_releases"),
            window,
            cx,
            open,
        );
        v_flex()
            .gap_1()
            .child(div().text_color(muted).child(t!("whats_new.older")))
            .child(h_flex().child(all))
    }
}

// An underlined link on the pane's own fill, so the ring that frames it on the keyboard has
// the pane around it and not the page behind.
fn link_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut Context<NotesView>,
    activate: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id: ElementId = id.into();
    let selector = id.clone();
    let focus = stop_of(id.clone(), window, cx);
    let calm = Calm::of(cx);
    let label: SharedString = label.into();
    let link = div()
        .id(id)
        .role(Role::Link)
        .aria_label(label.clone())
        .px(rem_px(LINK_PADDING))
        .rounded_sm()
        .border_1()
        .border_color(transparent_black())
        .bg(cx.theme().background)
        .text_color(calm.ink)
        .underline()
        .cursor_pointer()
        .child(label);
    let link = if keyboard_focus(&focus, window, cx) {
        link.border_color(calm.keyboard_border())
            .shadow(calm.flush_focus())
    } else {
        link
    };
    in_place(pressable(link, &focus, activate)).debug_selector(move || selector.to_string())
}

fn label_of(link: &NoteLink) -> String {
    match &link.target {
        Target::Release(version) => t!("whats_new.link.release", version = version),
        Target::Issue(number) => t!("whats_new.link.issue", number = number),
        Target::Pull(number) => t!("whats_new.link.pull", number = number),
        Target::Other => link.text.clone(),
    }
}

impl Render for NotesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let background = cx.theme().background;
        let calm = Calm::of(cx);
        let ring = keyboard_focus(&self.focus, window, cx);
        let factor = self.zoom.factor();
        let look = Look::new(window, cx, factor);
        let mut banner = None;
        let mut column = v_flex()
            .w_full()
            .max_w(rem_px(READING_WIDTH * factor))
            .mx_auto()
            .debug_selector(|| "whats-new-column".to_string())
            .px_6()
            .py_5()
            .gap_4()
            .child(
                div()
                    .text_size(rem_px(TITLE_SIZE * factor))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t!("whats_new.name")),
            );
        if let Some(shown) = &self.shown {
            banner = shown
                .plan
                .banner
                .map(|version| self.render_banner(version, window, cx).into_any_element());
            if let Some(line) = shown.plan.line {
                column = column.child(self.render_line(line, cx));
            }
            match &shown.plan.body {
                Body::Sections {
                    sections,
                    older_exist,
                } => {
                    for (index, section) in sections.iter().enumerate() {
                        let texts = shown.texts.get(index).map_or(&[][..], Vec::as_slice);
                        column = column
                            .child(self.render_section(index, section, texts, &look, window, cx));
                    }
                    if *older_exist {
                        column = column.child(self.render_older(window, cx));
                    }
                }
                Body::UpToDate => {
                    column =
                        column.child(self.render_message(t!("whats_new.up_to_date"), window, cx));
                }
                Body::NoNotes => {
                    column =
                        column.child(self.render_message(t!("whats_new.no_notes"), window, cx));
                }
                Body::Nothing => {}
            }
        }
        v_flex()
            .id("whats-new")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, _, cx| this.scroll_by_key(event, cx)))
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(background)
            .children(banner)
            .child(
                div()
                    .id("whats-new-scroll")
                    .debug_selector(|| "whats-new-scroll".to_string())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .when(ring, |scroll| scroll.shadow(calm.inset_focus()))
                    .child(column),
            )
    }
}
