use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Action, AnyWindowHandle, App, AppContext, Bounds, Entity, FocusHandle, KeyDownEvent, Keystroke,
    Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, Point,
    ScrollDelta, ScrollWheelEvent, TestAppContext, TouchPhase, VisualTestContext, Window,
    WindowBounds, WindowOptions, point, px, size,
};
use zenkai_engine::{Engine, Workbook};
use zenkai_grid::{FillGesture, GridEvent};
use zenkai_types::{CellPos, Range};

use super::{Severity, Workspace};
use crate::actions::Undo;
use crate::focus_ring::{self, InputMode};

pub(super) fn window_area() -> Bounds<Pixels> {
    Bounds {
        origin: Default::default(),
        size: size(px(1280.0), px(800.0)),
    }
}

fn cell(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap_or_else(|| panic!("{a1} is not a cell"))
}

pub(super) struct Harness<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    workspace: Entity<Workspace>,
}

impl<'a> Harness<'a> {
    pub(super) fn open(cx: &'a mut TestAppContext, workbook: Workbook) -> Harness<'a> {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(crate::agent_settings::AgentConfig::default());
            cx.set_global(crate::updates::Updates::default());
            crate::keymap::init(cx);
            crate::theme::init(cx);
            crate::interface_scale::init_default(cx);
            crate::focus_ring::init(cx);
        });
        let (window, workspace) = cx
            .update(|cx| {
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(window_area())),
                    ..Default::default()
                };
                gpui_kit::open_window(options, cx, |window, cx| {
                    cx.new(|cx| {
                        let mut workspace = Workspace::assemble(window, cx);
                        workspace.documents = crate::documents::Documents::new(workbook);
                        workspace.reset_grid(window, cx);
                        workspace
                    })
                })
            })
            .expect("the test window opens");
        let mut harness = Harness {
            cx,
            window,
            workspace,
        };
        harness.settle();
        harness
    }

    // The window gets its new size and two frames: layout measures, then what depends on it redraws.
    pub(super) fn resize_height(&mut self, height: f32) {
        self.resize(f32::from(window_area().size.width), height);
    }

    pub(super) fn resize(&mut self, width: f32, height: f32) {
        VisualTestContext::from_window(self.window, self.cx)
            .simulate_resize(size(px(width), px(height)));
        self.settle();
        self.settle();
    }

    pub(super) fn settle(&mut self) {
        self.cx.run_until_parked();
        self.cx
            .update_window(self.window, |_, window, cx| window.render_frame(cx))
            .expect("the test window is open");
        self.cx.run_until_parked();
    }

    // Runs what waits for the next frame, which no test window asks for by itself.
    pub(super) fn next_frame(&mut self) {
        self.cx
            .update_window(self.window, |_, window, cx| window.simulate_next_frame(cx))
            .expect("the test window is open");
        self.settle();
    }

    // Lets the timers of the app run for that long.
    pub(super) fn advance(&mut self, time: std::time::Duration) {
        self.cx.executor().advance_clock(time);
        self.settle();
    }

    pub(super) fn dispatch(&mut self, action: impl Action) {
        self.settle();
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.dispatch_action(Box::new(action), cx)
            })
            .expect("the test window is open");
        self.settle();
    }

    pub(super) fn dispatch_boxed(&mut self, action: Box<dyn Action>) {
        self.settle();
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.dispatch_action(action, cx)
            })
            .expect("the test window is open");
        self.settle();
    }

    pub(super) fn dispatch_unsettled(&mut self, action: impl Action) {
        self.dispatch_boxed_unsettled(Box::new(action));
    }

    pub(super) fn dispatch_boxed_unsettled(&mut self, action: Box<dyn Action>) {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.dispatch_action(action, cx)
            })
            .expect("the test window is open");
    }

    pub(super) fn update_in<R>(
        &mut self,
        change: impl FnOnce(&mut Workspace, &mut Window, &mut gpui_kit::Context<Workspace>) -> R,
    ) -> R {
        let workspace = self.workspace.clone();
        self.cx
            .update_window(self.window, |_, window, cx| {
                workspace.update(cx, |workspace, cx| change(workspace, window, cx))
            })
            .expect("the test window is open")
    }

    pub(super) fn press(&mut self, keys: &str) {
        self.settle();
        self.cx
            .update_window(self.window, |_, window, cx| window.press(keys, cx))
            .expect("the test window is open");
        self.settle();
    }

    // The key down the system sends again and again while a key stays pressed.
    pub(super) fn repeat_held_key(&mut self, key: &str) {
        self.settle();
        let repeated = KeyDownEvent {
            keystroke: Keystroke::parse(key).expect("the key exists"),
            is_held: true,
            prefer_character_input: false,
        };
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.dispatch_event(PlatformInput::KeyDown(repeated), cx);
            })
            .expect("the test window is open");
        self.settle();
    }

    pub(super) fn type_text(&mut self, text: &str) {
        self.settle();
        self.cx
            .update_window(self.window, |_, window, cx| window.input(text, cx))
            .expect("the test window is open");
        self.settle();
    }

    // Typed while what was started before is still running.
    pub(super) fn type_text_unsettled(&mut self, text: &str) {
        self.cx
            .update_window(self.window, |_, window, cx| window.input(text, cx))
            .expect("the test window is open");
    }

    pub(super) fn select(&mut self, range: &str) {
        let range = Range::parse_a1(range).unwrap_or_else(|| panic!("{range} is not a range"));
        let grid = self
            .workspace
            .read_with(self.cx, |workspace, _| workspace.grid.clone());
        grid.update(self.cx, |grid, cx| grid.select(range.start, range.end, cx));
        self.settle();
    }

    pub(super) fn select_areas(&mut self, areas: &[&str]) {
        let ranges: Vec<Range> = areas
            .iter()
            .map(|area| Range::parse_a1(area).unwrap_or_else(|| panic!("{area} is not a range")))
            .collect();
        let grid = self
            .workspace
            .read_with(self.cx, |workspace, _| workspace.grid.clone());
        grid.update(self.cx, |grid, cx| grid.select_ranges(&ranges, cx));
        self.settle();
    }

    // What Ctrl+Enter ends a typed entry with: the grid asks to fill every selected area.
    pub(super) fn commit_to_selection(&mut self, text: &str) {
        let grid = self
            .workspace
            .read_with(self.cx, |workspace, _| workspace.grid.clone());
        grid.update(self.cx, |grid, cx| {
            cx.emit(GridEvent::CommitToSelection {
                pos: grid.selection().active,
                text: text.to_string(),
                ranges: grid.selected_areas(),
            })
        });
        self.settle();
    }

    // What letting go of the fill handle over `target` asks for.
    pub(super) fn drag_fill_handle(&mut self, source: &str, target: &str) {
        self.fill_by_drag(source, target, FillGesture::Plain);
    }

    // The same drag with Ctrl held, or Option on macOS.
    pub(super) fn ctrl_drag_fill_handle(&mut self, source: &str, target: &str) {
        self.fill_by_drag(source, target, FillGesture::Toggled);
    }

    fn fill_by_drag(&mut self, source: &str, target: &str, gesture: FillGesture) {
        let [source, target] =
            [source, target].map(|area| Range::parse_a1(area).expect("a range like A1:A3"));
        let grid = self
            .workspace
            .read_with(self.cx, |workspace, _| workspace.grid.clone());
        grid.update(self.cx, |_, cx| {
            cx.emit(GridEvent::FillRequested {
                source,
                target,
                gesture,
            })
        });
        self.settle();
    }

    pub(super) fn notice_texts(&mut self) -> Vec<String> {
        self.update(|workspace, _| {
            workspace
                .notices
                .newest_first()
                .map(|notice| notice.text.to_string())
                .collect()
        })
    }

    pub(super) fn notice_severity(&mut self, text: &str) -> Option<Severity> {
        self.update(|workspace, _| {
            workspace
                .notices
                .newest_first()
                .find(|notice| notice.text == text)
                .map(|notice| notice.severity)
        })
    }

    pub(super) fn drawn_bounds(&mut self, selector: &'static str) -> Option<Bounds<Pixels>> {
        self.settle();
        VisualTestContext::from_window(self.window, self.cx).debug_bounds(selector)
    }

    pub(super) fn click_center(&mut self, selector: &'static str) {
        let center = self
            .drawn_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not drawn"))
            .center();
        self.click_at(center);
    }

    pub(super) fn click_at(&mut self, position: Point<Pixels>) {
        VisualTestContext::from_window(self.window, self.cx)
            .simulate_click(position, Modifiers::default());
        self.settle();
    }

    pub(super) fn press_grid(&mut self, button: MouseButton, click_count: usize) {
        let position = self.drawn_bounds("grid").expect("grid is drawn").center();
        let mut window = VisualTestContext::from_window(self.window, self.cx);
        window.simulate_event(MouseDownEvent {
            position,
            modifiers: Modifiers::default(),
            button,
            click_count,
            first_mouse: false,
        });
        window.simulate_event(MouseUpEvent {
            position,
            modifiers: Modifiers::default(),
            button,
            click_count,
        });
        self.settle();
    }

    // One notch of the wheel down for each line, over the middle of what `selector` drew.
    pub(super) fn wheel_down_over(&mut self, selector: &'static str, lines: f32) {
        let center = self
            .drawn_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not drawn"))
            .center();
        self.wheel_down_at(center, lines);
    }

    pub(super) fn wheel_down_at(&mut self, position: Point<Pixels>, lines: f32) {
        VisualTestContext::from_window(self.window, self.cx).simulate_event(ScrollWheelEvent {
            position,
            delta: ScrollDelta::Lines(point(0.0, -lines)),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        });
        self.settle();
    }

    // The press without its release: the element takes the focus and nothing is activated.
    pub(super) fn mouse_down_center(&mut self, selector: &'static str) {
        let center = self
            .drawn_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not drawn"))
            .center();
        VisualTestContext::from_window(self.window, self.cx).simulate_mouse_down(
            center,
            MouseButton::Left,
            Modifiers::default(),
        );
        self.settle();
    }

    pub(super) fn move_mouse_to_center(&mut self, selector: &'static str) {
        let center = self
            .drawn_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not drawn"))
            .center();
        self.move_mouse_to(center);
    }

    pub(super) fn move_mouse_to(&mut self, position: Point<Pixels>) {
        VisualTestContext::from_window(self.window, self.cx).simulate_mouse_move(
            position,
            None,
            Modifiers::default(),
        );
        self.settle();
    }

    fn grid_cell_at(&mut self, position: Point<Pixels>) -> Option<CellPos> {
        let grid = self
            .workspace
            .read_with(self.cx, |workspace, _| workspace.grid.clone());
        grid.read_with(self.cx, |grid, _| grid.cell_at(position))
    }

    // The top-left corner of the cells, found through the cell the grid reports under a
    // point, so the headers' sizes are never assumed.
    fn grid_body(&mut self) -> (Bounds<Pixels>, Point<Pixels>) {
        let bounds = self.drawn_bounds("grid").expect("the grid is drawn");
        let inside = |offset: f32| px(f32::from(bounds.origin.y) + offset);
        let top = (0..200)
            .map(|offset| offset as f32)
            .find(|offset| {
                let probe = point(bounds.center().x, inside(*offset));
                self.grid_cell_at(probe).is_some()
            })
            .expect("the grid draws cells under its column headers");
        let left = (0..200)
            .map(|offset| offset as f32)
            .find(|offset| {
                let probe = point(px(f32::from(bounds.origin.x) + offset), inside(top + 2.0));
                self.grid_cell_at(probe).is_some()
            })
            .expect("the grid draws cells beside its row headers");
        let body = point(
            px(f32::from(bounds.origin.x) + left),
            px(f32::from(bounds.origin.y) + top),
        );
        (bounds, body)
    }

    // The right border of a column, in its header.
    pub(super) fn column_border(&mut self, column: &str) -> Point<Pixels> {
        let target = cell(&format!("{column}1")).col;
        let (bounds, body) = self.grid_body();
        let y = body.y + px(2.0);
        let last = (0..1200)
            .map(|offset| f32::from(body.x) + offset as f32)
            .take_while(|x| {
                self.grid_cell_at(point(px(*x), y))
                    .is_some_and(|pos| pos.col <= target)
            })
            .last()
            .expect("the column is drawn");
        point(px(last + 0.5), (bounds.origin.y + body.y) / 2.0)
    }

    // The bottom border of a row, in its header.
    pub(super) fn row_border(&mut self, row: u32) -> Point<Pixels> {
        let target = cell(&format!("A{row}")).row;
        let (bounds, body) = self.grid_body();
        let x = body.x + px(2.0);
        let last = (0..700)
            .map(|offset| f32::from(body.y) + offset as f32)
            .take_while(|y| {
                self.grid_cell_at(point(x, px(*y)))
                    .is_some_and(|pos| pos.row <= target)
            })
            .last()
            .expect("the row is drawn");
        point((bounds.origin.x + body.x) / 2.0, px(last + 0.5))
    }

    pub(super) fn mouse_press_at(&mut self, position: Point<Pixels>, click_count: usize) {
        VisualTestContext::from_window(self.window, self.cx).simulate_event(MouseDownEvent {
            position,
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        self.settle();
    }

    pub(super) fn mouse_drag_to(&mut self, position: Point<Pixels>) {
        VisualTestContext::from_window(self.window, self.cx).simulate_mouse_move(
            position,
            MouseButton::Left,
            Modifiers::default(),
        );
        self.settle();
    }

    pub(super) fn mouse_release_at(&mut self, position: Point<Pixels>, click_count: usize) {
        VisualTestContext::from_window(self.window, self.cx).simulate_event(MouseUpEvent {
            position,
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count,
        });
        self.settle();
    }

    pub(super) fn input_mode(&mut self) -> InputMode {
        self.cx.update(|cx| focus_ring::input_mode(cx))
    }

    // Rings that a full frame asked for: what render draws, not what a predicate says.
    pub(super) fn rings_drawn(&mut self) -> usize {
        focus_ring::take_rings_drawn();
        self.settle();
        focus_ring::take_rings_drawn()
    }

    pub(super) fn lines_given(&mut self) -> usize {
        focus_ring::take_lines_given();
        self.settle();
        focus_ring::take_lines_given()
    }

    pub(super) fn set_input_mode(&mut self, mode: InputMode) {
        self.cx
            .update_window(self.window, |_, window, cx| {
                focus_ring::switch_to(mode, window, cx)
            })
            .expect("the test window is open");
    }

    pub(super) fn keyboard_focus(&mut self, handle: &FocusHandle) -> bool {
        self.settle();
        self.cx
            .update_window(self.window, |_, window, cx| {
                focus_ring::keyboard_focus(handle, window, cx)
            })
            .expect("the test window is open")
    }

    pub(super) fn is_focused(&mut self, handle: &FocusHandle) -> bool {
        self.settle();
        self.cx
            .update_window(self.window, |_, window, _| handle.is_focused(window))
            .expect("the test window is open")
    }

    // How many controls Tab visits before it comes back round, from wherever the focus is.
    pub(super) fn tab_stops(&mut self) -> usize {
        self.settle();
        self.cx
            .update_window(self.window, |_, window, cx| {
                let mut seen = Vec::new();
                for _ in 0..200 {
                    window.focus_next(cx);
                    let Some(handle) = window.focused(cx) else {
                        break;
                    };
                    if seen.contains(&handle) {
                        break;
                    }
                    seen.push(handle);
                }
                seen.len()
            })
            .expect("the test window is open")
    }

    pub(super) fn contains_focus(&mut self, handle: &FocusHandle) -> bool {
        self.settle();
        self.cx
            .update_window(self.window, |_, window, cx| {
                handle.contains_focused(window, cx)
            })
            .expect("the test window is open")
    }

    // The title and the text of the question the app waits for.
    pub(super) fn question(&self) -> Option<(String, String)> {
        self.cx.pending_prompt()
    }

    pub(super) fn answer_prompt(&mut self, button: &str) {
        self.settle();
        self.cx.simulate_prompt_answer(button);
        self.settle();
    }

    pub(super) fn prompt_detail(&mut self) -> Option<String> {
        self.settle();
        self.cx.pending_prompt().map(|(_, detail)| detail)
    }

    pub(super) fn opened_url(&self) -> Option<String> {
        self.cx.opened_url()
    }

    pub(super) fn asks_for_a_path(&self) -> bool {
        self.cx.did_prompt_for_new_path()
    }

    pub(super) fn choose_new_path(&mut self, path: &std::path::Path) {
        self.settle();
        let path = path.to_path_buf();
        self.cx.simulate_new_path_selection(|_| Some(path));
        self.settle();
    }

    pub(super) fn undo(&mut self) {
        self.dispatch(Undo);
    }

    pub(super) fn input(&mut self, a1: &str) -> String {
        self.with_workbook(|workbook, sheet| workbook.input(sheet, cell(a1)))
    }

    pub(super) fn with_workbook<R>(
        &mut self,
        read: impl FnOnce(&Workbook, zenkai_types::SheetId) -> R,
    ) -> R {
        self.workspace.read_with(self.cx, |workspace, _| {
            let document = workspace.documents.active().expect("a workbook is open");
            let workbook = document.workbook().expect("no recalculation is running");
            read(&workbook, document.sheet)
        })
    }

    pub(super) fn update_in_window<R>(
        &mut self,
        change: impl FnOnce(
            &mut Workspace,
            &mut gpui_kit::Window,
            &mut gpui_kit::Context<Workspace>,
        ) -> R,
    ) -> R {
        let mut window = VisualTestContext::from_window(self.window, self.cx);
        let result = self.workspace.update_in(&mut window, change);
        self.settle();
        result
    }

    pub(super) fn update<R>(
        &mut self,
        change: impl FnOnce(&mut Workspace, &mut gpui_kit::Context<Workspace>) -> R,
    ) -> R {
        self.workspace.update(self.cx, change)
    }

    pub(super) fn update_app<R>(&mut self, change: impl FnOnce(&mut App) -> R) -> R {
        self.cx.update(change)
    }
}
