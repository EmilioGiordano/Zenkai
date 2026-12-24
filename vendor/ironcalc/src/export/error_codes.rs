use ironcalc_base::expressions::token::Error;

/// What a file holds for the errors Excel has no code for. Excel itself stores `#SPILL!` and
/// `#CALC!` this way, and refuses the whole file for a code it does not know.
const WITHOUT_CODE: &str = "#VALUE!";

/// `None` for the errors of IronCalc alone and for those newer than the file format.
pub(super) fn excel_code(error: &Error) -> Option<&'static str> {
    match error {
        Error::REF => Some("#REF!"),
        Error::NAME => Some("#NAME?"),
        Error::VALUE => Some("#VALUE!"),
        Error::DIV => Some("#DIV/0!"),
        Error::NA => Some("#N/A"),
        Error::NUM => Some("#NUM!"),
        Error::NULL => Some("#NULL!"),
        Error::ERROR | Error::NIMPL | Error::SPILL | Error::CALC | Error::CIRC => None,
    }
}

pub(super) fn written_code(error: &Error) -> &'static str {
    excel_code(error).unwrap_or(WITHOUT_CODE)
}

/// Whether Excel takes `text` as the value of an error cell.
pub(super) fn is_excel_code(text: &str) -> bool {
    matches!(
        text,
        "#REF!"
            | "#NAME?"
            | "#VALUE!"
            | "#DIV/0!"
            | "#N/A"
            | "#NUM!"
            | "#NULL!"
            | "#GETTING_DATA"
    )
}
