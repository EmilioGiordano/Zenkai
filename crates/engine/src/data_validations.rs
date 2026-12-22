// Data validations as text: the model holds none, so Zenkai only keeps them
// (`sheet_elements`). Excel writes one that reads another sheet into the sheet's extension
// list, in a form of its own, and also reads it among the sheet's others, where it goes here.

use roxmltree::Node;

use crate::sheet_elements::{
    Unbuildable, attribute_entity, in_main, points_into_relationships, push_escaped, rebuild,
    text_entity,
};

pub(crate) const VALIDATIONS: &str = "dataValidations";
const EXTENDED: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";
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

fn text_of(node: Node) -> String {
    node.children()
        .filter(Node::is_text)
        .filter_map(|text| text.text())
        .collect()
}
