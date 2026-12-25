#![allow(clippy::unwrap_used)]

// After rows or columns are inserted or deleted only the formulas the edit can change are
// evaluated. The workbook must hold what evaluating every formula of it gives, to the text of
// its errors, whatever was edited, undone or left pending before.

use std::io::Write;

use crate::cell_areas::MIN_AREA_CELLS;
use crate::cf_types::{CfRuleInput, ValueOperator};
use crate::expressions::types::Area;
use crate::expressions::utils::number_to_column;
use crate::functions::Function;
use crate::language::get_default_language;
use crate::line_plan::is_known_to_ignore_position;
use crate::types::{Dxf, Fill, FormulaValue};
use crate::{Recalculation, UserModel};

const ROWS: i32 = 12;
const READ_COLUMNS: i32 = 4;

struct Random(u64);

impl Random {
    fn up_to(&mut self, last: i32) -> i32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % last as u64) as i32 + 1
    }

    fn chance(&mut self, percent: i32) -> bool {
        self.up_to(100) <= percent
    }

    fn cell_in(&mut self, columns: i32) -> String {
        let mut dollar = || if self.chance(40) { "$" } else { "" };
        let (a, b) = (dollar(), dollar());
        let (row, column) = (self.up_to(ROWS), self.up_to(columns));
        format!("{a}{}{b}{row}", number_to_column(column).unwrap())
    }

    fn cell(&mut self) -> String {
        self.cell_in(READ_COLUMNS)
    }

    // One column, as lookups and conditions want.
    fn column(&mut self) -> String {
        let column = number_to_column(self.up_to(READ_COLUMNS)).unwrap();
        match self.up_to(6) {
            1 => format!("{column}:{column}"),
            2 => format!("${column}:${column}"),
            _ => self.rows_of(&column),
        }
    }

    fn rows_of(&mut self, column: &str) -> String {
        let (a, b) = (self.up_to(ROWS), self.up_to(ROWS));
        let dollar = if self.chance(50) { "$" } else { "" };
        format!("{column}{dollar}{a}:{column}{dollar}{b}")
    }

    fn content(&mut self) -> String {
        match self.up_to(8) {
            1 => "abc".to_string(),
            2 => "TRUE".to_string(),
            3 => "#N/A".to_string(),
            _ => self.up_to(9).to_string(),
        }
    }

    // `from` is the sheet read, as `Sheet1!` or nothing, and `columns` how many of it.
    fn formula(&mut self, from: &str, columns: i32) -> String {
        let (a, b, c) = (self.cell_in(columns), self.cell(), self.cell());
        let (range, other) = (self.column(), self.column());
        let column = number_to_column(self.up_to(READ_COLUMNS)).unwrap();
        let cells = self.rows_of(&column);
        let n = self.up_to(9);
        match self.up_to(43) {
            1..=5 => format!("={from}{a}*2"),
            6 => format!("={from}{a}&\"x\"&{from}{b}"),
            7 | 8 => format!("=SUM({from}{b}:{c})"),
            9 => format!("=IF({from}{a}>3,SUM({from}{range}),{from}{b})"),
            10 => format!("=MATCH({n},{from}{range},0)"),
            11 => format!("=VLOOKUP({n},{from}$A$1:$D$9,2,FALSE)"),
            12 => format!("=INDEX({from}{range},3)"),
            13 => format!("=SUBTOTAL(109,{from}{range})"),
            14 => format!("=SUMIF({from}{range},\">2\",{from}{b})"),
            15 => format!("=COUNTIF({from}{range},{n})"),
            16 => "=ROW()".to_string(),
            17 => format!("=ROW({from}{a})+COLUMN()"),
            18 => format!("=ROWS({from}{range})"),
            19 => format!("=INDIRECT(\"{from}A{n}\")"),
            20 => format!("=OFFSET({from}{a},1,0)"),
            21 => format!("=@{from}{range}"),
            22 => format!("=named+{from}{a}"),
            23 => format!("=LET(x,{from}{a},x+1)"),
            24 => format!("=ADDRESS(ROW(),2)&CELL(\"address\",{from}{b})"),
            25 => format!("=COUNTBLANK({from}{range})+COUNTA({from}{other})"),
            26 => format!("=CHOOSE({{1,2}},{from}{range},{from}{b})"),
            27 => format!("=IFERROR({from}{a}/0,{from}{b})"),
            28 => format!("=SUM(block)+COUNTIF(block,{n})"),
            29 => format!("=COUNTA(block)+ROWS(below)+{from}{a}"),
            30 => "=SUM(below)+1".to_string(),
            // Evaluated once for each cell of a range, never of a whole column.
            31 => format!("=SUMPRODUCT(IF({from}{cells}>2,ABS({from}{cells}),{n}))"),
            32 => format!("=SUMPRODUCT(IFERROR(MATCH({from}{cells},{from}{range},0),0))"),
            33 => format!("=SUMPRODUCT(IFERROR(LARGE({from}{range},{from}{cells}),{n}))"),
            34 => format!("=SUMPRODUCT(LEN({from}{cells}))+SUMPRODUCT(ROUND(A{n}:C{n}/3,1))"),
            35 => format!("=SUMIF({from}{a},\">2\",{from}{b})+COUNTIF({from}{a},{n})"),
            36 => format!("={from}{a}*rate"),
            37 => format!("=IF(rate>0,{from}{a},{n})"),
            38 => format!("={from}{a}*SUM(tot)"),
            39 => format!("=SUM(beside)+{from}{a}"),
            40 => "=SUM(shown)".to_string(),
            41 => "=SUM(moved)*rate".to_string(),
            42 => format!("=LET(x,block,SUMIF({from}{range},\">2\",x))"),
            _ => format!("=SUM(INDEX({from}{range},0))"),
        }
    }

    fn model(&mut self) -> UserModel<'static> {
        let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
        model.pause_evaluation();
        model.new_sheet().unwrap();
        model
            .new_defined_name("named", None, "Sheet1!$A$2")
            .unwrap();
        // Edited lines move, cut and lose the cells of these.
        for (name, cells) in [("block", "$B$3:$C$5"), ("below", "$A$4:$A$1048576")] {
            let formula = format!("Sheet1!{cells}");
            model.new_defined_name(name, None, &formula).unwrap();
        }
        for (name, formula) in [
            ("rate", "=0.5"),
            ("tot", "=SUM(Sheet1!$A$2:$A$6)*rate"),
            // The cell before the one that uses it.
            ("beside", "=Sheet1!XFD1*2"),
            ("shown", "=SUBTOTAL(109,Sheet1!$A$1:$B$9)"),
            ("moved", "=OFFSET(Sheet1!$A$3,1,0)"),
        ] {
            model.new_defined_name(name, None, formula).unwrap();
        }
        for _ in 0..35 {
            let (row, column) = (self.up_to(ROWS), self.up_to(READ_COLUMNS));
            let content = self.content();
            model.set_user_input(0, row, column, &content).unwrap();
        }
        // Each formula column reads the ones before it too.
        for column in READ_COLUMNS + 1..=READ_COLUMNS + 3 {
            let formula = self.formula("", column - 1);
            for row in 1..=ROWS {
                if row > 1 && self.chance(30) {
                    // Filled down, so many cells share a formula.
                    model.set_user_input(0, 1, column, &formula).unwrap();
                    model
                        .auto_fill_rows(
                            &Area {
                                sheet: 0,
                                row: 1,
                                column,
                                width: 1,
                                height: 1,
                            },
                            row,
                        )
                        .unwrap();
                    break;
                }
                let formula = self.formula("", column - 1);
                model.set_user_input(0, row, column, &formula).unwrap();
            }
        }
        for row in 1..=5 {
            let formula = self.formula("Sheet1!", READ_COLUMNS + 3);
            model.set_user_input(1, row, 1, &formula).unwrap();
        }
        if self.chance(5) {
            model.set_user_input(0, 1, 10, "=SEQUENCE(2)").unwrap();
        }
        // Stored as an array formula, though it gives one value.
        if self.chance(5) {
            model.set_user_input(0, 5, 10, "=SUM(ABS(A1:B9))").unwrap();
        }
        let rule = CfRuleInput::CellIs {
            operator: ValueOperator::GreaterThan,
            formula: "$A$3".to_string(),
            formula2: None,
            format: Dxf {
                fill: Some(Fill::default()),
                ..Dxf::default()
            },
            stop_if_true: false,
        };
        model.add_conditional_formatting(0, "B2:E8", rule).unwrap();
        model.resume_evaluation();
        model.evaluate();
        model
    }

    // Values and formulas entered together, as Replace All writes them.
    fn enter_batch(&mut self, model: &mut UserModel) -> Result<(), String> {
        let inputs: Vec<(i32, i32, String)> = (0..self.up_to(5))
            .map(|_| {
                let column = self.up_to(READ_COLUMNS + 3);
                let input = if column > READ_COLUMNS {
                    self.formula("", READ_COLUMNS)
                } else {
                    self.content()
                };
                (self.up_to(ROWS), column, input)
            })
            .collect();
        model.set_user_inputs(0, inputs).map(|_| ())
    }

    // A formula filled over enough cells to be kept once for all of them.
    fn fill(&mut self, model: &mut UserModel) -> Result<(), String> {
        let columns = READ_COLUMNS + self.up_to(3);
        let formula = self.formula("", columns);
        let (row, column) = (self.up_to(4), READ_COLUMNS + self.up_to(3));
        let (height, width) = (MIN_AREA_CELLS as i32 + self.up_to(6), self.up_to(2));
        let (source, first) = match self.up_to(4) {
            1 => ((row + height, column), row),
            _ => ((row, column), row + 1),
        };
        model.set_user_input(0, source.0, source.1, &formula)?;
        let target = Area {
            sheet: 0,
            row: first,
            column,
            width,
            height,
        };
        model.fill_formula(source, &target).map(|_| ())
    }

    fn edit_lines(&mut self, model: &mut UserModel) -> Result<(), String> {
        let sheet = if self.chance(85) { 0 } else { 1 };
        let (at, count) = (self.up_to(ROWS), self.up_to(3));
        match self.up_to(4) {
            1 => model.insert_rows(sheet, at, count),
            2 => model.delete_rows(sheet, at, count),
            3 => model.insert_columns(sheet, self.up_to(8), count),
            _ => model.delete_columns(sheet, self.up_to(8), 1),
        }
    }

    fn step(&mut self, model: &mut UserModel) -> Result<(), String> {
        match self.up_to(15) {
            1..=5 => self.edit_lines(model),
            13.. => self.fill(model),
            12 => self.enter_batch(model),
            6 => {
                let content = self.content();
                model.set_user_input(0, self.up_to(ROWS), self.up_to(READ_COLUMNS), &content)
            }
            7 => {
                let formula = self.formula("", READ_COLUMNS);
                let column = READ_COLUMNS + self.up_to(3);
                model.set_user_input(0, self.up_to(ROWS), column, &formula)
            }
            8 => {
                let row = self.up_to(ROWS);
                model.set_rows_hidden(0, row, row + 1, self.chance(60))
            }
            9 | 10 => model.undo(),
            _ => model.redo(),
        }
    }
}

fn assert_as_evaluated_in_full(model: &UserModel, context: &str) {
    let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    fresh.evaluate();
    let sheets = model.get_model().workbook.worksheets.iter();
    for (sheet, (kept, full)) in (0u32..).zip(sheets.zip(&fresh.get_model().workbook.worksheets)) {
        for (row, column, cell) in full.sheet_data.iter() {
            assert_eq!(
                kept.sheet_data.get(row, column),
                Some(cell),
                "{context}: sheet {sheet}, row {row}, column {column}, {:?}",
                fresh.get_cell_content(sheet, row, column)
            );
        }
        assert!(kept.sheet_data == full.sheet_data, "{context}");
        for row in 1..=ROWS + 4 {
            for column in 1..=READ_COLUMNS + 6 {
                let format = |model: &UserModel| {
                    let style = model
                        .get_model()
                        .get_extended_style_for_cell(sheet, row, column);
                    format!("{:?}", style.unwrap())
                };
                assert_eq!(
                    format(model),
                    format(&fresh),
                    "{context}: the format of sheet {sheet}, row {row}, column {column}"
                );
            }
        }
    }
}

#[test]
fn any_history_of_edits_leaves_what_a_full_evaluation_gives() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let (mut incremental, mut full, mut groups, mut taken_back) = (0, 0, 0, 0);
    for round in 0..500 {
        let mut model = random.model();
        for step in 0..12 {
            let before = model.get_model().full_evaluations();
            if random.chance(20) {
                // Evaluated once, with places written before and after the lines moved.
                model.begin_edit_group().unwrap();
                let evaluated_after = random.up_to(6);
                let mut evaluated = false;
                for edit in 1..=random.up_to(4) {
                    let done = match random.up_to(3) {
                        1 => random.edit_lines(&mut model),
                        2 => random.enter_batch(&mut model),
                        _ => {
                            let content = random.content();
                            model.set_user_input(0, random.up_to(ROWS), 1, &content)
                        }
                    };
                    let _refused = done;
                    if edit == evaluated_after {
                        model.evaluate();
                        evaluated = true;
                    }
                }
                if random.chance(35) {
                    model.abandon_edit_group().unwrap();
                    taken_back += i32::from(evaluated);
                } else {
                    model.end_edit_group().unwrap();
                }
                groups += 1;
            } else if random.step(&mut model).is_err() {
                continue;
            }
            if model.get_model().full_evaluations() == before {
                incremental += 1;
            } else {
                full += 1;
            }
            assert_as_evaluated_in_full(&model, &format!("round {round}, step {step}"));
            assert_eq!(
                model.get_model().missing_dependencies(),
                Some(Vec::new()),
                "round {round}, step {step}"
            );
        }
    }
    writeln!(
        std::io::stderr(),
        "{incremental} incremental, {full} full, {groups} groups, {taken_back} taken back after \
         an evaluation"
    )
    .unwrap();
    assert!(incremental > 2_000, "{incremental} incremental");
    assert!(groups > 500, "{groups} groups");
    assert!(taken_back > 100, "{taken_back} taken back");
}

// A formula for each function that is not evaluated again where the edit does not reach it.
const TEMPLATES: [&str; 72] = [
    "=ABS(A3)",
    "=CEILING(A3,2)",
    "=CONCATENATE(A3,B3)",
    "=DATE(2024,A3,1)",
    "=DATEVALUE(\"2024-01-02\")+A3",
    "=DAY(A3)",
    "=DAYS(A4,A3)",
    "=EDATE(A3,1)",
    "=EOMONTH(A3,1)",
    "=EXACT(A3,B3)",
    "=EXP(A3)",
    "=IF(FALSE(),1,A3)",
    "=FIND(\"B\",B3)",
    "=FLOOR(A3,2)",
    "=HOUR(A3+0.3)",
    "=IFERROR(A3,1)",
    "=IFNA(A3,1)",
    "=IFS(A3>100,1,TRUE,A4)",
    "=INT(A3)",
    "=ISBLANK(A3)",
    "=ISERR(A3)",
    "=ISERROR(A3)",
    "=ISNA(A3)",
    "=ISNUMBER(A3)",
    "=ISTEXT(B3)",
    "=LEFT(B3,1)",
    "=LEN(B3)",
    "=LN(A3)",
    "=LOG(A3,3)",
    "=LOG10(A3)",
    "=LOWER(B3)",
    "=MID(B3,1,2)",
    "=MINUTE(A3+0.37)",
    "=MOD(A3,2)",
    "=MONTH(A3)",
    "=N(A3)&T(B3)",
    "=NOT(A3)",
    "=PI()*A3",
    "=POWER(A3,2)",
    "=PROPER(B3)",
    "=QUOTIENT(A3,2)",
    "=REPLACE(B3,1,1,\"z\")",
    "=REPT(B3,2)",
    "=RIGHT(B3,1)",
    "=ROUND(A3/7,2)&ROUNDDOWN(A3/7,2)&ROUNDUP(A3/7,2)",
    "=SEARCH(\"B\",B3)",
    "=SECOND(A3+0.377)",
    "=SIGN(A3)",
    "=SQRT(A3)",
    "=SUBSTITUTE(B3,\"a\",\"q\")",
    "=SWITCH(A3,1,2,A4)",
    "=TEXT(A3,\"0.00\")",
    "=TIME(A3,2,3)",
    "=TRIM(B3)&TRUE()&TRUNC(A3/3,1)&UPPER(B3)&VALUE(\"3\")",
    "=WEEKDAY(A3)&WEEKNUM(A3)&YEAR(A3)",
    "=AND(A3:A5)&OR(A3:A5)",
    "=AVERAGE(A3:A5)",
    "=CONCAT(A3:B5)",
    "=COUNT(A3:B5)&COUNTA(A3:B5)&COUNTBLANK(A3:C5)",
    "=HLOOKUP(A3,A3:C5,2,FALSE)",
    "=INDEX(A3:B5,2,1)",
    "=LARGE(A3:A5,2)&SMALL(A3:A5,2)",
    "=LOOKUP(A3,A3:A5,B3:B5)",
    "=MATCH(A4,A3:A5,0)",
    "=MAX(A3:A5)&MIN(A3:A5)&MEDIAN(A3:A5)",
    "=PRODUCT(A3:A5)",
    "=SUM(A3:A5)",
    "=SUMPRODUCT(A3:A5,A3:A5)",
    "=TEXTJOIN(\"-\",TRUE,A3:B5)",
    "=VLOOKUP(A4,A3:B5,2,FALSE)",
    "=XLOOKUP(A4,A3:A5,B3:B5)",
    "=(A3+1)*-A4^2/50%&(A3>=A4)",
];

#[test]
fn a_formula_that_moves_whole_keeps_the_value_a_full_evaluation_gives() {
    let covered = TEMPLATES.join(" ");
    for function in Function::into_iter() {
        assert!(
            !is_known_to_ignore_position(&function)
                || covered.contains(&format!(
                    "{}(",
                    function.to_localized_name(get_default_language())
                )),
            "no formula calls {}",
            function.to_localized_name(get_default_language())
        );
    }
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.pause_evaluation();
    for row in 1..=9 {
        model
            .set_user_input(0, row, 1, &(row * 3).to_string())
            .unwrap();
        model
            .set_user_input(0, row, 2, &format!("aB{row}"))
            .unwrap();
    }
    for (column, template) in (4..).zip(TEMPLATES) {
        model.set_user_input(0, 3, column, template).unwrap();
    }
    model.resume_evaluation();
    model.evaluate();
    let edits: [fn(&mut UserModel) -> Result<(), String>; 8] = [
        |model| model.insert_rows(0, 1, 2),
        |model| model.insert_columns(0, 1, 1),
        |model| model.delete_rows(0, 1, 1),
        |model| model.insert_rows(0, 8, 1),
        |model| model.undo(),
        |model| model.delete_columns(0, 1, 1),
        |model| model.undo(),
        |model| model.redo(),
    ];
    for (index, edit) in edits.iter().enumerate() {
        let before = model.get_model().full_evaluations();
        edit(&mut model).unwrap();
        assert_eq!(model.get_model().full_evaluations(), before, "edit {index}");
        assert_as_evaluated_in_full(&model, &format!("edit {index}"));
    }
}

// The template reading other cells: rows further down by `down`, `$` at random and, half of the
// times, the other sheet.
fn varied(random: &mut Random, template: &str) -> String {
    let (down, other) = (random.up_to(6) - 1, random.chance(50));
    let letters: Vec<char> = template.chars().collect();
    let mut formula = String::new();
    let (mut quoted, mut dollars) = (false, [false; 2]);
    let mut index = 0;
    while index < letters.len() {
        let letter = letters[index];
        quoted ^= letter == '"';
        let row = letters.get(index + 1).and_then(|next| next.to_digit(10));
        let starts = index == 0 || !letters[index - 1].is_alphanumeric();
        match row {
            Some(row) if !quoted && starts && matches!(letter, 'A'..='C') => {
                // Both ends of a range alike, or its size would change as it is filled.
                if letters[index - 1] != ':' {
                    dollars = [random.chance(30), random.chance(30)];
                    if other {
                        formula.push_str("Sheet2!");
                    }
                }
                let [column, line] = dollars.map(|on| ["", "$"][usize::from(on)]);
                formula += &format!("{column}{letter}{line}{}", row as i32 + down);
                index += 2;
            }
            _ => {
                formula.push(letter);
                index += 1;
            }
        }
    }
    formula
}

// Each function of the list over numbers, texts, blanks, booleans and errors, whatever lines
// are edited around, across or inside what it reads. The ones that gave a value and not an
// error, which is always evaluated again, are counted for each formula.
#[test]
fn every_function_kept_gives_what_a_full_evaluation_gives() {
    let mut random = Random(0xD1B5_4A32_D192_ED03);
    let mut values = [0; TEMPLATES.len()];
    let mut incremental = 0;
    for round in 0..250 {
        let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
        model.pause_evaluation();
        model.new_sheet().unwrap();
        for sheet in 0..2 {
            for row in 1..=ROWS {
                for column in 1..=3 {
                    let content = match random.up_to(12) {
                        1 => random.content(),
                        2 => String::new(),
                        _ if column == 2 => format!("aB{}", random.up_to(30)),
                        _ => random.up_to(30).to_string(),
                    };
                    model.set_user_input(sheet, row, column, &content).unwrap();
                }
            }
        }
        for (index, template) in (0..).zip(TEMPLATES) {
            let formula = varied(&mut random, template);
            let (row, column) = (random.up_to(ROWS), 5 + index);
            model.set_user_input(0, row, column, &formula).unwrap();
        }
        model.resume_evaluation();
        model.evaluate();
        for column in 0..TEMPLATES.len() as i32 {
            let cells = &model.get_model().workbook.worksheets[0].sheet_data;
            values[column as usize] += (1..=ROWS)
                .filter_map(|row| cells.get(row, 5 + column))
                .filter(|cell| !matches!(cell.formula_value(), None | Some(FormulaValue::Error(_))))
                .count();
        }
        for step in 0..6 {
            let before = model.get_model().full_evaluations();
            let sheet = random.up_to(2) as u32 - 1;
            let (at, count) = (random.up_to(ROWS + 2), random.up_to(3));
            let done = match random.up_to(6) {
                1 | 2 => model.insert_rows(sheet, at, count),
                3 => model.delete_rows(sheet, at, count),
                4 => model.insert_columns(sheet, random.up_to(6), count),
                5 => model.delete_columns(sheet, random.up_to(4), 1),
                _ => model.undo(),
            };
            done.unwrap();
            incremental += u64::from(model.get_model().full_evaluations() == before);
            assert_as_evaluated_in_full(&model, &format!("round {round}, step {step}"));
        }
    }
    let (fewest, template) = values.iter().zip(TEMPLATES).min().unwrap();
    writeln!(
        std::io::stderr(),
        "{incremental} incremental; {template} gave the fewest values, {fewest}"
    )
    .unwrap();
    assert!(incremental > 1_000, "{incremental} incremental");
    assert!(*fewest > 50, "{template} gave {fewest} values");
}

// Every formula of a column stays where it was read from, so none is evaluated again: a value
// planted in one is still there after the edit, and gone after a full evaluation.
#[test]
fn a_formula_the_edit_does_not_reach_is_not_evaluated() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    for row in 1..=5 {
        model.set_user_input(0, row, 1, "7").unwrap();
        model
            .set_user_input(0, row, 2, &format!("=A{row}*2"))
            .unwrap();
    }
    let planted = FormulaValue::Number(99.0);
    let cells = &mut model.model.workbook.worksheets[0].sheet_data;
    *cells.get_mut(4, 2).unwrap().formula_value_mut().unwrap() = planted;
    model.insert_rows(0, 2, 1).unwrap();
    assert_eq!(
        model.get_model().last_recalculation(),
        Recalculation::Incremental
    );
    assert_eq!(model.get_formatted_cell_value(0, 5, 2).unwrap(), "99");
    assert_eq!(model.get_formatted_cell_value(0, 6, 2).unwrap(), "14");
    // The formula still follows the cell it reads.
    model.set_user_input(0, 5, 1, "8").unwrap();
    assert_eq!(
        model.get_model().last_recalculation(),
        Recalculation::Incremental
    );
    assert_eq!(model.get_formatted_cell_value(0, 5, 2).unwrap(), "16");
}
