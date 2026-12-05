#![forbid(unsafe_code)]

use zenkai_types::Language;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Separators {
    pub decimal: char,
    pub group: char,
}

pub const ENGLISH: Separators = Separators {
    decimal: '.',
    group: ',',
};

pub const SPANISH: Separators = Separators {
    decimal: ',',
    group: '.',
};

impl Separators {
    pub fn of(language: Language) -> Separators {
        match language {
            Language::English => ENGLISH,
            Language::Spanish => SPANISH,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Affix {
    Plain,
    Percent,
    Currency,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParsedNumber {
    pub value: f64,
    pub affix: Affix,
    pub significant_digits: usize,
    pub leading_zero: bool,
    pub canonical: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    LossyZeros,
    LossyDigits,
    Ambiguous,
}

const MAX_NUMBER_TEXT_LEN: usize = 256;

pub fn parse_number_text(text: &str, separators: Separators) -> Option<ParsedNumber> {
    let trimmed = text.trim();
    if trimmed.len() > MAX_NUMBER_TEXT_LEN {
        return None;
    }
    if trimmed.is_empty()
        || trimmed.starts_with('\'')
        || trimmed.starts_with('=')
        || trimmed.starts_with('#')
        || trimmed.eq_ignore_ascii_case("true")
        || trimmed.eq_ignore_ascii_case("false")
    {
        return None;
    }
    let (body, shape, negative) = strip_affixes(trimmed)?;
    let amount = parse_amount(body, separators)?;
    if negative && amount.negative {
        return None;
    }
    let mut value = match shape.affix {
        Affix::Plain | Affix::Currency => amount.value,
        Affix::Percent => amount.value / 100.0,
    };
    if negative {
        value = -value;
    }
    if !value.is_finite() {
        return None;
    }
    Some(ParsedNumber {
        value,
        affix: shape.affix,
        significant_digits: amount.significant_digits,
        leading_zero: amount.leading_zero,
        canonical: canonical_input(&amount, negative, &shape),
    })
}

struct AffixShape {
    affix: Affix,
    currency_prefix: Option<&'static str>,
    currency_suffix: Option<&'static str>,
}

fn strip_affixes(text: &str) -> Option<(&str, AffixShape, bool)> {
    let (body, negative) = match text
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
    {
        Some(inner) => (inner.trim(), true),
        None => (text, false),
    };
    if negative && body.starts_with(['-', '+']) {
        return None;
    }
    let (body, percent) = match body.strip_suffix('%') {
        Some(inner) => (inner, true),
        None => (body, false),
    };
    let (body, prefix, suffix, currency_negative) = strip_currency(body.trim());
    if body.trim().is_empty() {
        return None;
    }
    // Typed into a cell it stays text, so a conversion could not turn it into a number.
    if percent && (prefix.is_some() || suffix.is_some()) {
        return None;
    }
    let negative = negative || currency_negative;
    let affix = if percent {
        Affix::Percent
    } else if prefix.is_some() || suffix.is_some() {
        Affix::Currency
    } else {
        Affix::Plain
    };
    Some((
        body,
        AffixShape {
            affix,
            currency_prefix: prefix,
            currency_suffix: suffix,
        },
        negative,
    ))
}

fn strip_currency(text: &str) -> (&str, Option<&'static str>, Option<&'static str>, bool) {
    for symbol in ["$", "€"] {
        if let Some(rest) = text.strip_prefix(&format!("-{symbol}")) {
            return (rest, Some(symbol), None, true);
        }
        if let Some(rest) = text.strip_prefix(symbol) {
            return (rest, Some(symbol), None, false);
        }
        if let Some(rest) = text.strip_suffix(symbol) {
            return (rest, None, Some(symbol), false);
        }
    }
    (text, None, None, false)
}

struct Amount {
    value: f64,
    significant_digits: usize,
    leading_zero: bool,
    digits: String,
    decimals: usize,
    exponent: String,
    negative: bool,
}

fn parse_amount(body: &str, separators: Separators) -> Option<Amount> {
    let body = body.trim();
    if body.is_empty() {
        return None;
    }
    let (negative, rest) = match body.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, body.strip_prefix('+').unwrap_or(body)),
    };
    if rest.is_empty() {
        return None;
    }
    let chars: Vec<char> = rest.chars().collect();
    if chars
        .first()
        .is_some_and(|first| *first == separators.group)
    {
        return None;
    }
    let mut digits = String::new();
    let mut groups = Vec::new();
    let mut position = 0;
    while position < chars.len() {
        let current = chars[position];
        if current.is_ascii_digit() {
            digits.push(current);
        } else if current == separators.group {
            groups.push(digits.len());
        } else {
            break;
        }
        position += 1;
    }
    if digits.is_empty() {
        return None;
    }
    for index in &groups {
        if !(digits.len() - index).is_multiple_of(3) {
            return None;
        }
    }
    let integer = digits.clone();
    let mut decimals = 0;
    if position < chars.len() && chars[position] == separators.decimal {
        position += 1;
        while position < chars.len() && chars[position].is_ascii_digit() {
            digits.push(chars[position]);
            position += 1;
        }
        decimals = digits.len() - integer.len();
    }
    let mut exponent = String::new();
    if position + 1 < chars.len() && (chars[position] == 'e' || chars[position] == 'E') {
        let next = chars[position + 1];
        if next == '-' || next == '+' || next.is_ascii_digit() {
            exponent.push('e');
            exponent.push(next);
            position += 2;
            let mut exponent_digits = u32::from(next.is_ascii_digit());
            while position < chars.len() && chars[position].is_ascii_digit() {
                exponent.push(chars[position]);
                exponent_digits += 1;
                position += 1;
            }
            if exponent_digits == 0 {
                return None;
            }
        }
    }
    if position != chars.len() {
        return None;
    }
    let mut plain = if negative { "-" } else { "" }.to_string();
    if decimals > 0 {
        let split = digits.len() - decimals;
        plain.push_str(&digits[..split]);
        plain.push('.');
        plain.push_str(&digits[split..]);
    } else {
        plain.push_str(&digits);
    }
    plain.push_str(&exponent);
    let value = plain.parse::<f64>().ok()?;
    if !value.is_finite() {
        return None;
    }
    let stripped = digits.trim_start_matches('0');
    let significant_digits = if stripped.is_empty() {
        1
    } else {
        stripped.len()
    };
    let leading_zero = integer.len() > 1 && integer.starts_with('0');
    Some(Amount {
        value,
        significant_digits,
        leading_zero,
        digits,
        decimals,
        exponent,
        negative,
    })
}

fn canonical_input(amount: &Amount, negative: bool, shape: &AffixShape) -> String {
    let mut out = String::new();
    if let Some(prefix) = shape.currency_prefix {
        out.push_str(prefix);
    }
    // After the currency: IronCalc drops a sign before it when there is an exponent.
    if negative || amount.negative {
        out.push('-');
    }
    if amount.decimals > 0 {
        let split = amount.digits.len() - amount.decimals;
        out.push_str(&amount.digits[..split]);
        out.push('.');
        out.push_str(&amount.digits[split..]);
    } else {
        out.push_str(&amount.digits);
    }
    out.push_str(&amount.exponent);
    if let Some(suffix) = shape.currency_suffix {
        out.push_str(suffix);
    }
    if shape.affix == Affix::Percent {
        out.push('%');
    }
    out
}

pub fn skip_reason(parsed: &ParsedNumber, ambiguous: bool) -> Option<SkipReason> {
    if parsed.leading_zero {
        Some(SkipReason::LossyZeros)
    } else if parsed.significant_digits > 15 {
        Some(SkipReason::LossyDigits)
    } else if ambiguous {
        Some(SkipReason::Ambiguous)
    } else {
        None
    }
}

pub fn parses_under_other_locale(text: &str, separators: Separators) -> Option<f64> {
    let other = if separators == ENGLISH {
        SPANISH
    } else {
        ENGLISH
    };
    parse_number_text(text, other).map(|parsed| parsed.value)
}

pub fn is_ambiguous_text(text: &str, separators: Separators, value: f64) -> bool {
    match parses_under_other_locale(text, separators) {
        Some(other) => (other - value).abs() > f64::EPSILON * value.abs().max(1.0),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parses(text: &str) -> Option<f64> {
        parse_number_text(text, ENGLISH).map(|parsed| parsed.value)
    }

    #[test]
    fn plain_and_signed_numbers_parse() {
        assert_eq!(parses("49"), Some(49.0));
        assert_eq!(parses(" 30 "), Some(30.0));
        assert_eq!(parses("-5"), Some(-5.0));
        assert_eq!(parses("+5"), Some(5.0));
        assert_eq!(parses("1E3"), Some(1000.0));
        assert_eq!(parses("1,234.50"), Some(1234.5));
    }

    #[test]
    fn overlong_text_is_rejected_before_parsing() {
        assert_eq!(parses(&"1".repeat(300)), None);
    }

    #[test]
    fn bad_grouping_is_not_a_number() {
        assert_eq!(parses("1,23.4"), None);
        assert_eq!(parses("12 apples"), None);
        assert_eq!(parses("not-a-number"), None);
        assert_eq!(parses(""), None);
        assert_eq!(parses("2024-03-02"), None);
        assert_eq!(parses("12/31/2020"), None);
    }

    #[test]
    fn currency_and_percent_parse() {
        assert_eq!(parses("$1,200"), Some(1200.0));
        assert_eq!(parses("12%"), Some(0.12));
        assert_eq!(parses("-$100"), Some(-100.0));
        assert_eq!(parses("$-345"), Some(-345.0));
        assert_eq!(parses("101.348 €"), Some(101.348));
    }

    #[test]
    fn text_typing_would_not_read_as_a_number_does_not_parse() {
        for text in ["$12%", "12€%", "-$12%", "($12%)", "-$-5", "($-5)"] {
            assert_eq!(parses(text), None, "{text}");
        }
    }

    #[test]
    fn parenthesized_negatives_parse() {
        assert_eq!(parses("(120)"), Some(-120.0));
        assert_eq!(parses("(8)"), Some(-8.0));
    }

    #[test]
    fn booleans_errors_and_formulas_are_not_numbers() {
        assert_eq!(parses("TRUE"), None);
        assert_eq!(parses("false"), None);
        assert_eq!(parses("=TEXT(5,\"0\")"), None);
        assert_eq!(parses("#DIV/0!"), None);
        assert_eq!(parses("'12"), None);
    }

    #[test]
    fn lossy_text_is_detected() {
        let zeros = parse_number_text("0049", ENGLISH).unwrap();
        assert!(zeros.leading_zero);
        assert_eq!(skip_reason(&zeros, false), Some(SkipReason::LossyZeros));
        let long = parse_number_text("12345678901234567", ENGLISH).unwrap();
        assert_eq!(long.significant_digits, 17);
        assert_eq!(skip_reason(&long, false), Some(SkipReason::LossyDigits));
        let tiny = parse_number_text("0.00000000000000001", ENGLISH).unwrap();
        assert_eq!(skip_reason(&tiny, false), None);
    }

    #[test]
    fn ambiguous_separators_are_detected() {
        let dot = parse_number_text("1.234", ENGLISH).unwrap();
        assert_eq!(dot.value, 1.234);
        assert!(is_ambiguous_text("1.234", ENGLISH, dot.value));
        let comma = parse_number_text("1,234", ENGLISH).unwrap();
        assert_eq!(comma.value, 1234.0);
        assert!(is_ambiguous_text("1,234", ENGLISH, comma.value));
        assert!(!is_ambiguous_text("1,234.50", ENGLISH, 1234.5));
        assert!(!is_ambiguous_text("49", ENGLISH, 49.0));
    }

    #[test]
    fn canonical_inputs_stay_in_english_form() {
        let parsed = parse_number_text("1,234.50", ENGLISH).unwrap();
        assert_eq!(parsed.canonical, "1234.50");
        let parsed = parse_number_text("1.234,50", SPANISH).unwrap();
        assert_eq!(parsed.canonical, "1234.50");
        let parsed = parse_number_text("$1,200", ENGLISH).unwrap();
        assert_eq!(parsed.canonical, "$1200");
        let parsed = parse_number_text("12%", ENGLISH).unwrap();
        assert_eq!(parsed.canonical, "12%");
        let parsed = parse_number_text("12,5%", SPANISH).unwrap();
        assert_eq!(parsed.canonical, "12.5%");
        let parsed = parse_number_text("-$100", ENGLISH).unwrap();
        assert_eq!(parsed.canonical, "$-100");
        let parsed = parse_number_text("$-345", ENGLISH).unwrap();
        assert_eq!(parsed.canonical, "$-345");
        let parsed = parse_number_text("(120)", ENGLISH).unwrap();
        assert_eq!(parsed.canonical, "-120");
        let parsed = parse_number_text("101.348 €", ENGLISH).unwrap();
        assert_eq!(parsed.canonical, "101.348€");
    }
}
