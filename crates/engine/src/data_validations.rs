// Data validations as text: the model holds none, so Zenkai only keeps them
// (`sheet_elements`). Excel writes one that reads another sheet into the sheet's extension
// list, in a form of its own, and also reads it among the sheet's others, where it goes here.

use ironcalc::base::{SheetTaken, with_sheet_renamed};
use roxmltree::{Document, Node};
use zenkai_xlsx_reader::SheetRenames;
use zenkai_xlsx_reader::limits::MAX_FORMULA_CHARS;

use crate::carried_moves::drop_before;
use crate::model::HistoryStep;
use crate::sheet_elements::{
    Element, MAIN, MAX_WORKBOOK_ELEMENT_BYTES, RELATIONSHIPS, Unbuildable, attribute_entity,
    in_main, points_into_relationships, push_escaped, rebuild, text_entity,
};
use crate::table_shift::SheetTables;

pub(crate) const VALIDATIONS: &str = "dataValidations";
const EXTENDED: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";
// What the history may hold of earlier elements. One step never holds more than a workbook
// may, so the last one can always be undone whole.
const MAX_HISTORY_BYTES: usize = MAX_WORKBOOK_ELEMENT_BYTES;
const EXTENDED_VALUES: &str = "http://schemas.microsoft.com/office/excel/2006/main";

fn is_named(node: Node, namespace: &str, name: &str) -> bool {
    node.tag_name().namespace() == Some(namespace) && node.tag_name().name() == name
}

// Where Excel writes them; the caller leaves alone a sheet with others elsewhere.
pub(crate) fn extension_lists<'a, 'input>(sheet: Node<'a, 'input>) -> Vec<Node<'a, 'input>> {
    sheet
        .children()
        .filter(|node| in_main(*node) && node.tag_name().name() == "extLst")
        .flat_map(|list| list.children())
        .flat_map(|extension| extension.children())
        .filter(|node| is_named(*node, EXTENDED, VALIDATIONS))
        .collect()
}

// The sheet's own validations, if any, followed by those of its extension list.
pub(crate) fn merged<'a, 'input>(
    own: Option<Node<'a, 'input>>,
    lists: &[Node<'a, 'input>],
    limit: usize,
) -> Result<String, Unbuildable> {
    if lists.iter().any(|list| points_into_relationships(*list)) {
        return Err(Unbuildable::Foreign);
    }
    let mut rules = String::new();
    let mut count = 0usize;
    let own_rules = own.into_iter().flat_map(|own| own.children());
    for rule in own_rules.filter(Node::is_element) {
        match rule.tag_name().name() {
            "dataValidation" if in_main(rule) => {
                rules.push_str(&rebuild(rule, limit.saturating_sub(rules.len()))?);
                count += 1;
            }
            "extLst" => {}
            _ => return Err(Unbuildable::Foreign),
        }
    }
    let extended_rules = lists.iter().flat_map(|list| list.children());
    for rule in extended_rules.filter(Node::is_element) {
        push_as_own(&mut rules, rule, limit)?;
        count += 1;
    }
    if count == 0 {
        return Err(Unbuildable::Foreign);
    }
    let mut xml = format!("<{VALIDATIONS}");
    if let Some(container) = own.or(lists.first().copied()) {
        push_attributes(&mut xml, container, "count", limit)?;
    }
    xml.push_str(&format!(" count=\"{count}\">{rules}</{VALIDATIONS}>"));
    if xml.len() > limit {
        return Err(Unbuildable::TooLarge);
    }
    Ok(xml)
}

fn push_attributes(
    xml: &mut String,
    node: Node,
    except: &str,
    limit: usize,
) -> Result<(), Unbuildable> {
    let plain = node.attributes().filter(|held| held.namespace().is_none());
    for attribute in plain.filter(|held| held.name() != except) {
        xml.push(' ');
        xml.push_str(attribute.name());
        xml.push_str("=\"");
        push_escaped(xml, attribute.value(), attribute_entity, limit)?;
        xml.push('"');
    }
    Ok(())
}

fn push_as_own(xml: &mut String, rule: Node, limit: usize) -> Result<(), Unbuildable> {
    if !is_named(rule, EXTENDED, "dataValidation") {
        return Err(Unbuildable::Foreign);
    }
    let mut formulas = String::new();
    let mut ranges = None;
    for part in rule.children().filter(Node::is_element) {
        let tag = part.tag_name().name();
        if is_named(part, EXTENDED_VALUES, "sqref") {
            ranges = Some(text_of(part));
        } else if part.tag_name().namespace() == Some(EXTENDED)
            && matches!(tag, "formula1" | "formula2")
        {
            let formula = part
                .children()
                .find(|node| is_named(*node, EXTENDED_VALUES, "f"))
                .ok_or(Unbuildable::Foreign)?;
            formulas.push_str(&format!("<{tag}>"));
            push_escaped(&mut formulas, &text_of(formula), text_entity, limit)?;
            formulas.push_str(&format!("</{tag}>"));
        } else {
            return Err(Unbuildable::Foreign);
        }
    }
    let ranges = ranges
        .filter(|ranges| !ranges.trim().is_empty())
        .ok_or(Unbuildable::Foreign)?;
    xml.push_str("<dataValidation");
    push_attributes(xml, rule, "sqref", limit)?;
    xml.push_str(" sqref=\"");
    push_escaped(xml, ranges.trim(), attribute_entity, limit)?;
    xml.push_str(&format!("\">{formulas}</dataValidation>"));
    match xml.len() > limit {
        true => Err(Unbuildable::TooLarge),
        false => Ok(()),
    }
}

pub(crate) fn text_of(node: Node) -> String {
    node.children()
        .filter(Node::is_text)
        .filter_map(|text| text.text())
        .collect()
}

// What happened to a sheet that validations, links and tables on any sheet may read.
#[derive(Clone, Copy, Debug)]
pub(crate) enum SheetEdit<'a> {
    Renamed {
        old: &'a str,
        new: &'a str,
    },
    // Deleted with `tables`, by their names, or moved.
    Taken {
        sheet: &'a SheetTaken<'a>,
        tables: &'a [String],
    },
}

impl SheetEdit<'_> {
    // `None` when the sheet keeps its name or is gone.
    pub(crate) fn renames(self) -> Option<SheetRenames> {
        match self {
            SheetEdit::Renamed { old, new } => Some(SheetRenames::new([(old, new)])),
            SheetEdit::Taken { .. } => None,
        }
    }

    // A longer sheet name can multiply the text, so the length is checked before too.
    fn applied(self, formula: &str) -> Result<Option<String>, Unbuildable> {
        let fits = |text: &str| text.chars().nth(MAX_FORMULA_CHARS).is_none();
        if !fits(formula) {
            return Err(Unbuildable::TooLarge);
        }
        let changed = match self {
            SheetEdit::Renamed { old, new } => with_sheet_renamed(formula, old, new),
            SheetEdit::Taken { sheet, .. } => sheet.in_formula(formula),
        };
        match changed.as_deref().is_none_or(fits) {
            true => Ok(changed),
            false => Err(Unbuildable::TooLarge),
        }
    }
}

// `xml` is the element as `sheet_elements` keeps it; `None` when no formula changes.
pub(crate) fn following(
    xml: &str,
    change: SheetEdit<'_>,
    limit: usize,
) -> Result<Option<String>, Unbuildable> {
    let head = format!(r#"<worksheet xmlns="{MAIN}" xmlns:r="{RELATIONSHIPS}">"#);
    let declared = format!("{head}{xml}</worksheet>");
    let document = Document::parse(&declared).map_err(|_| Unbuildable::Foreign)?;
    let formulas = document.descendants().filter(|node| {
        node.is_text()
            && node.parent().is_some_and(|parent| {
                in_main(parent) && matches!(parent.tag_name().name(), "formula1" | "formula2")
            })
    });
    let mut changed = String::new();
    let mut copied = head.len();
    for text in formulas {
        let Some(formula) = change.applied(text.text().unwrap_or_default())? else {
            continue;
        };
        changed.push_str(&declared[copied..text.range().start]);
        push_escaped(&mut changed, &formula, text_entity, limit)?;
        copied = text.range().end;
    }
    if copied == head.len() {
        return Ok(None);
    }
    changed.push_str(&declared[copied..head.len() + xml.len()]);
    match changed.len() > limit {
        true => Err(Unbuildable::TooLarge),
        false => Ok(Some(changed)),
    }
}

// An element as a sheet held it, `None` for a lost one: undoing the step leaves the sheet
// without it, and a save says so.
#[derive(Clone, Debug)]
pub(crate) struct ChangedElement {
    pub(crate) sheet_id: u32,
    pub(crate) name: &'static str,
    pub(crate) held: Option<Element>,
}

// What a renamed or deleted sheet changed on the others, as they held it before. `from` is
// the model's undo depth before that step; each undo or redo of it exchanges them.
#[derive(Clone, Debug)]
pub(crate) struct SheetChange {
    pub(crate) from: usize,
    pub(crate) elements: Vec<ChangedElement>,
    pub(crate) tables: Vec<(u32, SheetTables)>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SheetChangeHistory {
    done: Vec<SheetChange>,
    undone: Vec<SheetChange>,
}

impl SheetChangeHistory {
    pub(crate) fn push(&mut self, changed: SheetChange) {
        self.undone.clear();
        if !changed.elements.is_empty() || !changed.tables.is_empty() {
            self.done.push(changed);
            self.forget_past(MAX_HISTORY_BYTES);
        }
    }

    // Undoing only trades these for what the sheets hold, which has its own cap.
    pub(crate) fn forget_past(&mut self, limit: usize) {
        let held = |changed: &SheetChange| -> usize {
            let elements = changed.elements.iter();
            elements
                .filter_map(|element| element.held.as_ref())
                .map(Element::bytes)
                .sum()
        };
        let mut bytes: usize = self.done.iter().map(held).sum();
        for oldest in &mut self.done {
            if bytes <= limit {
                return;
            }
            bytes -= held(oldest);
            for element in &mut oldest.elements {
                element.held = None;
            }
        }
    }

    pub(crate) fn redo_emptied(&mut self) {
        self.undone.clear();
    }

    // The model dropped the steps before `bottom`.
    pub(crate) fn steps_dropped(&mut self, bottom: usize) {
        drop_before(&mut self.done, bottom, |changed| changed.from);
    }

    // What the next undo or redo exchanges, for the step the model takes from depth `from`.
    pub(crate) fn of_step(
        &self,
        step: HistoryStep,
        from: usize,
    ) -> impl Iterator<Item = &SheetChange> {
        let changes = match step {
            HistoryStep::Undo => &self.done,
            HistoryStep::Redo => &self.undone,
        };
        let newest = changes.iter().rev();
        newest.take_while(move |changed| changed.from == from)
    }

    // The next change of the step the model replayed, now at `model_depth`.
    pub(crate) fn pop(&mut self, step: HistoryStep, model_depth: usize) -> Option<SheetChange> {
        match step {
            HistoryStep::Undo => self.done.pop_if(|changed| changed.from >= model_depth),
            HistoryStep::Redo => self.undone.pop_if(|changed| changed.from < model_depth),
        }
    }

    pub(crate) fn push_inverse(&mut self, step: HistoryStep, inverse: SheetChange) {
        match step {
            HistoryStep::Undo => self.undone.push(inverse),
            HistoryStep::Redo => self.done.push(inverse),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: usize = 1 << 12;

    fn list(formula: &str) -> String {
        format!(
            concat!(
                r#"<dataValidations count="1"><dataValidation prompt="Data!A1" sqref="A1">"#,
                r#"<formula1>{}</formula1></dataValidation></dataValidations>"#
            ),
            formula
        )
    }

    fn followed(formula: &str, change: SheetEdit) -> Option<String> {
        following(&list(formula), change, LIMIT).ok().flatten()
    }

    #[test]
    fn a_formula_longer_than_excel_allows_is_told_before_and_after() {
        let renamed = SheetEdit::Renamed {
            old: "Data",
            new: "Datum",
        };
        let follows = |length: usize| {
            let formula = format!("Data!A1{}", " ".repeat(length - "Data!A1".len()));
            following(&list(&formula), renamed, usize::MAX)
        };
        assert!(matches!(follows(MAX_FORMULA_CHARS - 1), Ok(Some(_))));
        for length in [MAX_FORMULA_CHARS, MAX_FORMULA_CHARS + 1] {
            assert!(matches!(follows(length), Err(Unbuildable::TooLarge)));
        }
    }

    #[test]
    fn formulas_follow_the_sheet_and_nothing_else_changes() {
        let renamed = SheetEdit::Renamed {
            old: "Data",
            new: "A&B's",
        };
        for (before, after) in [
            ("Data!$A$1", "'A&amp;B''s'!$A$1"),
            (
                "IF(data!A1&lt;1,'Data 2'!A1,\"Data!A1\")",
                "IF('A&amp;B''s'!A1&lt;1,'Data 2'!A1,\"Data!A1\")",
            ),
        ] {
            assert_eq!(followed(before, renamed), Some(list(after)));
        }
        let sheets = ["Data", "Jan", "Feb", "Mar"].map(str::to_string);
        let deleted = SheetEdit::Taken {
            sheet: &SheetTaken::deleted(&sheets, 0),
            tables: &[],
        };
        let moved = SheetEdit::Taken {
            sheet: &SheetTaken::moved(&sheets, 3, 1),
            tables: &[],
        };
        let several = "SUM(Jan:Mar!$A$1)&gt;Data!$A$1";
        let left = "SUM(Jan:Feb!$A$1)&gt;Data!$A$1";
        assert_eq!(followed(several, moved), Some(list(left)));
        let without_data = "SUM(Jan:Mar!$A$1)&gt;#REF!";
        assert_eq!(followed(several, deleted), Some(list(without_data)));
        assert_eq!(followed("Data!$A$1:$A$3", deleted), Some(list("#REF!")));
        for kept in ["'My Data'!A1", "\"Data!A1\"", "[1]Data!A1", "$A$1", ""] {
            assert_eq!(followed(kept, renamed), None, "{kept}");
            assert_eq!(followed(kept, deleted), None, "{kept}");
        }
    }

    #[test]
    fn a_name_that_does_not_fit_is_told() {
        let before = list("Data!$A$1");
        let renamed = SheetEdit::Renamed {
            old: "Data",
            new: "Datum",
        };
        let fits = following(&before, renamed, before.len() + 1);
        assert_eq!(fits.ok().flatten(), Some(list("Datum!$A$1")));
        assert!(matches!(
            following(&before, renamed, before.len()),
            Err(Unbuildable::TooLarge)
        ));
    }
}
