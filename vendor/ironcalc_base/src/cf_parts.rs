use crate::cf_types::{CfCellResult, CfRule};
use crate::types::{Dxf, DxfBorder, DxfFont, Font};

/// What a result of a rule changes of how its cell looks, a bit for each thing that two rules may
/// differ on. The last result that changes a thing decides it, so no other one needs applying.
pub(crate) type Parts = u32;

/// Every result has it: it tells that a rule formats the cell, even with a format that says nothing.
const ANY: Parts = 1;
/// The rule stops the ones before it.
pub(crate) const STOPS: Parts = 1 << 1;
const FILL: Parts = 1 << 2;
const FONT_COLOR: Parts = 1 << 3;
const BOLD: Parts = 1 << 4;
const ITALIC: Parts = 1 << 5;
const UNDERLINE: Parts = 1 << 6;
const STRIKE: Parts = 1 << 7;
const LEFT: Parts = 1 << 8;
const RIGHT: Parts = 1 << 9;
const TOP: Parts = 1 << 10;
const BOTTOM: Parts = 1 << 11;
const NUMBER_FORMAT: Parts = 1 << 12;
const ALIGNMENT: Parts = 1 << 13;
/// How many of the bits, the first ones, a format may have. A blank gets nothing else.
pub(crate) const FORMAT_PARTS: usize = 14;
const DATA_BAR: Parts = 1 << 14;
const ICON: Parts = 1 << 15;
const RATING: Parts = 1 << 16;

/// The `dxfs` are the formats a result tells by their place.
pub(crate) fn parts_of(result: &CfCellResult, dxfs: &[Dxf]) -> Parts {
    match result {
        CfCellResult::Dxf(id) => parts_of_dxf(*id, dxfs),
        CfCellResult::ColorScale(_) => ANY | FILL,
        CfCellResult::DataBar { .. } => ANY | DATA_BAR,
        CfCellResult::Icon { .. } => ANY | ICON,
        CfCellResult::Rating { .. } => ANY | RATING,
    }
}

/// Those of every result the rule may give.
pub(crate) fn parts_of_rule(rule: &CfRule, dxfs: &[Dxf]) -> Parts {
    match rule {
        CfRule::ColorScale { .. } => ANY | FILL,
        CfRule::DataBar { .. } => ANY | DATA_BAR,
        CfRule::IconSet { .. } => ANY | ICON,
        CfRule::IconRating { .. } => ANY | RATING,
        _ => rule
            .dxf_id()
            .map_or(Parts::MAX, |id| parts_of_dxf(id, dxfs)),
    }
}

fn parts_of_dxf(id: u32, dxfs: &[Dxf]) -> Parts {
    ANY | dxfs.get(id as usize).map_or(0, parts_of_format)
}

// What `Dxf::apply_to` changes. Every field is named, so that a new one cannot be left out.
fn parts_of_format(dxf: &Dxf) -> Parts {
    let Dxf {
        font,
        fill,
        border,
        num_fmt,
        alignment,
    } = dxf;
    parts_changed(&[
        (fill.is_some(), FILL),
        (num_fmt.is_some(), NUMBER_FORMAT),
        (alignment.is_some(), ALIGNMENT),
    ]) | font.as_ref().map_or(0, parts_of_font)
        | border.as_ref().map_or(0, parts_of_border)
}

fn parts_of_font(font: &DxfFont) -> Parts {
    let DxfFont {
        strike,
        u,
        b,
        i,
        // A cell keeps its own, as in Excel.
        sz: _,
        color,
    } = font;
    parts_changed(&[
        (*color != Font::default().color, FONT_COLOR),
        (b.is_some(), BOLD),
        (i.is_some(), ITALIC),
        (u.is_some(), UNDERLINE),
        (strike.is_some(), STRIKE),
    ])
}

fn parts_of_border(border: &DxfBorder) -> Parts {
    let DxfBorder {
        left,
        right,
        top,
        bottom,
    } = border;
    parts_changed(&[
        (left.is_some(), LEFT),
        (right.is_some(), RIGHT),
        (top.is_some(), TOP),
        (bottom.is_some(), BOTTOM),
    ])
}

fn parts_changed(parts: &[(bool, Parts)]) -> Parts {
    let changed = parts.iter().filter(|(is_changed, _)| *is_changed);
    changed.fold(0, |all, (_, part)| all | part)
}
