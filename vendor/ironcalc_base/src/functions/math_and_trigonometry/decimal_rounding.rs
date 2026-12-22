const SIGNIFICANT_DIGITS: i64 = 15;
const MANTISSA_LIMIT: u64 = 10_u64.pow(SIGNIFICANT_DIGITS as u32);

const EXACT_POWERS_OF_TEN: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

#[derive(Clone, Copy)]
pub(crate) enum Rounding {
    HalfAwayFromZero,
    AwayFromZero,
    TowardZero,
}

/// Rounds the 15 significant digits Excel shows of `value`, not its binary expansion: 1.005 is
/// stored slightly below the tie and still rounds to 1.01. The result is infinite when it does
/// not fit in a `f64`.
pub(crate) fn round_decimal(value: f64, decimal_places: i32, rounding: Rounding) -> f64 {
    if !value.is_finite() {
        return value;
    }
    let Some((mantissa, exponent)) = significant_digits(value.abs()) else {
        return value;
    };
    let last_place = -i64::from(decimal_places);
    let magnitude = if last_place <= exponent {
        // The 15 digits of the largest numbers round past them.
        scaled(mantissa, exponent).min(f64::MAX)
    } else {
        let unit = dropped_unit(exponent, last_place);
        let kept = mantissa / unit;
        let remainder = mantissa % unit;
        match rounding {
            Rounding::TowardZero => scaled(kept, last_place),
            Rounding::HalfAwayFromZero => scaled(half_up(mantissa, unit), last_place),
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

/// The digits `round_decimal` gives with `HalfAwayFromZero`, before they become a `f64`: an
/// integer and the power of ten that scales it. `None` when the number is not finite.
pub(crate) fn rounded_digits(value: f64, decimal_places: i32) -> Option<(u64, i64)> {
    if !value.is_finite() {
        return None;
    }
    let (mantissa, exponent) = significant_digits(value.abs())?;
    let last_place = -i64::from(decimal_places);
    if last_place <= exponent {
        return Some((mantissa, exponent));
    }
    let unit = dropped_unit(exponent, last_place);
    Some((half_up(mantissa, unit), last_place))
}

// What the digits below `last_place` are counted in. One more digit than the mantissa has
// already drops all of it.
fn dropped_unit(exponent: i64, last_place: i64) -> u64 {
    10_u64.pow((last_place - exponent).min(SIGNIFICANT_DIGITS + 1) as u32)
}

fn half_up(mantissa: u64, unit: u64) -> u64 {
    mantissa / unit + u64::from(mantissa % unit * 2 >= unit)
}

// The mantissa, up to 10^15, and the power of ten that scales it.
fn significant_digits(magnitude: f64) -> Option<(u64, i64)> {
    if magnitude < 1e15 && magnitude.fract() == 0.0 {
        return Some((magnitude as u64, 0));
    }
    match shortest_digits_rounded(magnitude) {
        Some(digits) => Some(digits),
        None => exact_digits_rounded(magnitude),
    }
}

// The shortest decimal that reads back as `magnitude`, rounded to 15 digits without allocating.
// It rounds as the exact value does unless it is itself a tie, where the exact value may be on
// either side, or the number is subnormal and has fewer digits than 15: both give `None`.
fn shortest_digits_rounded(magnitude: f64) -> Option<(u64, i64)> {
    if magnitude < f64::MIN_POSITIVE {
        return None;
    }
    let mut buffer = ryu::Buffer::new();
    let text = buffer.format_finite(magnitude);
    let (digits, exponent) = text.split_once('e').unwrap_or((text, "0"));
    let mut mantissa = 0_u64;
    let mut exponent = exponent.parse::<i64>().ok()?;
    let mut in_decimals = false;
    for byte in digits.bytes() {
        if byte == b'.' {
            in_decimals = true;
        } else {
            mantissa = mantissa * 10 + u64::from(byte - b'0');
            exponent -= i64::from(in_decimals);
        }
    }
    while mantissa >= MANTISSA_LIMIT && mantissa.is_multiple_of(10) {
        mantissa /= 10;
        exponent += 1;
    }
    let mut unit = 1;
    while mantissa / unit >= MANTISSA_LIMIT {
        unit *= 10;
        exponent += 1;
    }
    let doubled_remainder = mantissa % unit * 2;
    if doubled_remainder == unit {
        return None;
    }
    Some((
        mantissa / unit + u64::from(doubled_remainder > unit),
        exponent,
    ))
}

fn exact_digits_rounded(magnitude: f64) -> Option<(u64, i64)> {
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{exact_digits_rounded, shortest_digits_rounded};

    fn without_trailing_zeros((mut mantissa, mut exponent): (u64, i64)) -> (u64, i64) {
        while mantissa.is_multiple_of(10) {
            mantissa /= 10;
            exponent += 1;
        }
        (mantissa, exponent)
    }

    fn assert_same_digits(magnitude: f64) {
        if let Some(digits) = shortest_digits_rounded(magnitude) {
            assert_eq!(
                without_trailing_zeros(digits),
                without_trailing_zeros(exact_digits_rounded(magnitude).unwrap()),
                "{magnitude:e}"
            );
        }
    }

    #[test]
    fn the_shortest_decimal_rounds_to_the_digits_of_the_exact_value() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        for _ in 0..200_000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            // Any exponent, then amounts with two decimals and their products.
            let any = f64::from_bits(state >> 1);
            if any.is_normal() {
                assert_same_digits(any);
            }
            let amount = (state % 100_000_000 + 1) as f64 / 100.0;
            assert_same_digits(amount);
            assert_same_digits(amount * 1.005);
            assert_same_digits(amount / 3.0);
            // A sixteenth digit of 5 is a tie.
            assert_same_digits(
                ((state % 900_000_000_000_000 + 100_000_000_000_000) * 10 + 5) as f64,
            );
        }
    }

    #[test]
    fn ties_and_subnormal_numbers_are_left_to_the_exact_digits() {
        assert_eq!(shortest_digits_rounded(1000000000000005.0), None);
        assert_eq!(shortest_digits_rounded(5e-324), None);
        assert!(shortest_digits_rounded(0.1 + 0.2).is_some());
        assert_same_digits(f64::MAX);
        assert_same_digits(f64::MIN_POSITIVE);
        assert_same_digits(999999999999999.9);
    }
}
