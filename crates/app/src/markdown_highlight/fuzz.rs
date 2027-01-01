// Structured fuzzing of the colors of the Markdown editor: whatever a document holds, its marks
// stay in order, inside the text and between whole characters.
use gpui_kit::component::input::{HighlightStyleResolver, InputHighlighter, Rope};
use gpui_kit::{HighlightStyle, Hsla};
use proptest::prelude::*;

use super::blocks::{next_fence, scan_line};
use super::{MAX_HIGHLIGHTED_BYTES, MarkdownHighlighter};

const PIECES: &[&str] = &[
    "> ", ">", "- ", "12. ", "1)", "#", "# ", "*", "**", "_", "__", "`", "``", "```", "~~~~", "[",
    "]", "](", ")", "![", "\\", " ", "    ", "\t", "\r", "\n", "\r\n", "\u{2028}", "\u{85}", "a",
    "ñ", "€", "😀", "e\u{301}", "---",
];

// Marks differ by the length of their name; the two of the same length differ in italics.
struct ColorPerName;

impl HighlightStyleResolver for ColorPerName {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        Some(HighlightStyle {
            color: Some(Hsla {
                h: name.len() as f32 / 100.0,
                s: 1.0,
                l: 0.5,
                a: 1.0,
            }),
            ..HighlightStyle::default()
        })
    }
}

fn pieces(most: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(PIECES.to_vec()), 0..most)
        .prop_map(|pieces| pieces.concat())
}

fn document() -> impl Strategy<Value = String> {
    let long = (
        pieces(20),
        prop::sample::select(PIECES.to_vec()),
        pieces(20),
    )
        .prop_map(|(before, piece, after)| {
            before + &piece.repeat(MAX_HIGHLIGHTED_BYTES / piece.len() + 1) + &after
        });
    prop_oneof![30 => pieces(80), 1 => long]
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
    fn the_marks_of_a_line_are_in_order_and_between_whole_characters(text in document()) {
        let mut open = None;
        for line in text.split('\n') {
            let mut reached = 0;
            for (span, token) in scan_line(line, open) {
                prop_assert!(span.start >= reached && span.end > span.start, "{line:?} {token:?}");
                prop_assert!(line.get(span.clone()).is_some(), "{line:?} {token:?}");
                reached = span.end;
            }
            open = next_fence(line, open);
        }
    }

    #[test]
    fn the_colors_of_any_part_of_a_document_end_between_characters(
        text in document(),
        from in any::<prop::sample::Index>(),
        to in any::<prop::sample::Index>(),
    ) {
        let ends = [from, to].map(|end| boundary(&text, end.index(text.len() + 1)));
        let asked = ends[0].min(ends[1])..ends[0].max(ends[1]);
        for (run, _) in highlighter(&text).styles(&asked, &ColorPerName) {
            prop_assert!(text.get(run).is_some());
        }
    }

    // The editor asks for what is on screen, and scrolling goes up as well as down.
    #[test]
    fn a_line_has_the_same_colors_in_whatever_order_the_lines_are_asked(
        (text, order) in document().prop_flat_map(|text| {
            let mut start = 0;
            let lines: Vec<_> = text
                .split_inclusive('\n')
                .map(|line| {
                    let from = start;
                    start += line.len();
                    from..start
                })
                .collect();
            (Just(text), Just(lines).prop_shuffle())
        }),
    ) {
        let whole: Vec<HighlightStyle> = highlighter(&text)
            .styles(&(0..text.len()), &ColorPerName)
            .into_iter()
            .flat_map(|(run, style)| run.map(move |_| style))
            .collect();
        let scrolled = highlighter(&text);
        for line in order {
            for (run, style) in scrolled.styles(&line, &ColorPerName) {
                prop_assert!(whole[run].iter().all(|expected| *expected == style));
            }
        }
    }
}
