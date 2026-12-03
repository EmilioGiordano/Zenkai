use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Action, AnyWindowHandle, AppContext, Entity, TestAppContext, WindowBounds, WindowOptions, px,
    size,
};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, Range};

use super::Workspace;
use crate::actions::Undo;

fn cell(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap_or_else(|| panic!("{a1} is not a cell"))
}

// A real Workspace in a headless window, driven the way the keyboard and the palette drive
// it: an action goes down the focus path to the handler the window registered, and the
// background work it starts runs before the call returns.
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
        });
        let (window, workspace) = cx
            .update(|cx| {
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds {
                        origin: Default::default(),
                        size: size(px(1280.0), px(800.0)),
                    })),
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

    // Runs every task the last step started, then draws, until nothing is left to run.
    pub(super) fn settle(&mut self) {
        self.cx.run_until_parked();
        self.cx
            .update_window(self.window, |_, window, cx| window.render_frame(cx))
            .expect("the test window is open");
        self.cx.run_until_parked();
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

    pub(super) fn press(&mut self, keys: &str) {
        self.settle();
        self.cx
            .update_window(self.window, |_, window, cx| window.press(keys, cx))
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

    pub(super) fn select(&mut self, range: &str) {
        let range = Range::parse_a1(range).unwrap_or_else(|| panic!("{range} is not a range"));
        let grid = self
            .workspace
            .read_with(self.cx, |workspace, _| workspace.grid.clone());
        grid.update(self.cx, |grid, cx| grid.select(range.start, range.end, cx));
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
}
