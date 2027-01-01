#![allow(clippy::unwrap_used)]

use crate::expressions::lexer::{Lexer, LexerMode};
use crate::expressions::token::TokenType::{self, *};
use crate::language::get_language;
use crate::locale::get_locale;

fn tokens(formula: &str, mode: LexerMode) -> Vec<TokenType> {
    let locale = get_locale("en").unwrap();
    let language = get_language("en").unwrap();
    let mut lexer = Lexer::new(formula, mode, locale, language);
    let mut tokens = Vec::new();
    loop {
        match lexer.next_token() {
            EOF => return tokens,
            token => tokens.push(token),
        }
    }
}

#[test]
fn a_sheet_of_another_workbook_reads_as_its_quoted_form() {
    for (mode, cell, range) in [
        (LexerMode::A1, "B$3", "$A$1:B3"),
        (LexerMode::R1C1, "R3C[1]", "R1C1:R[2]C[1]"),
    ] {
        for sheet in ["[1]Sheet1", "[12]Año_2.b", "[1]2024"] {
            for cells in [cell, range] {
                let formula = format!("{sheet}!{cells}*2");
                let read = tokens(&formula, mode.clone());
                assert_eq!(
                    read,
                    tokens(&format!("'{sheet}'!{cells}*2"), mode.clone()),
                    "{formula}"
                );
                assert_eq!(read.len(), 3, "{formula}");
                assert!(
                    matches!(
                        &read[0],
                        Reference { sheet: Some(name), .. } | Range { sheet: Some(name), .. }
                            if name == sheet
                    ),
                    "{formula}"
                );
            }
        }
    }
}

#[test]
fn other_brackets_stay_brackets() {
    for formula in [
        "[1]",
        "[1",
        "[",
        "[]Sheet1!A1",
        "[1]!Rate",
        "[1]Jan:Mar!A1",
        "[Book.xlsx]Sheet1!A1",
        "[1]Sheet1",
        "[1]*2",
    ] {
        for mode in [LexerMode::A1, LexerMode::R1C1] {
            assert_eq!(tokens(formula, mode)[0], LeftBracket, "{formula}");
        }
    }
}

#[test]
fn a_sheet_called_as_a_column_starts_a_reference_over_several_sheets() {
    for first in ["Jan", "c", "XFD"] {
        for last in ["Dec", "Sheet_3.b", "Año"] {
            let formula = format!("{first}:{last}!B2*2");
            let read = tokens(&formula, LexerMode::A1);
            assert_eq!(read[..2], [Ident(first.to_string()), Colon], "{formula}");
            assert!(
                matches!(&read[2], Reference { sheet: Some(name), .. } if name == last),
                "{formula}"
            );
        }
    }
    for columns in ["Jan:Dec", "A:B", "Jan:Dec*Sheet1!A1"] {
        let read = tokens(columns, LexerMode::A1);
        assert!(matches!(read[0], Range { sheet: None, .. }), "{columns}");
    }
}
