use zenkai_engine::{Blanks, Operation, Orientation};

use crate::internal_clip::special::{Choice, Content};

const CONTENTS: [Content; 4] = [
    Content::All,
    Content::Formulas,
    Content::Values,
    Content::Formats,
];

const OPERATIONS: [Operation; 5] = [
    Operation::None,
    Operation::Add,
    Operation::Subtract,
    Operation::Multiply,
    Operation::Divide,
];

// What the Paste Special dialog has chosen. After a cut only All is on offer, because the
// engine moves a cut whole and cannot turn it over, leave its content or formats behind, or
// do arithmetic on it. The operation chosen stays in memory while Formats, which has none,
// is picked, and comes back with the next option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    content: Content,
    orientation: Orientation,
    operation: Operation,
    blanks: Blanks,
    cut: bool,
}

impl State {
    pub fn new(cut: bool) -> State {
        State {
            content: Content::All,
            orientation: Orientation::AsCopied,
            operation: Operation::None,
            blanks: Blanks::Paste,
            cut,
        }
    }

    pub fn choice(&self) -> Choice {
        Choice {
            content: self.content,
            orientation: self.orientation,
            operation: if self.offers_operations() {
                self.operation
            } else {
                Operation::None
            },
            blanks: self.blanks,
        }
    }

    pub fn is_cut(&self) -> bool {
        self.cut
    }

    pub fn contents() -> [Content; 4] {
        CONTENTS
    }

    pub fn operations() -> [Operation; 5] {
        OPERATIONS
    }

    pub fn offers(&self, content: Content) -> bool {
        !self.cut || content == Content::All
    }

    pub fn offers_operations(&self) -> bool {
        !self.cut && self.content != Content::Formats
    }

    pub fn is_transposed(&self) -> bool {
        self.orientation == Orientation::Transposed
    }

    pub fn skips_blanks(&self) -> bool {
        self.blanks == Blanks::Skip
    }

    pub fn pick(&mut self, content: Content) {
        if self.offers(content) {
            self.content = content;
        }
    }

    pub fn pick_operation(&mut self, operation: Operation) {
        if self.offers_operations() {
            self.operation = operation;
        }
    }

    // The arrow keys: the next offered option, wrapping around as a Windows option group does.
    pub fn step(&mut self, delta: isize) {
        let offered: Vec<Content> = CONTENTS
            .into_iter()
            .filter(|content| self.offers(*content))
            .collect();
        if let Some(next) = stepped(&offered, self.content, delta) {
            self.content = next;
        }
    }

    pub fn step_operation(&mut self, delta: isize) {
        if !self.offers_operations() {
            return;
        }
        if let Some(next) = stepped(&OPERATIONS, self.operation, delta) {
            self.operation = next;
        }
    }

    pub fn toggle_transpose(&mut self) {
        if self.cut {
            return;
        }
        self.orientation = match self.orientation {
            Orientation::AsCopied => Orientation::Transposed,
            Orientation::Transposed => Orientation::AsCopied,
        };
    }

    pub fn toggle_skip_blanks(&mut self) {
        if self.cut {
            return;
        }
        self.blanks = match self.blanks {
            Blanks::Paste => Blanks::Skip,
            Blanks::Skip => Blanks::Paste,
        };
    }
}

fn stepped<T: Copy + PartialEq>(options: &[T], current: T, delta: isize) -> Option<T> {
    let at = options.iter().position(|option| *option == current)?;
    let count = options.len() as isize;
    let next = (at as isize + delta).rem_euclid(count) as usize;
    options.get(next).copied()
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{Blanks, Operation, Orientation};

    use super::State;
    use crate::internal_clip::special::Content;

    #[test]
    fn the_dialog_opens_on_all_and_not_transposed() {
        let state = State::new(false);
        assert_eq!(state.choice().content, Content::All);
        assert_eq!(state.choice().orientation, Orientation::AsCopied);
        assert!(!state.is_transposed());
    }

    #[test]
    fn the_arrows_walk_the_four_options_in_the_order_of_the_dialog_and_wrap() {
        let mut state = State::new(false);
        let mut seen = vec![state.choice().content];
        for _ in 0..4 {
            state.step(1);
            seen.push(state.choice().content);
        }
        assert_eq!(
            seen,
            [
                Content::All,
                Content::Formulas,
                Content::Values,
                Content::Formats,
                Content::All
            ]
        );
        state.step(-1);
        assert_eq!(state.choice().content, Content::Formats);
    }

    #[test]
    fn after_a_cut_only_all_is_offered_and_nothing_can_change() {
        let mut state = State::new(true);
        assert!(state.offers(Content::All));
        for content in [Content::Formulas, Content::Values, Content::Formats] {
            assert!(!state.offers(content));
            state.pick(content);
            assert_eq!(state.choice().content, Content::All);
        }
        state.step(1);
        state.step(-1);
        state.toggle_transpose();
        assert_eq!(state.choice(), State::new(true).choice());
    }

    #[test]
    fn transpose_toggles_independently_of_the_option() {
        let mut state = State::new(false);
        state.pick(Content::Values);
        state.toggle_transpose();
        assert!(state.is_transposed());
        assert_eq!(state.choice().content, Content::Values);
        state.toggle_transpose();
        assert!(!state.is_transposed());
    }

    #[test]
    fn the_operation_starts_on_none_and_the_arrows_walk_the_five_of_excel_and_wrap() {
        let mut state = State::new(false);
        assert_eq!(state.choice().operation, Operation::None);
        let mut seen = vec![state.choice().operation];
        for _ in 0..5 {
            state.step_operation(1);
            seen.push(state.choice().operation);
        }
        assert_eq!(
            seen,
            [
                Operation::None,
                Operation::Add,
                Operation::Subtract,
                Operation::Multiply,
                Operation::Divide,
                Operation::None
            ]
        );
        state.step_operation(-1);
        assert_eq!(state.choice().operation, Operation::Divide);
    }

    #[test]
    fn formats_have_no_operation_and_the_one_chosen_returns_with_the_next_option() {
        let mut state = State::new(false);
        state.pick_operation(Operation::Multiply);
        state.pick(Content::Formats);
        assert!(!state.offers_operations());
        assert_eq!(state.choice().operation, Operation::None);
        state.pick_operation(Operation::Add);
        state.step_operation(1);
        state.pick(Content::Values);
        assert_eq!(state.choice().operation, Operation::Multiply);
    }

    #[test]
    fn skip_blanks_and_transpose_stay_on_offer_with_formats() {
        let mut state = State::new(false);
        state.pick(Content::Formats);
        state.toggle_skip_blanks();
        state.toggle_transpose();
        assert_eq!(state.choice().blanks, Blanks::Skip);
        assert!(state.skips_blanks());
        assert!(state.is_transposed());
        state.toggle_skip_blanks();
        assert!(!state.skips_blanks());
    }

    #[test]
    fn after_a_cut_no_operation_and_no_skip_blanks_can_be_chosen() {
        let mut state = State::new(true);
        state.pick_operation(Operation::Add);
        state.step_operation(1);
        state.toggle_skip_blanks();
        assert_eq!(state.choice(), State::new(true).choice());
        assert!(!state.offers_operations());
    }
}
