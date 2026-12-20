use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_button::{ButtonLook, bar_button, shortcut_button, with_shortcut_tip};
use super::notices::{Expiry, Notice, Severity, WARNING_LIFETIME};
use crate::actions::{CopyNotice, DismissNotice, ShowMessages, ShowWhatsNew, UpdateNow};
use crate::calm::Calm;
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;

const CARD_WIDTH: f32 = 420.0;
pub(super) const STATUS_BAR_HEIGHT: f32 = 26.0;
pub(super) const EDGE_GAP: f32 = 12.0;
const LONG_TEXT_CHARS: usize = 200;
const LONG_TEXT_LINES: usize = 4;
const CARD_PADDING: f32 = 16.0;
const CARD_GAP: f32 = 10.0;
const CARD_RADIUS: f32 = 10.0;

struct CardText {
    shown: String,
    clamped: bool,
}

// The card never scrolls or cuts a line at its edge: a long message is clamped at a word
// boundary with an ellipsis, and "Show all" opens the full text.
fn clamp_text(text: &str) -> CardText {
    let mut shown = String::new();
    let mut chars = 0;
    let mut clamped = false;
    for (index, line) in text.lines().enumerate() {
        if index == LONG_TEXT_LINES {
            clamped = true;
            break;
        }
        if index > 0 {
            shown.push('\n');
            chars += 1;
        }
        let room = LONG_TEXT_CHARS - chars;
        if line.chars().count() <= room {
            chars += line.chars().count();
            shown.push_str(line);
            continue;
        }
        let end = line
            .char_indices()
            .nth(room)
            .map_or(line.len(), |(end, _)| end);
        let cut = &line[..end];
        let kept = if line[end..].starts_with(char::is_whitespace) {
            cut
        } else {
            cut.rfind(char::is_whitespace)
                .map_or(cut, |space| &cut[..space])
        };
        shown.push_str(kept.trim_end());
        clamped = true;
        break;
    }
    if clamped {
        shown.push('\u{2026}');
    }
    CardText { shown, clamped }
}

fn needs_show_all(notice: &Notice) -> bool {
    notice.detail().is_some() || clamp_text(&notice.text).clamped
}

pub(super) fn severity_title(severity: Severity) -> SharedString {
    match severity {
        Severity::Info => t!("notice.title.info").into(),
        Severity::Warning => t!("notice.title.warning").into(),
        Severity::Error => t!("notice.title.error").into(),
    }
}

// The triangle, the circle and the info mark tell the severities apart; only the error is
// coloured.
pub(super) fn severity_icon(severity: Severity, calm: &Calm) -> (IconName, Hsla) {
    match severity {
        Severity::Info => (IconName::Info, calm.muted_text),
        Severity::Warning => (IconName::TriangleAlert, calm.ink),
        Severity::Error => (IconName::CircleX, calm.danger_text),
    }
}

impl Workspace {
    pub(super) fn expire_warning_later(
        &mut self,
        severity: Severity,
        id: u64,
        cx: &mut Context<Self>,
    ) {
        if severity != Severity::Warning {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(WARNING_LIFETIME).await;
                let expiry = this.update(cx, |this, cx| {
                    let held = this.notice_hovered || this.notice_focused.get();
                    let expiry = this.notices.expire_warning(id, held);
                    if expiry == Expiry::Closed {
                        this.notice_hovered = false;
                        this.announce_shown_update(cx);
                        cx.notify();
                    }
                    expiry
                });
                if !matches!(expiry, Ok(Expiry::Held)) {
                    return;
                }
            }
        })
        .detach();
    }

    pub(super) fn dismiss_notice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.handle_format_painter_esc(cx) {
            return;
        }
        if self.notices.card().is_none() || self.messages.is_some() {
            cx.propagate();
            return;
        }
        let focused = self.notice_focus.contains_focused(window, cx);
        self.notices.dismiss_card();
        self.announce_shown_update(cx);
        self.notice_hovered = false;
        if focused {
            window.focus(&self.grid.focus_handle(cx), cx);
        }
        cx.notify();
    }

    pub(super) fn copy_notice(&mut self, cx: &mut Context<Self>) {
        if self.messages.is_some() {
            self.copy_selected_message(cx);
            return;
        }
        if let Some(card) = self.notices.card() {
            cx.write_to_clipboard(ClipboardItem::new_string(card.copy_text()));
        }
    }

    pub(super) fn focus_notice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.notices.card().is_some() {
            window.focus(&self.notice_focus, cx);
        }
    }

    pub(super) fn render_notice_card(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let notice = self.notices.card()?;
        if self.messages.is_some() {
            return None;
        }
        self.notice_focused
            .set(self.notice_focus.contains_focused(window, cx));
        let calm = Calm::of(cx);
        let (icon, color) = severity_icon(notice.severity, &calm);
        let icon = Icon::new(icon).text_color(color);
        let update_available = notice.is_update_available();
        let title = if update_available {
            SharedString::from(t!("update.title"))
        } else {
            severity_title(notice.severity)
        };
        #[cfg(windows)]
        let (title, icon) =
            super::update_cards::download_heading(notice.kind, &calm, cx).unwrap_or((title, icon));
        #[cfg(windows)]
        let download_parts = super::update_cards::download_parts(notice.kind, window, cx);
        #[cfg(not(windows))]
        let download_parts: Vec<AnyElement> = Vec::new();
        let ring = keyboard_focus(&self.notice_focus, window, cx);
        let copy = shortcut_button(
            "notice-copy",
            t!("notice.copy"),
            ButtonLook::Compact,
            window,
            cx,
            || Box::new(CopyNotice),
        );
        let close = with_shortcut_tip(
            bar_button(
                "notice-close",
                "✕",
                ButtonLook::Square,
                window,
                cx,
                || Box::new(DismissNotice),
            )
            .aria_label(t!("notice.close")),
            t!("notice.close"),
            &DismissNotice,
            cx,
        );
        let show_all = needs_show_all(notice).then(|| {
            shortcut_button(
                "notice-show-all",
                t!("notice.show_all"),
                ButtonLook::Compact,
                window,
                cx,
                || Box::new(ShowMessages),
            )
        });
        let update_buttons = update_available.then(|| {
            let whats_new = shortcut_button(
                "update-whats-new",
                t!("whats_new.name"),
                ButtonLook::Compact,
                window,
                cx,
                || Box::new(ShowWhatsNew),
            );
            let later = shortcut_button(
                "update-later",
                t!("update.later"),
                ButtonLook::Compact,
                window,
                cx,
                || Box::new(DismissNotice),
            );
            let now = shortcut_button(
                "update-now",
                t!("update.now"),
                ButtonLook::CompactPrimary,
                window,
                cx,
                || Box::new(UpdateNow),
            );
            h_flex()
                .justify_end()
                .gap_2()
                .child(whats_new)
                .child(later)
                .child(now)
        });
        let card = calm
            .float(v_flex().id("notice-card"), CARD_RADIUS)
            .occlude()
            .p(rem_px(CARD_PADDING))
            .gap(rem_px(CARD_GAP))
            .when(ring, |card| {
                card.border_color(calm.keyboard_border())
                    .shadow([calm.lift(), calm.flush_focus()].concat())
            });
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(rem_px(STATUS_BAR_HEIGHT + EDGE_GAP))
                .px(rem_px(EDGE_GAP))
                .flex()
                .justify_end()
                .child(
                    card.key_context("NoticeCard")
                        .track_focus(&self.notice_focus)
                        .on_hover(cx.listener(|this, hovered: &bool, _, _| {
                            this.notice_hovered = *hovered;
                        }))
                        .role(Role::Alert)
                        .aria_label(format!("{title}: {}", notice.text))
                        .w_full()
                        .max_w(rem_px(CARD_WIDTH))
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(icon)
                                .child(
                                    div()
                                        .flex_1()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(title),
                                )
                                .child(copy)
                                .child(close),
                        )
                        .child(
                            div()
                                .id("notice-card-text")
                                .text_sm()
                                .child(clamp_text(&notice.text).shown),
                        )
                        .children(show_all.map(|button| h_flex().justify_end().child(button)))
                        .children(update_buttons)
                        .children(download_parts),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::assets::IconNamed;
    use gpui_kit::component::Theme;

    use super::super::notices::{Lifetime, Notices, Severity};
    use super::{clamp_text, needs_show_all, severity_icon};
    use crate::calm::Calm;

    fn needs(text: &str, detail: Option<&str>) -> bool {
        let mut notices = Notices::default();
        notices.post(
            Severity::Error,
            text.to_string().into(),
            detail.map(|detail| detail.to_string().into()),
            Lifetime::UntilReplaced,
            "12:00:00".into(),
        );
        notices.card().is_some_and(needs_show_all)
    }

    #[test]
    fn a_short_message_without_detail_needs_no_button() {
        assert!(!needs("Could not save a.xlsx.", None));
    }

    #[test]
    fn a_long_or_tall_message_or_one_with_detail_offers_show_all() {
        assert!(needs(&"x".repeat(201), None));
        assert!(needs(
            "a
b
c
d
e",
            None
        ));
        assert!(needs("Short.", Some("data and path")));
    }

    #[test]
    fn a_short_text_is_shown_whole() {
        let text = clamp_text("Could not open a.xlsx: bad.\nSecond line.");
        assert_eq!(text.shown, "Could not open a.xlsx: bad.\nSecond line.");
        assert!(!text.clamped);
    }

    #[test]
    fn a_long_text_ends_at_a_word_with_an_ellipsis() {
        let text = clamp_text(&"word ".repeat(60));
        assert!(text.clamped);
        assert!(text.shown.ends_with("word\u{2026}"));
        assert!(text.shown.chars().count() <= 201);
    }

    #[test]
    fn a_word_longer_than_the_limit_is_cut_hard() {
        let text = clamp_text(&"x".repeat(300));
        assert_eq!(text.shown, format!("{}\u{2026}", "x".repeat(200)));
    }

    #[test]
    fn extra_lines_are_dropped_with_an_ellipsis() {
        let text = clamp_text("a\nb\nc\nd\ne");
        assert_eq!(text.shown, "a\nb\nc\nd\u{2026}");
        assert!(text.clamped);
    }

    #[test]
    fn a_text_of_exactly_the_limits_is_not_clamped() {
        assert!(!clamp_text(&"x".repeat(200)).clamped);
        assert!(!clamp_text("a\nb\nc\nd").clamped);
    }

    #[test]
    fn only_the_error_icon_is_coloured_and_the_severities_keep_their_own_shape() {
        for high_contrast in [false, true] {
            let calm = Calm::new(&Theme::default(), high_contrast);
            let shown = [Severity::Info, Severity::Warning, Severity::Error]
                .map(|severity| severity_icon(severity, &calm));
            let colours = shown.clone().map(|(_, colour)| colour);
            assert_eq!(colours, [calm.muted_text, calm.ink, calm.danger_text]);
            let shapes: Vec<_> = shown.into_iter().map(|(icon, _)| icon.path()).collect();
            assert!(shapes[0] != shapes[1] && shapes[1] != shapes[2] && shapes[0] != shapes[2]);
        }
    }
}
