use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;

use gpui_kit::*;

use crate::rotated_cache::SpriteCache;
use crate::svg_text::{self, Block, MARGIN, anchor};

const MAX_DEVICE_SIDE: f32 = 4_000.0;
// A picture is rasterised at twice its size, so this is a few megabytes of transient pixels
// at most, however many lines a cell holds.
const MAX_DEVICE_AREA: f32 = 1_500_000.0;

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

// Where the text turns: the centre of its cell, and the cell, since nothing outside the
// cell shows.
pub(crate) struct Placement {
    pub center: Point<Pixels>,
    pub cell: Size<Pixels>,
    pub degrees: i16,
}

// `Flat` means the text was not drawn because the sprite budget is spent: the caller
// draws it upright instead.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Drawn {
    Rotated,
    Flat,
}

// Text broken at `width` by the grid's own wrapping, so the lines match upright wrapped text.
pub(crate) struct Wrapped<'a> {
    pub lines: &'a [WrappedLine],
    pub text: &'a str,
    pub width: Pixels,
    pub align: TextAlign,
}

// Text is drawn as an SVG `<text>` through GPUI's SVG renderer, which has no glyph
// rotation of its own: the sprite is rotated about the centre of the text instead.
pub(crate) fn paint_line(
    line: &ShapedLine,
    face: &Face,
    at: &Placement,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::Result<Drawn> {
    let scale = window.scale_factor();
    let (reach_width, _) = reach(at, scale, f32::from(face.line_height));
    let (text, width) = centered_slice(&line.text, f32::from(line.width), reach_width);
    if text.is_empty() {
        return Ok(Drawn::Rotated);
    }
    let extent = width.min(reach_width);
    let key = cache_key(text, face, None, extent, &(0..1), scale);
    let build = || Block {
        lines: vec![text.to_string()],
        extent,
        wrap_width: width,
        align: TextAlign::Left,
        ascent: f32::from(line.ascent),
        descent: f32::from(line.descent),
    };
    draw(key, build, face, at, window, cx)
}

// The whole block turns as one piece about its own centre, like the mockup's wrapped cell.
// Only the lines that can reach the cell are drawn, so a cell holding hundreds of lines
// makes a picture no bigger than the cell shows.
pub(crate) fn paint_wrapped(
    wrapped: &Wrapped,
    face: &Face,
    at: &Placement,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::Result<Drawn> {
    let scale = window.scale_factor();
    let (reach_width, reach_height) = reach(at, scale, f32::from(face.line_height));
    let wrap_width = f32::from(wrapped.width).max(1.0);
    let extent = wrap_width.min(reach_width);
    let line_height = f32::from(face.line_height).max(1.0);
    let by_area = MAX_DEVICE_AREA / (scale * scale * (extent + 2.0 * MARGIN as f32) * line_height);
    let max_lines = ((reach_height / line_height) as usize + 2).min(by_area as usize);
    let rows = kept_range(line_count(wrapped.lines), max_lines);
    let wrap = Some((wrap_width, wrapped.align));
    let key = cache_key(wrapped.text, face, wrap, extent, &rows, scale);
    let build = || {
        let first = wrapped.lines.first();
        Block {
            lines: wrapped_lines(wrapped.lines, &rows),
            extent,
            wrap_width,
            align: wrapped.align,
            ascent: first.map_or(0.0, |line| f32::from(line.ascent())),
            descent: first.map_or(0.0, |line| f32::from(line.descent())),
        }
    };
    draw(key, build, face, at, window, cx)
}

fn draw(
    key: u64,
    build: impl FnOnce() -> Block,
    face: &Face,
    at: &Placement,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::Result<Drawn> {
    if !cx.has_global::<SpriteCache>() {
        cx.set_global(SpriteCache::default());
    }
    let scale = window.scale_factor();
    let rendered = {
        let mut sprites = cx.global::<SpriteCache>().state();
        match sprites.get(key) {
            Some(known) => known,
            None => {
                let block = build();
                let (width, height) = svg_text::dimensions(&block, face.line_height);
                let atlas_pixels = (width as f32 * height as f32 * scale * scale * 4.0) as u64;
                let rendered = sprites
                    .admit(key, atlas_pixels)
                    .then(|| svg_text::render(key, &block, face));
                sprites.put(key, rendered.clone());
                rendered
            }
        }
    };
    let Some(rendered) = rendered else {
        return Ok(Drawn::Flat);
    };
    let extent = size(px(rendered.width as f32), px(rendered.height as f32));
    let painted = window.paint_svg(
        Bounds::centered_at(at.center, extent),
        rendered.path.clone(),
        Some(&rendered.data[..]),
        rotation_about(at.center, at.degrees, scale),
        face.color,
        cx,
    );
    if painted.is_err() {
        cx.global::<SpriteCache>().state().put(key, None);
    }
    painted.map(|()| Drawn::Rotated)
}

// What of an unrotated block can show once the cell turns: the cell's own bounding box in
// the block's frame, capped to what GPUI rasterises without shrinking the text, and so that
// even one line stays under the area cap.
fn reach(at: &Placement, scale: f32, line_height: f32) -> (f32, f32) {
    let (width, height) = visible_extent(
        f32::from(at.cell.width),
        f32::from(at.cell.height),
        at.degrees,
    );
    let side = MAX_DEVICE_SIDE / scale;
    let by_area = MAX_DEVICE_AREA / (scale * scale * line_height.max(1.0)) - 2.0 * MARGIN as f32;
    (width.min(side).min(by_area), height.min(side))
}

fn visible_extent(cell_width: f32, cell_height: f32, degrees: i16) -> (f32, f32) {
    let (sin, cos) = f32::from(degrees).to_radians().sin_cos();
    let (sin, cos) = (sin.abs(), cos.abs());
    (
        cell_width * cos + cell_height * sin,
        cell_width * sin + cell_height * cos,
    )
}

// The middle of a line wider than `reach`, by character count: the text turns about its
// centre, so the ends are what falls outside. Returns the slice and its estimated width.
fn centered_slice(text: &str, width: f32, reach: f32) -> (&str, f32) {
    if width <= reach {
        return (text, width);
    }
    let total = text.chars().count();
    let wanted = ((total as f32) * reach / width).ceil() as usize + 8;
    let mut kept = wanted.min(total);
    if (total - kept) & 1 == 1 {
        kept += 1;
    }
    let skip = (total - kept) / 2;
    let start = text
        .char_indices()
        .nth(skip)
        .map_or(text.len(), |(at, _)| at);
    let end = text
        .char_indices()
        .nth(skip + kept)
        .map_or(text.len(), |(at, _)| at);
    (&text[start..end], width * (kept as f32) / (total as f32))
}

// The same number of lines is dropped above and below, so the block keeps its centre.
fn kept_range(total: usize, max: usize) -> Range<usize> {
    if total <= max {
        return 0..total;
    }
    let mut kept = max.max(1);
    if (total - kept) & 1 == 1 {
        kept += 1;
    }
    let start = (total - kept) / 2;
    start..start + kept
}

fn line_count(paragraphs: &[WrappedLine]) -> usize {
    paragraphs
        .iter()
        .map(|paragraph| paragraph.wrap_boundaries().len() + 1)
        .sum()
}

// Each line of a wrapped paragraph starts at the glyph its wrap boundary names; a space
// left at the end of a line is not part of what is drawn.
fn wrapped_lines(paragraphs: &[WrappedLine], rows: &Range<usize>) -> Vec<String> {
    let mut lines = Vec::with_capacity(rows.len());
    let mut index = 0;
    for paragraph in paragraphs {
        let mut starts = vec![0];
        starts.extend(paragraph.wrap_boundaries().iter().filter_map(|boundary| {
            let run = paragraph.runs().get(boundary.run_ix)?;
            Some(run.glyphs.get(boundary.glyph_ix)?.index)
        }));
        for (at, start) in starts.iter().enumerate() {
            if rows.contains(&index) {
                let end = starts.get(at + 1).copied().unwrap_or(paragraph.text.len());
                let line = paragraph.text.get(*start..end).unwrap_or("");
                lines.push(line.trim_end().to_string());
            }
            index += 1;
        }
        if index >= rows.end {
            break;
        }
    }
    lines
}

// Everything that changes the picture, and nothing that does not: the angle is not in it,
// so turning the text reuses the sprite.
fn cache_key(
    text: &str,
    face: &Face,
    wrap: Option<(f32, TextAlign)>,
    extent: f32,
    rows: &Range<usize>,
    scale: f32,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    face.family.hash(&mut hasher);
    f32::from(face.font_size).to_bits().hash(&mut hasher);
    f32::from(face.line_height).to_bits().hash(&mut hasher);
    (face.bold, face.italic, face.underline, face.strike).hash(&mut hasher);
    wrap.map(|(width, align)| (width.to_bits(), anchor(align)))
        .hash(&mut hasher);
    (extent.to_bits(), rows.start, rows.end, scale.to_bits()).hash(&mut hasher);
    hasher.finish()
}

fn rotation_about(center: Point<Pixels>, degrees: i16, scale: f32) -> TransformationMatrix {
    // Excel angles turn counterclockwise; GPUI rotates clockwise.
    TransformationMatrix::unit()
        .translate(center.scale(scale))
        .rotate(radians(-f32::from(degrees).to_radians()))
        .translate(center.scale(-scale))
}

#[cfg(test)]
mod tests {
    use gpui_kit::{TextAlign, black, point, px, size};

    use super::{
        Face, Placement, cache_key, centered_slice, kept_range, reach, rotation_about,
        visible_extent,
    };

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
    fn a_line_that_fits_is_kept_whole() {
        assert_eq!(centered_slice("hello", 50.0, 100.0), ("hello", 50.0));
    }

    #[test]
    fn a_wide_line_keeps_its_middle_at_char_boundaries() {
        let text = "é".repeat(100);
        let (slice, width) = centered_slice(&text, 1000.0, 100.0);
        assert_eq!(slice.chars().count(), 18);
        assert!(slice.chars().all(|character| character == 'é'));
        assert_eq!(width, 180.0);
        let (middle, _) = centered_slice("abcdefghijklmnopqrstuvwxyz", 260.0, 10.0);
        assert_eq!(middle, "ijklmnopqr");
    }

    #[test]
    fn the_slice_is_symmetric_about_the_original_centre() {
        let text: String = (0..200u32)
            .filter_map(|at| char::from_u32(0x4E00 + at))
            .collect();
        let (slice, _) = centered_slice(&text, 2000.0, 100.0);
        let from = text.find(slice).unwrap();
        assert_eq!(from, text.len() - from - slice.len());
    }

    #[test]
    fn a_cell_shows_its_bounding_box_in_the_block_frame() {
        let (width, height) = visible_extent(100.0, 20.0, 90);
        assert!((width - 20.0).abs() < 1e-3 && (height - 100.0).abs() < 1e-3);
        let (width, height) = visible_extent(100.0, 20.0, 0);
        assert!((width - 100.0).abs() < 1e-3 && (height - 20.0).abs() < 1e-3);
        let (width, height) = visible_extent(100.0, 20.0, -45);
        assert!((width - 84.85).abs() < 0.01 && (height - 84.85).abs() < 0.01);
    }

    #[test]
    fn a_huge_cell_is_capped_at_what_gpui_rasterises() {
        let placement = |width, height| Placement {
            center: point(px(0.0), px(0.0)),
            cell: size(px(width), px(height)),
            degrees: 0,
        };
        assert_eq!(
            reach(&placement(5000.0, 5000.0), 1.0, 17.0),
            (4000.0, 4000.0)
        );
        assert_eq!(reach(&placement(5000.0, 100.0), 2.0, 17.0), (2000.0, 100.0));
        let (width, _) = reach(&placement(5000.0, 5000.0), 1.0, 700.0);
        assert!((width - (1_500_000.0 / 700.0 - 4.0)).abs() < 0.01);
    }

    #[test]
    fn lines_are_dropped_evenly_above_and_below() {
        assert_eq!(kept_range(10, 20), 0..10);
        assert_eq!(kept_range(300, 4), 148..152);
        assert_eq!(kept_range(301, 4), 148..153);
        assert_eq!(kept_range(300, 0), 149..151);
        for total in 1..60 {
            for max in 0..60 {
                let kept = kept_range(total, max);
                assert!(kept.end <= total);
                assert_eq!(kept.start, total - kept.end, "{total} {max}");
                assert!(kept.len() <= max.max(1) + 1);
            }
        }
    }

    #[test]
    fn what_changes_the_picture_changes_the_key_and_the_angle_does_not() {
        let flat = cache_key("text", &face(), None, 50.0, &(0..1), 1.0);
        let wide = Some((80.0, TextAlign::Left));
        let wrapped = cache_key("text", &face(), wide, 50.0, &(0..1), 1.0);
        assert_ne!(flat, wrapped);
        let other_width = Some((90.0, TextAlign::Left));
        assert_ne!(
            wrapped,
            cache_key("text", &face(), other_width, 50.0, &(0..1), 1.0)
        );
        let centered = Some((80.0, TextAlign::Center));
        assert_ne!(
            wrapped,
            cache_key("text", &face(), centered, 50.0, &(0..1), 1.0)
        );
        assert_ne!(
            wrapped,
            cache_key("text", &face(), wide, 40.0, &(0..1), 1.0)
        );
        assert_ne!(
            wrapped,
            cache_key("text", &face(), wide, 50.0, &(0..2), 1.0)
        );
        assert_ne!(
            wrapped,
            cache_key("text", &face(), wide, 50.0, &(0..1), 2.0)
        );
        assert_eq!(
            wrapped,
            cache_key("text", &face(), wide, 50.0, &(0..1), 1.0)
        );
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
