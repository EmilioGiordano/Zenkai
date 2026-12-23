#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use crate::expressions::parser::move_formula::{move_formula, moved_node, MoveContext};
use crate::expressions::parser::stringify::to_localized_string;
use crate::expressions::parser::structured_reference::any_node;
use crate::expressions::parser::tests::utils::new_parser;
use crate::expressions::parser::{Node, Parser};
use crate::expressions::types::{Area, CellReferenceRC};
use crate::language::get_language;
use crate::locale::get_locale;

const CASES: usize = 4_000;
const MAX_DEPTH: usize = 4;

// The cut moves C2:F6 of Sheet1 to M12, and the formula in H9 stays.
const CUT: Area = Area {
    sheet: 0,
    row: 2,
    column: 3,
    width: 4,
    height: 5,
};
const FAR: Area = Area {
    sheet: 0,
    row: 900,
    column: 90,
    width: 2,
    height: 2,
};

// Each reference with what the cut makes of it.
const CELLS: [(&str, &str); 9] = [
    ("C2", "M12"),
    ("$D$5", "$N$15"),
    ("F$6", "P$16"),
    ("$E3", "$O13"),
    ("Sheet1!D4", "Sheet1!N14"),
    ("B2", "B2"),
    ("$G$7", "$G$7"),
    ("'My sheet'!D4", "'My sheet'!D4"),
    ("Missing!D4", "Missing!D4"),
];
const RANGES: [(&str, &str); 7] = [
    ("C2:F6", "M12:P16"),
    ("$D$3:E4", "$N$13:O14"),
    ("Sheet1!C2:C4", "Sheet1!M12:M14"),
    ("B2:D3", "B2:D3"),
    ("C:C", "C:C"),
    ("3:4", "3:4"),
    ("Missing!C2:D3", "Missing!C2:D3"),
];
const CONSTANTS: [&str; 17] = [
    "2",
    "0.5",
    "1E+20",
    "TRUE",
    "FALSE",
    "\"\"",
    "\"C2, \"\"x\"\"; {1}\"",
    "#N/A",
    "#DIV/0!",
    "{1,2}",
    "{1,2;3,4}",
    "{-1.5,TRUE;\"a\"\"b\",#N/A}",
    "{1;2;3}",
    "Rate",
    "undefined_name",
    "LAMBDA(x,[y],IF(ISOMITTED(y),x,x+y))(1,2)",
    "LET(a,2,b,a+1,a*b)",
];

struct Random(u64);

impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }

    fn of<T: Copy>(&mut self, options: &[T]) -> T {
        options[self.below(options.len())]
    }
}

type Texts = (String, String);

fn both(text: &str) -> Texts {
    (text.to_string(), text.to_string())
}

fn wrapped(before: &str, (cut, moved): Texts, after: &str) -> Texts {
    (
        format!("{before}{cut}{after}"),
        format!("{before}{moved}{after}"),
    )
}

fn joined(left: Texts, between: &str, right: Texts) -> Texts {
    (
        format!("{}{between}{}", left.0, right.0),
        format!("{}{between}{}", left.1, right.1),
    )
}

fn pair((cut, moved): (&str, &str)) -> Texts {
    (cut.to_string(), moved.to_string())
}

// A formula as it is before and after the cut.
fn formula(random: &mut Random, depth: usize) -> Texts {
    if depth == 0 {
        return match random.below(3) {
            0 => both(random.of(&CONSTANTS)),
            _ => pair(random.of(&CELLS)),
        };
    }
    let inner = depth - 1;
    match random.below(12) {
        0 => both(random.of(&CONSTANTS)),
        1 => pair(random.of(&CELLS)),
        2 => wrapped("SUM(", pair(random.of(&RANGES)), ")"),
        3 => wrapped("(", formula(random, inner), ")"),
        4 => wrapped("-", formula(random, inner), ""),
        5 => wrapped("", formula(random, inner), "%"),
        6 | 7 => {
            let operator = random.of(&["+", "-", "*", "/", "^", "&", "=", "<>", "<", ">="]);
            let left = formula(random, inner);
            joined(left, operator, formula(random, inner))
        }
        8 => {
            let name = random.of(&["IF", "LARGE", "_xlfn.UNHEARDOF", "XLOOKUP"]);
            let arguments = joined(formula(random, inner), ",", formula(random, inner));
            wrapped(&format!("{name}("), arguments, ",)")
        }
        9 => match random.below(3) {
            0 => wrapped("@", pair(random.of(&RANGES)), ""),
            1 => wrapped("", pair(random.of(&CELLS)), "#"),
            _ => joined(pair(random.of(&CELLS)), ":", both("INDEX(H1:H9,2)")),
        },
        10 => {
            let value = formula(random, inner);
            let body = joined(both("a*2"), "+", formula(random, inner));
            wrapped("LET(a,", joined(value, ",", body), ")")
        }
        _ => {
            let body = joined(both("x"), "*", formula(random, inner));
            let call = joined(wrapped("LAMBDA(x,", body, ")"), "(", formula(random, inner));
            wrapped("", call, ")")
        }
    }
}

fn holds_parse_error(node: &Node) -> bool {
    any_node(node, &|node| matches!(node, Node::ParseErrorKind { .. }))
}

fn sheets_parser() -> Parser<'static> {
    new_parser(
        vec!["Sheet1".to_string(), "My sheet".to_string()],
        vec![("Rate".to_string(), None, "Sheet1!$C$2".to_string())],
        HashMap::new(),
    )
}

fn at_h9() -> CellReferenceRC {
    CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 9,
        column: 8,
    }
}

fn moving(area: &Area, row_delta: i32, column_delta: i32) -> MoveContext<'_> {
    MoveContext {
        source_sheet_name: "Sheet1",
        row: 9,
        column: 8,
        formula_moves: false,
        area,
        target_sheet: 0,
        target_sheet_name: "Sheet1",
        row_delta,
        column_delta,
    }
}

#[test]
fn a_cut_changes_the_moved_references_and_no_other_text() {
    let mut random = Random(0x704);
    let mut parser = sheets_parser();
    let cell = at_h9();
    let languages: Vec<_> = [("en", "en"), ("de", "en"), ("es", "es"), ("fr", "fr")]
        .into_iter()
        .map(|(locale, language)| (get_locale(locale).unwrap(), get_language(language).unwrap()))
        .collect();
    let mut checked = 0;
    for _ in 0..CASES {
        let depth = 1 + random.below(MAX_DEPTH);
        let (before, after) = formula(&mut random, depth);
        let node = parser.parse(&before, &cell);
        let expected = parser.parse(&after, &cell);
        // A formula that does not parse is kept as text, references and all.
        if holds_parse_error(&node) || holds_parse_error(&expected) {
            continue;
        }
        checked += 1;
        assert!(
            moved_node(&node, &moving(&FAR, 10, 10)).is_none(),
            "{before}"
        );
        assert!(moved_node(&node, &moving(&CUT, 0, 0)).is_none(), "{before}");
        assert_eq!(
            moved_node(&node, &moving(&CUT, 10, 10)).is_some(),
            before != after,
            "{before}"
        );
        for (locale, language) in &languages {
            let text = |node: &Node| to_localized_string(node, &cell, locale, language);
            assert_eq!(
                move_formula(&node, &moving(&FAR, 10, 10), locale, language),
                text(&node)
            );
            assert_eq!(
                move_formula(&node, &moving(&CUT, 10, 10), locale, language),
                text(&expected),
                "{before}"
            );
        }
    }
    assert!(checked > CASES / 2, "only {checked} formulas parsed");
}

#[test]
fn a_formula_that_does_not_parse_is_kept_as_text() {
    let mut parser = sheets_parser();
    for text in ["C2+", "SUM(C2:F6", "C2;D3", "C2 D3"] {
        let node = parser.parse(text, &at_h9());
        assert!(matches!(node, Node::ParseErrorKind { .. }), "{text}");
        assert!(moved_node(&node, &moving(&CUT, 10, 10)).is_none(), "{text}");
    }
}

// Each case says whether the formula moves too, from Sheet1 to 'My sheet'.
#[test]
fn a_cut_to_another_sheet_names_the_sheet_each_reference_reads() {
    let mut parser = sheets_parser();
    let cases = [
        // The formula goes with the cells it reads.
        ("C2+B2", true, "M12+Sheet1!B2"),
        ("Sheet1!C2+Sheet1!B2", true, "'My sheet'!M12+Sheet1!B2"),
        (
            "SUM(C2:F6)+SUM(B2:D3)",
            true,
            "SUM(M12:P16)+SUM(Sheet1!B2:B3)",
        ),
        ("'My sheet'!C2", true, "'My sheet'!C2"),
        // The formula stays on Sheet1.
        ("C2+B2", false, "'My sheet'!M12+B2"),
        (
            "SUM(C2:F6)+SUM(B2:D3)",
            false,
            "SUM('My sheet'!M12:P16)+SUM(B2:B3)",
        ),
        ("Sheet1!C2", false, "'My sheet'!M12"),
        ("'My sheet'!C2", false, "'My sheet'!C2"),
    ];
    for (text, formula_moves, expected) in cases {
        let node = parser.parse(text, &at_h9());
        let context = MoveContext {
            formula_moves,
            target_sheet: 1,
            target_sheet_name: "My sheet",
            ..moving(&CUT, 10, 10)
        };
        let moved = move_formula(
            &node,
            &context,
            get_locale("en").unwrap(),
            get_language("en").unwrap(),
        );
        assert_eq!(moved, expected, "{text}, moves {formula_moves}");
    }
}
