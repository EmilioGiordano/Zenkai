use zenkai_engine::Orientation;

use crate::internal_clip::special::{Choice, Content};

const CONTENTS: [Content; 4] = [
    Content::All,
    Content::Formulas,
    Content::Values,
    Content::Formats,
];

// What the Paste Special dialog has chosen. After a cut only All is on offer, because the
// engine moves a cut whole and cannot turn it over or leave its content or formats behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    choice: Choice,
    cut: bool,
}

impl State {
    pub fn new(cut: bool) -> State {
        State {
            choice: Choice {
                content: Content::All,
                orientation: Orientation::AsCopied,
            },
            cut,
        }
    }

    pub fn choice(&self) -> Choice {
        self.choice
    }

    pub fn is_cut(&self) -> bool {
        self.cut
    }

    pub fn contents() -> [Content; 4] {
        CONTENTS
    }

    pub fn offers(&self, content: Content) -> bool {
        !self.cut || content == Content::All
    }

    pub fn is_transposed(&self) -> bool {
        self.choice.orientation == Orientation::Transposed
    }

    pub fn pick(&mut self, content: Content) {
        if self.offers(content) {
            self.choice.content = content;
        }
    }

    // The arrow keys: the next offered option, wrapping around as a Windows option group does.
    pub fn step(&mut self, delta: isize) {
        let offered: Vec<Content> = CONTENTS
            .into_iter()
            .filter(|content| self.offers(*content))
            .collect();
        let Some(at) = offered
            .iter()
            .position(|content| *content == self.choice.content)
        else {
            return;
        };
        let count = offered.len() as isize;
        let next = (at as isize + delta).rem_euclid(count) as usize;
        self.choice.content = offered[next];
    }

    pub fn toggle_transpose(&mut self) {
        if self.cut {
            return;
        }
        self.choice.orientation = match self.choice.orientation {
            Orientation::AsCopied => Orientation::Transposed,
            Orientation::Transposed => Orientation::AsCopied,
        };
    }
}

#[cfg(test)]
mod tests {
    use zenkai_engine::Orientation;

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
}
