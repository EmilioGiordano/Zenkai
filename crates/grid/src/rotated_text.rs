use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use gpui_kit::*;

const MAX_ENTRIES: usize = 256;
// GPUI rasterises an SVG at twice its size and shrinks anything past 8192 pixels, which
// would draw the text smaller than the cell's font, so larger blocks are cut first.
const MAX_DEVICE_SIDE: f32 = 4_000.0;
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

// Text broken at `width` by the grid's own wrapping, so the lines match upright wrapped text.
pub(crate) struct Wrapped<'a> {
    pub lines: &'a [WrappedLine],
    pub text: &'a str,
    pub width: Pixels,
    pub align: TextAlign,
}

struct Block {
    lines: Vec<String>,
    width: f32,
    align: TextAlign,
    ascent: f32,
    descent: f32,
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
pub(crate) fn paint_line(
    line: &ShapedLine,
    face: &Face,
    center: Point<Pixels>,
    degrees: i16,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::Result<()> {
    let max_side = MAX_DEVICE_SIDE / window.scale_factor();
    let (text, width) = fitted(&line.text, f32::from(line.width), max_side);
    if text.is_empty() {
        return Ok(());
    }
    let key = cache_key(text, face, None);
    let build = || Block {
        lines: vec![text.to_string()],
        width,
        align: TextAlign::Left,
        ascent: f32::from(line.ascent),
        descent: f32::from(line.descent),
    };
    draw(key, build, face, center, degrees, window, cx)
}

// The whole block turns as one piece about its own centre, like the mockup's wrapped cell.
pub(crate) fn paint_wrapped(
    wrapped: &Wrapped,
    face: &Face,
    center: Point<Pixels>,
    degrees: i16,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::Result<()> {
    let max_side = MAX_DEVICE_SIDE / window.scale_factor();
    let width = f32::from(wrapped.width).min(max_side);
    let key = cache_key(wrapped.text, face, Some((width, wrapped.align)));
    let build = || {
        let line_height = f32::from(face.line_height).max(1.0);
        let first = wrapped.lines.first();
        Block {
            lines: wrapped_lines(wrapped.lines, (max_side / line_height) as usize),
            width,
            align: wrapped.align,
            ascent: first.map_or(0.0, |line| f32::from(line.ascent())),
            descent: first.map_or(0.0, |line| f32::from(line.descent())),
        }
    };
    draw(key, build, face, center, degrees, window, cx)
}

fn draw(
    key: u64,
    build: impl FnOnce() -> Block,
    face: &Face,
    center: Point<Pixels>,
    degrees: i16,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::Result<()> {
    if !cx.has_global::<RenderedTexts>() {
        cx.set_global(RenderedTexts::default());
    }
    let rendered = {
        let mut texts = cx.global::<RenderedTexts>().0.borrow_mut();
        match texts.get(&key) {
            Some(found) => found.clone(),
            None => {
                if texts.len() >= MAX_ENTRIES {
                    texts.clear();
                }
                let rendered = render(key, &build(), face);
                texts.insert(key, rendered.clone());
                rendered
            }
        }
    };
    let extent = size(px(rendered.width as f32), px(rendered.height as f32));
    window.paint_svg(
        Bounds::centered_at(center, extent),
        rendered.path.clone(),
        Some(&rendered.data[..]),
        rotation_about(center, degrees, window.scale_factor()),
        face.color,
        cx,
    )
}

// Each line of a wrapped paragraph starts at the glyph its wrap boundary names; a space
// left at the end of a line is not part of what is drawn.
fn wrapped_lines(paragraphs: &[WrappedLine], max_lines: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in paragraphs {
        let mut starts = vec![0];
        starts.extend(paragraph.wrap_boundaries().iter().filter_map(|boundary| {
            let run = paragraph.runs().get(boundary.run_ix)?;
            Some(run.glyphs.get(boundary.glyph_ix)?.index)
        }));
        for (at, start) in starts.iter().enumerate() {
            let end = starts.get(at + 1).copied().unwrap_or(paragraph.text.len());
            let line = paragraph.text.get(*start..end).unwrap_or("");
            lines.push(line.trim_end().to_string());
        }
        if lines.len() >= max_lines {
            lines.truncate(max_lines);
            break;
        }
    }
    lines
}

fn cache_key(text: &str, face: &Face, wrapped: Option<(f32, TextAlign)>) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    face.family.hash(&mut hasher);
    f32::from(face.font_size).to_bits().hash(&mut hasher);
    f32::from(face.line_height).to_bits().hash(&mut hasher);
    (face.bold, face.italic, face.underline, face.strike).hash(&mut hasher);
    wrapped
        .map(|(width, align)| (width.to_bits(), anchor(align)))
        .hash(&mut hasher);
    hasher.finish()
}

fn anchor(align: TextAlign) -> &'static str {
    match align {
        TextAlign::Left => "start",
        TextAlign::Center => "middle",
        TextAlign::Right => "end",
    }
}

fn render(key: u64, block: &Block, face: &Face) -> Rendered {
    let width = block.width.ceil() as u32 + 2 * MARGIN;
    let line_height = f32::from(face.line_height).max(1.0);
    let height = (line_height * block.lines.len() as f32).ceil().max(1.0) as u32;
    let x = match block.align {
        TextAlign::Left => MARGIN as f32,
        TextAlign::Center => width as f32 / 2.0,
        TextAlign::Right => (width - MARGIN) as f32,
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
    use super::{Block, Face, cache_key, escape_xml, fitted, render, rotation_about, svg_family};
    use gpui_kit::{TextAlign, black, point, px};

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
    fn the_wrap_width_and_alignment_are_part_of_the_cache_key() {
        let flat = cache_key("text", &face(), None);
        let wrapped = cache_key("text", &face(), Some((80.0, TextAlign::Left)));
        assert_ne!(flat, wrapped);
        assert_ne!(
            wrapped,
            cache_key("text", &face(), Some((90.0, TextAlign::Left)))
        );
        assert_ne!(
            wrapped,
            cache_key("text", &face(), Some((80.0, TextAlign::Center)))
        );
    }

    #[test]
    fn a_block_draws_one_escaped_text_element_per_line() {
        let block = Block {
            lines: vec!["a<b".into(), "c&d".into(), String::new()],
            width: 60.0,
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
}
