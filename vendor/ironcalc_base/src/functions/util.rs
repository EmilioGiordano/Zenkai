#[cfg(target_arch = "wasm32")]
use regex_lite as regex;

use std::cmp::Ordering;
use std::sync::OnceLock;

use crate::{
    calc_result::CalcResult,
    expressions::token::{is_english_error_string, Error},
    formatter::{
        clock::{read_clock, split_date_and_clock},
        format::{parse_date, ParsedDate},
    },
    locale::Locale,
    lookup_indexes::SearchFrom,
    number_format::to_excel_precision,
    types::{CachedValue, Cell, DateSystem, FormulaValue, SpillValue},
};

/// The number that a criterion writes after its operator, if any: a number, a date in the given
/// locale, a time, or a date with a time as an Excel serial number.
pub(crate) fn criterion_number(s: &str, locale: &Locale, date_system: DateSystem) -> Option<f64> {
    let trimmed = s.trim();
    plain_number(trimmed).or_else(|| date_or_time(trimmed, locale, date_system, |_| true))
}

// `parse` also reads words such as "nan" and "inf", which are texts for Excel.
fn plain_number(text: &str) -> Option<f64> {
    text.parse().ok().filter(|number: &f64| number.is_finite())
}

// Nothing here allocates, as a criterion reads every text of a column with it.
fn date_or_time(
    text: &str,
    locale: &Locale,
    date_system: DateSystem,
    accepts: impl Fn(&ParsedDate) -> bool,
) -> Option<f64> {
    let date = |text| {
        parse_date(text, locale, date_system)
            .filter(&accepts)
            .map(|date| f64::from(date.serial))
    };
    if let Some(serial) = date(text) {
        return Some(serial);
    }
    let decimal = locale.numbers.symbols.decimal.chars().next().unwrap_or('.');
    if let Some(time) = read_clock(text, decimal) {
        return Some(time.days);
    }
    let (day, time) = split_date_and_clock(text, decimal)?;
    Some(date(day)? + time.days)
}

fn error_sort_rank(e: &Error) -> u8 {
    match e {
        Error::NULL => 1,
        Error::DIV => 2,
        Error::VALUE => 3,
        Error::REF => 4,
        Error::NAME => 5,
        Error::NUM => 6,
        Error::NA => 7,
        _ => 8,
    }
}

// Two numbers that round to the same 15 digits are at most one unit of the 15th digit apart,
// 1e-14 of the smaller one. Twice that also covers the wider steps of subnormal numbers.
const SAME_NUMBER_GAP: f64 = 2e-14;

/// Whether two numbers are equal as Excel compares them, by their 15 significant digits. An
/// infinite number equals nothing. Only numbers close enough to be equal are rounded, so a
/// scan pays a subtraction per cell.
#[inline]
pub(crate) fn same_number(left: f64, right: f64) -> bool {
    let gap = (left - right).abs();
    gap == 0.0
        || (gap.is_finite()
            && gap <= left.abs() * SAME_NUMBER_GAP
            && to_excel_precision(left, 15) == to_excel_precision(right, 15))
}

// In Excel there are two ways of comparing cell values.
// The old school comparison valid in formulas like D3 < D4 or HLOOKUP,... cast empty cells into empty strings or 0
// For the new formulas like XLOOKUP or SORT an empty cell is always larger than anything else.

// ..., -2, -1, 0, 1, 2, ..., A-Z, FALSE, TRUE;
pub(crate) fn compare_values(left: &CalcResult, right: &CalcResult) -> i32 {
    match (left, right) {
        (CalcResult::Number(value1), CalcResult::Number(value2)) => {
            if same_number(*value1, *value2) {
                return 0;
            }
            if value1 < value2 {
                return -1;
            }
            1
        }
        (CalcResult::Number(_value1), CalcResult::String(_value2)) => -1,
        (CalcResult::Number(_value1), CalcResult::Boolean(_value2)) => -1,
        (CalcResult::String(value1), CalcResult::String(value2)) => {
            match cmp_uppercase(value1, value2) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            }
        }
        (CalcResult::String(_value1), CalcResult::Boolean(_value2)) => -1,
        (CalcResult::Boolean(value1), CalcResult::Boolean(value2)) => {
            if value1 == value2 {
                return 0;
            }
            if *value1 {
                return 1;
            }
            -1
        }
        (CalcResult::EmptyCell, CalcResult::String(_value2)) => {
            compare_values(&CalcResult::String("".to_string()), right)
        }
        (CalcResult::String(_value1), CalcResult::EmptyCell) => {
            compare_values(left, &CalcResult::String("".to_string()))
        }
        (CalcResult::EmptyCell, CalcResult::Number(_value2)) => {
            compare_values(&CalcResult::Number(0.0), right)
        }
        (CalcResult::Number(_value1), CalcResult::EmptyCell) => {
            compare_values(left, &CalcResult::Number(0.0))
        }
        (CalcResult::EmptyCell, CalcResult::Boolean(_)) => {
            compare_values(&CalcResult::Boolean(false), right)
        }
        (CalcResult::Boolean(_), CalcResult::EmptyCell) => {
            compare_values(left, &CalcResult::Boolean(false))
        }
        (CalcResult::EmptyCell, CalcResult::EmptyCell) => 0,
        // Errors sort after everything else, ordered by Excel's canonical rank
        (CalcResult::Error { error: e1, .. }, CalcResult::Error { error: e2, .. }) => {
            let r1 = error_sort_rank(e1);
            let r2 = error_sort_rank(e2);
            if r1 < r2 {
                -1
            } else if r1 > r2 {
                1
            } else {
                0
            }
        }
        (CalcResult::Error { .. }, _) => 1,
        (_, CalcResult::Error { .. }) => -1,
        (_, _) => 1,
    }
}

/// Orders values as MATCH, VLOOKUP, HLOOKUP, LOOKUP, XLOOKUP and XMATCH do: as
/// `compare_values`, but Excel searches the exact number instead of its 15 digits.
pub(crate) fn compare_lookup_values(left: &CalcResult, right: &CalcResult) -> i32 {
    match (left, right) {
        (CalcResult::Number(value1), CalcResult::Number(value2)) => {
            if value1 == value2 {
                0
            } else if value1 < value2 {
                -1
            } else {
                1
            }
        }
        _ => compare_values(left, right),
    }
}

/// Orders values as the searches of XLOOKUP and XMATCH for the next smaller or larger item do:
/// as `compare_lookup_values`, with a blank larger than anything else.
pub(crate) fn compare_neighbours(left: &CalcResult, right: &CalcResult) -> i32 {
    match (left, right) {
        (CalcResult::EmptyCell, CalcResult::EmptyCell) => 0,
        (CalcResult::EmptyCell, _) => 1,
        (_, CalcResult::EmptyCell) => -1,
        _ => compare_lookup_values(left, right),
    }
}

/// What a search for the next smaller or larger item finds in `whole` cells when only those up to
/// the last used one, `read`, were searched and gave `found`: the cells after them are blank.
pub(crate) fn neighbour_in_whole(
    lookup_value: &CalcResult,
    read: &[CalcResult],
    found: Option<usize>,
    whole: usize,
    from: SearchFrom,
    is_larger: bool,
) -> Option<usize> {
    let is_blank = |value: &CalcResult| matches!(value, CalcResult::EmptyCell);
    let seeks_blank = is_blank(lookup_value);
    if whole <= read.len() || !(is_larger || seeks_blank) {
        return found;
    }
    let first_after = match from {
        SearchFrom::First => read.len(),
        SearchFrom::Last => whole - 1,
    };
    match (found, from) {
        (None, _) => Some(first_after),
        (Some(index), SearchFrom::Last) if is_blank(&read[index]) => Some(first_after),
        (Some(index), _) if seeks_blank && !is_blank(&read[index]) => Some(first_after),
        _ => found,
    }
}

/// We convert an Excel wildcard into a Rust (Perl family) regex
pub(crate) fn from_wildcard_to_regex(
    wildcard: &str,
    exact: bool,
) -> Result<regex::Regex, regex::Error> {
    regex::Regex::new(&wildcard_to_pattern(wildcard, exact))
}

fn wildcard_to_pattern(wildcard: &str, exact: bool) -> String {
    // 1. Escape all
    let reg = &regex::escape(wildcard);

    // 2. We convert the escaped '?' into '.' (matches a single character)
    let reg = &reg.replace("\\?", ".");
    // 3. We convert the escaped '*' into '.*' (matches anything)
    let reg = &reg.replace("\\*", ".*");

    // 4. We send '\\~\\~' to '??' that is an unescaped regular expression, therefore cannot be in reg
    let reg = &reg.replace("\\~\\~", "??");

    // 5. If the escaped and converted '*' is preceded by '~' then it's a raw '*'
    let reg = &reg.replace("\\~.*", "\\*");
    // 6. If the escaped and converted '.' is preceded by '~' then it's a raw '?'
    let reg = &reg.replace("\\~.", "\\?");
    // '~' is used in Excel to escape any other character.
    //    So ~x goes to x (whatever x is)
    // 7. Remove all the others '\\~d' --> 'd'
    let reg = &reg.replace("\\~", "");
    // 8. Put back the '\\~\\~'  as '\\~'
    let reg = &reg.replace("??", "\\~");

    // And we have a valid Perl regex! (As Kim Kardashian said before me: "I know, right?")
    if exact {
        return format!("^{reg}$");
    }
    reg.to_string()
}

// NUMBERS ///
//*********///

// It could be either the number or a string representation of the number
// In the rest of the cases calc_result needs to be a number (cannot be the string "23", for instance)
// Excel also matches a text that reads as the number, only here: such a text is not equal to it
// under `<>`, nor less or greater.
pub(crate) fn result_is_equal_to_number(
    calc_result: &CalcResult,
    target: f64,
    locale: &Locale,
    date_system: DateSystem,
) -> bool {
    match calc_result {
        CalcResult::Number(f) => same_number(*f, target),
        CalcResult::String(s) => {
            text_as_number(s, locale, date_system).is_some_and(|f| same_number(f, target))
        }
        _ => false,
    }
}

// The number, date or time that the text of a cell writes. The locale does not say how its author
// reads `5/3/2026`, so a date that reads two ways is no number here.
fn text_as_number(text: &str, locale: &Locale, date_system: DateSystem) -> Option<f64> {
    let trimmed = text.trim();
    // Most texts are words, told by their first character without parsing them.
    if !trimmed.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    plain_number(trimmed)
        .or_else(|| date_or_time(trimmed, locale, date_system, |date| !date.reads_two_ways))
}

fn result_is_less_than_number(calc_result: &CalcResult, target: f64) -> bool {
    match calc_result {
        CalcResult::Number(f) => *f < target && !same_number(*f, target),
        _ => false,
    }
}

fn result_is_less_or_equal_than_number(calc_result: &CalcResult, target: f64) -> bool {
    match calc_result {
        CalcResult::Number(f) => *f <= target || same_number(*f, target),
        _ => false,
    }
}

fn result_is_greater_than_number(calc_result: &CalcResult, target: f64) -> bool {
    match calc_result {
        CalcResult::Number(f) => *f > target && !same_number(*f, target),
        _ => false,
    }
}

fn result_is_greater_or_equal_than_number(calc_result: &CalcResult, target: f64) -> bool {
    match calc_result {
        CalcResult::Number(f) => *f >= target || same_number(*f, target),
        _ => false,
    }
}

fn result_is_not_equal_to_number(calc_result: &CalcResult, target: f64) -> bool {
    match calc_result {
        CalcResult::Number(f) => !same_number(*f, target),
        _ => true,
    }
}

// BOOLEANS ///
//**********///

// Booleans have to be "exactly" equal
fn result_is_equal_to_bool(calc_result: &CalcResult, target: bool) -> bool {
    match calc_result {
        CalcResult::Boolean(f) => target == *f,
        _ => false,
    }
}

fn result_is_not_equal_to_bool(calc_result: &CalcResult, target: bool) -> bool {
    match calc_result {
        CalcResult::Boolean(f) => target != *f,
        _ => true,
    }
}

// STRINGS ///
//*********///

// Note that strings are case insensitive. `target` must always be lower case.

pub(crate) fn result_matches_regex(calc_result: &CalcResult, reg: &regex::Regex) -> bool {
    match calc_result {
        CalcResult::String(s) => reg.is_match(&s.to_lowercase()),
        _ => false,
    }
}

/// What the test of an exact lookup reads of a value, borrowed from its cell or from a list.
#[derive(Clone, Copy)]
pub(crate) enum ValueRef<'v> {
    Number(f64),
    Text(&'v str),
    Boolean(bool),
    Blank,
    /// An error, or anything else that equals no value.
    Other,
}

impl<'v> From<&'v CalcResult> for ValueRef<'v> {
    fn from(value: &'v CalcResult) -> ValueRef<'v> {
        match value {
            CalcResult::Number(number) => ValueRef::Number(*number),
            CalcResult::String(text) => ValueRef::Text(text),
            CalcResult::Boolean(boolean) => ValueRef::Boolean(*boolean),
            CalcResult::EmptyCell => ValueRef::Blank,
            _ => ValueRef::Other,
        }
    }
}

impl<'v> ValueRef<'v> {
    /// The value of a cell that needs no evaluation, as `Model::get_cell_value` gives it.
    pub(crate) fn of_cell(cell: &'v Cell, shared_strings: &'v [String]) -> ValueRef<'v> {
        match cell {
            Cell::EmptyCell { .. } => ValueRef::Blank,
            Cell::BooleanCell { v, .. } => ValueRef::Boolean(*v),
            Cell::NumberCell { v, .. } => ValueRef::Number(*v),
            Cell::ErrorCell { .. } => ValueRef::Other,
            Cell::SharedString { si, .. } => shared_strings
                .get(*si as usize)
                .map_or(ValueRef::Other, |text| ValueRef::Text(text)),
            Cell::CellFormula { v, .. } => ValueRef::of_formula(v),
            Cell::ArrayFormula(array) => ValueRef::of_formula(&array.v),
            Cell::SpillCell(spill) => match &spill.v {
                SpillValue::Number(number) => ValueRef::Number(*number),
                SpillValue::Boolean(boolean) => ValueRef::Boolean(*boolean),
                SpillValue::Text(text) => ValueRef::Text(text),
                SpillValue::Error(_) => ValueRef::Other,
            },
        }
    }

    fn of_formula(value: &'v FormulaValue) -> ValueRef<'v> {
        match value {
            FormulaValue::Unevaluated | FormulaValue::Error(_) => ValueRef::Other,
            FormulaValue::Boolean(boolean) => ValueRef::Boolean(*boolean),
            FormulaValue::Number(number) => ValueRef::Number(*number),
            FormulaValue::Text(text) => ValueRef::Text(text),
            FormulaValue::Cached(cached) | FormulaValue::Circular(cached) => match &**cached {
                CachedValue::Boolean(boolean) => ValueRef::Boolean(*boolean),
                CachedValue::Number(number) => ValueRef::Number(*number),
                CachedValue::Text(text) => ValueRef::Text(text),
                CachedValue::Error(_) => ValueRef::Other,
            },
        }
    }
}

/// The test an exact lookup applies to each value.
pub(crate) type ValueTest = Box<dyn Fn(ValueRef<'_>) -> bool>;

/// Returns the test an exact match with wildcards applies to each value: text cells only,
/// case insensitive, with `*`, `?` and `~` as in Excel.
pub(crate) fn wildcard_matcher(pattern: &str) -> ValueTest {
    let pattern = pattern.to_lowercase();
    if !has_wildcards(&pattern) {
        // Without wildcards the anchored regex only tests the lowercase texts for equality.
        return text_matcher(pattern);
    }
    match from_wildcard_to_regex(&pattern, true) {
        Ok(reg) => Box::new(move |x: ValueRef<'_>| match x {
            ValueRef::Text(s) => reg.is_match(&s.to_lowercase()),
            _ => false,
        }),
        Err(_) => Box::new(|_: ValueRef<'_>| false),
    }
}

// Matches the texts whose lowercase is `target`, as `LookupKey::text` keys them.
fn text_matcher(target: String) -> ValueTest {
    Box::new(move |x: ValueRef<'_>| match x {
        ValueRef::Text(s) => cmp_lowercase(s, &target) == Ordering::Equal,
        _ => false,
    })
}

/// The bits of a number, the same for 0 and -0.
fn number_bits(value: f64) -> u64 {
    if value == 0.0 { 0.0 } else { value }.to_bits()
}

/// What an exact lookup (MATCH, VLOOKUP, HLOOKUP, XLOOKUP and XMATCH) compares: a number as
/// it is, unlike `same_number`, a text in lowercase, a boolean as it is. Two values with
/// keys are equal exactly when their keys are, so a number never equals a text or a boolean.
#[derive(PartialEq, Eq, Hash, Debug)]
pub(crate) enum LookupKey {
    Number(u64),
    Text(Box<str>),
    Boolean(bool),
}

impl LookupKey {
    /// `None` for an infinite number, which only a file can hold and which equals nothing.
    pub(crate) fn number(value: f64) -> Option<LookupKey> {
        value
            .is_finite()
            .then(|| LookupKey::Number(number_bits(value)))
    }

    pub(crate) fn text(value: &str) -> LookupKey {
        LookupKey::Text(value.to_lowercase().into())
    }

    /// `None` for a blank, an error or anything else no key is equal to.
    pub(crate) fn of(value: &CalcResult) -> Option<LookupKey> {
        match value {
            CalcResult::Number(number) => LookupKey::number(*number),
            CalcResult::String(text) => Some(LookupKey::text(text)),
            CalcResult::Boolean(boolean) => Some(LookupKey::Boolean(*boolean)),
            _ => None,
        }
    }
}

/// Returns the test an exact lookup applies to each value: equal `LookupKey`s, and a blank
/// for a blank lookup value. `*`, `?` and `~` are plain characters; see `wildcard_matcher`.
pub(crate) fn exact_matcher(lookup_value: &CalcResult) -> ValueTest {
    match lookup_value {
        CalcResult::String(text) => text_matcher(text.to_lowercase()),
        CalcResult::Number(number) if number.is_finite() => {
            let number = *number;
            Box::new(move |x: ValueRef<'_>| matches!(x, ValueRef::Number(other) if other == number))
        }
        CalcResult::Boolean(boolean) => {
            let boolean = *boolean;
            Box::new(
                move |x: ValueRef<'_>| matches!(x, ValueRef::Boolean(other) if other == boolean),
            )
        }
        // Excel's XLOOKUP finds the first blank cell for a blank lookup value, never a 0, ""
        // or FALSE; MATCH, VLOOKUP and HLOOKUP refuse a blank lookup value before searching.
        CalcResult::EmptyCell => Box::new(|x: ValueRef<'_>| matches!(x, ValueRef::Blank)),
        _ => Box::new(|_: ValueRef<'_>| false),
    }
}

pub(crate) fn has_wildcards(text: &str) -> bool {
    text.contains(['*', '?', '~'])
}

// The same as `left.to_uppercase().cmp(&right.to_uppercase())`, without allocating: unlike
// lowercasing, uppercasing has no rule that depends on the next character.
fn cmp_uppercase(left: &str, right: &str) -> Ordering {
    if left.is_ascii() && right.is_ascii() {
        left.bytes()
            .map(|byte| byte.to_ascii_uppercase())
            .cmp(right.bytes().map(|byte| byte.to_ascii_uppercase()))
    } else {
        left.chars()
            .flat_map(char::to_uppercase)
            .cmp(right.chars().flat_map(char::to_uppercase))
    }
}

// The same as `value.to_lowercase().as_str().cmp(target)`, without allocating per cell.
fn cmp_lowercase(value: &str, target: &str) -> Ordering {
    if value.is_ascii() {
        value
            .bytes()
            .map(|byte| byte.to_ascii_lowercase())
            .cmp(target.bytes())
    } else if value.contains('\u{3A3}') {
        // `to_lowercase` turns a word-final capital sigma into 'ς', which a
        // character-by-character mapping cannot know.
        value.to_lowercase().as_str().cmp(target)
    } else {
        value
            .chars()
            .flat_map(char::to_lowercase)
            .cmp(target.chars())
    }
}

pub(crate) fn result_is_equal_to_string(calc_result: &CalcResult, target: &str) -> bool {
    match calc_result {
        CalcResult::String(s) => cmp_lowercase(s, target) == Ordering::Equal,
        CalcResult::EmptyCell => target.is_empty(),
        _ => false,
    }
}

fn result_is_not_equal_to_string(calc_result: &CalcResult, target: &str) -> bool {
    match calc_result {
        CalcResult::String(s) => cmp_lowercase(s, target) != Ordering::Equal,
        _ => true,
    }
}

fn result_is_less_than_string(calc_result: &CalcResult, target: &str) -> bool {
    match calc_result {
        CalcResult::String(s) => cmp_lowercase(s, target) == Ordering::Less,
        _ => false,
    }
}

fn result_is_less_or_equal_than_string(calc_result: &CalcResult, target: &str) -> bool {
    match calc_result {
        CalcResult::String(s) => cmp_lowercase(s, target) != Ordering::Greater,
        _ => false,
    }
}

fn result_is_greater_than_string(calc_result: &CalcResult, target: &str) -> bool {
    match calc_result {
        CalcResult::String(s) => cmp_lowercase(s, target) == Ordering::Greater,
        _ => false,
    }
}

fn result_is_greater_or_equal_than_string(calc_result: &CalcResult, target: &str) -> bool {
    match calc_result {
        CalcResult::String(s) => cmp_lowercase(s, target) != Ordering::Less,
        _ => false,
    }
}

// Matches text against a wildcard criterion as `result_matches_regex` does. For ASCII text
// and an ASCII criterion, ignoring case gives the same answer without lowercasing a copy.
// Each regex is compiled on first need, so a criterion usually compiles one. A pattern
// that cannot compile (past the regex size limit) matches nothing, as before.
struct Wildcard {
    lowercase_pattern: String,
    ascii_criterion: bool,
    lowercase: OnceLock<Option<regex::Regex>>,
    ascii_any_case: OnceLock<Option<regex::Regex>>,
}

impl Wildcard {
    fn new(criterion: &str) -> Wildcard {
        Wildcard {
            lowercase_pattern: wildcard_to_pattern(&criterion.to_lowercase(), true),
            ascii_criterion: criterion.is_ascii(),
            lowercase: OnceLock::new(),
            ascii_any_case: OnceLock::new(),
        }
    }

    fn matches(&self, calc_result: &CalcResult) -> Option<bool> {
        match calc_result {
            CalcResult::String(s) if s.is_ascii() && self.ascii_criterion => self
                .ascii_any_case
                .get_or_init(|| regex::Regex::new(&format!("(?i){}", self.lowercase_pattern)).ok())
                .as_ref()
                .map(|any_case| any_case.is_match(s)),
            _ => self
                .lowercase
                .get_or_init(|| regex::Regex::new(&self.lowercase_pattern).ok())
                .as_ref()
                .map(|lowercase| result_matches_regex(calc_result, lowercase)),
        }
    }
}

// ERRORS ///
//********///

fn result_is_equal_to_error(calc_result: &CalcResult, target: &str) -> bool {
    match calc_result {
        CalcResult::Error { error, .. } => target == error.to_string(),
        _ => false,
    }
}

fn result_is_not_equal_to_error(calc_result: &CalcResult, target: &str) -> bool {
    match calc_result {
        CalcResult::Error { error, .. } => target != error.to_string(),
        _ => true,
    }
}

// EMPTY ///
//*******///

// Note that these two are not inverse of each other.
// In particular, you can never match an empty cell.

fn result_is_not_equal_to_empty(calc_result: &CalcResult) -> bool {
    !matches!(calc_result, CalcResult::EmptyCell)
}

fn result_is_equal_to_empty(calc_result: &CalcResult) -> bool {
    match calc_result {
        CalcResult::Number(f) => *f == 0.0,
        _ => false,
    }
}

/// This returns a function (closure) of signature fn(&CalcResult) -> bool
/// It is Boxed because it returns different closures, so the size cannot be known at compile time
/// The lifetime (a) of value has to be longer or equal to the lifetime of the returned closure
///
/// `locale` is used to recognise date literals in the criterion string (e.g.
/// "<7/31/2023" or "<31/7/2023" depending on the locale's short date format).
/// When the post-operator string is not parseable as a number, we try to parse
/// it as a date or a time and, on success, fall back to numeric comparison against the
/// resulting Excel serial. This is what lets COUNTIF/SUMIF/AVERAGEIF (and the
/// *IFS variants) match date-serial cells with date-string criteria.
/// A compiled criterion predicate, as returned by `build_criteria`.
pub(crate) type Criterion<'c> = Box<dyn Fn(&CalcResult) -> bool + 'c>;

pub(crate) fn build_criteria<'a>(
    value: &'a CalcResult,
    locale: &'a Locale,
    date_system: DateSystem,
) -> Criterion<'a> {
    match value {
        CalcResult::String(s) => {
            if let Some(v) = s.strip_prefix("<=") {
                // TODO: I am not implementing <= ERROR or <= BOOLEAN
                if let Some(f) = criterion_number(v, locale, date_system) {
                    Box::new(move |x| result_is_less_or_equal_than_number(x, f))
                } else if v.is_empty() {
                    Box::new(move |_x| false)
                } else {
                    let target = v.to_lowercase();
                    Box::new(move |x| result_is_less_or_equal_than_string(x, &target))
                }
            } else if let Some(v) = s.strip_prefix(">=") {
                // TODO: I am not implementing >= ERROR or >= BOOLEAN
                if let Some(f) = criterion_number(v, locale, date_system) {
                    Box::new(move |x| result_is_greater_or_equal_than_number(x, f))
                } else if v.is_empty() {
                    Box::new(move |_x| false)
                } else {
                    let target = v.to_lowercase();
                    Box::new(move |x| result_is_greater_or_equal_than_string(x, &target))
                }
            } else if let Some(v) = s.strip_prefix("<>") {
                if let Some(f) = criterion_number(v, locale, date_system) {
                    Box::new(move |x| result_is_not_equal_to_number(x, f))
                } else if let Ok(b) = v.to_lowercase().parse::<bool>() {
                    Box::new(move |x| result_is_not_equal_to_bool(x, b))
                } else if is_english_error_string(v) {
                    Box::new(move |x| result_is_not_equal_to_error(x, v))
                } else if v.contains('*') || v.contains('?') {
                    let wildcard = Wildcard::new(v);
                    Box::new(move |x| wildcard.matches(x) == Some(false))
                } else if v.is_empty() {
                    Box::new(result_is_not_equal_to_empty)
                } else {
                    let target = v.to_lowercase();
                    Box::new(move |x| result_is_not_equal_to_string(x, &target))
                }
            } else if let Some(v) = s.strip_prefix('<') {
                // TODO: I am not implementing < ERROR or < BOOLEAN
                if let Some(f) = criterion_number(v, locale, date_system) {
                    Box::new(move |x| result_is_less_than_number(x, f))
                } else if v.is_empty() {
                    Box::new(move |_x| false)
                } else {
                    let target = v.to_lowercase();
                    Box::new(move |x| result_is_less_than_string(x, &target))
                }
            } else if let Some(v) = s.strip_prefix('>') {
                // TODO: I am not implementing > ERROR or > BOOLEAN
                if let Some(f) = criterion_number(v, locale, date_system) {
                    Box::new(move |x| result_is_greater_than_number(x, f))
                } else if v.is_empty() {
                    Box::new(move |_x| false)
                } else {
                    let target = v.to_lowercase();
                    Box::new(move |x| result_is_greater_than_string(x, &target))
                }
            } else {
                let v = if let Some(a) = s.strip_prefix('=') {
                    a
                } else {
                    s
                };
                if let Some(f) = criterion_number(v, locale, date_system) {
                    // The same text always matches, whatever number is read in it.
                    let target = v.to_lowercase();
                    Box::new(move |x| {
                        result_is_equal_to_string(x, &target)
                            || result_is_equal_to_number(x, f, locale, date_system)
                    })
                } else if let Ok(b) = v.to_lowercase().parse::<bool>() {
                    Box::new(move |x| result_is_equal_to_bool(x, b))
                } else if is_english_error_string(v) {
                    Box::new(move |x| result_is_equal_to_error(x, v))
                } else if v.contains('*') || v.contains('?') {
                    let wildcard = Wildcard::new(v);
                    Box::new(move |x| wildcard.matches(x) == Some(true))
                } else {
                    let target = v.to_lowercase();
                    Box::new(move |x| result_is_equal_to_string(x, &target))
                }
            }
        }
        CalcResult::Number(target) => {
            Box::new(move |x| result_is_equal_to_number(x, *target, locale, date_system))
        }
        CalcResult::Boolean(b) => Box::new(move |x| result_is_equal_to_bool(x, *b)),
        CalcResult::Error { error, .. } => {
            // An error will match an error (never a string that is an error)
            let target = error.to_string();
            Box::new(move |x| result_is_equal_to_error(x, &target))
        }
        CalcResult::Range { left: _, right: _ } => Box::new(move |_x| false),
        CalcResult::Array(_) | CalcResult::Lambda(_) => Box::new(move |_x| false),
        CalcResult::EmptyCell | CalcResult::EmptyArg => Box::new(result_is_equal_to_empty),
    }
}

/// A value a criterion that matches by equality alone looks for. An infinite number equals
/// nothing and has no key.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum MatchKey {
    Number(u64),
    Text(Box<str>),
}

impl MatchKey {
    // The key two finite numbers share exactly when `same_number` holds them equal.
    fn number(value: f64) -> Option<MatchKey> {
        // Every integer below 1e15 has 15 digits or fewer, so most keys need no rounding.
        let rounded = if value.trunc() == value && value.abs() < 1e15 {
            value
        } else if value.is_finite() {
            to_excel_precision(value, 15)
        } else {
            return None;
        };
        Some(MatchKey::Number(number_bits(rounded)))
    }
}

/// The keys of which every value `build_criteria(criterion)` matches has one among its
/// `value_keys`, or none when the criterion can match values without them. Follows the branches
/// of `build_criteria`.
pub(crate) fn criterion_keys(
    criterion: &CalcResult,
    locale: &Locale,
    date_system: DateSystem,
) -> [Option<MatchKey>; 2] {
    match criterion {
        CalcResult::Number(target) => [MatchKey::number(*target), None],
        CalcResult::String(s) => {
            if s.starts_with(['<', '>']) {
                return [None, None];
            }
            let v = s.strip_prefix('=').unwrap_or(s);
            let text = || Some(MatchKey::Text(v.to_lowercase().into()));
            if let Some(f) = criterion_number(v, locale, date_system) {
                [MatchKey::number(f), text()]
            } else if v.is_empty()
                || v.to_lowercase().parse::<bool>().is_ok()
                || is_english_error_string(v)
                || v.contains(['*', '?'])
            {
                [None, None]
            } else {
                [text(), None]
            }
        }
        _ => [None, None],
    }
}

/// The keys a value is found by: its number, or its lowercase text and the number the
/// text reads as, as `result_is_equal_to_number` reads it.
pub(crate) fn value_keys(
    value: &CalcResult,
    locale: &Locale,
    date_system: DateSystem,
) -> [Option<MatchKey>; 2] {
    match value {
        CalcResult::Number(number) => [MatchKey::number(*number), None],
        CalcResult::String(text) => [
            Some(MatchKey::Text(text.to_lowercase().into())),
            text_as_number(text, locale, date_system).and_then(MatchKey::number),
        ],
        _ => [None, None],
    }
}

#[cfg(test)]
mod tests {
    use super::{
        build_criteria, cmp_lowercase, cmp_uppercase, criterion_keys, exact_matcher,
        from_wildcard_to_regex, result_matches_regex, same_number, to_excel_precision, value_keys,
        wildcard_matcher, LookupKey,
    };
    use crate::calc_result::CalcResult;
    use crate::expressions::token::Error;
    use crate::expressions::types::CellReferenceIndex;
    use crate::locale::get_locale;
    use crate::types::DateSystem;

    fn texts() -> Vec<CalcResult> {
        [
            "apple",
            "APPLE",
            "Apple ",
            "b*n",
            "Straße",
            "STRASSE",
            "İstanbul",
            "ΟΔΟΣ",
            "3",
            "3.0",
            " 3",
            "2",
            "2.5",
            "1e1",
            "10",
            "-7",
            "TRUE",
            "true",
            "#N/A",
            "1/1/2020",
            "10:30",
            "10:30 PM",
            "25:30",
            "1/1/2020 10:30",
            "10:30:00",
            "0.4375",
            " 10:30",
            "12-34-5678",
            "10:30 ",
            "\t3",
            "5/3/2026",
            "5/3/2026 ",
            "5-3-2026",
            "",
            "NaN",
            "inf",
            "1.9999999999999998",
            "2.0000000000000004",
        ]
        .into_iter()
        .map(|text| CalcResult::String(text.to_string()))
        .collect()
    }

    fn numbers() -> Vec<CalcResult> {
        [
            0.0,
            -0.0,
            0.5,
            1.0,
            1.0 - f64::EPSILON / 2.0,
            1.9999999999999998,
            2.0,
            2.0000000000000004,
            2.5,
            3.0,
            10.0,
            -7.0,
            43831.0,
            0.4375,
            0.9375,
            1.0625,
            43831.4375,
            46145.0,
            1e300,
        ]
        .into_iter()
        .map(CalcResult::Number)
        .collect()
    }

    fn describe(value: &CalcResult) -> String {
        match value {
            CalcResult::String(text) => format!("text {text:?}"),
            CalcResult::Number(number) => format!("number {number:e}"),
            CalcResult::Boolean(boolean) => format!("boolean {boolean}"),
            CalcResult::EmptyCell => "empty".to_string(),
            CalcResult::Error { error, .. } => format!("error {error}"),
            _ => "other".to_string(),
        }
    }

    #[test]
    fn a_keyed_criterion_matches_only_values_with_its_key() {
        let locale = get_locale("en").unwrap();
        let origin = CellReferenceIndex {
            sheet: 0,
            row: 1,
            column: 1,
        };
        let mut values = texts();
        values.extend(numbers());
        values.extend([
            CalcResult::Boolean(true),
            CalcResult::Boolean(false),
            CalcResult::EmptyCell,
            CalcResult::new_error(Error::NA, origin, String::new()),
        ]);
        let mut criteria = values.clone();
        for prefix in ["=", "<", ">", "<>", ">=", "<="] {
            for value in texts() {
                if let CalcResult::String(text) = value {
                    criteria.push(CalcResult::String(format!("{prefix}{text}")));
                }
            }
        }
        let mut keyed = 0;
        for criterion in &criteria {
            let keys = criterion_keys(criterion, locale, DateSystem::Date1900);
            if keys == [None, None] {
                continue;
            }
            keyed += 1;
            let matches = build_criteria(criterion, locale, DateSystem::Date1900);
            for value in &values {
                if matches(value) {
                    assert!(
                        value_keys(value, locale, DateSystem::Date1900)
                            .iter()
                            .any(|key| key.is_some() && keys.contains(key)),
                        "{} matches {} without its keys {keys:?}",
                        describe(criterion),
                        describe(value)
                    );
                }
            }
        }
        assert!(keyed > 20);
    }

    // An index answers with the cells that share the key, so a number has to match exactly
    // the numbers with its key.
    #[test]
    fn a_number_criterion_matches_exactly_the_numbers_with_its_key() {
        let locale = get_locale("en").unwrap();
        let mut values = numbers();
        values.extend(
            [
                1e-300,
                1e-20,
                -1e-20,
                1e-17,
                0.3,
                0.1 + 0.2,
                0.1 + 0.2 - 0.3,
                1234567890.12345,
                1234567890.123451,
                1e15,
                1e15 + 1.0,
                f64::INFINITY,
                f64::NAN,
            ]
            .map(CalcResult::Number),
        );
        for criterion in &values {
            let [key, _] = criterion_keys(criterion, locale, DateSystem::Date1900);
            let matches = build_criteria(criterion, locale, DateSystem::Date1900);
            for value in &values {
                assert_eq!(
                    matches(value),
                    key.is_some() && value_keys(value, locale, DateSystem::Date1900).contains(&key),
                    "{} against {}",
                    describe(criterion),
                    describe(value)
                );
            }
        }
    }

    #[test]
    fn cmp_uppercase_matches_uppercasing_copies() {
        let values = [
            "",
            "apple",
            "APPLE",
            "apples",
            "b*n",
            "Zebra",
            "_under",
            "[x]",
            "ÉCLAIR",
            "éclair",
            "Straße",
            "STRASSE",
            "strasse",
            "ǆemal",
            "ǅemal",
            "ﬁne",
            "FINE",
            "İstanbul",
            "ıstanbul",
            "ΟΔΟΣ",
            "οδος",
            "ΣΑΣ",
            "日本",
        ];
        for left in values {
            for right in values {
                assert_eq!(
                    cmp_uppercase(left, right),
                    left.to_uppercase().cmp(&right.to_uppercase()),
                    "{left} against {right}"
                );
            }
        }
    }

    #[test]
    fn cmp_lowercase_matches_lowercasing_a_copy() {
        let values = [
            "",
            "apple",
            "APPLE",
            "b*n",
            "Zebra",
            "ÉCLAIR",
            "Straße",
            "İstanbul",
            "ΟΔΟΣ",
            "ΣΑΣ",
            "日本",
        ];
        for value in values {
            for target in values.map(str::to_lowercase) {
                assert_eq!(
                    cmp_lowercase(value, &target),
                    value.to_lowercase().as_str().cmp(target.as_str()),
                    "{value} against {target}"
                );
            }
        }
    }

    #[test]
    fn text_without_wildcards_matches_as_the_regex_does() {
        let texts = [
            "",
            "P0098",
            "p0098",
            "p0098 ",
            "a.b",
            "a+b",
            "(x)",
            "line
break",
            "Straße",
            "STRASSE",
            "İstanbul",
            "i̇stanbul",
            "ΟΔΟΣ",
            "οδος",
            "οδοσ",
            "日本",
        ];
        let others = [
            CalcResult::EmptyCell,
            CalcResult::Number(98.0),
            CalcResult::Boolean(false),
        ];
        for pattern in texts {
            let regex = from_wildcard_to_regex(&pattern.to_lowercase(), true).unwrap();
            let matcher = wildcard_matcher(pattern);
            for text in texts {
                let value = CalcResult::String(text.to_string());
                assert_eq!(
                    matcher((&value).into()),
                    result_matches_regex(&value, &regex),
                    "{pattern} against {text}"
                );
            }
            for value in &others {
                assert!(!matcher(value.into()));
            }
        }
    }

    #[test]
    fn text_with_wildcards_still_uses_them() {
        let text = |s: &str| CalcResult::String(s.to_string());
        let is_match =
            |pattern: &str, value: CalcResult| wildcard_matcher(pattern)((&value).into());
        assert!(is_match("p*8", text("P0098")));
        assert!(is_match("p?098", text("P0098")));
        assert!(!is_match("p~*", text("P0098")));
        assert!(is_match("p~*", text("P*")));
        assert!(is_match("a~b", text("ab")));
    }

    #[test]
    fn an_exact_match_is_an_equal_lookup_key() {
        let origin = CellReferenceIndex {
            sheet: 0,
            row: 1,
            column: 1,
        };
        let mut values = texts();
        values.extend(numbers());
        values.extend(
            [
                0.1 + 0.2,
                0.3,
                1e-17,
                1234567890.12345,
                1234567890.123451,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NAN,
            ]
            .map(CalcResult::Number),
        );
        values.extend(
            ["ß", "SS", "ss", "οδος", "i̇stanbul"].map(|text| CalcResult::String(text.to_string())),
        );
        values.extend([
            CalcResult::Boolean(true),
            CalcResult::Boolean(false),
            CalcResult::new_error(Error::NA, origin, String::new()),
        ]);
        for lookup in &values {
            let matcher = exact_matcher(lookup);
            let key = LookupKey::of(lookup);
            for value in values.iter().chain([&CalcResult::EmptyCell]) {
                assert_eq!(
                    matcher(value.into()),
                    key.is_some() && LookupKey::of(value) == key,
                    "{} against {}",
                    describe(lookup),
                    describe(value)
                );
            }
        }
    }

    #[test]
    fn same_number_is_an_equal_rounding_to_fifteen_digits() {
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state >> 8
        };
        let mut equal = 0;
        for _ in 0..200_000 {
            let digits = match next() % 4 {
                0 => 1.0,
                1 => 9.99999999999999,
                2 => 9.99999999999999e-2,
                _ => 1.0 + next() as f64 / 1e16,
            };
            let base = digits * 10f64.powi((next() % 620) as i32 - 323);
            let bits = base.to_bits();
            let left = f64::from_bits(bits.saturating_sub(next() % 12));
            let right = f64::from_bits(bits + next() % 12);
            if !left.is_finite() || !right.is_finite() {
                continue;
            }
            let expected = to_excel_precision(left, 15) == to_excel_precision(right, 15);
            equal += usize::from(expected);
            for (left, right) in [(left, right), (right, left), (-left, -right)] {
                assert_eq!(same_number(left, right), expected, "{left:e} {right:e}");
            }
            assert_eq!(same_number(left, -right), left == 0.0 && right == 0.0);
        }
        assert!(equal > 10_000);
        assert!(same_number(0.0, -0.0));
        let unequal = [f64::INFINITY, f64::NEG_INFINITY, f64::NAN];
        for other in unequal {
            for value in unequal.into_iter().chain([0.0, 1.0, f64::MAX]) {
                assert!(!same_number(value, other), "{value} {other}");
                assert!(!same_number(other, value), "{other} {value}");
            }
        }
    }

    #[test]
    fn an_exact_match_compares_exact_numbers_and_folds_case() {
        let number = |value: f64| CalcResult::Number(value);
        let text = |value: &str| CalcResult::String(value.to_string());
        let is_equal =
            |lookup: CalcResult, value: CalcResult| exact_matcher(&lookup)((&value).into());
        assert!(is_equal(number(0.3), number(0.3)));
        assert!(!is_equal(number(0.1 + 0.2), number(0.3)));
        assert!(!is_equal(
            number(1234567890.123451),
            number(1234567890.12345)
        ));
        assert!(is_equal(number(-0.0), number(0.0)));
        assert!(!is_equal(number(1e-17), number(0.0)));
        assert!(is_equal(text("STRASSE"), text("strasse")));
        assert!(!is_equal(text("ss"), text("ß")));
        assert!(!is_equal(text("0"), number(0.0)));
        assert!(!is_equal(CalcResult::Boolean(false), CalcResult::EmptyCell));
        assert!(!is_equal(number(0.0), CalcResult::EmptyCell));
        assert!(!is_equal(text(""), CalcResult::EmptyCell));
        assert!(is_equal(CalcResult::EmptyCell, CalcResult::EmptyCell));
        assert!(!is_equal(CalcResult::EmptyCell, text("")));
    }
}
