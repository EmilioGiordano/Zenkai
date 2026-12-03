use gpui_kit::{Pixels, TextAlign};

use crate::rotated_cache::Rendered;
use crate::rotated_text::Face;

pub(crate) const MARGIN: u32 = 2;

// Lines already cut to what can show: `extent` is the width of the picture, `wrap_width`
// the width the lines were laid out in, which they align inside and may overflow.
pub(crate) struct Block {
    pub lines: Vec<String>,
    pub extent: f32,
    pub wrap_width: f32,
    pub align: TextAlign,
    pub ascent: f32,
    pub descent: f32,
}

pub(crate) fn dimensions(block: &Block, line_height: Pixels) -> (u32, u32) {
    let line_height = f32::from(line_height).max(1.0);
    let width = block.extent.ceil() as u32 + 2 * MARGIN;
    let height = (line_height * block.lines.len() as f32).ceil().max(1.0) as u32;
    (width, height)
}

pub(crate) fn render(key: u64, block: &Block, face: &Face) -> Rendered {
    let (width, height) = dimensions(block, face.line_height);
    let line_height = f32::from(face.line_height).max(1.0);
    let middle = width as f32 / 2.0;
    let x = match block.align {
        TextAlign::Left => middle - block.wrap_width / 2.0,
        TextAlign::Center => middle,
        TextAlign::Right => middle + block.wrap_width / 2.0,
    };
    let weight = if face.bold { 700 } else { 400 };
    let style = if face.italic { "italic" } else { "normal" };
    let decoration = match (face.underline, face.strike) {
        (false, false) => "none",
        (true, false) => "underline",
        (false, true) => "line-through",
        (true, true) => "underline line-through",
    };
    let attributes = format!(
        r##"text-anchor="{anchor}" font-family="{family}" font-size="{size:.2}" font-weight="{weight}" font-style="{style}" text-decoration="{decoration}" xml:space="preserve" fill="#000000""##,
        anchor = anchor(block.align),
        family = svg_family(face.family),
        size = f32::from(face.font_size),
    );
    let first_baseline = (line_height - block.ascent - block.descent) / 2.0 + block.ascent;
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"#
    );
    for (at, line) in block.lines.iter().enumerate() {
        let y = first_baseline + line_height * at as f32;
        svg.push_str(&format!(
            r#"<text x="{x:.2}" y="{y:.2}" {attributes}>{}</text>"#,
            escape_xml(line)
        ));
    }
    svg.push_str("</svg>");
    Rendered {
        path: format!("zenkai-rotated-text-{key:016x}").into(),
        data: svg.into_bytes().into(),
        width,
        height,
    }
}

pub(crate) fn anchor(align: TextAlign) -> &'static str {
    match align {
        TextAlign::Left => "start",
        TextAlign::Center => "middle",
        TextAlign::Right => "end",
    }
}

// ".SystemUIFont" is GPUI's own name for the platform font and means nothing to the SVG
// renderer, which looks fonts up by family name. The name comes from a settings file, so
// only plain family characters get through.
fn svg_family(family: &str) -> String {
    let named = match family {
        ".SystemUIFont" if cfg!(target_os = "windows") => "Segoe UI",
        ".SystemUIFont" if cfg!(target_os = "macos") => "Helvetica Neue",
        ".SystemUIFont" => "sans-serif",
        other => other,
    };
    let plain: String = named
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '(' | ')'))
        .collect();
    format!("'{plain}', sans-serif")
}

// Cell text is untrusted: markup characters are escaped, characters XML 1.0 cannot carry
// become spaces or are dropped, and the bidi controls that would reorder the text are dropped.
fn escape_xml(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            '\u{FFFE}' | '\u{FFFF}' | '\u{200E}' | '\u{200F}' => {}
            '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => {}
            control if control.is_control() => escaped.push(' '),
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use gpui_kit::{TextAlign, black, px};

    use super::{Block, escape_xml, render, svg_family};
    use crate::rotated_text::Face;

    fn face() -> Face<'static> {
        Face {
            family: "Calibri",
            font_size: px(13.0),
            line_height: px(17.0),
            color: black(),
            bold: false,
            italic: false,
            underline: false,
            strike: false,
        }
    }

    #[test]
    fn markup_characters_are_escaped() {
        assert_eq!(
            escape_xml(r#"<a href="x">&'</a>"#),
            "&lt;a href=&quot;x&quot;&gt;&amp;&apos;&lt;/a&gt;"
        );
    }

    #[test]
    fn control_characters_become_spaces_and_noncharacters_vanish() {
        assert_eq!(escape_xml("a\u{0}b\nc\u{7f}d\u{FFFE}e"), "a b c de");
    }

    #[test]
    fn bidi_controls_are_dropped() {
        assert_eq!(escape_xml("a\u{202E}b\u{2067}c\u{200F}d"), "abcd");
    }

    #[test]
    fn family_names_cannot_break_out_of_the_attribute() {
        assert_eq!(
            svg_family("Evil\" onload='x'<script>"),
            "'Evil onloadxscript', sans-serif"
        );
        assert_eq!(svg_family("Calibri"), "'Calibri', sans-serif");
    }

    #[test]
    fn the_system_font_is_named_for_the_svg_renderer() {
        assert!(!svg_family(".SystemUIFont").contains('.'));
    }

    #[test]
    fn a_block_draws_one_escaped_text_element_per_line() {
        let block = Block {
            lines: vec!["a<b".into(), "c&d".into(), String::new()],
            extent: 60.0,
            wrap_width: 60.0,
            align: TextAlign::Center,
            ascent: 10.0,
            descent: 3.0,
        };
        let rendered = render(7, &block, &face());
        let svg = String::from_utf8(rendered.data.to_vec()).unwrap();
        assert_eq!(svg.matches("<text ").count(), 3);
        assert!(svg.contains(">a&lt;b</text>") && svg.contains(">c&amp;d</text>"));
        assert!(svg.contains(r#"text-anchor="middle""#));
        assert_eq!((rendered.width, rendered.height), (64, 51));
    }

    #[test]
    fn text_laid_out_wider_than_the_picture_starts_left_of_it() {
        let block = Block {
            lines: vec!["wide".into()],
            extent: 40.0,
            wrap_width: 100.0,
            align: TextAlign::Left,
            ascent: 10.0,
            descent: 3.0,
        };
        let svg = String::from_utf8(render(1, &block, &face()).data.to_vec()).unwrap();
        assert!(svg.contains(r#"x="-28.00""#), "{svg}");
    }
}
