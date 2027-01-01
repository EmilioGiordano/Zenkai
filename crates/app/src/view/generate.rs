use std::time::{SystemTime, UNIX_EPOCH};

use chrono::Datelike;
use gpui_kit::*;
use zenkai_datagen::Date;
use zenkai_engine::{Engine, Workbook, with_large_stack};
use zenkai_i18n::t;
use zenkai_types::Range;

use super::region_scan::Verdict;
use super::{Severity, Workspace};
use crate::generate_dialog::{DialogEvent, GenerateDialog, Layout, Opening, Target};

pub(super) struct GenerateSession {
    dialog: Entity<GenerateDialog>,
    _events: Subscription,
}

// Seeds stay short enough to read and retype; the dialog shows the one it used.
fn fresh_seed() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos() as u64 % 100_000)
}

fn today() -> Option<Date> {
    let now = chrono::Local::now().date_naive();
    Date::from_ymd(i64::from(now.year()), now.month(), now.day())
}

fn generate_verdict(workspace: &Workspace, _: &App) -> Verdict {
    if workspace.generate.is_some()
        || workspace.fill_series_is_open()
        || workspace.condfmt_sheet_locked()
    {
        return Verdict::Quiet;
    }
    let read_only = workspace
        .documents
        .sheet_on_screen()
        .is_some_and(|document| document.read_only);
    if read_only {
        return Verdict::Say(t!("generate.read_only").to_string());
    }
    Verdict::Go
}

impl Workspace {
    pub(super) fn open_generate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.documents.sheet_on_screen() else {
            return;
        };
        let (target, sheet) = (
            Target {
                document: document.id,
                generation: document.generation(),
                sheet: document.sheet,
            },
            document.sheet,
        );
        let sheet_name: SharedString = document
            .sheets
            .get(sheet.0 as usize)
            .map(|info| info.name.clone())
            .unwrap_or_default()
            .into();
        let Some(selection) = self.single_area(cx) else {
            return;
        };
        self.read_sheet_then(
            window,
            cx,
            generate_verdict,
            move |workbook, sheet| {
                let contents = workbook.contents(sheet)?;
                let filled = |pos| contents(pos).is_filled();
                let end = workbook.used_end(sheet);
                Ok(with_large_stack(|| {
                    Layout::from_selection(selection, end, filled, |pos| workbook.input(sheet, pos))
                }))
            },
            move |this, layout, window, cx| {
                let Some(today) = today() else {
                    this.notify(Severity::Error, t!("generate.date_out_of_range"), cx);
                    return;
                };
                let Some(layout) = layout else {
                    this.notify(Severity::Warning, t!("region.too_scattered"), cx);
                    return;
                };
                let opening = Opening {
                    layout,
                    seed: fresh_seed(),
                    today,
                    target,
                    sheet_name,
                };
                let dialog = cx.new(|cx| GenerateDialog::new(opening, window, cx));
                let events = cx.subscribe_in(&dialog, window, Self::on_generate_event);
                dialog.update(cx, |dialog, cx| dialog.focus_first(window, cx));
                this.generate = Some(GenerateSession {
                    dialog,
                    _events: events,
                });
                cx.notify();
            },
        );
    }

    fn on_generate_event(
        &mut self,
        _: &Entity<GenerateDialog>,
        event: &DialogEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DialogEvent::Close => self.close_generate(window, cx),
            DialogEvent::Relayout(range) => self.relayout_generate(*range, window, cx),
            DialogEvent::Write => self.write_generated(window, cx),
        }
    }

    fn close_generate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.generate = None;
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn generate_target_is_active(&self, target: Target) -> bool {
        self.documents.active().is_some_and(|document| {
            document.id == target.document
                && document.generation() == target.generation
                && document.sheet == target.sheet
        })
    }

    fn relayout_generate(&mut self, range: Range, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.generate.as_ref().map(|session| session.dialog.clone()) else {
            return;
        };
        let target = dialog.read(cx).target();
        if !self.generate_target_is_active(target) {
            return;
        }
        let Some(workbook) = self
            .documents
            .active()
            .and_then(|document| document.workbook())
        else {
            return;
        };
        let (book, sheet): (&Workbook, _) = (&workbook, target.sheet);
        let layout = with_large_stack(|| Layout::from_range(range, |pos| book.input(sheet, pos)));
        drop(workbook);
        dialog.update(cx, |dialog, cx| dialog.apply_layout(layout, window, cx));
    }

    // Headers and rows go in as one rectangular write, so one Ctrl+Z undoes both.
    fn write_generated(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(write) = self
            .generate
            .as_ref()
            .and_then(|session| session.dialog.update(cx, |dialog, _| dialog.take_write()))
        else {
            return;
        };
        self.close_generate(window, cx);
        if !self.generate_target_is_active(write.target) {
            self.notify(Severity::Warning, t!("generate.target_changed"), cx);
            return;
        }
        let sheet = write.target.sheet;
        let (origin, rows, selection) =
            (write.block.origin, write.block.rows, write.block.selection);
        self.edit_on(sheet, window, cx, move |workbook, sheet| {
            workbook.enter_block(sheet, origin, &rows)
        });
        self.grid.update(cx, |grid, cx| {
            grid.select(selection.start, selection.end, cx)
        });
        self.notify(Severity::Info, write.notice, cx);
    }

    pub(super) fn render_generate(&self) -> Option<Entity<GenerateDialog>> {
        self.generate.as_ref().map(|session| session.dialog.clone())
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use zenkai_engine::{Engine, Workbook};
    use zenkai_types::{CellPos, SheetId};

    use crate::actions;
    use crate::view::harness::Harness;

    fn people() -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        let rows = [["Name", "Total"], ["Ana", "5"], ["Bruno", "7"]];
        let rows: Vec<Vec<String>> = rows
            .iter()
            .map(|row| row.iter().map(ToString::to_string).collect())
            .collect();
        book.set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        book
    }

    fn open_dialog(app: &mut Harness) {
        app.select("A1:B3");
        app.dispatch(actions::GenerateData);
        assert!(app.update(|workspace, _| workspace.generate.is_some()));
    }

    fn dialog_is_open(app: &mut Harness) -> bool {
        app.update(|workspace, _| workspace.generate.is_some())
    }

    #[gpui_kit::test]
    fn after_a_type_is_picked_the_focus_stays_in_the_dialog_and_escape_closes_it(
        cx: &mut TestAppContext,
    ) {
        let mut app = Harness::open(cx, people());
        open_dialog(&mut app);
        app.click_center("type-0");
        app.click_center("kind-1");
        assert!(app.drawn_bounds("kind-1").is_none(), "the menu closed");
        app.press("escape");
        assert!(!dialog_is_open(&mut app));
    }

    #[gpui_kit::test]
    fn escape_closes_the_type_menu_from_a_row_and_then_the_dialog(cx: &mut TestAppContext) {
        let mut app = Harness::open(cx, people());
        open_dialog(&mut app);
        app.click_center("type-0");
        app.mouse_down_center("kind-1");
        app.press("escape");
        assert!(app.drawn_bounds("kind-1").is_none(), "the menu closed");
        assert!(
            dialog_is_open(&mut app),
            "the first Escape only closed the menu"
        );
        app.press("escape");
        assert!(!dialog_is_open(&mut app));
    }

    #[gpui_kit::test]
    fn escape_closes_the_options_popover_and_then_the_dialog(cx: &mut TestAppContext) {
        let mut app = Harness::open(cx, people());
        open_dialog(&mut app);
        app.click_center("options-0");
        assert!(dialog_is_open(&mut app));
        app.press("escape");
        assert!(
            dialog_is_open(&mut app),
            "the first Escape only closed the popover"
        );
        app.press("escape");
        assert!(!dialog_is_open(&mut app));
    }

    #[gpui_kit::test]
    fn removing_an_added_column_leaves_the_focus_on_the_add_column_button(cx: &mut TestAppContext) {
        let mut app = Harness::open(cx, people());
        open_dialog(&mut app);
        app.dispatch(actions::AddGenerateColumn);
        assert!(app.drawn_bounds("remove-2").is_some());
        app.click_center("remove-2");
        assert!(app.drawn_bounds("remove-2").is_none(), "the column is gone");
        app.press("enter");
        assert!(
            app.drawn_bounds("remove-2").is_some(),
            "Enter did not press Add column"
        );
    }

    #[gpui_kit::test]
    fn discarding_a_header_keeps_the_focus_in_the_dialog_so_escape_closes_it(
        cx: &mut TestAppContext,
    ) {
        let mut app = Harness::open(cx, people());
        open_dialog(&mut app);
        app.type_text("x");
        assert!(app.drawn_bounds("discard-0").is_some());
        app.click_center("discard-0");
        assert!(
            app.drawn_bounds("discard-0").is_none(),
            "the header was discarded"
        );
        app.press("escape");
        assert!(!dialog_is_open(&mut app));
    }
}
