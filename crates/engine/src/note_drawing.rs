// The VML drawing that shows a sheet's notes. Read only when it holds note shapes alone,
// and written anew from the notes, never edited in place: Excel's VML need not be
// well-formed, and a note's own size and position go back to Excel's default.

use std::fmt::{self, Write};

use roxmltree::{Document, Node};
use zenkai_types::{CellPos, ColIdx, RowIdx};

const VML: &str = "urn:schemas-microsoft-com:vml";
const OFFICE: &str = "urn:schemas-microsoft-com:office:office";
const EXCEL: &str = "urn:schemas-microsoft-com:office:excel";
const SHAPE_PREFIX: &str = "_x0000_s";
// The shape blocks Excel writes in o:idmap are numbers below 1024 / 1024 each; a list this
// long is no file Excel wrote.
const MAX_IDMAP_CHARS: usize = 256;
// What one note shape below takes, rounded up, so the drawing grows once.
const SHAPE_BYTES: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Shown {
    OnHover,
    Always,
}

pub(crate) fn is(node: Node, namespace: &str, name: &str) -> bool {
    node.is_element() && node.has_tag_name((namespace, name))
}

pub(crate) fn only_child<'a, 'input>(
    node: Node<'a, 'input>,
    namespace: &str,
    name: &str,
) -> Option<Node<'a, 'input>> {
    let mut found = node.children().filter(|child| is(*child, namespace, name));
    let first = found.next();
    match found.next() {
        Some(_) => None,
        None => first,
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Shape {
    pub(crate) at: CellPos,
    pub(crate) number: u32,
    pub(crate) shown: Shown,
}

// The shape block list and every note shape; None when the drawing holds anything else.
pub(crate) fn note_shapes(document: &Document) -> Option<(String, Vec<Shape>)> {
    let root = document.root_element();
    if root.tag_name().name() != "xml" || root.tag_name().namespace().is_some() {
        return None;
    }
    let mut idmap = None;
    let mut shapes = Vec::new();
    for node in root.children().filter(Node::is_element) {
        if is(node, OFFICE, "shapelayout") {
            let data = only_child(node, OFFICE, "idmap")?.attribute("data")?;
            let valid = !data.is_empty()
                && data.len() <= MAX_IDMAP_CHARS
                && data.bytes().all(|b| b.is_ascii_digit() || b == b',');
            idmap = Some(valid.then(|| data.to_string())?);
        } else if is(node, VML, "shape") {
            shapes.push(note_shape_read(node)?);
        } else if !is(node, VML, "shapetype") {
            return None;
        }
    }
    Some((idmap?, shapes))
}

fn note_shape_read(shape: Node) -> Option<Shape> {
    let data = only_child(shape, EXCEL, "ClientData")?;
    if data.attribute("ObjectType") != Some("Note") {
        return None;
    }
    let number =
        |name: &str| -> Option<u32> { only_child(data, EXCEL, name)?.text()?.trim().parse().ok() };
    let row = RowIdx::new(number("Row")?)?;
    let column = ColIdx::new(u16::try_from(number("Column")?).ok()?)?;
    let id = shape
        .attribute((OFFICE, "spid"))
        .or_else(|| shape.attribute("id"))?;
    let shape_number = id.strip_prefix(SHAPE_PREFIX)?.parse().ok()?;
    let shown = shown(data)?;
    Some(Shape {
        at: CellPos::new(row, column),
        number: shape_number,
        shown,
    })
}

// x:Visible holds an ST_TrueFalseBlank, blank meaning true; a value outside it, or two of
// them, is no note to guess about.
fn shown(data: Node) -> Option<Shown> {
    let mut visible = data.children().filter(|child| is(*child, EXCEL, "Visible"));
    let first = visible.next();
    if visible.next().is_some() {
        return None;
    }
    let Some(first) = first else {
        return Some(Shown::OnHover);
    };
    match first.text().unwrap_or_default().trim() {
        "" | "t" | "true" | "True" => Some(Shown::Always),
        "f" | "false" | "False" => Some(Shown::OnHover),
        _ => None,
    }
}

// Excel's note shapes for the notes `placed`: shape number, how it shows and its cell.
pub(crate) fn drawing(
    idmap: &str,
    placed: impl Iterator<Item = (u32, Shown, CellPos)>,
) -> Result<String, fmt::Error> {
    let (fewest, most) = placed.size_hint();
    let shapes = most.unwrap_or(fewest);
    let mut xml = String::with_capacity(SHAPE_BYTES.saturating_mul(shapes.saturating_add(1)));
    xml.push_str(concat!(
        r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" "#,
        r#"xmlns:o="urn:schemas-microsoft-com:office:office" "#,
        r#"xmlns:x="urn:schemas-microsoft-com:office:excel">"#
    ));
    write!(
        xml,
        r#"<o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="{idmap}"/></o:shapelayout>"#
    )?;
    xml.push_str(concat!(
        r#"<v:shapetype id="_x0000_t202" coordsize="21600,21600" o:spt="202" "#,
        r#"path="m,l,21600r21600,l21600,xe"><v:stroke joinstyle="miter"/>"#,
        r#"<v:path gradientshapeok="t" o:connecttype="rect"/></v:shapetype>"#
    ));
    for (z, (number, shown, at)) in placed.enumerate() {
        note_shape(&mut xml, number, shown, at, z + 1)?;
    }
    xml.push_str("</xml>");
    Ok(xml)
}

// Excel's default box for a note: from the column right of its cell and the row above it,
// two default columns (64 pixels each) wide and 74 pixels tall over 20-pixel rows, moved
// back inside the sheet at its last rows and columns.
fn anchor(at: CellPos) -> [u32; 8] {
    let (row, column) = (at.row.get(), u32::from(at.col.get()));
    let last_row = RowIdx::LAST.get();
    let last_column = u32::from(ColIdx::LAST.get());
    let (mut left, mut right) = (column + 1, column + 3);
    if right > last_column {
        let past = right - last_column;
        (left, right) = (left - past, right - past);
    }
    let top_offset = if row == 0 { 2 } else { 10 };
    let mut top = row.saturating_sub(1);
    let reach = top_offset + 74;
    let mut bottom = top + reach / 20;
    if bottom > last_row {
        let past = bottom - last_row;
        (top, bottom) = (top - past, bottom - past);
    }
    [left, 15, top, top_offset, right, 15, bottom, reach % 20]
}

fn note_shape(xml: &mut String, number: u32, shown: Shown, at: CellPos, z: usize) -> fmt::Result {
    let anchor = anchor(at);
    let [left, left_offset, top, top_offset, ..] = anchor;
    // Points: 0.75 per pixel, 48 per default column and 15 per default row.
    let margin_left = f64::from(left) * 48.0 + f64::from(left_offset) * 0.75;
    let margin_top = f64::from(top) * 15.0 + f64::from(top_offset) * 0.75;
    let (visibility, visible) = match shown {
        Shown::Always => ("visible", "<x:Visible/>"),
        Shown::OnHover => ("hidden", ""),
    };
    write!(
        xml,
        concat!(
            r##"<v:shape id="{prefix}{id}" type="#_x0000_t202" "##,
            r#"style="position:absolute;margin-left:{margin_left}pt;margin-top:{margin_top}pt;"#,
            r#"width:96pt;height:55.5pt;z-index:{z};visibility:{visibility}" "#,
            r##"fillcolor="#ffffe1" o:insetmode="auto"><v:fill color2="#ffffe1"/>"##,
            r#"<v:shadow on="t" color="black" obscured="t"/><v:path o:connecttype="none"/>"#,
            r#"<v:textbox style="mso-direction-alt:auto"><div style="text-align:left"></div>"#,
            r#"</v:textbox><x:ClientData ObjectType="Note"><x:MoveWithCells/><x:SizeWithCells/>"#,
            r#"<x:Anchor>{a0}, {a1}, {a2}, {a3}, {a4}, {a5}, {a6}, {a7}</x:Anchor>"#,
            r#"<x:AutoFill>False</x:AutoFill>"#,
            r#"<x:Row>{row}</x:Row><x:Column>{column}</x:Column>{visible}</x:ClientData></v:shape>"#
        ),
        prefix = SHAPE_PREFIX,
        id = number,
        margin_left = margin_left,
        margin_top = margin_top,
        z = z,
        visibility = visibility,
        a0 = anchor[0],
        a1 = anchor[1],
        a2 = anchor[2],
        a3 = anchor[3],
        a4 = anchor[4],
        a5 = anchor[5],
        a6 = anchor[6],
        a7 = anchor[7],
        row = at.row.get(),
        column = at.col.get(),
        visible = visible,
    )
}

#[cfg(test)]
mod tests {
    use zenkai_types::CellPos;

    use super::anchor;

    #[test]
    fn the_default_box_stays_inside_the_sheet() {
        let at = |a1: &str| CellPos::parse_a1(a1).unwrap();
        assert_eq!(anchor(at("A1")), [1, 15, 0, 2, 3, 15, 3, 16]);
        assert_eq!(anchor(at("B3")), [2, 15, 1, 10, 4, 15, 5, 4]);
        assert_eq!(
            anchor(at("XFD1048576")),
            [16_381, 15, 1_048_571, 10, 16_383, 15, 1_048_575, 4]
        );
    }
}
