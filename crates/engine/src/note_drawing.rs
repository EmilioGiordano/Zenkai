// The VML drawing that shows a sheet's notes. Read only when it is well-formed and every shape
// in it is known to be a note or a form control. A note that moved is written by changing the cell and the box its shape names;
// the rest of the text, with the size, the colors and the font of the note, is the file's.

use std::ops::Range;

use roxmltree::{Document, Node};
use zenkai_types::{CellPos, ColIdx, RowIdx};

pub(crate) const VML: &str = "urn:schemas-microsoft-com:vml";
pub(crate) const OFFICE: &str = "urn:schemas-microsoft-com:office:office";
pub(crate) const EXCEL: &str = "urn:schemas-microsoft-com:office:excel";

// The ObjectType of every shape that is not a note, in ECMA-376 part 4, ST_ObjectType.
const CONTROLS: [&str; 18] = [
    "Button", "Checkbox", "Dialog", "Drop", "Edit", "GBox", "Group", "Label", "LineA", "List",
    "Movie", "Pict", "Radio", "Rect", "RectA", "Scroll", "Shape", "Spin",
];

pub(crate) type Replaced = (Range<usize>, String);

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

// The whole numbers an element holds, separated by commas, and where they are.
struct Numbers {
    place: Range<usize>,
    values: Vec<i32>,
}

impl Numbers {
    // None for an element with anything else inside, such as a comment, whose text cannot be
    // replaced as one.
    fn of(text: &str, node: Node) -> Option<Numbers> {
        let mut children = node.children();
        let held = children.next().filter(Node::is_text)?;
        if children.next().is_some() {
            return None;
        }
        let place = held.range();
        let values = text
            .get(place.clone())?
            .split(',')
            .map(|number| number.trim().parse().ok())
            .collect::<Option<Vec<i32>>>()?;
        Some(Numbers { place, values })
    }

    fn only(&self) -> Option<u32> {
        match self.values[..] {
            [value] => u32::try_from(value).ok(),
            _ => None,
        }
    }
}

struct NoteBox {
    place: Range<usize>,
    // The left column, the pixels into it, the top row, the pixels into it, and the same of
    // the right column and the bottom row.
    anchor: [i32; 8],
}

pub(crate) struct Shape {
    pub(crate) at: CellPos,
    whole: Range<usize>,
    row: Range<usize>,
    column: Range<usize>,
    // A shape without one is placed by whoever opens the file.
    shown_in: Option<NoteBox>,
}

impl Shape {
    fn read(text: &str, shape: Node) -> Option<Shape> {
        let data = only_child(shape, EXCEL, "ClientData")?;
        if data.attribute("ObjectType") != Some("Note") {
            return None;
        }
        let row = Numbers::of(text, only_child(data, EXCEL, "Row")?)?;
        let column = Numbers::of(text, only_child(data, EXCEL, "Column")?)?;
        let at = CellPos::new(
            RowIdx::new(row.only()?)?,
            ColIdx::new(u16::try_from(column.only()?).ok()?)?,
        );
        let has_box = data.children().any(|child| is(child, EXCEL, "Anchor"));
        let shown_in = match has_box {
            true => {
                let numbers = Numbers::of(text, only_child(data, EXCEL, "Anchor")?)?;
                Some(NoteBox {
                    place: numbers.place,
                    anchor: numbers.values.try_into().ok()?,
                })
            }
            false => None,
        };
        Some(Shape {
            at,
            whole: shape.range(),
            row: row.place,
            column: column.place,
            shown_in,
        })
    }

    // What puts the shape on the cell `to`, or takes it out when its cell went.
    pub(crate) fn moved(self, to: Option<CellPos>) -> Vec<Replaced> {
        let Some(to) = to else {
            return vec![(self.whole, String::new())];
        };
        if to == self.at {
            return Vec::new();
        }
        let mut replaced = vec![
            (self.row, to.row.get().to_string()),
            (self.column, to.col.get().to_string()),
        ];
        if let Some(NoteBox { place, anchor }) = self.shown_in {
            let numbers = moved_box(anchor, self.at, to).map(|number| number.to_string());
            replaced.push((place, numbers.join(", ")));
        }
        replaced
    }
}

pub(crate) struct Shapes {
    pub(crate) notes: Vec<Shape>,
    // Form controls, which a sort leaves as they are.
    pub(crate) holds_controls: bool,
}

// A control, and nothing a note could be inside it.
fn is_control(shape: Node) -> bool {
    let data = shape
        .descendants()
        .filter(|node| is(*node, EXCEL, "ClientData"));
    data.count() == 1
        && only_child(shape, EXCEL, "ClientData")
            .and_then(|data| data.attribute("ObjectType"))
            .is_some_and(|kind| CONTROLS.contains(&kind))
}

// The shapes of the drawing `document`, parsed from `text`; None when it holds anything else.
pub(crate) fn shapes(text: &str, document: &Document) -> Option<Shapes> {
    let root = document.root_element();
    if root.tag_name().name() != "xml" || root.tag_name().namespace().is_some() {
        return None;
    }
    let mut shapes = Shapes {
        notes: Vec::new(),
        holds_controls: false,
    };
    for node in root.children().filter(Node::is_element) {
        if node.tag_name().namespace() == Some(VML) && is_control(node) {
            shapes.holds_controls = true;
        } else if is(node, VML, "shape") {
            shapes.notes.push(Shape::read(text, node)?);
        } else if !is(node, OFFICE, "shapelayout") && !is(node, VML, "shapetype") {
            return None;
        }
    }
    Some(shapes)
}

// The box goes as many rows and columns as its cell and keeps its size, so at the edges of the
// sheet it goes fewer.
fn moved_box(anchor: [i32; 8], from: CellPos, to: CellPos) -> [i64; 8] {
    let [left, dx, top, dy, right, end_dx, bottom, end_dy] = anchor.map(i64::from);
    let shift = |moved: i64, first: i64, last: i64, most: i64| {
        let back = -first;
        moved.clamp(back, (most - last).max(back))
    };
    let rows = shift(
        i64::from(to.row.get()) - i64::from(from.row.get()),
        top,
        bottom,
        i64::from(RowIdx::LAST.get()),
    );
    let columns = shift(
        i64::from(to.col.get()) - i64::from(from.col.get()),
        left,
        right,
        i64::from(ColIdx::LAST.get()),
    );
    [
        left + columns,
        dx,
        top + rows,
        dy,
        right + columns,
        end_dx,
        bottom + rows,
        end_dy,
    ]
}

#[cfg(test)]
mod tests {
    use zenkai_types::CellPos;

    use super::moved_box;

    #[test]
    fn a_box_moves_with_its_cell_and_stays_inside_the_sheet() {
        let at = |a1: &str| CellPos::parse_a1(a1).unwrap();
        let anchor = [2, 15, 1, 10, 6, 15, 9, 4];
        assert_eq!(
            moved_box(anchor, at("B3"), at("C13")),
            [3, 15, 11, 10, 7, 15, 19, 4]
        );
        assert_eq!(
            moved_box(anchor, at("B3"), at("A1")),
            [1, 15, 0, 10, 5, 15, 8, 4]
        );
        assert_eq!(
            moved_box(anchor, at("B3"), at("XFD1048576")),
            [16_379, 15, 1_048_567, 10, 16_383, 15, 1_048_575, 4]
        );
    }

    #[test]
    fn a_box_no_file_should_hold_moves_without_a_panic() {
        let at = |a1: &str| CellPos::parse_a1(a1).unwrap();
        for anchor in [[i32::MAX; 8], [i32::MIN; 8]] {
            moved_box(anchor, at("A1"), at("XFD1048576"));
            moved_box(anchor, at("XFD1048576"), at("A1"));
        }
    }
}
