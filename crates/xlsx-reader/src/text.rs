use std::borrow::Cow;

// Excel's `_xHHHH_` escapes for characters XML 1.0 cannot carry, decoded as IronCalc does.
fn xlsx_escape_at(s: &str) -> Option<char> {
    let bytes = s.as_bytes();
    if bytes.len() >= 7
        && bytes[0] == b'_'
        && bytes[1] == b'x'
        && bytes[6] == b'_'
        && let Some(hex) = s.get(2..6)
        && hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return u32::from_str_radix(hex, 16).ok().and_then(char::from_u32);
    }
    None
}

pub fn decoded_xlsx_chars(s: &str) -> impl Iterator<Item = char> + '_ {
    let mut rest = s;
    std::iter::from_fn(move || {
        if let Some(c) = xlsx_escape_at(rest) {
            rest = &rest[7..];
            return Some(c);
        }
        let c = rest.chars().next()?;
        rest = &rest[c.len_utf8()..];
        Some(c)
    })
}

pub fn decode_xlsx_escapes(s: &str) -> Cow<'_, str> {
    let is_escape = |(at, _): (usize, &str)| xlsx_escape_at(&s[at..]).is_some();
    if !s.match_indices("_x").any(is_escape) {
        return Cow::Borrowed(s);
    }
    Cow::Owned(decoded_xlsx_chars(s).collect())
}

// XML reads a CR LF or a lone CR of the file as one LF; quick-xml leaves that to its caller.
// One written as a reference (`&#13;`) stays, so this comes before unescaping.
pub(crate) fn with_line_feeds(text: Cow<'_, str>) -> Cow<'_, str> {
    if !text.contains('\r') {
        return text;
    }
    Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
}

// An xsd:boolean attribute read as IronCalc reads it: trimmed, case-insensitive, and false
// when absent or unrecognised.
pub(crate) fn parse_bool_false(value: Option<&str>) -> bool {
    match value.map(str::trim) {
        Some(value) => value == "1" || value.eq_ignore_ascii_case("true"),
        None => false,
    }
}
