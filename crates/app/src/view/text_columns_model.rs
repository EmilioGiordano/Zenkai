use zenkai_engine::{Breaks, Consecutive, Delimiter, PreviewRow, Qualifier, Split};

use super::text_columns::{Phase, Step};
use super::text_columns_widgets::MAX_SHOWN_COLUMNS;

// A fixed-width line is cut at this many characters in the preview, the ruler and the break
// proposal, so a hostile row cannot make the ruler as wide as the cell holds.
pub(super) const RULER_COLUMNS: usize = 512;
const PIECE_CHARS: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Delimited,
    FixedWidth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Separators {
    pub(super) tab: bool,
    pub(super) semicolon: bool,
    pub(super) comma: bool,
    pub(super) space: bool,
    pub(super) other_on: bool,
    pub(super) other: Option<char>,
}

impl Default for Separators {
    fn default() -> Separators {
        Separators {
            tab: true,
            semicolon: false,
            comma: false,
            space: false,
            other_on: false,
            other: None,
        }
    }
}

impl Separators {
    pub(super) fn delimiters(&self) -> Vec<Delimiter> {
        let mut delimiters = Vec::new();
        if self.tab {
            delimiters.push(Delimiter::Tab);
        }
        if self.semicolon {
            delimiters.push(Delimiter::Semicolon);
        }
        if self.comma {
            delimiters.push(Delimiter::Comma);
        }
        if self.space {
            delimiters.push(Delimiter::Space);
        }
        if self.other_on
            && let Some(first) = self.other
        {
            delimiters.push(Delimiter::Other(first));
        }
        delimiters
    }

    pub(super) fn toggle(&mut self, delimiter: Delimiter) {
        match delimiter {
            Delimiter::Tab => self.tab = !self.tab,
            Delimiter::Semicolon => self.semicolon = !self.semicolon,
            Delimiter::Comma => self.comma = !self.comma,
            Delimiter::Space => self.space = !self.space,
            Delimiter::Other(_) => self.other_on = !self.other_on,
        }
    }

    pub(super) fn choose(&mut self, found: &[Delimiter]) {
        self.tab = found.contains(&Delimiter::Tab);
        self.semicolon = found.contains(&Delimiter::Semicolon);
        self.comma = found.contains(&Delimiter::Comma);
        self.space = found.contains(&Delimiter::Space);
    }
}

pub(super) fn split_of(
    kind: Kind,
    separators: &Separators,
    consecutive: bool,
    qualifier: Qualifier,
    breaks: &[u32],
) -> Split {
    match kind {
        Kind::Delimited => Split::Delimited {
            delimiters: separators.delimiters(),
            consecutive: if consecutive {
                Consecutive::TreatedAsOne
            } else {
                Consecutive::EachSplits
            },
            qualifier,
        },
        Kind::FixedWidth => Split::FixedWidth(Breaks::new(breaks.iter().copied())),
    }
}

// What the engine returned for the first rows, cut to what the dialog can show. `widest` is
// the real number of pieces, so a column past the ones drawn still takes General.
#[derive(Default)]
pub(super) struct Preview {
    pub(super) rows: Vec<PreviewRow>,
    pub(super) widest: usize,
    pub(super) longest_line: String,
    pub(super) longest: usize,
    pub(super) failed: bool,
}

impl Preview {
    pub(super) fn failed() -> Preview {
        Preview {
            failed: true,
            ..Preview::default()
        }
    }
}

fn clip(text: &mut String, max_chars: usize) {
    if let Some((at, _)) = text.char_indices().nth(max_chars) {
        text.truncate(at);
    }
}

pub(super) fn cap_preview(rows: Vec<PreviewRow>) -> Preview {
    let widest = rows
        .iter()
        .filter(|row| row.is_text)
        .map(|row| row.pieces.len())
        .max()
        .unwrap_or(0);
    let mut longest_line = String::new();
    let mut longest = 0;
    let rows = rows
        .into_iter()
        .map(|mut row| {
            clip(&mut row.text, RULER_COLUMNS);
            row.pieces.truncate(MAX_SHOWN_COLUMNS);
            for piece in &mut row.pieces {
                clip(piece, PIECE_CHARS);
            }
            if row.is_text {
                let length = row.text.chars().count();
                if length > longest {
                    longest = length;
                    longest_line = row.text.clone();
                }
            }
            row
        })
        .collect();
    Preview {
        rows,
        widest,
        longest_line,
        longest,
        failed: false,
    }
}

// A column break goes before the character at its index, so the indexes count characters.
pub(super) fn propose_breaks(line: &str) -> Vec<u32> {
    let chars: Vec<char> = line.chars().collect();
    let mut breaks = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == ' ' {
            let mut end = index;
            while end < chars.len() && chars[end] == ' ' {
                end += 1;
            }
            if index > 0 && end - index >= 2 && end < chars.len() {
                breaks.push(index as u32);
            }
            index = end;
        } else {
            index += 1;
        }
    }
    breaks
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control {
    Choice,
    Delimiters,
    Ruler,
    Columns,
}

pub(super) fn first_control(step: Step, kind: Kind) -> Control {
    match (step, kind) {
        (Step::One, _) => Control::Choice,
        (Step::Two, Kind::Delimited) => Control::Delimiters,
        (Step::Two, Kind::FixedWidth) => Control::Ruler,
        (Step::Three, _) => Control::Columns,
    }
}

pub(super) fn picks_destination(
    step: Step,
    phase: Phase,
    advanced_open: bool,
    field_focused: bool,
) -> bool {
    step == Step::Three && phase == Phase::Editing && !advanced_open && field_focused
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{Breaks, Consecutive, Delimiter, PreviewRow, Qualifier, Split};

    use super::{
        Control, Kind, RULER_COLUMNS, Separators, cap_preview, first_control, picks_destination,
        propose_breaks, split_of,
    };
    use crate::view::text_columns::Step;

    fn row(text: &str, pieces: &[&str]) -> PreviewRow {
        PreviewRow {
            text: text.to_string(),
            is_text: true,
            pieces: pieces.iter().map(|piece| piece.to_string()).collect(),
        }
    }

    #[test]
    fn a_grid_click_picks_the_destination_only_on_step_three_while_editing_with_the_field_focused()
    {
        use crate::view::text_columns::Phase;
        assert!(picks_destination(Step::Three, Phase::Editing, false, true));
        assert!(!picks_destination(Step::Two, Phase::Editing, false, true));
        assert!(!picks_destination(
            Step::Three,
            Phase::Scanning,
            false,
            true
        ));
        assert!(!picks_destination(
            Step::Three,
            Phase::Confirming,
            false,
            true
        ));
        assert!(!picks_destination(Step::Three, Phase::Editing, true, true));
        assert!(!picks_destination(
            Step::Three,
            Phase::Editing,
            false,
            false
        ));
    }

    #[test]
    fn delimited_split_uses_the_checked_separators_in_a_fixed_order() {
        let separators = Separators {
            tab: false,
            semicolon: true,
            comma: true,
            space: false,
            other_on: true,
            other: Some('|'),
        };
        assert_eq!(
            split_of(
                Kind::Delimited,
                &separators,
                true,
                Qualifier::SingleQuote,
                &[4]
            ),
            Split::Delimited {
                delimiters: vec![
                    Delimiter::Semicolon,
                    Delimiter::Comma,
                    Delimiter::Other('|')
                ],
                consecutive: Consecutive::TreatedAsOne,
                qualifier: Qualifier::SingleQuote,
            }
        );
    }

    #[test]
    fn an_unchecked_or_empty_other_adds_no_delimiter() {
        let unchecked = Separators {
            other: Some('|'),
            ..Separators::default()
        };
        assert_eq!(unchecked.delimiters(), [Delimiter::Tab]);
        let empty = Separators {
            other_on: true,
            ..Separators::default()
        };
        assert_eq!(empty.delimiters(), [Delimiter::Tab]);
    }

    #[test]
    fn fixed_width_split_keeps_the_breaks_and_ignores_the_separators() {
        let split = split_of(
            Kind::FixedWidth,
            &Separators::default(),
            false,
            Qualifier::DoubleQuote,
            &[8, 3],
        );
        assert_eq!(split, Split::FixedWidth(Breaks::new([3, 8])));
    }

    #[test]
    fn toggling_other_flips_only_its_box_and_choosing_leaves_it_alone() {
        let mut separators = Separators::default();
        separators.toggle(Delimiter::Other(' '));
        assert!(separators.other_on);
        separators.choose(&[Delimiter::Comma, Delimiter::Space]);
        assert_eq!(
            (separators.tab, separators.comma, separators.space),
            (false, true, true)
        );
        assert!(separators.other_on);
    }

    #[test]
    fn the_break_proposal_counts_characters_and_picks_the_longest_line_by_characters() {
        let rows = vec![
            row("\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}  x", &[]),
            row("abcdefghijklmn  y", &[]),
        ];
        let preview = cap_preview(rows);
        assert_eq!(preview.longest, 17);
        assert_eq!(preview.longest_line, "abcdefghijklmn  y");
        assert_eq!(propose_breaks(&preview.longest_line), [14]);
        assert_eq!(propose_breaks("\u{e9}\u{e9}  ab   c"), [2, 6]);
        assert_eq!(propose_breaks("  a  b"), [3]);
    }

    #[test]
    fn single_spaces_and_trailing_spaces_get_no_break() {
        assert_eq!(propose_breaks("one two three"), Vec::<u32>::new());
        assert_eq!(propose_breaks("name   "), Vec::<u32>::new());
        assert_eq!(propose_breaks(""), Vec::<u32>::new());
    }

    #[test]
    fn the_preview_keeps_the_real_width_but_cuts_what_one_row_can_hold() {
        let long = "x".repeat(RULER_COLUMNS + 100);
        let pieces: Vec<String> = (0..100).map(|_| long.clone()).collect();
        let many = PreviewRow {
            text: long.clone(),
            is_text: true,
            pieces,
        };
        let preview = cap_preview(vec![many]);
        assert_eq!(preview.widest, 100);
        assert_eq!(preview.rows[0].pieces.len(), 64);
        assert_eq!(preview.rows[0].pieces[0].chars().count(), 200);
        assert_eq!(preview.rows[0].text.chars().count(), RULER_COLUMNS);
        assert_eq!(preview.longest, RULER_COLUMNS);
    }

    #[test]
    fn rows_that_are_not_text_neither_set_the_width_nor_the_ruler() {
        let number = PreviewRow {
            text: "12345678901234567890".to_string(),
            is_text: false,
            pieces: Vec::new(),
        };
        let preview = cap_preview(vec![number, row("a;b", &["a", "b"])]);
        assert_eq!(preview.widest, 2);
        assert_eq!(preview.longest_line, "a;b");
    }

    #[test]
    fn each_step_starts_on_its_first_control() {
        assert_eq!(first_control(Step::One, Kind::Delimited), Control::Choice);
        assert_eq!(first_control(Step::One, Kind::FixedWidth), Control::Choice);
        assert_eq!(
            first_control(Step::Two, Kind::Delimited),
            Control::Delimiters
        );
        assert_eq!(first_control(Step::Two, Kind::FixedWidth), Control::Ruler);
        assert_eq!(
            first_control(Step::Three, Kind::Delimited),
            Control::Columns
        );
    }
}
