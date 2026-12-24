use std::fmt;

/// A number as a file holds it: its shortest digits that read back exactly, with an exponent when
/// it is large or small, as Excel writes it. Excel refuses a file with a number of 255 characters
/// and never writes more than 24.
#[derive(Clone, Copy, Debug)]
pub struct NumberText(pub f64);

// Between these a number of 17 digits takes at most 24 characters written plainly.
const SMALLEST_PLAIN: f64 = 1e-5;
const LARGEST_PLAIN: f64 = 1e21;

impl fmt::Display for NumberText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let magnitude = self.0.abs();
        if magnitude == 0.0 || (SMALLEST_PLAIN..LARGEST_PLAIN).contains(&magnitude) {
            return write!(f, "{}", self.0);
        }
        let text = format!("{:E}", self.0);
        match text.split_once('E') {
            Some((digits, exponent)) if !exponent.starts_with('-') => {
                write!(f, "{digits}E+{exponent}")
            }
            _ => f.write_str(&text),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::NumberText;

    #[test]
    fn only_large_and_small_numbers_have_an_exponent() {
        for (number, text) in [
            (0.0, "0"),
            (-2.5, "-2.5"),
            (0.1 + 0.2, "0.30000000000000004"),
            (1e-5, "0.00001"),
            (9.5e-6, "9.5E-6"),
            (1e20, "100000000000000000000"),
            (1e21, "1E+21"),
            (-9.99e307, "-9.99E+307"),
            (1e-307, "1E-307"),
            (5e-324, "5E-324"),
        ] {
            assert_eq!(NumberText(number).to_string(), text);
        }
    }

    #[test]
    fn every_number_reads_back_exactly_from_at_most_24_characters() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        for _ in 0..200_000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let number = f64::from_bits(state);
            if !number.is_finite() {
                continue;
            }
            let text = NumberText(number).to_string();
            assert!(text.len() <= 24, "{text}");
            assert_eq!(text.parse::<f64>().unwrap().to_bits(), number.to_bits());
        }
        for exponent in -7..23 {
            let number = -1.234_567_890_123_456_7 * 10f64.powi(exponent);
            assert!(NumberText(number).to_string().len() <= 24, "{number}");
        }
    }
}
