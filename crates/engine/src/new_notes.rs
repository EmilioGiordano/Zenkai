use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use ironcalc::export::escape_xml;
use roxmltree::{Document, Node};
use zenkai_types::{CellPos, ColIdx, RowIdx};
use zenkai_xlsx_reader::decoded_xlsx_chars;

use crate::note_drawing::{EXCEL, OFFICE, Replaced, VML, is, only_child};
use crate::sheet_notes::{
    MAIN, MAX_AUTHOR_CHARS, MAX_NOTE_UTF16, element_prefix, normalize_and_cut, spliced, write_t,
};

const EMPTY_COMMENTS_XML: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    "\n",
    r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors/><commentList/></comments>"#,
);

const EMPTY_VML_XML: &str = concat!(
    r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" "#,
    r#"xmlns:o="urn:schemas-microsoft-com:office:office" "#,
    r#"xmlns:x="urn:schemas-microsoft-com:office:excel">"#,
    r#"<o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout>"#,
    r#"</xml>"#,
);

const NOTE_SHAPETYPE_ID: &str = "_x0000_t202";

pub(crate) fn empty_comments_text() -> Arc<str> {
    static TEXT: OnceLock<Arc<str>> = OnceLock::new();
    Arc::clone(TEXT.get_or_init(|| Arc::from(EMPTY_COMMENTS_XML)))
}

pub(crate) fn empty_vml_text() -> Arc<str> {
    static TEXT: OnceLock<Arc<str>> = OnceLock::new();
    Arc::clone(TEXT.get_or_init(|| Arc::from(EMPTY_VML_XML)))
}

pub(crate) fn empty_comments_bytes() -> Vec<u8> {
    EMPTY_COMMENTS_XML.as_bytes().to_vec()
}

pub(crate) fn empty_vml_bytes(block: u32) -> Vec<u8> {
    with_shape_block(EMPTY_VML_XML, block).into_bytes()
}

pub(crate) fn normalize_author(author: Option<&str>) -> Option<Arc<str>> {
    let raw = author?;
    let mut one_line = String::with_capacity(raw.len());
    let mut pending_cr = false;
    for c in raw.chars() {
        if pending_cr {
            pending_cr = false;
            if c == '\n' {
                continue;
            }
        }
        if c == '\r' {
            pending_cr = true;
            one_line.push(' ');
        } else if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
            one_line.push(' ');
        } else {
            one_line.push(c);
        }
    }
    let trimmed = one_line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let bounded: String = trimmed.chars().take(MAX_AUTHOR_CHARS).collect();
    let final_author = bounded.trim_end();
    if final_author.is_empty() {
        return None;
    }
    Some(Arc::from(final_author))
}

pub(crate) fn normalize_new_note(
    author: Option<&str>,
    text: &str,
) -> (Option<Arc<str>>, Arc<str>, u16) {
    let author = normalize_author(author);
    let author_utf16 = author.as_deref().map_or(0, |name| {
        (name.encode_utf16().count() + 2).min(MAX_NOTE_UTF16)
    });
    let max_body = MAX_NOTE_UTF16.saturating_sub(author_utf16);
    let body = normalize_and_cut(text, max_body);
    (author, Arc::from(body), author_utf16 as u16)
}

pub(crate) struct CreatedNote<'a> {
    pub(crate) at: CellPos,
    pub(crate) author: Option<&'a str>,
    pub(crate) text: &'a str,
}

fn append_inside_element(
    xml: &str,
    node: Node,
    prefix: &str,
    local_name: &str,
    added: &str,
) -> Option<Replaced> {
    let range = node.range();
    let slice = xml.get(range.clone())?;
    if slice.ends_with("/>") {
        let slash = range.end.checked_sub(2)?;
        Some((slash..range.end, format!(">{added}</{prefix}{local_name}>")))
    } else {
        let close = slice.rfind("</")?;
        let at = range.start + close;
        Some((at..at, added.to_string()))
    }
}

fn decoded_node_text(node: Node) -> String {
    let mut out = String::new();
    let mut pending_cr = false;
    for piece in node.children().filter(Node::is_text) {
        let Some(raw) = piece.text() else {
            continue;
        };
        for c in decoded_xlsx_chars(raw) {
            if pending_cr {
                pending_cr = false;
                if c == '\n' {
                    continue;
                }
            }
            if c == '\r' {
                pending_cr = true;
                out.push('\n');
            } else {
                out.push(c);
            }
        }
    }
    out
}

fn write_excel_run(out: &mut String, prefix: &str, bold: bool, text: &str) {
    out.push('<');
    out.push_str(prefix);
    out.push_str("r><");
    out.push_str(prefix);
    out.push_str("rPr>");
    if bold {
        out.push('<');
        out.push_str(prefix);
        out.push_str("b/>");
    }
    out.push('<');
    out.push_str(prefix);
    out.push_str(r#"sz val="9"/><"#);
    out.push_str(prefix);
    out.push_str(r#"color indexed="81"/><"#);
    out.push_str(prefix);
    out.push_str(r#"rFont val="Tahoma"/><"#);
    out.push_str(prefix);
    out.push_str(r#"family val="2"/></"#);
    out.push_str(prefix);
    out.push_str("rPr>");
    write_t(out, prefix, text);
    out.push_str("</");
    out.push_str(prefix);
    out.push_str("r>");
}

pub(crate) fn splice_added_comments(xml: &str, added: &[CreatedNote<'_>]) -> Option<String> {
    if added.is_empty() {
        return Some(xml.to_string());
    }
    let document = Document::parse(xml).ok()?;
    let root = document.root_element();
    if !is(root, MAIN, "comments") {
        return None;
    }
    let root_prefix = element_prefix(xml, root);
    let authors_node = only_child(root, MAIN, "authors");
    let list_node = only_child(root, MAIN, "commentList")?;
    let author_prefix = authors_node.map_or(root_prefix, |node| element_prefix(xml, node));
    let list_prefix = element_prefix(xml, list_node);

    let mut author_ids: HashMap<String, usize> = HashMap::new();
    let mut next_author_id = 0usize;
    if let Some(authors) = authors_node {
        for node in authors.children().filter(|node| is(*node, MAIN, "author")) {
            let text = decoded_node_text(node);
            author_ids.entry(text).or_insert(next_author_id);
            next_author_id += 1;
        }
    }

    let mut new_authors = String::new();
    let mut new_comments = String::new();
    for note in added {
        let key = note.author.unwrap_or("");
        let author_id = match author_ids.get(key) {
            Some(&id) => id,
            None => {
                let id = next_author_id;
                next_author_id += 1;
                author_ids.insert(key.to_string(), id);
                if key.is_empty() {
                    new_authors.push('<');
                    new_authors.push_str(author_prefix);
                    new_authors.push_str("author/>");
                } else {
                    new_authors.push('<');
                    new_authors.push_str(author_prefix);
                    new_authors.push_str("author>");
                    new_authors.push_str(&escape_xml(key));
                    new_authors.push_str("</");
                    new_authors.push_str(author_prefix);
                    new_authors.push_str("author>");
                }
                id
            }
        };

        new_comments.push('<');
        new_comments.push_str(list_prefix);
        new_comments.push_str(r#"comment ref=""#);
        new_comments.push_str(&note.at.to_string());
        new_comments.push_str(r#"" authorId=""#);
        new_comments.push_str(&author_id.to_string());
        new_comments.push_str(r#""><"#);
        new_comments.push_str(list_prefix);
        new_comments.push_str("text>");
        if let Some(author) = note.author.filter(|name| !name.is_empty()) {
            let author_line = format!("{author}:");
            let body_line = format!("\n{}", note.text);
            write_excel_run(&mut new_comments, list_prefix, true, &author_line);
            write_excel_run(&mut new_comments, list_prefix, false, &body_line);
        } else {
            write_excel_run(&mut new_comments, list_prefix, false, note.text);
        }
        new_comments.push_str("</");
        new_comments.push_str(list_prefix);
        new_comments.push_str("text></");
        new_comments.push_str(list_prefix);
        new_comments.push_str("comment>");
    }

    let mut edits = Vec::with_capacity(2);
    if !new_authors.is_empty() {
        match authors_node {
            Some(node) => {
                edits.push(append_inside_element(
                    xml,
                    node,
                    author_prefix,
                    "authors",
                    &new_authors,
                )?);
            }
            None => {
                let at = list_node.range().start;
                edits.push((
                    at..at,
                    format!("<{root_prefix}authors>{new_authors}</{root_prefix}authors>"),
                ));
            }
        }
    }
    edits.push(append_inside_element(
        xml,
        list_node,
        list_prefix,
        "commentList",
        &new_comments,
    )?);
    Some(spliced(xml, edits))
}

// Box of 2 columns by 4 rows beside `at`, kept inside the sheet at the right and bottom edges.
pub(crate) fn note_anchor(at: CellPos) -> [u32; 8] {
    let col = u32::from(at.col.get());
    let last_col = u32::from(ColIdx::LAST.get());
    let (left_col, right_col) = if col + 3 <= last_col {
        (col + 1, col + 3)
    } else {
        let right = col.saturating_sub(1);
        (right.saturating_sub(2), right)
    };
    let row = at.row.get();
    let last_row = RowIdx::LAST.get();
    let top_row = row.saturating_sub(1).min(last_row.saturating_sub(4));
    let bottom_row = top_row + 4;
    [left_col, 15, top_row, 10, right_col, 15, bottom_row, 10]
}

fn ns_binding(root: Node, uri: &str, fallback: &str) -> (String, Option<String>) {
    for ns in root.namespaces() {
        if ns.uri() == uri {
            let prefix = ns
                .name()
                .map_or_else(String::new, |name| format!("{name}:"));
            return (prefix, None);
        }
    }
    (
        format!("{fallback}:"),
        Some(format!(r#" xmlns:{fallback}="{uri}""#)),
    )
}

// Excel gives the shapes of each drawing of a workbook their own block of 1024 ids, which the
// drawing names.
const SHAPE_IDS_IN_A_BLOCK: u32 = 1024;
const LAST_BLOCK: u32 = 1 << 20;

#[derive(Default)]
pub(crate) struct ShapeBlocks(BTreeSet<u32>);

impl ShapeBlocks {
    // Read as text, as the drawings of other programs are not always well-formed XML.
    pub(crate) fn take_those_of(&mut self, vml: &str) {
        for map in vml.split("idmap").skip(1) {
            let tag = map.split('>').next().unwrap_or_default();
            let Some(value) = tag.split("data=").nth(1) else {
                continue;
            };
            let list = value.trim_start_matches(['"', '\'']);
            let list = list.split(['"', '\'']).next().unwrap_or_default();
            self.0
                .extend(list.split(',').filter_map(|n| n.trim().parse::<u32>().ok()));
        }
    }

    pub(crate) fn take_free(&mut self) -> u32 {
        let free = (1..=LAST_BLOCK)
            .find(|block| !self.0.contains(block))
            .unwrap_or(1);
        self.0.insert(free);
        free
    }
}

pub(crate) fn with_shape_block(vml: &str, block: u32) -> String {
    vml.replacen(r#"data="1""#, &format!(r#"data="{block}""#), 1)
}

fn first_shape_id(root: Node) -> u32 {
    let block = root
        .descendants()
        .find(|node| is(*node, OFFICE, "idmap"))
        .and_then(|node| node.attribute("data"))
        .and_then(|blocks| blocks.split(',').next())
        .and_then(|block| block.trim().parse::<u32>().ok())
        .filter(|block| (1..=LAST_BLOCK).contains(block))
        .unwrap_or(1);
    block * SHAPE_IDS_IN_A_BLOCK + 1
}

fn next_free_shape_id(taken: &mut HashSet<String>, next: &mut u32) -> String {
    loop {
        let candidate = format!("_x0000_s{next}");
        *next += 1;
        if taken.insert(candidate.clone()) {
            return candidate;
        }
    }
}

pub(crate) fn splice_added_shapes(vml: &str, added: &[CreatedNote<'_>]) -> Option<String> {
    if added.is_empty() {
        return Some(vml.to_string());
    }
    let document = Document::parse(vml).ok()?;
    let root = document.root_element();
    if root.tag_name().name() != "xml" || root.tag_name().namespace().is_some() {
        return None;
    }
    let (v_pfx, v_decl) = ns_binding(root, VML, "v");
    let (o_pfx, o_decl) = ns_binding(root, OFFICE, "o");
    let (x_pfx, x_decl) = ns_binding(root, EXCEL, "x");

    let mut taken_ids: HashSet<String> = document
        .descendants()
        .filter(|node| node.is_element())
        .filter_map(|node| node.attribute("id").map(str::to_string))
        .collect();

    let existing_type = root
        .children()
        .filter(|node| is(*node, VML, "shapetype"))
        .find(|node| {
            node.attribute((OFFICE, "spt")) == Some("202")
                || node.attribute("id") == Some(NOTE_SHAPETYPE_ID)
        })
        .and_then(|node| node.attribute("id").map(str::to_string));

    let mut inserted = String::new();
    let type_id = match existing_type {
        Some(id) => id,
        None => {
            let id = if taken_ids.insert(NOTE_SHAPETYPE_ID.to_string()) {
                NOTE_SHAPETYPE_ID.to_string()
            } else {
                let mut suffix = 1u32;
                loop {
                    let candidate = format!("{NOTE_SHAPETYPE_ID}_{suffix}");
                    if taken_ids.insert(candidate.clone()) {
                        break candidate;
                    }
                    suffix += 1;
                }
            };
            let decls = format!(
                "{}{}",
                v_decl.as_deref().unwrap_or(""),
                o_decl.as_deref().unwrap_or(""),
            );
            inserted.push_str(&format!(
                concat!(
                    r#"<{v}shapetype{decls} id="{id}" coordsize="21600,21600" {o}spt="202" path="m,l,21600r21600,l21600,xe">"#,
                    r#"<{v}stroke joinstyle="miter"/>"#,
                    r#"<{v}path gradientshapeok="t" {o}connecttype="rect"/>"#,
                    r#"</{v}shapetype>"#,
                ),
                v = v_pfx,
                o = o_pfx,
                decls = decls,
                id = id,
            ));
            id
        }
    };

    let existing_shape_count = root
        .children()
        .filter(|node| is(*node, VML, "shape"))
        .count();
    let shape_decls = format!(
        "{}{}{}",
        v_decl.as_deref().unwrap_or(""),
        o_decl.as_deref().unwrap_or(""),
        x_decl.as_deref().unwrap_or(""),
    );
    let mut next_id = first_shape_id(root);
    for (offset, note) in added.iter().enumerate() {
        let shape_id = next_free_shape_id(&mut taken_ids, &mut next_id);
        let z_index = existing_shape_count + offset + 1;
        let anchor = note_anchor(note.at).map(|n| n.to_string()).join(", ");
        let row = note.at.row.get();
        let col = note.at.col.get();
        inserted.push_str(&format!(
            concat!(
                r##"<{v}shape{decls} id="{shape_id}" type="#{type_id}" style="position:absolute;margin-left:59.25pt;margin-top:1.5pt;width:96pt;height:55.5pt;z-index:{z_index};visibility:hidden" fillcolor="#ffffe1" {o}insetmode="auto">"##,
                r##"<{v}fill color2="#ffffe1"/>"##,
                r#"<{v}shadow on="t" color="black" obscured="t"/>"#,
                r#"<{v}path {o}connecttype="none"/>"#,
                r#"<{v}textbox style="mso-direction-alt:auto"><div style="text-align:left"></div></{v}textbox>"#,
                r#"<{x}ClientData ObjectType="Note">"#,
                r#"<{x}MoveWithCells/><{x}SizeWithCells/>"#,
                r#"<{x}Anchor>{anchor}</{x}Anchor>"#,
                r#"<{x}AutoFill>False</{x}AutoFill>"#,
                r#"<{x}Row>{row}</{x}Row><{x}Column>{col}</{x}Column>"#,
                r#"</{x}ClientData></{v}shape>"#,
            ),
            v = v_pfx,
            o = o_pfx,
            x = x_pfx,
            decls = shape_decls,
            shape_id = shape_id,
            type_id = type_id,
            z_index = z_index,
            anchor = anchor,
            row = row,
            col = col,
        ));
    }

    let edit = append_inside_element(vml, root, "", "xml", &inserted)?;
    Some(spliced(vml, vec![edit]))
}

pub(crate) fn vml_has_relationships(vml: &str) -> bool {
    const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let Ok(document) = Document::parse(vml) else {
        return true;
    };
    document.descendants().any(|node| {
        node.is_element()
            && node.attributes().any(|attr| {
                attr.namespace() == Some(REL_NS)
                    || (attr.namespace() == Some(OFFICE) && attr.name() == "relid")
                    || matches!(attr.name(), "relid" | "pict")
            })
    })
}
