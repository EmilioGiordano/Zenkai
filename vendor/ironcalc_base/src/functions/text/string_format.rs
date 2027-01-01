// DOLLAR, FIXED, NUMBERVALUE, PROPER, REPLACE, ARRAYTOTEXT

use crate::{
    calc_result::CalcResult,
    expressions::{parser::Node, token::Error, types::CellReferenceIndex},
    functions::{
        math_and_trigonometry::decimal_rounding::rounded_digits,
        text::counting::with_units_replaced,
    },
    model::Model,
    types::CompatibilityVersion,
};

// Excel's FIXED and DOLLAR take at most 127 decimals and are #VALUE! past it.
const MAX_DECIMALS: i32 = 127;

// Excel's FIXED and DOLLAR give #VALUE! for a longer text, separators and decimals counted.
const MAX_FORMATTED_CHARACTERS: usize = 255;

fn decimals_too_many(cell: CellReferenceIndex) -> CalcResult {
    CalcResult::new_error(
        Error::VALUE,
        cell,
        format!("Decimals must be at most {MAX_DECIMALS}"),
    )
}

fn group_thousands(digits: &str) -> String {
    let mut result = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            result.push(',');
        }
        result.push(digit);
    }
    result
}

/// Writes `mantissa * 10^exponent`, which `rounded_digits` rounded to `decimals`. Excel pads its
/// 15 significant digits with zeros, so the text never comes from the binary value.
fn format_digits(mantissa: u64, exponent: i64, decimals: i32, use_thousands: bool) -> String {
    let mut digits = mantissa.to_string();
    let fraction = if exponent < 0 {
        let places = exponent.unsigned_abs() as usize;
        digits = format!("{digits:0>width$}", width = places + 1);
        digits.split_off(digits.len() - places)
    } else {
        // Zero rounded to any place is still one digit.
        if mantissa > 0 {
            digits.push_str(&"0".repeat(exponent as usize));
        }
        String::new()
    };
    let mut result = if use_thousands {
        group_thousands(&digits)
    } else {
        digits
    };
    if decimals > 0 {
        let width = decimals as usize;
        result.push_str(&format!(".{fraction:0<width$}"));
    }
    result
}

fn formatted_or_too_long(text: String, cell: CellReferenceIndex) -> CalcResult {
    if text.len() > MAX_FORMATTED_CHARACTERS {
        return CalcResult::new_error(Error::VALUE, cell, "Text is too long".to_string());
    }
    CalcResult::String(text)
}

impl<'a> Model<'a> {
    /// DOLLAR(number, [decimals]) — Formats a number as a dollar currency string.
    /// Negative numbers use parentheses: ($1,234.57)
    pub(crate) fn fn_dollar(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.is_empty() || args.len() > 2 {
            return CalcResult::new_args_number_error(cell);
        }
        let value = match self.get_number(&args[0], cell) {
            Ok(f) => f,
            Err(e) => return e,
        };
        let decimals = if args.len() == 2 {
            match self.get_number(&args[1], cell) {
                Ok(f) => f.floor() as i32,
                Err(e) => return e,
            }
        } else {
            2
        };
        if decimals > MAX_DECIMALS {
            return decimals_too_many(cell);
        }
        let Some((mantissa, exponent)) = rounded_digits(value, decimals) else {
            return CalcResult::new_error(Error::VALUE, cell, "Invalid number".to_string());
        };
        let formatted = format_digits(mantissa, exponent, decimals, true);
        let result = if value < 0.0 {
            format!("(${})", formatted)
        } else {
            format!("${}", formatted)
        };
        formatted_or_too_long(result, cell)
    }

    /// FIXED(number, [decimals], [no_commas]) — Formats a number as text with fixed decimal places.
    pub(crate) fn fn_fixed(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.is_empty() || args.len() > 3 {
            return CalcResult::new_args_number_error(cell);
        }
        let value = match self.get_number(&args[0], cell) {
            Ok(f) => f,
            Err(e) => return e,
        };
        let decimals = if args.len() >= 2 {
            match self.get_number(&args[1], cell) {
                Ok(f) => f.floor() as i32,
                Err(e) => return e,
            }
        } else {
            2
        };
        let no_commas = if args.len() == 3 {
            match self.get_boolean(&args[2], cell) {
                Ok(b) => b,
                Err(e) => return e,
            }
        } else {
            false
        };
        if decimals > MAX_DECIMALS {
            return decimals_too_many(cell);
        }
        let Some((mantissa, exponent)) = rounded_digits(value, decimals) else {
            return CalcResult::new_error(Error::VALUE, cell, "Invalid number".to_string());
        };
        let formatted = format_digits(mantissa, exponent, decimals, !no_commas);
        // Excel shows no sign once the number rounds to zero.
        let result = if value < 0.0 && mantissa > 0 {
            format!("-{}", formatted)
        } else {
            formatted
        };
        formatted_or_too_long(result, cell)
    }

    /// NUMBERVALUE(text, [decimal_separator], [group_separator])
    /// Converts text to a number using the given separators.
    pub(crate) fn fn_numbervalue(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.is_empty() || args.len() > 3 {
            return CalcResult::new_args_number_error(cell);
        }
        let text = match self.get_string(&args[0], cell) {
            Ok(s) => s,
            Err(e) => return e,
        };
        let decimal_sep = if args.len() >= 2 {
            match self.get_string(&args[1], cell) {
                Ok(s) => s,
                Err(e) => return e,
            }
        } else {
            ".".to_string()
        };
        let group_sep = if args.len() == 3 {
            match self.get_string(&args[2], cell) {
                Ok(s) => s,
                Err(e) => return e,
            }
        } else {
            ",".to_string()
        };

        if decimal_sep.is_empty() || decimal_sep == group_sep {
            return CalcResult::new_error(Error::VALUE, cell, "Invalid separators".to_string());
        }

        // The documented result of an empty text, which VALUE does not share.
        if text.is_empty() {
            return CalcResult::Number(0.0);
        }

        let trimmed = text.trim();

        // Handle percentage suffix
        let (trimmed, pct_count) = {
            let mut t = trimmed;
            let mut count = 0u32;
            while t.ends_with('%') {
                t = &t[..t.len() - 1];
                count += 1;
            }
            (t.trim_end(), count)
        };

        if trimmed.is_empty() {
            return CalcResult::new_error(Error::VALUE, cell, "Empty string".to_string());
        }

        // Remove group separators, replace decimal separator with '.'
        let cleaned = trimmed.replace(&group_sep, "");
        let cleaned = cleaned.replace(&decimal_sep, ".");

        // Reject if more than one '.' after replacement
        if cleaned.matches('.').count() > 1 {
            return CalcResult::new_error(
                Error::VALUE,
                cell,
                "Multiple decimal separators".to_string(),
            );
        }

        match cleaned.parse::<f64>() {
            Ok(mut v) => {
                for _ in 0..pct_count {
                    v /= 100.0;
                }
                CalcResult::Number(v)
            }
            Err(_) => match self.time_or_date(text.trim_matches(' ')) {
                Some(value) => CalcResult::Number(value),
                None => {
                    CalcResult::new_error(Error::VALUE, cell, "Cannot parse number".to_string())
                }
            },
        }
    }

    /// PROPER(text) — Converts text to title case (first letter of each word uppercase).
    pub(crate) fn fn_proper(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        let s = match self.get_string(&args[0], cell) {
            Ok(s) => s,
            Err(e) => return e,
        };
        let result = proper_case(&s);
        CalcResult::String(result)
    }

    /// REPLACE(old_text, start_num, num_chars, new_text)
    /// Replaces num_chars characters starting at start_num (1-indexed) with new_text.
    pub(crate) fn fn_replace(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 4 {
            return CalcResult::new_args_number_error(cell);
        }
        let old_text = match self.get_string(&args[0], cell) {
            Ok(s) => s,
            Err(e) => return e,
        };
        let start_num = match self.get_number(&args[1], cell) {
            Ok(f) => {
                let n = f.floor() as i64;
                if n < 1 {
                    return CalcResult::new_error(
                        Error::VALUE,
                        cell,
                        "start_num must be >= 1".to_string(),
                    );
                }
                n as usize
            }
            Err(e) => return e,
        };
        let num_chars = match self.get_number(&args[2], cell) {
            Ok(f) => {
                let n = f.floor() as i64;
                if n < 0 {
                    return CalcResult::new_error(
                        Error::VALUE,
                        cell,
                        "num_chars must be >= 0".to_string(),
                    );
                }
                n as usize
            }
            Err(e) => return e,
        };
        let new_text = match self.get_string(&args[3], cell) {
            Ok(s) => s,
            Err(e) => return e,
        };

        if self.workbook.settings.compatibility_version == CompatibilityVersion::Version1 {
            let replaced = with_units_replaced(&old_text, start_num - 1, num_chars, &new_text);
            return CalcResult::String(replaced);
        }
        let chars: Vec<char> = old_text.chars().collect();
        let len = chars.len();
        // start_num is 1-indexed; clamp to valid range
        let start = (start_num - 1).min(len);
        let end = (start + num_chars).min(len);
        let result: String = chars[..start]
            .iter()
            .chain(new_text.chars().collect::<Vec<_>>().iter())
            .chain(chars[end..].iter())
            .collect();
        CalcResult::String(result)
    }
}

fn proper_case(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut capitalize_next = true;
    for c in s.chars() {
        if c.is_alphabetic() {
            if capitalize_next {
                result.extend(c.to_uppercase());
                capitalize_next = false;
            } else {
                result.extend(c.to_lowercase());
            }
        } else {
            result.push(c);
            capitalize_next = true;
        }
    }
    result
}
