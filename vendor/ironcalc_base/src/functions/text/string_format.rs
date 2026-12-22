// DOLLAR, FIXED, NUMBERVALUE, PROPER, REPLACE, ARRAYTOTEXT

use crate::{
    calc_result::CalcResult,
    expressions::{parser::Node, token::Error, types::CellReferenceIndex},
    functions::math_and_trigonometry::decimal_rounding::{round_decimal, Rounding},
    model::Model,
};

// Excel's FIXED and DOLLAR take at most 127 decimals and are #VALUE! past it.
const MAX_DECIMALS: i32 = 127;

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

/// Formats a non-negative number that `round_decimal` already rounded to `decimals`.
fn format_rounded(rounded: f64, decimals: i32, use_thousands: bool) -> String {
    // Excel shows at most 15 significant digits and pads the decimals past them with zeros.
    let magnitude = if rounded > 0.0 {
        rounded.log10().floor() as i32
    } else {
        0
    };
    let shown = decimals.min(14 - magnitude).max(0) as usize;
    let text = format!("{rounded:.shown$}");
    let (integer, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let mut result = if use_thousands {
        group_thousands(integer)
    } else {
        integer.to_string()
    };
    if decimals > 0 {
        result.push('.');
        result.push_str(fraction);
        result.push_str(&"0".repeat(decimals as usize - shown));
    }
    result
}

fn round_for_text(value: f64, decimals: i32, cell: CellReferenceIndex) -> Result<f64, CalcResult> {
    let rounded = round_decimal(value, decimals, Rounding::HalfAwayFromZero);
    if rounded.is_finite() {
        Ok(rounded)
    } else {
        Err(CalcResult::new_error(
            Error::VALUE,
            cell,
            "Result is too large".to_string(),
        ))
    }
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
        let rounded = match round_for_text(value, decimals, cell) {
            Ok(f) => f,
            Err(e) => return e,
        };
        let formatted = format_rounded(rounded.abs(), decimals, true);
        let result = if value < 0.0 {
            format!("(${})", formatted)
        } else {
            format!("${}", formatted)
        };
        CalcResult::String(result)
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
        let rounded = match round_for_text(value, decimals, cell) {
            Ok(f) => f,
            Err(e) => return e,
        };
        let formatted = format_rounded(rounded.abs(), decimals, !no_commas);
        // Excel shows no sign once the number rounds to zero.
        let result = if rounded < 0.0 {
            format!("-{}", formatted)
        } else {
            formatted
        };
        CalcResult::String(result)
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
            Err(_) => CalcResult::new_error(Error::VALUE, cell, "Cannot parse number".to_string()),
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
