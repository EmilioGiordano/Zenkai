use crate::expressions::token::{TableReference, TableSpecifier};

/// A structured reference as a formula wrote it, such as `Sales[[#Data],[Qty]]`. The parser
/// keeps it on the reference or range it resolves to.
#[derive(PartialEq, Clone, Debug)]
pub struct StructuredReference {
    pub table_name: String,
    pub specifier: Option<TableSpecifier>,
    pub table_reference: Option<TableReference>,
}
