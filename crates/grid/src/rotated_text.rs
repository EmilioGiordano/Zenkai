use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use gpui_kit::*;

const MAX_ENTRIES: usize = 256;
// GPUI rasterises an SVG at twice its size and shrinks anything past 8192 pixels, which
// would draw the text smaller than the cell's font, so wider lines are cut first.
const MAX_DEVICE_WIDTH: f32 = 4_000.0;
const MARGIN: u32 = 2;

pub(crate) struct Face<'a> {
    pub family: &'a str,
    pub font_size: Pixels,
    pub line_height: Pixels,
    pub color: Hsla,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

#[derive(Clone)]
struct Rendered {
    path: SharedString,
    data: Arc<[u8]>,
    width: u32,
    height: u32,
}

// The SVG bytes are built once per distinct text and face; GPUI then rasterises them into
// its sprite atlas under the same path, so a frame only looks both up.
#[derive(Default)]
struct RenderedTexts(RefCell<HashMap<u64, Rendered>>);

impl Global for RenderedTexts {}

// Text is drawn as an SVG `<text>` through GPUI's SVG renderer, which has no glyph
// rotation of its own: the sprite is rotated about the centre of the text instead.
pub(crate) fn paint(
    line: &ShapedLine,
    face: &Face,
    center: Point<Pixels>,
    degrees: i16,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::Result<()> {
    let scale = window.scale_factor();
    let (text, width) = fitted(&line.text, f32::from(line.width), MAX_DEVICE_WIDTH / scale);
    if text.is_empty() {
        return Ok(());
    }
    if !cx.has_global::<RenderedTexts>() {
        cx.set_global(RenderedTexts::default());
    }
    let rendered = rendered_text(cx.global::<RenderedTexts>(), text, width, line, face);
    let extent = size(px(rendered.width as f32), px(rendered.height as f32));
    window.paint_svg(
        Bounds::centered_at(center, extent),
        rendered.path.clone(),
        Some(&rendered.data[..]),
        rotation_about(center, degrees, scale),
        face.color,
        cx,
    )
}

fn rendered_text(
    texts: &RenderedTexts,
    text: &str,
    width: f32,
    line: &ShapedLine,
    face: &Face,
) -> Rendered {
    let key = cache_key(text, face);
    let mut texts = texts.0.borrow_mut();
    if let Some(found) = texts.get(&key) {
        return found.clone();
    }
    if texts.len() >= MAX_ENTRIES {
        texts.clear();
    }
    let rendered = render(key, text, width, line, face);
    texts.insert(key, rendered.clone());
    rendered
}

fn cache_key(text: &str, face: &Face) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    face.family.hash(&mut hasher);
    f32::from(face.font_size).to_bits().hash(&mut hasher);
    f32::from(face.line_height).to_bits().hash(&mut hasher);
    (face.bold, face.italic, face.underline, face.strike).hash(&mut hasher);
    hasher.finish()
}

fn render(key: u64, text: &str, width: f32, line: &ShapedLine, face: &Face) -> Rendered {
    let width = width.ceil() as u32 + 2 * MARGIN;
    let height = f32::from(face.line_height).ceil().max(1.0) as u32;
    let glyph_height = f32::from(line.ascent + line.descent);
    let baseline = (height as f32 - glyph_height) / 2.0 + f32::from(line.ascent);
    let weight = if face.bold { 700 } else { 400 };
    let style = if face.italic { "italic" } else { "normal" };
    let decoration = match (face.underline, face.strike) {
        (false, false) => "none",
        (true, false) => "underline",
        (false, true) => "line-through",
        (true, true) => "underline line-through",
    };
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}"><text x="{MARGIN}" y="{baseline:.2}" font-family="{family}" font-size="{size:.2}" font-weight="{weight}" font-style="{style}" text-decoration="{decoration}" xml:space="preserve" fill="#000000">{text}</text></svg>"##,
        family = svg_family(face.family),
        size = f32::from(face.font_size),
        text = escape_xml(text),
    );
    Rendered {
        path: format!("zenkai-rotated-text-{key:016x}").into(),
        data: svg.into_bytes().into(),
        width,
        height,
    }
}

// The longest prefix whose estimated width fits `max_width`; the width of that prefix.
fn fitted(text: &str, width: f32, max_width: f32) -> (&str, f32) {
    if width <= max_width {
        return (text, width);
    }
    let total = text.chars().count().max(1);
    let kept = ((total as f32) * max_width / width) as usize;
    let cut = text
        .char_indices()
        .nth(kept)
        .map_or(text.len(), |(at, _)| at);
    (&text[..cut], width * (kept as f32) / (total as f32))
}

fn rotation_about(center: Point<Pixels>, degrees: i16, scale: f32) -> TransformationMatrix {
    // Excel angles turn counterclockwise; GPUI rotates clockwise.
    TransformationMatrix::unit()
        .translate(center.scale(scale))
        .rotate(radians(-f32::from(degrees).to_radians()))
        .translate(center.scale(-scale))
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

// Cell text is untrusted: markup characters are escaped, and characters XML 1.0 cannot
// carry become spaces or are dropped.
fn escape_xml(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            '\u{FFFE}' | '\u{FFFF}' => {}
            control if control.is_control() => escaped.push(' '),
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::{escape_xml, fitted, rotation_about, svg_family};
    use gpui_kit::{point, px};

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
    fn a_line_that_fits_is_kept_whole() {
        assert_eq!(fitted("hello", 50.0, 100.0), ("hello", 50.0));
    }

    #[test]
    fn a_line_too_wide_is_cut_by_characters_at_a_char_boundary() {
        let (text, width) = fitted("ééééé", 100.0, 40.0);
        assert_eq!(text, "éé");
        assert_eq!(width, 40.0);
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
    fn positive_excel_degrees_turn_text_counterclockwise_about_the_centre() {
        let matrix = rotation_about(point(px(10.0), px(10.0)), 90, 1.0);
        let turned = matrix.apply(point(px(20.0), px(10.0)));
        assert!((f32::from(turned.x) - 10.0).abs() < 1e-3);
        assert!((f32::from(turned.y) - 0.0).abs() < 1e-3);
        let unmoved = matrix.apply(point(px(10.0), px(10.0)));
        assert!((f32::from(unmoved.x) - 10.0).abs() < 1e-3);
        assert!((f32::from(unmoved.y) - 10.0).abs() < 1e-3);
    }
}
