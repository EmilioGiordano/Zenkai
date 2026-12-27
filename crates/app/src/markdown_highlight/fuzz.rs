// Structured fuzzing of the colors of the Markdown editor: whatever a document holds, its marks
// stay in order, inside the text and between whole characters.
use gpui_kit::HighlightStyle;
use gpui_kit::component::input::{HighlightStyleResolver, InputHighlighter, Rope};
use proptest::prelude::*;

use super::MarkdownHighlighter;

const PIECES: &[&str] = &[
    "> ", ">", "- ", "12. ", "1)", "#", "# ", "*", "**", "_", "__", "`", "``", "```", "~~~~", "[",
    "]", "](", ")", "![", "\\", " ", "    ", "\t", "\r", "\n", "\r\n", "\u{2028}", "\u{85}", "a",
    "ñ", "€", "😀", "e\u{301}", "---",
];

struct NoStyles;

impl HighlightStyleResolver for NoStyles {
    fn style(&self, _: &str) -> Option<HighlightStyle> {
        None
    }
}

fn document() -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(PIECES.to_vec()), 0..80)
        .prop_map(|pieces| pieces.concat())
}

fn highlighter(text: &str) -> MarkdownHighlighter {
    let mut highlighter = MarkdownHighlighter::new();
    highlighter.text = Rope::from(text);
    highlighter
}

fn boundary(text: &str, at: usize) -> usize {
    (0..=at)
        .rev()
        .find(|at| text.is_char_boundary(*at))
        .unwrap_or(0)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 3000, ..ProptestConfig::default() })]

    #[test]
    fn the_marks_of_any_part_of_a_document_cover_it_in_order(
        text in document(),
        from in any::<prop::sample::Index>(),
        to in any::<prop::sample::Index>(),
    ) {
        let ends = [from, to].map(|end| boundary(&text, end.index(text.len() + 1)));
        let asked = ends[0].min(ends[1])..ends[0].max(ends[1]);
        let mut reached = asked.start;
        for (run, _) in highlighter(&text).styles(&asked, &NoStyles) {
            prop_assert_eq!(run.start, reached);
            prop_assert!(run.end > run.start);
            prop_assert!(text.is_char_boundary(run.end));
            reached = run.end;
        }
        prop_assert_eq!(reached, asked.end);
    }

    // The editor asks for what is on screen, so a color cannot depend on what was asked before.
    #[test]
    fn a_line_is_colored_the_same_alone_and_with_the_lines_above(text in document()) {
        let whole = highlighter(&text);
        let all = whole.styles(&(0..text.len()), &NoStyles);
        let mut start = 0;
        for line in text.split_inclusive('\n') {
            let asked = start..start + line.len();
            let alone = highlighter(&text).styles(&asked, &NoStyles);
            for (run, style) in alone {
                for at in run {
                    let above = all.iter().find(|(run, _)| run.contains(&at));
                    prop_assert_eq!(above.map(|(_, style)| style), Some(&style));
                }
            }
            start = asked.end;
        }
    }
}
