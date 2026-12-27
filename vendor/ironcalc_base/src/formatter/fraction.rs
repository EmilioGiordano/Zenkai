use crate::locale::Locale;

use super::{
    format::use_group_separator,
    parser::{Fraction, NumberPart, TextToken},
};

// Excel shows an error for a fraction with no whole part and a numerator past these.
const MAX_NUMERATOR: f64 = 2_147_483_646.0;
const MAX_NUMERATOR_OF_WRITTEN_DENOMINATOR: f64 = 32_767.0;

// The digits of a denominator that are looked for: a number holds no more of them.
const MAX_DENOMINATOR_DIGITS: usize = 15;

/// The text of `value` in a section that holds a fraction. None when Excel shows an error.
pub(super) fn fraction_text(
    value: f64,
    part: &NumberPart,
    fraction: &Fraction,
    locale: &Locale,
) -> Option<String> {
    let before = &part.tokens[..fraction.start];
    let above = digit_kinds(&part.tokens[fraction.start..fraction.slash]);
    let below = digit_kinds(&part.tokens[fraction.slash + 1..fraction.end]);
    let whole_kinds = digit_kinds(before);
    let has_whole = !whole_kinds.is_empty();

    let size = value.abs();
    let mut whole = size.floor();
    let (mut numerator, denominator) = match fraction.denominator {
        Some(fixed) => {
            let fixed = f64::from(fixed);
            (((size - whole) * fixed).round(), fixed)
        }
        None => closest_fraction(size - whole, below.len()),
    };
    if !has_whole {
        numerator += whole * denominator;
        let largest = match fraction.denominator {
            Some(_) => MAX_NUMERATOR_OF_WRITTEN_DENOMINATOR,
            None => MAX_NUMERATOR,
        };
        if numerator > largest {
            return None;
        }
    } else if numerator == denominator {
        whole += 1.0;
        numerator = 0.0;
    }
    // With no fraction left, `?` keeps its place empty, `#` takes none and `0` shows 0/1.
    let shows_fraction = !has_whole || numerator > 0.0 || above.contains(&'0');
    let shows_whole = whole > 0.0 || !shows_fraction || whole_kinds.contains(&'0');
    let keeps_place = above.first() == Some(&'?');

    let mut text = String::new();
    if value < 0.0 && (has_whole || numerator > 0.0) {
        text.push('-');
    }
    let whole_digits: Vec<char> = whole.to_string().chars().collect();
    let mut places = whole_kinds.len();
    let mut has_started = false;
    for token in before {
        if let TextToken::Digit(digit) = token {
            if shows_whole {
                let first = if has_started {
                    places
                } else {
                    places.max(whole_digits.len())
                };
                for place in (places..=first).rev() {
                    push_digit(&mut text, &whole_digits, place, digit.kind, part, locale);
                }
            }
            has_started = true;
            places -= 1;
            continue;
        }
        let literal = literal_text(token);
        let separates = has_started && places == 0;
        if separates && !(shows_whole && shows_fraction) {
            if keeps_place {
                push_spaces(&mut text, literal.chars().count());
            }
        } else if shows_whole || !has_started || separates {
            text.push_str(&literal);
        }
    }

    let fixed = fraction.denominator.map(|fixed| fixed.to_string());
    if shows_fraction {
        let numerator = numerator.to_string();
        push_missing_digits(&mut text, &above, numerator.len());
        text.push_str(&numerator);
        text.push('/');
        match fixed {
            Some(fixed) => text.push_str(&fixed),
            None => push_denominator(&mut text, &denominator.to_string(), &below),
        }
    } else if keeps_place {
        let below = fixed.map_or(below.len(), |fixed| fixed.len());
        push_spaces(&mut text, above.len() + 1 + below);
    }
    for token in &part.tokens[fraction.end..] {
        text.push_str(&literal_text(token));
    }
    Some(text)
}

// Excel takes the last convergent of the continued fraction whose denominator fits, which is
// not always the closest one that does: 0.1 as `?/?` is 0, not 1/9.
fn closest_fraction(value: f64, digits: usize) -> (f64, f64) {
    let digits = digits.min(MAX_DENOMINATOR_DIGITS);
    let largest = 10.0_f64.powi(digits as i32) - 1.0;
    let (mut last_numerator, mut last_denominator) = (1.0, 0.0);
    let (mut numerator, mut denominator) = (0.0, 1.0);
    let mut rest = value;
    while rest > 0.0 {
        let inverse = 1.0 / rest;
        let term = inverse.floor();
        let next = term * denominator + last_denominator;
        if next > largest {
            break;
        }
        (last_numerator, numerator) = (numerator, term * numerator + last_numerator);
        (last_denominator, denominator) = (denominator, next);
        rest = inverse - term;
    }
    (numerator, denominator)
}

fn digit_kinds(tokens: &[TextToken]) -> Vec<char> {
    tokens
        .iter()
        .filter_map(|token| match token {
            TextToken::Digit(digit) => Some(digit.kind),
            _ => None,
        })
        .collect()
}

fn literal_text(token: &TextToken) -> String {
    match token {
        TextToken::Literal(c) => c.to_string(),
        TextToken::Text(text) => text.clone(),
        TextToken::Ghost(_) | TextToken::Spacer(_) => " ".to_string(),
        _ => String::new(),
    }
}

fn push_spaces(text: &mut String, count: usize) {
    text.extend(std::iter::repeat_n(' ', count));
}

// `place` counts from the right, from 1.
fn push_digit(
    text: &mut String,
    digits: &[char],
    place: usize,
    kind: char,
    part: &NumberPart,
    locale: &Locale,
) {
    let digit = match digits.len().checked_sub(place) {
        Some(index) => digits[index],
        None if kind == '0' => '0',
        None if kind == '?' => ' ',
        None => return,
    };
    text.push(digit);
    let group_sizes = &locale.numbers.decimal_formats.standard;
    if digit != ' ' && use_group_separator(part.use_thousands, place as i32, group_sizes) {
        text.push_str(&locale.numbers.symbols.group);
    }
}

fn push_missing_digits(text: &mut String, kinds: &[char], written: usize) {
    let missing = kinds.len().saturating_sub(written);
    for kind in &kinds[..missing] {
        match kind {
            '0' => text.push('0'),
            '?' => text.push(' '),
            _ => {}
        }
    }
}

// Next to its bar: what it lacks goes after it, but for the zeros.
fn push_denominator(text: &mut String, denominator: &str, kinds: &[char]) {
    if kinds.contains(&'0') {
        push_missing_digits(text, kinds, denominator.len());
        text.push_str(denominator);
    } else {
        text.push_str(denominator);
        push_missing_digits(text, kinds, denominator.len());
    }
}
