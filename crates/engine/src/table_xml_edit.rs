use std::ops::Range as ByteRange;

use roxmltree::Node;

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

pub(crate) fn is_main(node: Node<'_, '_>, name: &str) -> bool {
    node.is_element() && node.has_tag_name((MAIN, name))
}

pub(crate) fn escape_xml_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn find_attribute_value_range(
    xml: &str,
    node: Node<'_, '_>,
    attr_name: &str,
) -> Option<ByteRange<usize>> {
    let node_range = node.range();
    let slice = &xml[node_range.clone()];
    let bytes = slice.as_bytes();
    if bytes.first() != Some(&b'<') {
        return None;
    }
    let mut i = 1;
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' && bytes[i] != b'/'
    {
        i += 1;
    }
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'>' || bytes[i] == b'/' {
            return None;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let name_end = i;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.get(i) != Some(&b'=') {
            return None;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let quote = *bytes.get(i)?;
        if quote != b'"' && quote != b'\'' {
            return None;
        }
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let val_end = i;
        i += 1;
        if &slice[name_start..name_end] == attr_name {
            return Some((node_range.start + val_start)..(node_range.start + val_end));
        }
    }
    None
}

pub(crate) fn inner_text_range(xml: &str, node: Node<'_, '_>) -> Option<ByteRange<usize>> {
    let node_range = node.range();
    let slice = &xml[node_range.clone()];
    let bytes = slice.as_bytes();
    let mut i = 0;
    let mut quote = 0u8;
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b'>' {
            if i > 0 && bytes[i - 1] == b'/' {
                return None;
            }
            let open_end = i + 1;
            let close_start = slice.rfind("</")?;
            return (open_end <= close_start)
                .then_some((node_range.start + open_end)..(node_range.start + close_start));
        }
        i += 1;
    }
    None
}

pub(crate) fn splice_edits(
    xml: &str,
    mut edits: Vec<(ByteRange<usize>, String)>,
) -> Option<String> {
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut out = String::with_capacity(xml.len());
    let mut cursor = 0;
    for (range, replacement) in edits {
        if range.start < cursor || range.end > xml.len() {
            return None;
        }
        out.push_str(&xml[cursor..range.start]);
        out.push_str(&replacement);
        cursor = range.end;
    }
    out.push_str(&xml[cursor..]);
    Some(out)
}
