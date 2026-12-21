const SIGNIFICANT_DIGITS: i64 = 15;

const EXACT_POWERS_OF_TEN: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

#[derive(Clone, Copy)]
pub(super) enum Rounding {
    HalfAwayFromZero,
    AwayFromZero,
    TowardZero,
}

/// Rounds the 15 significant digits Excel shows of `value`, not its binary expansion: 1.005 is
/// stored slightly below the tie and still rounds to 1.01. The result is infinite when it does
/// not fit in a `f64`.
pub(super) fn round_decimal(value: f64, decimal_places: i32, rounding: Rounding) -> f64 {
    if !value.is_finite() {
        return value;
    }
    let Some((mantissa, exponent)) = significant_digits(value.abs()) else {
        return value;
    };
    let last_place = -i64::from(decimal_places);
    let dropped_digits = last_place - exponent;
    let magnitude = if dropped_digits <= 0 {
        // The 15 digits of the largest numbers round past them.
        scaled(mantissa, exponent).min(f64::MAX)
    } else {
        // One more digit than the mantissa has already drops all of it.
        let unit = 10_u64.pow(dropped_digits.min(SIGNIFICANT_DIGITS + 1) as u32);
        let kept = mantissa / unit;
        let remainder = mantissa % unit;
        match rounding {
            Rounding::TowardZero => scaled(kept, last_place),
            Rounding::HalfAwayFromZero => {
                scaled(kept + u64::from(remainder * 2 >= unit), last_place)
            }
            Rounding::AwayFromZero if remainder == 0 => scaled(kept, last_place),
            // Deliberate: Excel adds the step in binary, so ROUNDUP(0.25,1) is 0.2+0.1 and
            // not the f64 nearest to 0.3.
            Rounding::AwayFromZero => scaled(kept, last_place) + scaled(1, last_place),
        }
    };
    if value < 0.0 && magnitude != 0.0 {
        -magnitude
    } else {
        magnitude
    }
}

// The mantissa, below 10^15, and the power of ten that scales it.
fn significant_digits(magnitude: f64) -> Option<(u64, i64)> {
    if magnitude < 1e15 && magnitude.fract() == 0.0 {
        return Some((magnitude as u64, 0));
    }
    let decimals = SIGNIFICANT_DIGITS - 1;
    let text = format!("{magnitude:.*e}", decimals as usize);
    let (digits, exponent) = text.split_once('e')?;
    let mantissa = digits
        .bytes()
        .filter(u8::is_ascii_digit)
        .fold(0, |mantissa, digit| mantissa * 10 + u64::from(digit - b'0'));
    Some((mantissa, exponent.parse::<i64>().ok()? - decimals))
}

// The f64 nearest to mantissa * 10^exponent, for a mantissa up to 10^15.
fn scaled(mantissa: u64, exponent: i64) -> f64 {
    let power = usize::try_from(exponent.unsigned_abs())
        .ok()
        .and_then(|index| EXACT_POWERS_OF_TEN.get(index));
    match power {
        // Both operands are exact, so the single operation is correctly rounded.
        Some(power) if exponent < 0 => mantissa as f64 / power,
        Some(power) => mantissa as f64 * power,
        None => format!("{mantissa}e{exponent}")
            .parse()
            .unwrap_or(f64::INFINITY),
    }
}
