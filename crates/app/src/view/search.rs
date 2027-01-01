use gpui_kit::base::h_flex;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::*;
use zenkai_i18n::t;

use super::{OverlayPlace, Workspace, command_overlay, nothing_matches};
use crate::accents::{self, Query};
use crate::actions::CloseSearch;
use crate::file_search::{self, Group, Target};

pub(super) struct SearchOverlay {
    pub(super) state: Entity<CommandState>,
    // Kept as built: the palette reports a choice as a group and a row.
    groups: Vec<Group>,
}

impl Workspace {
    pub(super) fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_some() && self.overlay_holds_focus(window, cx) {
            self.close_search(window, cx);
            return;
        }
        self.remember_focus_under_overlay(window, cx);
        self.palette = None;
        self.revert_theme_preview(cx);
        let groups = file_search::collect(&self.documents, &self.recent);
        let state = cx.new(|cx| CommandState::new(window, cx));
        state.update(cx, |state, cx| state.focus(window, cx));
        self.search = Some(SearchOverlay { state, groups });
        cx.notify();
    }

    pub(super) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search = None;
        self.leave_overlay(window, cx);
        cx.notify();
    }

    fn confirm_search(
        &mut self,
        section: usize,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self
            .search
            .as_ref()
            .and_then(|search| search.groups.get(section))
            .and_then(|group| group.hits.get(row))
            .map(|hit| hit.target.clone());
        self.close_search(window, cx);
        match target {
            Some(Target::Workbook(id)) => self.switch_to(id, window, cx),
            Some(Target::Sheet(id, sheet)) => {
                self.switch_to(id, window, cx);
                if self.documents.active_id() == Some(id) {
                    self.switch_sheet(sheet, window, cx);
                }
            }
            Some(Target::Recent(path)) => self.open_path(path, window, cx),
            None => {}
        }
    }

    pub(super) fn render_search(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let search = self.search.as_ref()?;
        let entity = cx.entity().downgrade();
        let query = Query::of(&search.state, cx);
        let command = search
            .groups
            .iter()
            .map(|group| {
                CommandGroup::new()
                    .label(group.heading)
                    .items(group.hits.iter().map(|hit| {
                        let (label, detail) = (hit.label.clone(), hit.detail.clone());
                        CommandItem::new()
                            .label(hit.label.clone())
                            .keywords([hit.detail.clone()])
                            .keywords(query.keywords([hit.label.as_str(), hit.detail.as_str()]))
                            .child(move |_, cx| {
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .gap_3()
                                    .child(
                                        div()
                                            .debug_selector(|| format!("file-hit-{label}"))
                                            .min_w_0()
                                            .truncate()
                                            .child(label.clone()),
                                    )
                                    .child(
                                        div()
                                            .debug_selector(|| "file-hit-detail".into())
                                            .flex_none()
                                            .max_w(relative(0.5))
                                            .truncate()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(detail.clone()),
                                    )
                            })
                    }))
            })
            .fold(Command::new(&search.state), Command::group)
            .placeholder(t!("search.placeholder"))
            .empty(|_, _, cx| nothing_matches(t!("search.none"), cx))
            .on_query(accents::reveal_highlight(&search.state))
            .on_confirm(move |path, window, cx| {
                let update = entity.update(cx, |this, cx| {
                    this.confirm_search(path.section, path.row, window, cx)
                });
                if let Err(error) = update {
                    tracing::debug!(%error, "workspace dropped");
                }
            })
            .on_cancel(|window, cx| window.dispatch_action(Box::new(CloseSearch), cx));
        Some(
            command_overlay(
                command,
                "SearchOverlay",
                OverlayPlace::floating(t!("search.placeholder"), window),
                &self.overlay_focus,
                cx,
                || Box::new(CloseSearch),
            )
            .into_any_element(),
        )
    }
}
