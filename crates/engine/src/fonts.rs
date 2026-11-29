use ironcalc::base::types::FontUnderline;
use zenkai_types::Underline;

pub(crate) fn underline_of(kind: FontUnderline) -> Underline {
    match kind {
        FontUnderline::None => Underline::None,
        FontUnderline::Single => Underline::Single,
        FontUnderline::Double => Underline::Double,
        FontUnderline::SingleAccounting => Underline::SingleAccounting,
        FontUnderline::DoubleAccounting => Underline::DoubleAccounting,
    }
}
