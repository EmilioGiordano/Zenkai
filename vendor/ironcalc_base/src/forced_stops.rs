//! Panics where a test asks for one, to check what is done about an evaluation or an edit that
//! stops part way. It is compiled for tests only.

use std::cell::RefCell;

use crate::expressions::types::CellReferenceIndex;

/// Where an evaluation or an edit can be stopped
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Point {
    /// Before the formula of the cell, or of a rule that formats it, is evaluated
    Formula(CellReferenceIndex),
    /// Once the formulas are evaluated, before the evaluation ends
    Evaluated,
    /// Before an input is written in the cell
    Input(CellReferenceIndex),
    /// Once rows or columns are moved, before the edit is recorded
    LinesMoved,
}

type Asked = Box<dyn FnMut(Point) -> bool>;

thread_local! {
    static ASKED: RefCell<Option<Asked>> = const { RefCell::new(None) };
}

/// Makes this thread panic at each point for which `asked` gives true, until it is asked again
pub fn stop_when(asked: impl FnMut(Point) -> bool + 'static) {
    ASKED.set(Some(Box::new(asked)));
}

/// Takes back [stop_when]
pub fn stop_nowhere() {
    ASKED.set(None);
}

pub(crate) fn reach(point: Point) {
    let stops = ASKED.with_borrow_mut(|asked| asked.as_mut().is_some_and(|asked| asked(point)));
    assert!(!stops, "a test stopped the engine at {point:?}");
}
