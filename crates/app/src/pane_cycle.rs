#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pane {
    Grid,
    Toolbar,
    FormulaBar,
    SheetTabs,
    Sidebar,
    Chat,
    TitleBar,
}

const ORDER: [Pane; 7] = [
    Pane::Grid,
    Pane::Toolbar,
    Pane::FormulaBar,
    Pane::SheetTabs,
    Pane::Sidebar,
    Pane::Chat,
    Pane::TitleBar,
];

// The panes that are drawn and can hold the focus beyond the four that always are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    pub formula_bar: bool,
    pub sidebar: bool,
    pub chat: bool,
}

impl Shown {
    fn includes(self, pane: Pane) -> bool {
        match pane {
            Pane::Grid | Pane::Toolbar | Pane::SheetTabs | Pane::TitleBar => true,
            Pane::FormulaBar => self.formula_bar,
            Pane::Sidebar => self.sidebar,
            Pane::Chat => self.chat,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Next,
    Previous,
}

// The grid is always shown, so the walk ends at the latest on the pane it started from.
pub(crate) fn step(from: Pane, shown: Shown, step: Step) -> Pane {
    match step {
        Step::Next => first_shown_after(ORDER.iter().cycle(), from, shown),
        Step::Previous => first_shown_after(ORDER.iter().rev().cycle(), from, shown),
    }
}

fn first_shown_after<'a>(walk: impl Iterator<Item = &'a Pane>, from: Pane, shown: Shown) -> Pane {
    walk.skip_while(|pane| **pane != from)
        .skip(1)
        .find(|pane| shown.includes(**pane))
        .copied()
        .unwrap_or(from)
}

#[cfg(test)]
mod tests {
    use super::{ORDER, Pane, Shown, Step, step};

    fn every_combination() -> Vec<Shown> {
        let mut all = Vec::new();
        for formula_bar in [false, true] {
            for sidebar in [false, true] {
                for chat in [false, true] {
                    all.push(Shown {
                        formula_bar,
                        sidebar,
                        chat,
                    });
                }
            }
        }
        all
    }

    fn stops(shown: Shown) -> Vec<Pane> {
        ORDER
            .into_iter()
            .filter(|pane| shown.includes(*pane))
            .collect()
    }

    #[test]
    fn forward_visits_every_shown_pane_in_order_and_wraps_to_the_grid() {
        for shown in every_combination() {
            let expected = stops(shown);
            let mut walked = vec![Pane::Grid];
            for _ in 1..expected.len() {
                let last = *walked.last().unwrap();
                walked.push(step(last, shown, Step::Next));
            }
            assert_eq!(walked, expected, "{shown:?}");
            assert_eq!(step(*walked.last().unwrap(), shown, Step::Next), Pane::Grid);
        }
    }

    #[test]
    fn backward_walks_the_same_stops_in_reverse() {
        for shown in every_combination() {
            let mut expected = stops(shown);
            expected.reverse();
            expected.rotate_right(1);
            let mut walked = vec![Pane::Grid];
            for _ in 1..expected.len() {
                let last = *walked.last().unwrap();
                walked.push(step(last, shown, Step::Previous));
            }
            assert_eq!(walked, expected, "{shown:?}");
            assert_eq!(
                step(*walked.last().unwrap(), shown, Step::Previous),
                Pane::Grid
            );
        }
    }

    #[test]
    fn previous_undoes_next_from_every_shown_pane() {
        for shown in every_combination() {
            for pane in stops(shown) {
                let forward = step(pane, shown, Step::Next);
                assert_eq!(step(forward, shown, Step::Previous), pane, "{shown:?}");
                let backward = step(pane, shown, Step::Previous);
                assert_eq!(step(backward, shown, Step::Next), pane, "{shown:?}");
            }
        }
    }

    #[test]
    fn a_pane_that_is_not_shown_is_never_a_target() {
        for shown in every_combination() {
            for from in ORDER {
                for direction in [Step::Next, Step::Previous] {
                    assert!(shown.includes(step(from, shown, direction)));
                }
            }
        }
    }

    #[test]
    fn with_nothing_optional_shown_the_cycle_is_grid_toolbar_tabs_title_bar() {
        let none = Shown {
            formula_bar: false,
            sidebar: false,
            chat: false,
        };
        assert_eq!(step(Pane::Grid, none, Step::Next), Pane::Toolbar);
        assert_eq!(step(Pane::Toolbar, none, Step::Next), Pane::SheetTabs);
        assert_eq!(step(Pane::SheetTabs, none, Step::Next), Pane::TitleBar);
        assert_eq!(step(Pane::TitleBar, none, Step::Next), Pane::Grid);
        assert_eq!(step(Pane::Grid, none, Step::Previous), Pane::TitleBar);
    }

    #[test]
    fn with_everything_shown_the_cycle_is_the_design_order() {
        let all = Shown {
            formula_bar: true,
            sidebar: true,
            chat: true,
        };
        assert_eq!(
            stops(all),
            [
                Pane::Grid,
                Pane::Toolbar,
                Pane::FormulaBar,
                Pane::SheetTabs,
                Pane::Sidebar,
                Pane::Chat,
                Pane::TitleBar
            ]
        );
    }
}
