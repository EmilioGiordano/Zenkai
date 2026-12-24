#![allow(clippy::unwrap_used)]

use crate::expressions::{
    lexer::{Lexer, LexerError, LexerMode},
    token::{TableReference, TableSpecifier, TokenType::*},
};
use crate::language::get_language;
use crate::locale::get_locale;

fn new_lexer(formula: &str) -> Lexer<'_> {
    let locale = get_locale("en").unwrap();
    let language = get_language("en").unwrap();
    Lexer::new(formula, LexerMode::A1, locale, language)
}

#[test]
fn table_this_row() {
    let mut lx = new_lexer("tbInfo[[#This Row], [Jan]:[Dec]]");
    assert_eq!(
        lx.next_token(),
        StructuredReference {
            table_name: "tbInfo".to_string(),
            specifier: Some(TableSpecifier::ThisRow),
            table_reference: Some(TableReference::RangeReference((
                "Jan".to_string(),
                "Dec".to_string()
            )))
        }
    );
    assert_eq!(lx.next_token(), EOF);
}

#[test]
fn table_no_specifier() {
    let mut lx = new_lexer("tbInfo[December]");
    assert_eq!(
        lx.next_token(),
        StructuredReference {
            table_name: "tbInfo".to_string(),
            specifier: None,
            table_reference: Some(TableReference::ColumnReference("December".to_string()))
        }
    );
    assert_eq!(lx.next_token(), EOF);
}

#[test]
fn table_no_specifier_white_spaces() {
    let mut lx = new_lexer("tbInfo[[First Month]]");
    assert_eq!(
        lx.next_token(),
        StructuredReference {
            table_name: "tbInfo".to_string(),
            specifier: None,
            table_reference: Some(TableReference::ColumnReference("First Month".to_string()))
        }
    );
    assert_eq!(lx.next_token(), EOF);
}

#[test]
fn table_totals_no_reference() {
    let mut lx = new_lexer("tbInfo[#Totals]");
    assert_eq!(
        lx.next_token(),
        StructuredReference {
            table_name: "tbInfo".to_string(),
            specifier: Some(TableSpecifier::Totals),
            table_reference: None
        }
    );
    assert_eq!(lx.next_token(), EOF);
}

#[test]
fn table_named_like_a_cell() {
    let mut lx = new_lexer("Tbl1[[#Data],[Qty]]+Tbl1");
    assert_eq!(
        lx.next_token(),
        StructuredReference {
            table_name: "Tbl1".to_string(),
            specifier: Some(TableSpecifier::Data),
            table_reference: Some(TableReference::ColumnReference("Qty".to_string()))
        }
    );
    assert!(matches!(lx.next_token(), Addition(_)));
    assert!(matches!(lx.next_token(), Reference { .. }));
    assert_eq!(lx.next_token(), EOF);
}

#[test]
fn empty_brackets_name_the_whole_table() {
    for table_name in ["tbInfo", "Tbl1"] {
        for mode in [LexerMode::A1, LexerMode::R1C1] {
            let formula = format!("{table_name}[]");
            let mut lx = new_lexer(&formula);
            lx.set_lexer_mode(mode);
            assert_eq!(
                lx.next_token(),
                StructuredReference {
                    table_name: table_name.to_string(),
                    specifier: None,
                    table_reference: None
                },
                "{formula}"
            );
            assert_eq!(lx.next_token(), EOF, "{formula}");
        }
    }
}

#[test]
fn cell_before_an_open_bracket_stays_a_cell() {
    let mut lx = new_lexer("A1[");
    assert_eq!(
        lx.next_token(),
        Reference {
            sheet: None,
            row: 1,
            column: 1,
            absolute_column: false,
            absolute_row: false,
        }
    );
    assert_eq!(lx.next_token(), LeftBracket);
    assert_eq!(lx.next_token(), EOF);
}

#[test]
fn lowercase_table_named_like_a_cell() {
    let mut lx = new_lexer("tbl1[qty]");
    assert_eq!(
        lx.next_token(),
        StructuredReference {
            table_name: "tbl1".to_string(),
            specifier: None,
            table_reference: Some(TableReference::ColumnReference("qty".to_string()))
        }
    );
    assert_eq!(lx.next_token(), EOF);
}

#[test]
fn last_cell_alone_stays_a_cell() {
    let mut lx = new_lexer("XFD1048576");
    assert_eq!(
        lx.next_token(),
        Reference {
            sheet: None,
            row: 1048576,
            column: 16384,
            absolute_column: false,
            absolute_row: false,
        }
    );
    assert_eq!(lx.next_token(), EOF);
}

// Stored formulas are R1C1 and keep their structured references, while R[1]C[1] and R2C[1]
// still start references.
#[test]
fn r1c1_mode_reads_tables_but_not_relative_references() {
    for table_name in ["Tbl1", "Sales", "Rate"] {
        let formula = format!("{table_name}[Qty]");
        let mut lx = new_lexer(&formula);
        lx.set_lexer_mode(LexerMode::R1C1);
        assert_eq!(
            lx.next_token(),
            StructuredReference {
                table_name: table_name.to_string(),
                specifier: None,
                table_reference: Some(TableReference::ColumnReference("Qty".to_string()))
            },
            "{formula}"
        );
        assert_eq!(lx.next_token(), EOF, "{formula}");
    }

    let mut lx = new_lexer("Tbl1[[#Data],[Qty]]+Tbl1[#Totals]");
    lx.set_lexer_mode(LexerMode::R1C1);
    assert_eq!(
        lx.next_token(),
        StructuredReference {
            table_name: "Tbl1".to_string(),
            specifier: Some(TableSpecifier::Data),
            table_reference: Some(TableReference::ColumnReference("Qty".to_string()))
        }
    );
    assert!(matches!(lx.next_token(), Addition(_)));
    assert_eq!(
        lx.next_token(),
        StructuredReference {
            table_name: "Tbl1".to_string(),
            specifier: Some(TableSpecifier::Totals),
            table_reference: None
        }
    );
    assert_eq!(lx.next_token(), EOF);

    let mut lx = new_lexer("R[1]C[1]");
    lx.set_lexer_mode(LexerMode::R1C1);
    assert_eq!(
        lx.next_token(),
        Reference {
            sheet: None,
            row: 1,
            column: 1,
            absolute_column: false,
            absolute_row: false,
        }
    );
    assert_eq!(lx.next_token(), EOF);

    let mut lx = new_lexer("R2C[1]");
    lx.set_lexer_mode(LexerMode::R1C1);
    assert_eq!(
        lx.next_token(),
        Reference {
            sheet: None,
            row: 2,
            column: 1,
            absolute_column: false,
            absolute_row: true,
        }
    );
    assert_eq!(lx.next_token(), EOF);
}

#[test]
fn table_reference_without_its_closing_bracket_is_illegal() {
    let mut lx = new_lexer("tbInfo[Qty");
    assert_eq!(
        lx.next_token(),
        Illegal(LexerError {
            position: 7,
            message: "Invalid structured reference".to_string(),
        })
    );
    assert_eq!(lx.next_token(), EOF);
}
