use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use zenkai_engine::{Engine, EngineError, Operand, Workbook};
use zenkai_types::{CellPos, Range, SheetId, ValueKind};

use crate::visible_cells::CopyShape;

pub const MAX_COPY_CELLS: u64 = 1_000_000;

// What a key press copies within a frame of 16 ms at 3 us a cell. Empty cells inside the used
// area count too, as a copy looks at each of them.
pub const MAX_CELLS_COPIED_AT_ONCE: u64 = 5_000;

// A value to enter in a cell. A text has to stay one, whatever it reads as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PastedValue {
    Text(String),
    Typed(String),
}

impl PastedValue {
    pub fn fill(
        &self,
        workbook: &mut Workbook,
        sheet: SheetId,
        from: CellPos,
        range: Range,
    ) -> Result<(), EngineError> {
        match self {
            Self::Text(text) => workbook.fill_with_text(sheet, text, range),
            Self::Typed(input) => workbook.fill_with(sheet, from, input, range),
        }
    }
}

// The fields of a copy that hold a text, as rows and columns from its first cell, sorted.
pub struct TextFields(Vec<(u32, u16)>);

impl TextFields {
    pub fn new(mut fields: Vec<(u32, u16)>) -> Self {
        fields.sort_unstable();
        Self(fields)
    }

    fn contains(&self, row: u32, col: u16) -> bool {
        self.0.binary_search(&(row, col)).is_ok()
    }
}

// What is left of a copy once its workbook is off screen: the clipboard has its text, which
// does not say which fields were texts.
pub struct LeftCopy {
    pub text: String,
    pub texts: Arc<TextFields>,
}

// The fields of the clipboard, `left` being the last copy of a workbook now off screen.
pub fn fields(text: &str, left: Option<&LeftCopy>) -> Vec<Vec<PastedValue>> {
    let left = left.filter(|copy| copy.text == text);
    (0..)
        .zip(parse_tsv(text))
        .map(|(row, fields)| {
            (0..)
                .zip(fields)
                .map(|(col, field)| {
                    if left.is_some_and(|copy| copy.texts.contains(row, col)) {
                        PastedValue::Text(field)
                    } else {
                        PastedValue::Typed(field)
                    }
                })
                .collect()
        })
        .collect()
}

// `fields` as values: a formula of another program is only its text.
pub fn values_only(text: &str, left: Option<&LeftCopy>) -> Vec<Vec<PastedValue>> {
    let as_value = |value| match value {
        PastedValue::Typed(field) if field.starts_with('=') => PastedValue::Text(field),
        value => value,
    };
    fields(text, left)
        .into_iter()
        .map(|row| row.into_iter().map(as_value).collect())
        .collect()
}

// The values of copied cells: numbers at full precision, everything else as shown.
pub fn cell_values(
    workbook: &Workbook,
    sheet: SheetId,
    shape: &CopyShape,
) -> Vec<Vec<PastedValue>> {
    shape
        .rows()
        .map(|row| {
            shape
                .cols()
                .map(|col| cell_value(workbook, sheet, CellPos::new(row, col)))
                .collect()
        })
        .collect()
}

fn cell_value(workbook: &Workbook, sheet: SheetId, pos: CellPos) -> PastedValue {
    let view = workbook.cell(sheet, pos);
    match (view.kind, view.number) {
        (ValueKind::Number, Some(number)) => PastedValue::Typed(number.to_string()),
        (ValueKind::Text, _) => PastedValue::Text(view.text),
        _ => PastedValue::Typed(view.text),
    }
}

pub fn enter_values(
    workbook: &mut Workbook,
    sheet: SheetId,
    origin: CellPos,
    rows: Vec<Vec<PastedValue>>,
) -> Result<(), EngineError> {
    let inputs: Vec<Vec<String>> = (0..)
        .zip(rows)
        .map(|(row, values)| {
            (0..)
                .zip(values)
                .map(|(col, value)| match value {
                    PastedValue::Text(text) => {
                        let target = CellPos::new(origin.row.offset(row), origin.col.offset(col));
                        workbook.input_for_text(sheet, target, &text)
                    }
                    PastedValue::Typed(input) => input,
                })
                .collect()
        })
        .collect();
    let rows = i64::try_from(inputs.len()).unwrap_or(i64::MAX);
    let cols = inputs.iter().map(Vec::len).max().unwrap_or_default();
    let cols = i64::try_from(cols).unwrap_or(i64::MAX);
    if rows == 0 || cols == 0 {
        return Ok(());
    }
    let end = CellPos::new(origin.row.offset(rows - 1), origin.col.offset(cols - 1));
    workbook.naming_headers(sheet, &[Range::new(origin, end)], |workbook| {
        workbook.set_inputs(sheet, origin, &inputs)
    })
}

// The copied cells as an operation reads them: what each one computes to, never its formula.
pub fn operands(workbook: &Workbook, sheet: SheetId, shape: &CopyShape) -> Vec<Vec<Operand>> {
    shape
        .rows()
        .map(|row| {
            shape
                .cols()
                .map(|col| {
                    let view = workbook.cell(sheet, CellPos::new(row, col));
                    match (view.kind, view.number) {
                        (ValueKind::Number, Some(number)) => Operand::Number(number),
                        (ValueKind::Empty, _) => Operand::Blank,
                        (ValueKind::Error, _) => Operand::Error(view.text),
                        (ValueKind::Text, _) => Operand::Text(view.text),
                        _ => Operand::Logical(view.text),
                    }
                })
                .collect()
        })
        .collect()
}

pub fn shown_text(
    workbook: &Workbook,
    sheet: SheetId,
    shape: &CopyShape,
    cancel: &AtomicBool,
) -> Result<String, EngineError> {
    let mut text = String::new();
    for (index, row) in shape.rows().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        if index > 0 {
            text.push('\n');
        }
        let line_start = text.len();
        for (offset, col) in shape.cols().enumerate() {
            if offset > 0 {
                text.push('\t');
            }
            push_field(
                &mut text,
                &workbook.cell(sheet, CellPos::new(row, col)).text,
            );
        }
        if text.len() == line_start {
            text.push_str("\"\"");
        }
    }
    Ok(text)
}

// Quotes like the engine's own clipboard text, so `parse_tsv` reads it back.
fn push_field(text: &mut String, field: &str) {
    if field.contains(['\t', '\n', '\r', '"']) {
        text.push('"');
        text.push_str(&field.replace('"', "\"\""));
        text.push('"');
    } else {
        text.push_str(field);
    }
}

pub fn parse_tsv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    let mut at_field_start = true;
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' if at_field_start => {
                quoted = true;
                at_field_start = false;
            }
            '\t' => {
                row.push(std::mem::take(&mut field));
                at_field_start = true;
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                at_field_start = true;
            }
            _ => {
                field.push(c);
                at_field_start = false;
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> PastedValue {
        PastedValue::Text(value.to_string())
    }

    fn typed(value: &str) -> PastedValue {
        PastedValue::Typed(value.to_string())
    }

    #[test]
    fn copied_cells_paste_their_full_precision_values() {
        let mut book = Workbook::new_empty().unwrap();
        let rows = vec![vec![
            "3.14159".to_string(),
            "=A1*2".to_string(),
            "hola".to_string(),
        ]];
        book.set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        let range = Range::parse_a1("A1:C1").unwrap();
        book.set_number_format(SheetId(0), range, "0.00").unwrap();
        assert_eq!(
            cell_values(&book, SheetId(0), &CopyShape::whole(range)),
            vec![vec![typed("3.14159"), typed("6.28318"), text("hola")]]
        );
    }

    fn text_of(book: &Workbook, shape: &CopyShape) -> String {
        shown_text(book, SheetId(0), shape, &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn shown_text_joins_the_cells_of_a_shape_with_tabs_and_lines() {
        let mut book = Workbook::new_empty().unwrap();
        let rows = vec![
            vec!["1".to_string(), "a".to_string()],
            vec!["2".to_string(), "b".to_string()],
        ];
        book.set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        let shape = CopyShape::whole(Range::parse_a1("A1:B2").unwrap());
        assert_eq!(text_of(&book, &shape), "1\ta\n2\tb");
    }

    #[test]
    fn a_field_with_a_tab_a_line_break_or_a_quote_is_quoted_and_parses_back() {
        let mut text = String::new();
        for field in ["a\tb", "two\nlines", "say \"hi\"", "plain"] {
            push_field(&mut text, field);
            text.push('\t');
        }
        assert_eq!(
            text,
            "\"a\tb\"\t\"two\nlines\"\t\"say \"\"hi\"\"\"\tplain\t"
        );
        assert_eq!(
            parse_tsv(&text),
            vec![vec!["a\tb", "two\nlines", "say \"hi\"", "plain", ""]]
        );
    }

    #[test]
    fn a_blank_line_of_one_column_is_written_as_an_empty_quoted_field() {
        let mut book = Workbook::new_empty().unwrap();
        let rows = vec![
            vec!["a".to_string()],
            vec![String::new()],
            vec!["b".to_string()],
        ];
        book.set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        let shape = CopyShape::whole(Range::parse_a1("A1:A3").unwrap());
        let text = text_of(&book, &shape);
        assert_eq!(text, "a\n\"\"\nb");
        assert_eq!(parse_tsv(&text), vec![vec!["a"], vec![""], vec!["b"]]);
    }

    #[test]
    fn values_pasted_over_table_headers_name_their_columns_in_one_step() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sales.xlsx");
        let mut source = rust_xlsxwriter::Workbook::new();
        let columns =
            ["Name", "Qty"].map(|header| rust_xlsxwriter::TableColumn::new().set_header(header));
        let table = rust_xlsxwriter::Table::new()
            .set_name("Sales")
            .set_columns(&columns);
        let sheet = source.add_worksheet();
        sheet.add_table(0, 0, 2, 1, &table).unwrap();
        sheet.write_number(1, 1, 7.0).unwrap();
        source.save(&path).unwrap();
        let mut book = zenkai_engine::open_xlsx(&path).unwrap().workbook;
        let (sheet, sum) = (SheetId(0), CellPos::parse_a1("D1").unwrap());
        book.set_input(sheet, sum, "=SUM(Sales[Qty])").unwrap();
        let depth = book.undo_depth();

        let rows = vec![
            vec![text("Units"), text("Sold")],
            vec![text("a"), typed("7")],
        ];
        enter_values(&mut book, sheet, CellPos::default(), rows).unwrap();
        assert_eq!(book.undo_depth(), depth + 1);
        assert_eq!(book.input(sheet, sum), "=SUM(Sales[Sold])");
        assert_eq!(book.cell(sheet, sum).text, "7");
        book.undo().unwrap();
        assert_eq!(book.input(sheet, sum), "=SUM(Sales[Qty])");
    }

    #[test]
    fn values_keep_formula_looking_text_as_text() {
        let rows = values_only(
            "=A1	5
-3	$4.00
",
            None,
        );
        assert_eq!(
            rows,
            vec![
                vec![text("=A1"), typed("5")],
                vec![typed("-3"), typed("$4.00")]
            ]
        );
    }

    #[test]
    fn parses_excel_clipboard() {
        let rows = parse_tsv("a\tb\r\n\"multi\nline\"\t\"q\"\"x\"\r\n");
        assert_eq!(rows, vec![vec!["a", "b"], vec!["multi\nline", "q\"x"]]);
        assert_eq!(parse_tsv("1\t2"), vec![vec!["1", "2"]]);
        assert!(parse_tsv("").is_empty());
    }
}
