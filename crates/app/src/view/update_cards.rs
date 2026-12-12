use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::*;
use zenkai_i18n::t;

use super::dialog_button::{ButtonLook, shortcut_button};
use super::notices::NoticeKind;
use crate::actions::{
    CancelUpdate, DismissNotice, OpenInstallPage, OpenReleases, RestartToUpdate, ShowWhatsNew,
    UpdateNow,
};
use crate::calm::Calm;
use crate::keymap;
use crate::updates::{self, DownloadPhase};

const BYTES_PER_TENTH_OF_MB: u64 = 100_000;

// Decimal megabytes with at most one decimal, as in the approved mockup: "12.4 MB of 31 MB".
fn megabytes(bytes: u64) -> String {
    let tenths = bytes.saturating_add(BYTES_PER_TENTH_OF_MB / 2) / BYTES_PER_TENTH_OF_MB;
    if tenths.is_multiple_of(10) {
        (tenths / 10).to_string()
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

pub(super) fn download_heading(
    kind: NoticeKind,
    calm: &Calm,
    cx: &App,
) -> Option<(SharedString, Icon)> {
    match kind {
        NoticeKind::UpdateDownloading(started) => {
            let version = match updates::download_phase(cx) {
                DownloadPhase::Downloading { version, .. } => version,
                DownloadPhase::Idle
                | DownloadPhase::Stopping
                | DownloadPhase::Ready(_)
                | DownloadPhase::Staging(_)
                | DownloadPhase::Staged(_) => started,
            };
            Some((
                t!("update.downloading_title", version = version).into(),
                Icon::new(IconName::Download).text_color(calm.muted_text),
            ))
        }
        NoticeKind::UpdateReady(_) => Some((
            t!("update.ready_title").into(),
            Icon::new(IconName::CircleCheck).text_color(calm.ink),
        )),
        NoticeKind::UpdateNotVerified(_) => Some((
            t!("update.not_verified_title").into(),
            Icon::new(IconName::TriangleAlert).text_color(calm.ink),
        )),
        NoticeKind::UpdateBlocked(_) | NoticeKind::UpdateNotInstalled => Some((
            t!("update.blocked_title").into(),
            Icon::new(IconName::TriangleAlert).text_color(calm.ink),
        )),
        NoticeKind::Updated(version) => Some((
            t!("update.updated_title", version = version).into(),
            Icon::new(IconName::CircleCheck).text_color(calm.ink),
        )),
        NoticeKind::Plain | NoticeKind::UpdateAvailable(_) => None,
    }
}

fn later_button(window: &mut Window, cx: &mut App) -> Stateful<Div> {
    shortcut_button(
        "update-later",
        t!("update.later"),
        ButtonLook::Compact,
        window,
        cx,
        || Box::new(DismissNotice),
    )
}

fn primary_button(
    id: &'static str,
    label: &str,
    action: fn() -> Box<dyn Action>,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    shortcut_button(id, label, ButtonLook::CompactPrimary, window, cx, action)
}

fn button_row(buttons: Vec<Stateful<Div>>) -> AnyElement {
    h_flex()
        .justify_end()
        .gap_2()
        .children(buttons)
        .into_any_element()
}

pub(super) fn download_parts(
    kind: NoticeKind,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    match kind {
        NoticeKind::UpdateDownloading(_) => {
            let cancel = shortcut_button(
                "update-cancel",
                t!("update.cancel"),
                ButtonLook::Compact,
                window,
                cx,
                || Box::new(CancelUpdate),
            );
            let mut parts: Vec<AnyElement> = render_progress(updates::download_phase(cx), cx)
                .into_iter()
                .collect();
            parts.push(button_row(vec![cancel]));
            parts
        }
        NoticeKind::UpdateReady(_) => {
            let restart = primary_button(
                "update-restart-now",
                t!("update.restart_now"),
                || Box::new(RestartToUpdate),
                window,
                cx,
            );
            vec![button_row(vec![later_button(window, cx), restart])]
        }
        NoticeKind::UpdateBlocked(_) => {
            let releases = primary_button(
                "update-open-releases",
                t!("update.open_releases"),
                || Box::new(OpenReleases),
                window,
                cx,
            );
            vec![button_row(vec![later_button(window, cx), releases])]
        }
        NoticeKind::UpdateNotInstalled => {
            let install = primary_button(
                "update-open-install-page",
                t!("update.open_install_page"),
                || Box::new(OpenInstallPage),
                window,
                cx,
            );
            vec![button_row(vec![later_button(window, cx), install])]
        }
        NoticeKind::Updated(_) => {
            let notes = shortcut_button(
                "update-whats-new",
                t!("whats_new.name"),
                ButtonLook::Compact,
                window,
                cx,
                || Box::new(ShowWhatsNew),
            );
            vec![button_row(vec![notes])]
        }
        NoticeKind::UpdateNotVerified(_) => {
            let again = primary_button(
                "update-try-again",
                t!("update.try_again"),
                || Box::new(UpdateNow),
                window,
                cx,
            );
            vec![button_row(vec![later_button(window, cx), again])]
        }
        NoticeKind::Plain | NoticeKind::UpdateAvailable(_) => Vec::new(),
    }
}

pub(super) fn download_status(cx: &App) -> Option<AnyElement> {
    let phase = updates::download_phase(cx);
    let text: SharedString = match phase {
        DownloadPhase::Downloading { .. } => match phase.percent() {
            Some(percent) => t!("update.status_downloading", percent = percent).into(),
            None => t!("update.status_downloading_unknown").into(),
        },
        DownloadPhase::Staging(_) | DownloadPhase::Staged(_) => {
            t!("update.status_preparing").into()
        }
        DownloadPhase::Ready(_) => return Some(restart_status(cx)),
        DownloadPhase::Idle | DownloadPhase::Stopping => return None,
    };
    Some(
        h_flex()
            .gap_1()
            .items_center()
            .child(Icon::new(IconName::Download).size_3())
            .child(text)
            .into_any_element(),
    )
}

fn restart_status(cx: &App) -> AnyElement {
    let label = t!("update.status_restart");
    h_flex()
        .id("status-restart-to-update")
        .role(Role::Button)
        .aria_label(label)
        .gap_1()
        .items_center()
        .cursor_pointer()
        .text_color(Calm::of(cx).ink)
        .underline()
        .tooltip(|window, cx| {
            Tooltip::new(keymap::labeled(
                cx,
                t!("update.restart_now"),
                &RestartToUpdate,
            ))
            .build(window, cx)
        })
        .on_click(|_, window, cx| window.dispatch_action(Box::new(RestartToUpdate), cx))
        .child(Icon::new(IconName::CircleCheck).size_3())
        .child(label)
        .into_any_element()
}

fn render_progress(phase: DownloadPhase, cx: &App) -> Option<AnyElement> {
    let DownloadPhase::Downloading {
        received, total, ..
    } = phase
    else {
        return None;
    };
    let percent = phase.percent();
    let size: SharedString = match total {
        Some(total) => t!(
            "update.download_size",
            received = megabytes(received),
            total = megabytes(total)
        )
        .into(),
        None => t!("update.download_received", received = megabytes(received)).into(),
    };
    let shown_percent: Option<SharedString> =
        percent.map(|percent| t!("update.download_percent", percent = percent).into());
    Some(
        v_flex()
            .gap_1()
            .child(
                Progress::new("update-download-progress")
                    .small()
                    .value(f32::from(percent.unwrap_or(0)))
                    .loading(percent.is_none())
                    .accessibility_label(t!("update.download_progress")),
            )
            .child(
                h_flex()
                    .justify_between()
                    .text_xs()
                    .text_color(Calm::of(cx).muted_text)
                    .child(size)
                    .children(shown_percent),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::megabytes;

    #[test]
    fn sizes_show_in_megabytes_with_at_most_one_decimal() {
        assert_eq!(megabytes(0), "0");
        assert_eq!(megabytes(12_400_000), "12.4");
        assert_eq!(megabytes(31_000_000), "31");
        assert_eq!(megabytes(30_980_000), "31");
        assert_eq!(megabytes(49_999), "0");
        assert_eq!(megabytes(50_000), "0.1");
        assert_eq!(megabytes(u64::MAX), "18446744073709.5");
    }
}
