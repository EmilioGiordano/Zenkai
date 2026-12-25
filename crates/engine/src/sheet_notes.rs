// A sheet's notes: its comments part, the threaded comments beside it and the VML shapes
// that show them. A row or column move takes them to the cells they moved to, as Excel does,
// and the next save into the file writes the three parts again. They are kept only when
// every part reads back with certainty; otherwise the sheet has none here, and a move drops
// its relationships and reports the loss (`sheet_elements`).
//
// The comments and threaded parts are written as read, with each ref moved and the notes of
// deleted cells cut out. The VML is written anew from the notes: Excel's VML need not be
// well-formed, so it is never edited in place, and a note's own size and position go back
// to Excel's default.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use roxmltree::{Document, Node};
use zenkai_types::{CellPos, ColIdx, LineAxis, LineChange, LineOp, RowIdx};
use zenkai_xlsx_reader::{NotePart, NoteParts};

use crate::error::EngineError;
use crate::kept_beside::Weight;
use crate::note_drawing::{Shape, Shown, drawing, is, note_shapes, only_child};
use crate::save::rejected;

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const THREADED: &str = "http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Note {
    // Where the comments part read with the workbook puts it.
    read_at: CellPos,
    // None once a deleted row or column took its cell.
    at: Option<CellPos>,
    shape: u32,
    shown: Shown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    name: Arc<str>,
    text: Arc<str>,
}

impl Part {
    fn of(part: &NotePart) -> Part {
        Part {
            name: part.name.as_str().into(),
            text: part.text.as_str().into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Notes {
    comments: Part,
    threaded: Option<Part>,
    drawing: Arc<str>,
    idmap: Arc<str>,
    // Of the sheet's relationships to the three parts.
    rel_ids: Vec<String>,
    // In the order of the comments part.
    notes: Vec<Note>,
    // Of the parts' text, taken once when read.
    digest: u64,
}

// Every save hashes a sheet's notes into its print; the parts' text is hashed once when
// read, and its digest stands for it.
impl Hash for Notes {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.digest, &self.drawing, &self.idmap, &self.notes).hash(state);
    }
}

impl Notes {
    pub(crate) fn texts(&self) -> impl Iterator<Item = &Arc<str>> {
        let parts = std::iter::once(&self.comments).chain(&self.threaded);
        parts
            .flat_map(|part| [&part.name, &part.text])
            .chain([&self.drawing, &self.idmap])
    }

    // Beside its texts.
    pub(crate) fn weigh(&self, weight: &mut Weight) {
        weight.list(&self.notes);
        weight.list(&self.rel_ids);
        self.rel_ids.iter().for_each(|id| weight.string(id));
    }

    pub(crate) fn rel_ids(&self) -> &[String] {
        &self.rel_ids
    }

    // None when the parts hold anything a rewrite could get wrong: a comment whose cell is
    // not certain, VML that is not well-formed or holds other shapes, shapes and comments
    // that do not pair one to one, or a threaded comment with no legacy note on its cell.
    pub(crate) fn read(parts: &NoteParts) -> Option<Notes> {
        let comments = Document::parse(&parts.comments.text).ok()?;
        let cells = comment_nodes(&comments)?
            .into_iter()
            .map(cell_of)
            .collect::<Option<Vec<CellPos>>>()?;
        let by_cell: HashMap<CellPos, usize> = cells
            .iter()
            .enumerate()
            .map(|(index, cell)| (*cell, index))
            .collect();
        if by_cell.len() != cells.len() {
            return None;
        }
        let drawing = Document::parse(&parts.drawing.text).ok()?;
        let (idmap, shapes) = note_shapes(&drawing)?;
        if shapes.len() != cells.len() {
            return None;
        }
        let mut paired: Vec<Option<Shape>> = vec![None; cells.len()];
        let mut numbers = HashSet::new();
        for shape in shapes {
            let index = *by_cell.get(&shape.at)?;
            if paired[index].is_some() || !numbers.insert(shape.number) {
                return None;
            }
            paired[index] = Some(shape);
        }
        if let Some(threaded) = &parts.threaded {
            let document = Document::parse(&threaded.text).ok()?;
            for node in threaded_nodes(&document)? {
                if !by_cell.contains_key(&cell_of(node)?) {
                    return None;
                }
            }
        }
        let notes = cells
            .into_iter()
            .zip(paired)
            .map(|(cell, shape)| {
                shape.map(|shape| Note {
                    read_at: cell,
                    at: Some(cell),
                    shape: shape.number,
                    shown: shape.shown,
                })
            })
            .collect::<Option<Vec<Note>>>()?;
        let mut hasher = DefaultHasher::new();
        let threaded = parts.threaded.as_ref().map(|part| (&part.name, &part.text));
        (&parts.comments.name, &parts.comments.text, threaded).hash(&mut hasher);
        Some(Notes {
            comments: Part::of(&parts.comments),
            threaded: parts.threaded.as_ref().map(Part::of),
            drawing: parts.drawing.name.as_str().into(),
            idmap: idmap.into(),
            rel_ids: parts.note_ids.clone(),
            notes,
            digest: hasher.finish(),
        })
    }

    pub(crate) fn shift(&mut self, op: LineOp) {
        for note in &mut self.notes {
            note.at = note.at.and_then(|at| moved(at, op));
        }
    }

    // Where every note stands now, so a save can tell whether the file holds them there.
    pub(crate) fn print(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        hasher.finish()
    }

    // The three parts with every note on its cell now, by part name as the package spells
    // it, lowercase. Only fails on parts that no longer read as they did when the workbook
    // was opened.
    pub(crate) fn parts(&self) -> Result<Vec<(String, Vec<u8>)>, EngineError> {
        let changed = || rejected("a notes part no longer reads as it did");
        let mut parts = Vec::with_capacity(3);
        let comments = Document::parse(&self.comments.text).map_err(|_| changed())?;
        let nodes = comment_nodes(&comments).ok_or_else(changed)?;
        if nodes.len() != self.notes.len() {
            return Err(changed());
        }
        let edits = nodes
            .into_iter()
            .zip(&self.notes)
            .map(|(node, note)| moved_ref(&self.comments.text, node, note.at))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(changed)?;
        parts.push((
            self.comments.name.to_string(),
            spliced(&self.comments.text, edits),
        ));
        if let Some(threaded) = &self.threaded {
            let document = Document::parse(&threaded.text).map_err(|_| changed())?;
            let now: HashMap<CellPos, Option<CellPos>> = self
                .notes
                .iter()
                .map(|note| (note.read_at, note.at))
                .collect();
            let edits = threaded_nodes(&document)
                .ok_or_else(changed)?
                .into_iter()
                .map(|node| {
                    let at = *now.get(&cell_of(node)?)?;
                    moved_ref(&threaded.text, node, at)
                })
                .collect::<Option<Vec<_>>>()
                .ok_or_else(changed)?;
            parts.push((threaded.name.to_string(), spliced(&threaded.text, edits)));
        }
        let placed = self
            .notes
            .iter()
            .filter_map(|note| note.at.map(|at| (note.shape, note.shown, at)));
        let vml = drawing(&self.idmap, placed).map_err(|_| changed())?;
        parts.push((self.drawing.to_string(), vml.into_bytes()));
        Ok(parts)
    }
}

fn moved(at: CellPos, op: LineOp) -> Option<CellPos> {
    match op.axis {
        LineAxis::Row => {
            let row = RowIdx::new(moved_line(at.row.get(), op)?)?;
            Some(CellPos::new(row, at.col))
        }
        LineAxis::Column => {
            let column = u16::try_from(moved_line(u32::from(at.col.get()), op)?).ok()?;
            Some(CellPos::new(at.row, ColIdx::new(column)?))
        }
    }
}

// None for a line the operation deleted.
fn moved_line(index: u32, op: LineOp) -> Option<u32> {
    if index < op.at {
        return Some(index);
    }
    match op.change {
        LineChange::Insert => index.checked_add(op.count),
        LineChange::Delete if index - op.at < op.count => None,
        LineChange::Delete => Some(index - op.count),
    }
}

// Every element in the comment list, which must all be comments.
fn comment_nodes<'a, 'input>(document: &'a Document<'input>) -> Option<Vec<Node<'a, 'input>>> {
    let root = document.root_element();
    if !is(root, MAIN, "comments") {
        return None;
    }
    let list = only_child(root, MAIN, "commentList")?;
    list.children()
        .filter(Node::is_element)
        .map(|node| is(node, MAIN, "comment").then_some(node))
        .collect()
}

// Every threaded comment, replies included; an extension list is the only other element.
fn threaded_nodes<'a, 'input>(document: &'a Document<'input>) -> Option<Vec<Node<'a, 'input>>> {
    let root = document.root_element();
    if !is(root, THREADED, "ThreadedComments") {
        return None;
    }
    root.children()
        .filter(|node| node.is_element() && node.tag_name().name() != "extLst")
        .map(|node| is(node, THREADED, "threadedComment").then_some(node))
        .collect()
}

// Only a single cell written as Excel writes it: a reference spelled any other way may be
// read differently by another application.
fn cell_of(node: Node) -> Option<CellPos> {
    let reference = node.attribute("ref")?;
    let cell = CellPos::parse_a1(reference)?;
    (cell.to_string() == reference).then_some(cell)
}

// The edit that puts the element's ref on `at`, or cuts the element out when its cell went.
fn moved_ref(text: &str, node: Node, at: Option<CellPos>) -> Option<(Range<usize>, String)> {
    match at {
        Some(at) => Some((ref_value(text, node)?, at.to_string())),
        None => Some((node.range(), String::new())),
    }
}

// The quoted value of the element's ref attribute in the text it was parsed from.
fn ref_value(text: &str, node: Node) -> Option<Range<usize>> {
    let start = node
        .attributes()
        .find(|attribute| attribute.namespace().is_none() && attribute.name() == "ref")?
        .position();
    let equals = start + text.get(start..)?.find('=')? + 1;
    let after = text.get(equals..)?;
    let open = equals + (after.len() - after.trim_start().len());
    let quote = char::from(*text.as_bytes().get(open)?);
    if quote != '"' && quote != '\'' {
        return None;
    }
    let value = open + 1;
    Some(value..value + text.get(value..)?.find(quote)?)
}

// `text` with each range replaced; the ranges never overlap.
fn spliced(text: &str, mut edits: Vec<(Range<usize>, String)>) -> Vec<u8> {
    edits.sort_by_key(|(range, _)| range.start);
    let mut out = Vec::with_capacity(text.len());
    let mut from = 0;
    for (range, replacement) in edits {
        out.extend_from_slice(&text.as_bytes()[from..range.start]);
        out.extend_from_slice(replacement.as_bytes());
        from = range.end;
    }
    out.extend_from_slice(&text.as_bytes()[from..]);
    out
}

#[cfg(test)]
mod tests {
    use zenkai_types::{LineAxis, LineChange, LineOp};
    use zenkai_xlsx_reader::{NotePart, NoteParts};

    use super::{Notes, moved_line};

    const COMMENTS: &str = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" "#,
        r#"xmlns:xr="http://schemas.microsoft.com/office/spreadsheetml/2014/revision">"#,
        r#"<authors><author>me</author></authors><commentList>"#,
        r#"<comment ref="B2" authorId="0" shapeId="0" xr:uid="{AA}"><text><t>first</t></text></comment>"#,
        "\n",
        r#"<comment authorId="0" ref = 'C5'><text><r><rPr><b/></rPr><t>second</t></r></text></comment>"#,
        r#"</commentList></comments>"#
    );
    const THREADED: &str = concat!(
        r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
        r#"<threadedComment ref="B2" id="{AA}"><text>first</text></threadedComment>"#,
        r#"<threadedComment ref="B2" id="{AB}" parentId="{AA}"><text>reply</text></threadedComment>"#,
        r#"<threadedComment ref="C5" id="{AC}"><text>second</text></threadedComment>"#,
        r#"</ThreadedComments>"#
    );

    fn shape(id: u32, row: u32, column: u32, extra: &str) -> String {
        format!(
            concat!(
                r##"<v:shape id="_x0000_s{}" type="#_x0000_t202" style='width:300pt'>"##,
                r#"<v:textbox><div style='text-align:left'></div></v:textbox>"#,
                r#"<x:ClientData ObjectType="Note"><x:Anchor>1, 2, 3, 4, 5, 6, 7, 8</x:Anchor>"#,
                r#"<x:Row>{}</x:Row><x:Column>{}</x:Column>{}</x:ClientData></v:shape>"#
            ),
            id, row, column, extra
        )
    }

    fn drawing(shapes: &str) -> String {
        format!(
            concat!(
                r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" "#,
                r#"xmlns:o="urn:schemas-microsoft-com:office:office" "#,
                r#"xmlns:x="urn:schemas-microsoft-com:office:excel">"#,
                r#"<o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout>"#,
                r#"<v:shapetype id="_x0000_t202"/>{}</xml>"#
            ),
            shapes
        )
    }

    fn two_shapes() -> String {
        drawing(&format!(
            "{}{}",
            shape(1025, 1, 1, ""),
            shape(1026, 4, 2, "<x:Visible/>")
        ))
    }

    fn parts(comments: &str, vml: &str, threaded: Option<&str>) -> NoteParts {
        let part = |name: &str, text: &str| NotePart {
            name: name.to_string(),
            text: text.to_string(),
        };
        NoteParts {
            comments: part("xl/comments1.xml", comments),
            drawing: part("xl/drawings/vmldrawing1.vml", vml),
            drawing_id: "rId1".to_string(),
            threaded: threaded.map(|text| part("xl/threadedcomments/threadedcomment1.xml", text)),
            note_ids: vec!["rId1".to_string(), "rId2".to_string()],
            table_ids: Vec::new(),
        }
    }

    fn op(axis: LineAxis, change: LineChange, at: u32, count: u32) -> LineOp {
        LineOp {
            axis,
            change,
            at,
            count,
        }
    }

    fn parts_written(notes: &Notes) -> Vec<(String, String)> {
        notes
            .parts()
            .unwrap()
            .into_iter()
            .map(|(name, bytes)| (name, String::from_utf8(bytes).unwrap()))
            .collect()
    }

    fn cells_of_shapes(vml: &str) -> Vec<(String, String, bool)> {
        let document = roxmltree::Document::parse(vml).unwrap();
        document
            .descendants()
            .filter(|node| node.tag_name().name() == "ClientData")
            .map(|data| {
                let text = |name: &str| {
                    data.children()
                        .find(|child| child.tag_name().name() == name)
                        .and_then(|child| child.text())
                        .unwrap_or_default()
                        .to_string()
                };
                let visible = data
                    .children()
                    .any(|child| child.tag_name().name() == "Visible");
                (text("Row"), text("Column"), visible)
            })
            .collect()
    }

    #[test]
    fn notes_not_moved_are_written_as_read() {
        let notes = Notes::read(&parts(COMMENTS, &two_shapes(), Some(THREADED))).unwrap();
        let written = parts_written(&notes);
        assert_eq!(
            written[0],
            ("xl/comments1.xml".to_string(), COMMENTS.to_string())
        );
        assert_eq!(written[1].1, THREADED);
        assert_eq!(written[2].0, "xl/drawings/vmldrawing1.vml");
        assert_eq!(
            cells_of_shapes(&written[2].1),
            [
                ("1".to_string(), "1".to_string(), false),
                ("4".to_string(), "2".to_string(), true)
            ]
        );
    }

    #[test]
    fn notes_move_with_their_cells_and_go_with_deleted_ones() {
        let mut notes = Notes::read(&parts(COMMENTS, &two_shapes(), Some(THREADED))).unwrap();
        let before = notes.print();
        notes.shift(op(LineAxis::Row, LineChange::Insert, 0, 2));
        notes.shift(op(LineAxis::Column, LineChange::Insert, 2, 1));
        assert_ne!(notes.print(), before);
        let written = parts_written(&notes);
        assert_eq!(
            written[0].1,
            COMMENTS
                .replace(r#"ref="B2""#, r#"ref="B4""#)
                .replace("ref = 'C5'", "ref = 'D7'")
        );
        assert_eq!(
            written[1].1,
            THREADED
                .replace(r#"ref="B2""#, r#"ref="B4""#)
                .replace(r#"ref="C5""#, r#"ref="D7""#)
        );
        assert_eq!(
            cells_of_shapes(&written[2].1),
            [
                ("3".to_string(), "1".to_string(), false),
                ("6".to_string(), "3".to_string(), true)
            ]
        );

        notes.shift(op(LineAxis::Row, LineChange::Delete, 2, 2));
        let written = parts_written(&notes);
        assert!(!written[0].1.contains("first"), "{}", written[0].1);
        assert!(written[0].1.contains("ref = 'D5'"), "{}", written[0].1);
        assert!(
            written[0]
                .1
                .contains("<authors><author>me</author></authors>")
        );
        assert_eq!(
            written[1].1,
            concat!(
                r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
                r#"<threadedComment ref="D5" id="{AC}"><text>second</text></threadedComment>"#,
                r#"</ThreadedComments>"#
            )
        );
        assert_eq!(
            cells_of_shapes(&written[2].1),
            [("4".to_string(), "3".to_string(), true)]
        );
        assert!(written[2].1.contains(r#"id="_x0000_s1026""#));
        assert!(written[2].1.contains(r#"<o:idmap v:ext="edit" data="1"/>"#));
    }

    #[test]
    fn every_note_deleted_leaves_empty_parts() {
        let mut notes = Notes::read(&parts(COMMENTS, &two_shapes(), None)).unwrap();
        notes.shift(op(LineAxis::Column, LineChange::Delete, 0, 5));
        let written = parts_written(&notes);
        assert!(
            written[0].1.contains("<commentList>\n</commentList>"),
            "{}",
            written[0].1
        );
        assert!(cells_of_shapes(&written[1].1).is_empty());
    }

    #[test]
    fn vml_that_is_not_well_formed_keeps_no_notes() {
        let unclosed = two_shapes().replace("</div>", "<br></div>");
        assert!(Notes::read(&parts(COMMENTS, &unclosed, None)).is_none());
    }

    #[test]
    fn vml_holding_other_shapes_keeps_no_notes() {
        let button = shape(1027, 9, 9, "").replace("\"Note\"", "\"Button\"");
        let with_button = drawing(&format!(
            "{}{}{button}",
            shape(1025, 1, 1, ""),
            shape(1026, 4, 2, "")
        ));
        assert!(Notes::read(&parts(COMMENTS, &with_button, None)).is_none());
        let with_rect = two_shapes().replace("</xml>", "<v:rect/></xml>");
        assert!(Notes::read(&parts(COMMENTS, &with_rect, None)).is_none());
        let grouped = drawing(&format!(
            "<v:group>{}{}</v:group>",
            shape(1025, 1, 1, ""),
            shape(1026, 4, 2, "")
        ));
        assert!(Notes::read(&parts(COMMENTS, &grouped, None)).is_none());
    }

    #[test]
    fn a_note_shows_always_only_when_its_visible_value_says_so() {
        for (visible, always) in [
            ("<x:Visible/>", true),
            ("<x:Visible>True</x:Visible>", true),
            ("<x:Visible>t</x:Visible>", true),
            ("<x:Visible>False</x:Visible>", false),
            ("<x:Visible>f</x:Visible>", false),
            ("", false),
        ] {
            let vml = drawing(&format!(
                "{}{}",
                shape(1025, 1, 1, ""),
                shape(1026, 4, 2, visible)
            ));
            let notes = Notes::read(&parts(COMMENTS, &vml, None)).unwrap();
            let written = parts_written(&notes);
            let shown: Vec<bool> = cells_of_shapes(&written[1].1)
                .into_iter()
                .map(|(.., shown)| shown)
                .collect();
            assert_eq!(shown, [false, always], "{visible}");
        }
    }

    #[test]
    fn a_visible_value_outside_true_false_or_blank_keeps_no_notes() {
        for visible in [
            "<x:Visible>maybe</x:Visible>",
            "<x:Visible>False</x:Visible><x:Visible/>",
        ] {
            let vml = drawing(&format!(
                "{}{}",
                shape(1025, 1, 1, ""),
                shape(1026, 4, 2, visible)
            ));
            assert!(
                Notes::read(&parts(COMMENTS, &vml, None)).is_none(),
                "{visible}"
            );
        }
    }

    #[test]
    fn comment_and_shape_counts_that_differ_keep_no_notes() {
        let one_shape = drawing(&shape(1025, 1, 1, ""));
        assert!(Notes::read(&parts(COMMENTS, &one_shape, None)).is_none());
        let elsewhere = drawing(&format!(
            "{}{}",
            shape(1025, 1, 1, ""),
            shape(1026, 9, 9, "")
        ));
        assert!(Notes::read(&parts(COMMENTS, &elsewhere, None)).is_none());
        let same_number = drawing(&format!(
            "{}{}",
            shape(1025, 1, 1, ""),
            shape(1025, 4, 2, "")
        ));
        assert!(Notes::read(&parts(COMMENTS, &same_number, None)).is_none());
    }

    #[test]
    fn a_threaded_comment_without_its_legacy_note_keeps_no_notes() {
        let orphan = THREADED.replace(r#"ref="C5""#, r#"ref="E9""#);
        assert!(Notes::read(&parts(COMMENTS, &two_shapes(), Some(&orphan))).is_none());
        let foreign = THREADED.replace("</ThreadedComments>", "<other/></ThreadedComments>");
        assert!(Notes::read(&parts(COMMENTS, &two_shapes(), Some(&foreign))).is_none());
    }

    #[test]
    fn a_comment_whose_cell_is_not_certain_keeps_no_notes() {
        for reference in ["B2:B3", "$B$2", "b2", " B2", "B0", "XFE1"] {
            let comments = COMMENTS.replace(r#"ref="B2""#, &format!(r#"ref="{reference}""#));
            assert!(
                Notes::read(&parts(&comments, &two_shapes(), None)).is_none(),
                "{reference}"
            );
        }
        let twice = COMMENTS.replace("ref = 'C5'", "ref = 'B2'");
        assert!(Notes::read(&parts(&twice, &two_shapes(), None)).is_none());
        let without_map = two_shapes().replace(r#" data="1""#, "");
        assert!(Notes::read(&parts(COMMENTS, &without_map, None)).is_none());
    }

    #[test]
    fn lines_past_the_sheet_or_deleted_take_their_notes() {
        let insert = |at, count| op(LineAxis::Row, LineChange::Insert, at, count);
        let delete = |at, count| op(LineAxis::Row, LineChange::Delete, at, count);
        assert_eq!(moved_line(4, insert(5, 3)), Some(4));
        assert_eq!(moved_line(5, insert(5, 3)), Some(8));
        assert_eq!(moved_line(4, delete(5, 3)), Some(4));
        assert_eq!(moved_line(7, delete(5, 3)), None);
        assert_eq!(moved_line(8, delete(5, 3)), Some(5));
        assert_eq!(moved_line(u32::MAX, insert(0, 1)), None);
        let mut notes = Notes::read(&parts(COMMENTS, &two_shapes(), None)).unwrap();
        notes.shift(insert(2, 1_048_572));
        let written = parts_written(&notes);
        assert!(written[0].1.contains(r#"ref="B2""#));
        assert!(!written[0].1.contains("second"));
    }
}
