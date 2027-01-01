// The function in the formula of a what-if data table, which Excel shows and never takes.

use ironcalc::base::expressions::lexer::util::get_tokens;
use ironcalc::base::expressions::token::TokenType;

const FUNCTION: &str = "TABLE";

pub(crate) fn calls_table(formula: &str) -> bool {
    let has_the_word = formula
        .as_bytes()
        .windows(FUNCTION.len())
        .any(|word| word.eq_ignore_ascii_case(FUNCTION.as_bytes()));
    has_the_word
        && get_tokens(formula).windows(2).any(|pair| {
            matches!(&pair[0].token, TokenType::Ident(name) if name.eq_ignore_ascii_case(FUNCTION))
                && pair[1].token == TokenType::LeftParenthesis
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_call_of_the_function_counts() {
        for formula in [
            "=TABLE(B1,B2)",
            "=TABLE(,B2)",
            "=(table(B1,))+5",
            "=SUM(1,Table (B1,B2))",
        ] {
            assert!(calls_table(formula), "{formula}");
        }
        for formula in [
            "=LEN(\"TABLE(1)\")",
            "='Table (2)'!A1",
            "=SUM(Table[Table (2)])",
            "=TABLES(1)",
            "=MY.TABLE(1)",
            "=Table+(1)",
            "=SUM(A1)",
        ] {
            assert!(!calls_table(formula), "{formula}");
        }
    }
}
