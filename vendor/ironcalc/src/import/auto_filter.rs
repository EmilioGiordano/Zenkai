use std::collections::{BTreeSet, HashMap, HashSet};

use ironcalc_base::expressions::utils::parse_reference_a1;
use ironcalc_base::types::{AutoFilter, FilterColumn, FilterCriteria, SortCondition, SortState};
use roxmltree::Node;

use super::shared_strings::decode_xlsx_escapes;
use super::util::{get_bool, get_bool_false};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";
// A column cannot show more values than a sheet has rows.
const MAX_VALUES: usize = 1_048_576;
// Excel's longest cell text; a value longer than any cell matches no cell.
const MAX_VALUE_CHARS: usize = 32_767;
// Excel sorts by at most 64 levels.
const MAX_SORT_CONDITIONS: usize = 64;
// What the rebuilt rules and extension lists of a filter may add to the bytes they were
// read from: the declarations of the namespaces they use, which a file may declare once on
// the sheet. A rule Excel writes uses one or two (`x14`, `xr`), under 80 bytes each.
const DECLARATIONS_ALLOWANCE: usize = 4096;
// A rebuilt fragment looks up the namespace of every element and attribute it holds. The
// namespaces Excel writes take under 80 bytes and a rule uses one or two, so a fragment
// using a longer namespace or more of them is refused rather than looked up at that cost.
const MAX_NAMESPACE_BYTES: usize = 256;
const MAX_FRAGMENT_NAMESPACES: usize = 64;

// What reading a sheet's `<autoFilter>` kept: the filter, and whether some of it could not
// be read (a range outside the sheet, a column or a rule that does not fit) and is lost
// when the sheet is written.
struct Loaded {
    filter: Option<AutoFilter>,
    damaged: bool,
}

pub(super) fn load_auto_filter(ws: Node) -> Option<AutoFilter> {
    read_auto_filter(ws).filter
}

/// Whether the `<autoFilter>` of the sheet `ws` holds something the reader drops, which a
/// save that writes the sheet loses.
pub fn is_auto_filter_damaged(ws: Node) -> bool {
    read_auto_filter(ws).damaged
}

// The bytes a filter's texts take in memory, a value counted with its string. Every filter
// command copies the filter, and an undo step that changes its criteria keeps both sides.
// Excel's longest list, 10,000 values of 255 bytes, takes 2.8 MB.
const MAX_FILTER_BYTES: usize = 4 * 1024 * 1024;

// What a filter may still take: its rebuilt rules and extension lists never more than the
// filter took in the file, and all its texts never more than MAX_FILTER_BYTES.
struct Budget {
    rebuilt_left: usize,
    held_left: usize,
}

impl Budget {
    fn of(filter: Node) -> Budget {
        Budget {
            rebuilt_left: filter.range().len().saturating_add(DECLARATIONS_ALLOWANCE),
            held_left: MAX_FILTER_BYTES,
        }
    }

    // At most the fragment's own bytes, and what the filter has left.
    fn limit(&self, fragment: &[Node]) -> usize {
        let source: usize = fragment.iter().map(|n| n.range().len()).sum();
        self.rebuilt_left
            .min(self.held_left)
            .min(source.saturating_add(DECLARATIONS_ALLOWANCE))
    }

    fn rebuild(&mut self, fragment: &[Node]) -> Option<String> {
        let xml = rebuilt(fragment, self.limit(fragment))?;
        self.rebuilt_left -= xml.len();
        self.held_left -= xml.len();
        Some(xml)
    }

    // `None`, taking nothing, when the filter has less than `bytes` left.
    fn hold(&mut self, bytes: usize) -> Option<()> {
        self.held_left = self.held_left.checked_sub(bytes)?;
        Some(())
    }
}

fn held_values(values: &[String]) -> usize {
    values
        .iter()
        .map(|value| value.len() + std::mem::size_of::<String>())
        .sum()
}

// 18.3.1.2 autoFilter
// <autoFilter ref="A1:C10">
//   <filterColumn colId="1">
//     <filters blank="1"><filter val="North"/></filters>
//   </filterColumn>
//   <sortState ref="A2:C10"><sortCondition descending="1" ref="B2:B10"/></sortState>
// </autoFilter>
// A rule other than a list of values is kept as written; the rows the file hides stay
// hidden.
fn read_auto_filter(ws: Node) -> Loaded {
    let Some(node) = main_children(ws, "autoFilter").next() else {
        return Loaded {
            filter: None,
            damaged: false,
        };
    };
    let Some(mut filter) = node.attribute("ref").and_then(parse_area).and_then(
        |(first_row, first_column, last_row, last_column)| {
            let filter = AutoFilter {
                first_row,
                first_column,
                last_row,
                last_column,
                columns: Vec::new(),
                filtered_rows: Vec::new(),
                kept_rows: Vec::new(),
                sort_state: None,
                extensions: String::new(),
            };
            filter.is_valid().then_some(filter)
        },
    ) else {
        return Loaded {
            filter: None,
            damaged: true,
        };
    };
    let mut damaged = node.children().any(|n| {
        n.is_element()
            && !["filterColumn", "sortState", "extLst"]
                .iter()
                .any(|name| n.has_tag_name((MAIN, *name)))
    });
    let mut budget = Budget::of(node);
    // At most the columns of a sheet: the range is inside one.
    let width = filter.last_column - filter.first_column + 1;
    let mut seen = vec![false; usize::try_from(width).unwrap_or(0)];
    for column in main_children(node, "filterColumn") {
        let Some((id, index)) = column
            .attribute("colId")
            .and_then(|id| id.trim().parse::<i32>().ok())
            .and_then(|id| Some((id, usize::try_from(id).ok()?)))
            .filter(|(_, index)| seen.get(*index) == Some(&false))
        else {
            damaged = true;
            continue;
        };
        seen[index] = true;
        let Some(criteria) = load_criteria(column, &mut budget, &mut damaged) else {
            damaged = true;
            continue;
        };
        filter.columns.push(FilterColumn {
            column: id,
            criteria,
            hidden_button: get_bool_false(column, "hiddenButton"),
            show_button: get_bool(column, "showButton"),
        });
    }
    filter.columns.sort_by_key(|column| column.column);
    filter.sort_state = main_children(node, "sortState").next().and_then(|state| {
        let loaded = load_sort_state(state, &mut budget).filter(SortState::is_valid);
        damaged |= loaded.is_none();
        loaded
    });
    if let Some(list) = main_children(node, "extLst").next() {
        match budget.rebuild(&[list]) {
            Some(extensions) => filter.extensions = extensions,
            None => damaged = true,
        }
    }
    Loaded {
        filter: Some(filter),
        damaged,
    }
}

fn main_children<'a, 'input>(
    node: Node<'a, 'input>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children()
        .filter(move |n| n.has_tag_name((MAIN, name)))
}

fn parse_area(reference: &str) -> Option<(i32, i32, i32, i32)> {
    let (start, end) = reference.split_once(':').unwrap_or((reference, reference));
    let start = parse_reference_a1(start.trim())?;
    let end = parse_reference_a1(end.trim())?;
    Some((
        start.row.min(end.row),
        start.column.min(end.column),
        start.row.max(end.row),
        start.column.max(end.column),
    ))
}

// Extension lists count as part of a rule, so a rule holding one is kept whole.
fn rule_elements<'a, 'input>(node: Node<'a, 'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children().filter(|n| n.is_element())
}

// `None` when the rule or the list does not fit in what the filter has left.
fn load_criteria(column: Node, budget: &mut Budget, damaged: &mut bool) -> Option<FilterCriteria> {
    let rules: Vec<Node> = rule_elements(column).collect();
    match rules.as_slice() {
        [] => Some(FilterCriteria::None),
        [filters] if is_value_list(*filters) => {
            let written: Vec<&str> = rule_elements(*filters)
                .filter_map(|filter| filter.attribute("val"))
                .collect();
            let values: Vec<String> = written
                .iter()
                .copied()
                .filter(|value| value.chars().count() <= MAX_VALUE_CHARS)
                .take(MAX_VALUES)
                .map(decode_xlsx_escapes)
                .collect();
            budget.hold(held_values(&values))?;
            *damaged |= values.len() < written.len();
            Some(FilterCriteria::Values {
                values,
                blank: get_bool_false(*filters, "blank"),
            })
        }
        _ => Some(FilterCriteria::Kept(budget.rebuild(&rules)?)),
    }
}

// Only `<filters>` holding `<filter>` values, without a calendar (which only date groups
// use), is a plain list of values.
fn is_value_list(filters: Node) -> bool {
    filters.has_tag_name((MAIN, "filters"))
        && filters.attributes().all(|a| a.name() == "blank")
        && rule_elements(filters).all(|n| n.has_tag_name((MAIN, "filter")))
}

fn escape_markup(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            c => out.push(c),
        }
    }
}

// The attributes of no namespace, escaped, each after a space; the others, such as
// revision ids, mean nothing once the element is written elsewhere.
fn plain_attributes(node: Node, skipped: &[&str], out: &mut String) {
    for attribute in node
        .attributes()
        .filter(|a| a.namespace().is_none() && !skipped.contains(&a.name()))
    {
        out.push(' ');
        out.push_str(attribute.name());
        out.push_str("=\"");
        escape_markup(attribute.value(), out);
        out.push('"');
    }
}

// The namespaces of a fragment's elements and attributes other than the main one, each
// with the one prefix it is written with.
#[derive(Default)]
struct Prefixes<'a> {
    bound: Vec<(&'a str, String)>,
    by_namespace: HashMap<&'a str, usize>,
    taken: HashSet<String>,
}

impl<'a> Prefixes<'a> {
    // The prefix the file gives `namespace` at `node` when no other namespace took it, so
    // the fragment is no longer than in the file, else the first free `n` and a number.
    // `None` for a namespace past MAX_NAMESPACE_BYTES or MAX_FRAGMENT_NAMESPACES, checked
    // before the namespace is hashed.
    fn index(&mut self, namespace: &'a str, node: Node<'a, '_>) -> Option<usize> {
        if namespace.len() > MAX_NAMESPACE_BYTES {
            return None;
        }
        if let Some(index) = self.by_namespace.get(namespace) {
            return Some(*index);
        }
        if self.bound.len() == MAX_FRAGMENT_NAMESPACES {
            return None;
        }
        let prefix = match node.lookup_prefix(namespace).filter(|prefix| {
            !self.taken.contains(*prefix) && !prefix.to_ascii_lowercase().starts_with("xml")
        }) {
            Some(prefix) => prefix.to_string(),
            None => {
                let mut number = self.bound.len();
                loop {
                    let prefix = format!("n{number}");
                    if !self.taken.contains(&prefix) {
                        break prefix;
                    }
                    number += 1;
                }
            }
        };
        let index = self.bound.len();
        self.taken.insert(prefix.clone());
        self.by_namespace.insert(namespace, index);
        self.bound.push((namespace, prefix));
        Some(index)
    }

    fn push_prefix(
        &mut self,
        namespace: &'a str,
        node: Node<'a, '_>,
        out: &mut String,
    ) -> Option<()> {
        let index = self.index(namespace, node)?;
        out.push_str(&self.bound[index].1);
        out.push(':');
        Some(())
    }

    // `None` for an element of no namespace, which needs a default namespace other than
    // the main one around it.
    fn element(&mut self, node: Node<'a, '_>, out: &mut String) -> Option<()> {
        let namespace = node.tag_name().namespace()?;
        if namespace != MAIN {
            self.push_prefix(namespace, node, out)?;
        }
        out.push_str(node.tag_name().name());
        Some(())
    }

    fn attributes(&mut self, node: Node<'a, '_>, out: &mut String) -> Option<()> {
        for attribute in node.attributes() {
            out.push(' ');
            match attribute.namespace() {
                None => {}
                Some(XML_NAMESPACE) => out.push_str("xml:"),
                Some(uri) => self.push_prefix(uri, node, out)?,
            }
            out.push_str(attribute.name());
            out.push_str("=\"");
            escape_markup(attribute.value(), out);
            out.push('"');
        }
        Some(())
    }

    // The namespaces the subtree of `root` uses, each declared once on it. `None` at the
    // first namespace refused, before the rest of the subtree is read.
    fn declarations(&mut self, root: Node<'a, '_>, out: &mut String) -> Option<()> {
        let mut used: BTreeSet<usize> = BTreeSet::new();
        for node in root.descendants().filter(|n| n.is_element()) {
            let element = node.tag_name().namespace().filter(|uri| *uri != MAIN);
            let attributes = node
                .attributes()
                .filter_map(|a| a.namespace())
                .filter(|uri| *uri != XML_NAMESPACE);
            for uri in element.into_iter().chain(attributes) {
                used.insert(self.index(uri, node)?);
            }
        }
        for index in used {
            let (uri, prefix) = &self.bound[index];
            out.push_str(" xmlns:");
            out.push_str(prefix);
            out.push_str("=\"");
            escape_markup(uri, out);
            out.push('"');
        }
        Some(())
    }
}

enum Visit<'a, 'input> {
    // The element or text, and whether it is a root of the fragment.
    Open(Node<'a, 'input>, bool),
    Close(Node<'a, 'input>),
}

// The fragment as it reads, rebuilt from the parsed elements, never copied as text, for a
// place where the main namespace is the default one. Every other namespace gets one
// prefix, declared on each root that uses it, so the fragment means the same in the file
// written. `None` past `limit` bytes, when an element has no namespace, or when a
// namespace is too long or one too many. Walks with its own stack, however deep.
fn rebuilt(fragment: &[Node], limit: usize) -> Option<String> {
    let mut xml = String::new();
    let mut prefixes = Prefixes::default();
    let mut pending: Vec<Visit> = fragment
        .iter()
        .rev()
        .map(|n| Visit::Open(*n, true))
        .collect();
    while let Some(visit) = pending.pop() {
        match visit {
            Visit::Open(n, _) if n.is_text() => {
                escape_markup(n.text().unwrap_or_default(), &mut xml)
            }
            Visit::Open(n, root) if n.is_element() => {
                xml.push('<');
                prefixes.element(n, &mut xml)?;
                if root {
                    prefixes.declarations(n, &mut xml)?;
                }
                prefixes.attributes(n, &mut xml)?;
                if n.children().any(|c| c.is_element() || c.is_text()) {
                    xml.push('>');
                    pending.push(Visit::Close(n));
                    let mut child = n.last_child();
                    while let Some(next) = child {
                        pending.push(Visit::Open(next, false));
                        child = next.prev_sibling();
                    }
                } else {
                    xml.push_str("/>");
                }
            }
            Visit::Open(..) => {}
            Visit::Close(n) => {
                xml.push_str("</");
                prefixes.element(n, &mut xml)?;
                xml.push('>');
            }
        }
        if xml.len() > limit {
            return None;
        }
    }
    Some(xml)
}

// `None` when the state or one of its conditions cannot be read, or its attributes or its
// extension list do not fit in what the filter has left.
fn load_sort_state(node: Node, budget: &mut Budget) -> Option<SortState> {
    let (first_row, first_column, last_row, last_column) = parse_area(node.attribute("ref")?)?;
    let written: Vec<Node> = main_children(node, "sortCondition").collect();
    if written.len() > MAX_SORT_CONDITIONS {
        return None;
    }
    let conditions = written
        .iter()
        .map(|condition| {
            let (first_row, first_column, last_row, last_column) =
                parse_area(condition.attribute("ref")?)?;
            let mut attributes = String::new();
            plain_attributes(*condition, &["ref", "descending"], &mut attributes);
            Some(SortCondition {
                first_row,
                first_column,
                last_row,
                last_column,
                descending: get_bool_false(*condition, "descending"),
                attributes,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let mut attributes = String::new();
    plain_attributes(node, &["ref"], &mut attributes);
    let held: usize = conditions
        .iter()
        .map(|condition| condition.attributes.len())
        .sum();
    budget.hold(held + attributes.len())?;
    let extensions = match main_children(node, "extLst").next() {
        None => String::new(),
        Some(list) => budget.rebuild(&[list])?,
    };
    Some(SortState {
        first_row,
        first_column,
        last_row,
        last_column,
        conditions,
        attributes,
        extensions,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn read_of(inner: &str) -> (Option<AutoFilter>, bool) {
        let xml =
            format!(r#"<worksheet xmlns="{MAIN}" xmlns:x="urn:x"><sheetData/>{inner}</worksheet>"#);
        let document = roxmltree::Document::parse(&xml).unwrap();
        let loaded = read_auto_filter(document.root_element());
        (loaded.filter, loaded.damaged)
    }

    fn filter_of(inner: &str) -> Option<AutoFilter> {
        read_of(inner).0
    }

    fn kept(rule: &str) -> FilterCriteria {
        FilterCriteria::Kept(rule.to_string())
    }

    #[test]
    fn value_lists_are_read_and_other_rules_kept_as_written() {
        let (filter, damaged) = read_of(concat!(
            r#"<autoFilter ref="B2:D10" x:uid="1">"#,
            r#"<filterColumn colId="0"><filters blank="1"><filter val="a&amp;b"/>"#,
            r#"<filter val="x_x000D_y"/></filters></filterColumn>"#,
            r#"<filterColumn colId="2" hiddenButton="1"><customFilters and="1">"#,
            r#"<customFilter operator="greaterThan" val="&lt;3"/></customFilters></filterColumn>"#,
            r#"<filterColumn colId="1"><filters><dateGroupItem year="2024" "#,
            r#"dateTimeGrouping="year"/></filters></filterColumn>"#,
            r#"<sortState ref="B3:D10" caseSensitive="1"><sortCondition descending="1" "#,
            r#"ref="C3:C10"/></sortState></autoFilter>"#
        ));
        let filter = filter.unwrap();
        assert!(!damaged);
        assert_eq!(
            (
                filter.first_row,
                filter.first_column,
                filter.last_row,
                filter.last_column
            ),
            (2, 2, 10, 4)
        );
        assert_eq!(
            filter.columns[0].criteria,
            FilterCriteria::Values {
                values: vec!["a&b".to_string(), "x\ry".to_string()],
                blank: true
            }
        );
        assert_eq!(
            filter.columns[1].criteria,
            kept(r#"<filters><dateGroupItem year="2024" dateTimeGrouping="year"/></filters>"#)
        );
        assert_eq!(
            filter.columns[2].criteria,
            kept(concat!(
                r#"<customFilters and="1"><customFilter operator="greaterThan" val="&lt;3"/>"#,
                r#"</customFilters>"#
            ))
        );
        assert!(filter.columns[2].hidden_button);
        let sort = filter.sort_state.unwrap();
        assert_eq!(sort.attributes, r#" caseSensitive="1""#);
        assert!(sort.conditions[0].descending);
        assert_eq!(sort.conditions[0].first_column, 3);
    }

    #[test]
    fn damaged_filters_are_not_read_or_lose_only_what_is_damaged() {
        assert_eq!(read_of(""), (None, false));
        assert_eq!(read_of(r#"<autoFilter/>"#), (None, true));
        assert_eq!(read_of(r#"<autoFilter ref=""/>"#), (None, true));
        assert_eq!(read_of(r#"<autoFilter ref="A0:B2"/>"#), (None, true));
        assert_eq!(read_of(r#"<autoFilter ref="A1:XFE2"/>"#), (None, true));
        let (filter, damaged) = read_of(concat!(
            r#"<autoFilter ref="A1:B2"><filterColumn colId="5"/><filterColumn colId="x"/>"#,
            r#"<filterColumn colId="1"><x:rule/></filterColumn>"#,
            r#"<filterColumn colId="0"/><filterColumn colId="0"><filters/></filterColumn>"#,
            r#"<sortState ref="nowhere"/></autoFilter>"#
        ));
        let filter = filter.unwrap();
        assert!(damaged);
        assert_eq!(filter.columns.len(), 2);
        assert_eq!(filter.columns[0].criteria, FilterCriteria::None);
        assert_eq!(
            filter.columns[1].criteria,
            kept(r#"<x:rule xmlns:x="urn:x"/>"#)
        );
        assert_eq!(filter.sort_state, None);
        for damaged in [
            r#"<autoFilter ref="A1:B2"><filterColumn colId="2"/></autoFilter>"#,
            r#"<autoFilter ref="A1:B2"><filterColumn colId="-1"/></autoFilter>"#,
            r#"<autoFilter ref="A1:B2"><x:unknown/></autoFilter>"#,
            r#"<autoFilter ref="A1:B2"><sortState ref="A2:B2"><sortCondition/></sortState></autoFilter>"#,
        ] {
            let (filter, damaged) = read_of(damaged);
            assert!(filter.is_some() && damaged);
        }
    }

    #[test]
    fn only_elements_of_the_main_namespace_are_read() {
        let filter = filter_of(concat!(
            r#"<x:autoFilter ref="A1:A2"/><autoFilter ref="B1:C2">"#,
            r#"<x:filterColumn colId="0"/><filterColumn colId="1"/>"#,
            r#"<x:sortState ref="B2:C2"/></autoFilter>"#
        ))
        .unwrap();
        assert_eq!(filter.first_column, 2);
        assert_eq!(filter.columns.len(), 1);
        assert_eq!(filter.columns[0].column, 1);
        assert_eq!(filter.sort_state, None);
    }

    #[test]
    fn a_rule_declares_each_namespace_once_on_its_roots_with_the_files_prefix() {
        let filter = filter_of(concat!(
            r#"<autoFilter ref="A1:B2"><filterColumn colId="0"><x:top xml:lang="en" "#,
            r#"x:val="1" val="2"><x:inner x:a="1"><x:deeper/></x:inner>"#,
            r#"<dynamicFilter type="today"/></x:top><x:second/></filterColumn>"#,
            r#"<filterColumn colId="1"><filters><filter val="a"/></filters>"#,
            r#"<extLst><ext uri="{1}"><x:more/></ext></extLst></filterColumn></autoFilter>"#
        ))
        .unwrap();
        assert_eq!(
            filter.columns[0].criteria,
            kept(concat!(
                r#"<x:top xmlns:x="urn:x" xml:lang="en" x:val="1" val="2">"#,
                r#"<x:inner x:a="1"><x:deeper/></x:inner><dynamicFilter type="today"/>"#,
                r#"</x:top><x:second xmlns:x="urn:x"/>"#
            ))
        );
        assert_eq!(
            filter.columns[1].criteria,
            kept(concat!(
                r#"<filters><filter val="a"/></filters><extLst xmlns:x="urn:x">"#,
                r#"<ext uri="{1}"><x:more/></ext></extLst>"#
            ))
        );
    }

    #[test]
    fn a_rule_that_would_grow_past_its_bytes_is_dropped() {
        // Declared once on the sheet, a namespace declared again on every root would make a
        // small rule huge.
        let uri = "u".repeat(MAX_NAMESPACE_BYTES);
        let roots = DECLARATIONS_ALLOWANCE / MAX_NAMESPACE_BYTES + 1;
        let xml = format!(
            concat!(
                r#"<worksheet xmlns="{}" xmlns:y="{}"><sheetData/><autoFilter ref="A1:B2">"#,
                r#"<filterColumn colId="0"><top10/></filterColumn>"#,
                r#"<filterColumn colId="1">{}</filterColumn></autoFilter></worksheet>"#
            ),
            MAIN,
            uri,
            "<y:a/>".repeat(roots)
        );
        let document = roxmltree::Document::parse(&xml).unwrap();
        let loaded = read_auto_filter(document.root_element());
        let filter = loaded.filter.unwrap();
        assert!(loaded.damaged);
        assert_eq!(filter.columns.len(), 1);
        assert_eq!(filter.columns[0].criteria, kept("<top10/>"));
        let wide = format!(
            r#"<autoFilter ref="A1:B2"><filterColumn colId="0"><x:a>{}</x:a></filterColumn></autoFilter>"#,
            "<x:b/>".repeat(10_000)
        );
        let (filter, damaged) = read_of(&wide);
        assert!(!damaged);
        let Some(FilterCriteria::Kept(rule)) =
            filter.map(|filter| filter.columns[0].criteria.clone())
        else {
            panic!("the rule was not kept");
        };
        assert!(rule.len() <= wide.len());
        let clashing = concat!(
            r#"<autoFilter ref="A1:B2"><filterColumn colId="0"><x:a/>"#,
            r#"<x:b xmlns:x="urn:other"/></filterColumn></autoFilter>"#
        );
        assert_eq!(
            filter_of(clashing).unwrap().columns[0].criteria,
            kept(r#"<x:a xmlns:x="urn:x"/><n1:b xmlns:n1="urn:other"/>"#)
        );
    }

    fn column_rule(declarations: &str, rule: &str) -> (Option<FilterCriteria>, bool) {
        let xml = format!(
            concat!(
                r#"<worksheet xmlns="{}"{}><sheetData/><autoFilter ref="A1:B2">"#,
                r#"<filterColumn colId="0">{}</filterColumn></autoFilter></worksheet>"#
            ),
            MAIN, declarations, rule
        );
        let document = roxmltree::Document::parse(&xml).unwrap();
        let loaded = read_auto_filter(document.root_element());
        let filter = loaded.filter.unwrap();
        let criteria = filter.columns.first().map(|column| column.criteria.clone());
        (criteria, loaded.damaged)
    }

    #[test]
    fn a_rule_in_a_namespace_longer_than_any_file_uses_is_dropped_without_reading_it() {
        // Looked up for every element, a namespace of a MiB over 100,000 elements took
        // hours to hash.
        let huge = format!(r#" xmlns:y="{}""#, "u".repeat(1 << 20));
        let rule = format!("<y:a>{}</y:a>", "<y:b/>".repeat(100_000));
        assert_eq!(column_rule(&huge, &rule), (None, true));
        let longest = format!(r#" xmlns:y="{}""#, "u".repeat(MAX_NAMESPACE_BYTES));
        let (kept, damaged) = column_rule(&longest, "<y:a/>");
        assert!(kept.is_some() && !damaged);
        let longer = format!(r#" xmlns:y="{}""#, "u".repeat(MAX_NAMESPACE_BYTES + 1));
        assert_eq!(column_rule(&longer, "<y:a/>"), (None, true));
    }

    #[test]
    fn a_rule_using_more_namespaces_than_any_file_does_is_dropped() {
        let rule = |count: usize| -> String {
            (0..count)
                .map(|i| format!(r#"<p{i}:a xmlns:p{i}="urn:{i}"/>"#))
                .collect()
        };
        let (kept, damaged) = column_rule("", &rule(MAX_FRAGMENT_NAMESPACES));
        assert!(kept.is_some() && !damaged);
        assert_eq!(
            column_rule("", &rule(MAX_FRAGMENT_NAMESPACES + 1)),
            (None, true)
        );
    }

    #[test]
    fn a_filter_holds_its_values_only_up_to_its_bytes() {
        // 4096 values of a KiB each with its string take the cap exactly.
        let count = 4096;
        let each = MAX_FILTER_BYTES / count - std::mem::size_of::<String>();
        let list = |longer: usize| -> (Option<FilterCriteria>, bool) {
            let values: String = (0..count)
                .map(|i| {
                    let extra = if i == 0 { longer } else { 0 };
                    format!(r#"<filter val="{}"/>"#, "v".repeat(each + extra))
                })
                .collect();
            column_rule("", &format!("<filters>{values}</filters>"))
        };
        let (kept, damaged) = list(0);
        assert!(!damaged);
        let Some(FilterCriteria::Values { values, .. }) = kept else {
            panic!("the list was not kept");
        };
        assert_eq!(held_values(&values), MAX_FILTER_BYTES);
        assert_eq!(list(1), (None, true));
    }

    #[test]
    fn extension_lists_of_the_filter_and_its_sort_are_kept() {
        let filter = filter_of(concat!(
            r#"<autoFilter ref="A1:B3"><sortState ref="A2:B3"><sortCondition ref="A2:A3"/>"#,
            r#"<extLst><ext uri="{B}"/></extLst></sortState>"#,
            r#"<extLst><ext uri="{A}"><x:thing/></ext></extLst></autoFilter>"#
        ))
        .unwrap();
        assert_eq!(
            filter.extensions,
            r#"<extLst xmlns:x="urn:x"><ext uri="{A}"><x:thing/></ext></extLst>"#
        );
        assert_eq!(
            filter.sort_state.unwrap().extensions,
            r#"<extLst><ext uri="{B}"/></extLst>"#
        );
    }

    #[test]
    fn long_deep_and_nested_rules_are_kept_without_overflowing() {
        let long = format!(
            r#"<autoFilter ref="A1:B2"><filterColumn colId="0"><customFilters><customFilter val="{}"/></customFilters></filterColumn></autoFilter>"#,
            "v".repeat(1 << 20)
        );
        assert_eq!(filter_of(&long).unwrap().columns.len(), 1);
        let deep = format!(
            r#"<autoFilter ref="A1:B2"><filterColumn colId="0">{}{}</filterColumn></autoFilter>"#,
            "<top10>".repeat(500),
            "</top10>".repeat(500)
        );
        assert_eq!(filter_of(&deep).unwrap().columns.len(), 1);
        let nested = r#"<autoFilter ref="A1:B2"><filterColumn colId="0"><top10><autoFilter/></top10></filterColumn></autoFilter>"#;
        assert_eq!(
            filter_of(nested).unwrap().columns[0].criteria,
            kept("<top10><autoFilter/></top10>")
        );
    }
}
