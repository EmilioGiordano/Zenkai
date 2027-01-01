// Spec: editing recalculates only what an edit affects, with the same results as
// evaluating the whole workbook. Drives the engine through the calls `Workbook` makes and
// compares every cell against a fresh model evaluated from scratch after each step.
#![allow(clippy::unwrap_used)]

use std::io::Write;

use ironcalc::base::cell::CellValue;
use ironcalc::base::cf_types::{
    CfRuleInput, Cfvo, CfvoFormulaType, ColorScaleThreshold, TextOperator, ValueOperator,
};
use ironcalc::base::expressions::types::Area;
use ironcalc::base::types::{
    AutoFilter, Color, DateSystem, DefinedName, Dxf, Fill, FilterColumn, FilterCriteria,
    FormulaValue,
};
use ironcalc::base::{ClipboardData, Model, Recalculation, UserModel};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

const SHEETS: u32 = 2;
const ROWS: i32 = 6;
const COLUMNS: i32 = 4;
// Inserted lines push contents away, so the comparison looks past the edited grid.
const COMPARED_ROWS: i32 = ROWS + 4;
const COMPARED_COLUMNS: i32 = COLUMNS + 4;
const RULE_KINDS: u8 = 23;

#[derive(Clone, Debug)]
enum Op {
    Set(u32, i32, i32, String),
    // Inputs over scattered cells of a sheet as one step, as Replace All writes them.
    SetScattered(u32, Vec<(i32, i32, String)>),
    Paste(u32, i32, i32, Vec<Vec<String>>),
    Clear(u32, i32, i32, i32, i32),
    CopyPaste {
        from: (u32, i32, i32, i32, i32),
        to: (u32, i32, i32),
        cut: bool,
    },
    InsertRow(u32, i32),
    DeleteRow(u32, i32),
    InsertColumn(u32, i32),
    // Deleting the filter's column drops its criteria and shows the rows they hid.
    DeleteColumn(u32, i32),
    HideRow(u32, i32, bool),
    // A run of rows hidden or shown as one diff, as the Hide and Unhide commands do.
    HideRows(u32, i32, i32, bool),
    // Any set of rows hidden or shown as one diff, as a filter does.
    HideScattered(u32, Vec<(i32, bool)>),
    // A filter whose header is the given row over the rest of the grid, hiding the data
    // rows flagged; SUBTOTAL leaves filtered rows out even with 1 to 11.
    Filter(u32, i32, Vec<bool>),
    Unfilter(u32),
    DefineName(String),
    // A name that holds a constant or a formula, which cells and the formula of another read.
    DefineFormula(&'static str, String),
    AddRule(u32, u8),
    // Sets the range of the sheet's first rule, as clearing the rules of a selection does.
    TrimRule(u32, u8),
    RemoveDuplicates {
        area: (u32, i32, i32, i32, i32),
        key: i32,
        header_rows: i32,
    },
    // The rows of the area ordered by `keys`, ties keeping their order, the rows flagged in
    // `stay` left where they are, as a sort over a filter moves its rows.
    ReorderRows {
        area: (u32, i32, i32, i32, i32),
        keys: Vec<u8>,
        stay: Vec<bool>,
    },
    // Pastes in one edit group, evaluated once when it ends, as Text to Columns writes.
    GroupedPastes(Vec<(u32, i32, i32, Vec<Vec<String>>)>),
    // The formula of a cell shared over an area, as Ctrl+D (with the cell's format) and the
    // fill handle do.
    Fill {
        from: (u32, i32, i32),
        area: (i32, i32, i32, i32),
        with_style: bool,
    },
    AddSheet,
    RenameSheet(u32, &'static str),
    MoveSheet(u32, u32),
    Undo,
    Redo,
}

fn column_name(column: i32) -> char {
    char::from(b'A' + u8::try_from(column - 1).unwrap())
}

fn cell() -> impl Strategy<Value = String> {
    (0..SHEETS, 1..=ROWS, 1..=COLUMNS, 0..4u8).prop_map(|(sheet, row, column, anchoring)| {
        let prefix = if sheet == 0 { "" } else { "Sheet2!" };
        let dollar_column = if anchoring & 1 == 1 { "$" } else { "" };
        let dollar_row = if anchoring & 2 == 2 { "$" } else { "" };
        format!(
            "{prefix}{dollar_column}{}{dollar_row}{row}",
            column_name(column)
        )
    })
}

fn range() -> impl Strategy<Value = String> {
    (0..SHEETS, 1..=ROWS, 1..=COLUMNS, 1..=ROWS, 1..=COLUMNS).prop_map(
        |(sheet, row1, column1, row2, column2)| {
            let prefix = if sheet == 0 { "" } else { "Sheet2!" };
            format!(
                "{prefix}{}{}:{}{}",
                column_name(column1.min(column2)),
                row1.min(row2),
                column_name(column1.max(column2)),
                row1.max(row2)
            )
        },
    )
}

// Volatile functions take part, but in a way that keeps the result deterministic.
fn formula() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => (cell(), cell()).prop_map(|(a, b)| format!("={a}+{b}")),
        3 => (cell(), cell()).prop_map(|(a, b)| format!("={a}*2-{b}")),
        3 => range().prop_map(|r| format!("=SUM({r})")),
        3 => (range(), range()).prop_map(|(a, b)| format!("=SUMIF({a},\">2\",{b})")),
        3 => range().prop_map(|r| format!("=COUNTIF({r},\"<5\")")),
        3 => (cell(), range()).prop_map(|(a, r)| format!("=VLOOKUP({a},{r},2,FALSE)")),
        3 => (cell(), cell(), cell()).prop_map(|(a, b, c)| format!("=IF({a}>3,{b},{c}*2)")),
        3 => cell().prop_map(|a| format!("=IF(RAND()<2,{a},0)")),
        3 => cell().prop_map(|a| format!("=TODAY()-TODAY()+NOW()-NOW()+{a}")),
        3 => cell().prop_map(|a| format!("=INDIRECT(\"B2\")+{a}")),
        3 => cell().prop_map(|a| format!("=OFFSET({a},1,0)")),
        2 => (cell(), cell(), range())
            .prop_map(|(a, b, r)| format!("=({a}*2)+SUM(({r}),({b}))")),
        1 => Just("=SEQUENCE(2)".to_string()),
        // Spills across columns, past the area of a row reorder that moves it.
        1 => Just("=SEQUENCE(1,2)".to_string()),
        1 => cell().prop_map(|a| format!("=SEQUENCE(MAX(1,MIN(3,{a})))")),
        2 => range().prop_map(|r| format!("=SUBTOTAL(109,{r})")),
        2 => range().prop_map(|r| format!("=SUBTOTAL(9,{r})")),
        1 => range().prop_map(|r| format!("=SUBTOTAL(103,{r})")),
        1 => (range(), cell()).prop_map(|(r, a)| format!("=1+SUBTOTAL(109,{r})*{a}")),
        // Over both sheets at once, hiding rows on either changes it.
        1 => (range(), range()).prop_map(|(a, b)| format!("=SUBTOTAL(109,{a},{b})")),
        2 => Just("=SUM(total)*2".to_string()),
        2 => prop::sample::select(vec![
            "=computed",
            "=SUM(computed)*2",
            "=computed+A1",
            "=outer&\"\"",
            "=COUNTIF(A1:D6,computed)",
            "=COUNTIFS(total,\">0\",computed,\"<5\")",
            "=LET(x,total,SUMIF(A1:B6,\">0\",x))",
            "=B2*rate",
            "=SUM(near)-SUM(computed)*rate",
            "=IF(rate<1,SUM(total),near)",
        ])
        .prop_map(str::to_string),
        1 => Just("=SUM(A1:T3)".to_string()),
        1 => Just("=SUM(Sheet2!B:B)".to_string()),
        1 => Just("=SUMIF($A$1:$D$300,\">2\",$B$1:$E$300)".to_string()),
        1 => Just("=COUNTIF(Sheet2!$A$1:$D$300,\"<5\")".to_string()),
        2 => range().prop_map(|r| format!("=CONCAT({r})")),
        2 => range().prop_map(|r| format!("=TEXTJOIN(\",\",FALSE,{r})")),
        1 => Just("=TEXTJOIN(\"-\",TRUE,Sheet2!A:D)".to_string()),
        4 => criteria_total(),
        2 => exact_lookup(),
        2 => date_formula(),
        2 => one_cell_reference(),
        2 => array_dimensions(),
        2 => rounded(),
        2 => array_argument(),
        2 => range_operands(),
        3 => one_value_functions(),
        3 => one_value_arguments(),
        3 => several_positions(),
        3 => criteria_arrays(),
        3 => criteria_over_one_cell(),
        3 => lookups_and_choices(),
    ]
}

// One answer per criterion of a range or an array, over areas small and large enough to keep
// their totals.
fn criteria_arrays() -> impl Strategy<Value = String> {
    prop_oneof![
        (range(), range()).prop_map(|(a, b)| format!("=SUM(COUNTIF({a},{b}))")),
        range().prop_map(|r| format!("=SUM(COUNTIF($A$1:$A$1100,{r}))")),
        range()
            .prop_map(|r| format!("=SUM(COUNTIFS($A$1:$A$1100,{r},$B$1:$B$1100,{{\"<3\",\"\"}}))")),
        range().prop_map(|r| format!("=SUM(IFERROR(SUMIFS($B$1:$B$1100,$A$1:$A$1100,{r}),0))")),
        Just("=SUM(SUMIF($A$1:$A$1100,{\">2\",\"a*\"},$C$1:$C$1100))".to_string()),
        range().prop_map(|r| format!("=SUM(IFERROR(AVERAGEIF($A$1:$A$1100,{r},$D$1:$D$1100),0))")),
        range().prop_map(|r| format!(
            "=SUM(IFERROR(MAXIFS($B$1:$B$6,$A$1:$A$6,{r})-MINIFS($B$1:$B$6,$A$1:$A$6,{r}),0))"
        )),
    ]
}

// One answer per value to look for or to choose by, and aggregates over computed arrays.
fn lookups_and_choices() -> impl Strategy<Value = String> {
    prop_oneof![
        range().prop_map(|r| format!("=SUM(IFERROR(MATCH({r},$A$1:$A$1100,0),0))")),
        range().prop_map(|r| format!("=SUM(IFERROR(VLOOKUP({r},$A$1:$D$1100,2,FALSE),0))")),
        range().prop_map(|r| format!(
            "=CONCAT(IFERROR(XLOOKUP({r},$A$1:$A$6,$D$1:$D$6,\"-\"),\"!\"))"
        )),
        range().prop_map(|r| format!("=SUM(IFERROR(LARGE($B$1:$B$6,{r}),0))")),
        range().prop_map(|r| format!("=SUM(IFERROR(SMALL({r},ROW({r})),0))+SUM(COLUMN({r}))")),
        range().prop_map(|r| format!("=CONCAT(IFERROR(SWITCH({r},1,\"a\",2,{r},\"z\"),\"!\"))")),
        range().prop_map(|r| format!("=SUM(IFERROR(IFS({r}>2,{r},{r}<1,1,TRUE,0),0))")),
        range().prop_map(|r| format!("=PRODUCT(IFERROR({r}*1,1))+NPV(1,IFERROR({r}*1,0))")),
        range().prop_map(|r| format!("=TEXTJOIN({{\",\",\"-\"}},TRUE,IFERROR({r},\"!\"))")),
        range()
            .prop_map(|r| format!("=IFERROR(AVERAGE(IF({r}>1,{r})),0)+IFERROR(AVERAGEA({r}&1),0)")),
    ]
}

// Functions of one value over every cell of a range, or over an array computed from it.
fn one_value_functions() -> impl Strategy<Value = String> {
    prop_oneof![
        range().prop_map(|r| format!("=SUMPRODUCT(--ISNUMBER(SEARCH(\"a\",{r})))")),
        range().prop_map(|r| format!("=SUMPRODUCT(--ISBLANK({r}))+SUMPRODUCT(--ISERROR({r}))")),
        range().prop_map(|r| format!("=SUM(LEN(IFERROR({r},\"\")))")),
        range().prop_map(|r| format!("=SUM(--NOT(ISTEXT({r})))")),
        range().prop_map(|r| format!("=SUM(IFERROR(VALUE({r}),0))+N({r})")),
        (range(), cell()).prop_map(|(r, a)| format!("=SUMPRODUCT(--ISNUMBER(FIND({a},{r})))")),
        range().prop_map(|r| format!("=SUM(IFERROR(--ISODD(+{r}),0),N(+{r}))")),
        range().prop_map(|r| format!("=SUM(IFERROR(LEN(IFS(TRUE,{r})),0))")),
        range().prop_map(|r| format!("=CONCAT(IFERROR(T({r}),\"!\"),TYPE({r}*1))")),
    ]
}

// Arguments of one value that get a range or an array, among others that are read whole.
fn one_value_arguments() -> impl Strategy<Value = String> {
    prop_oneof![
        range().prop_map(|r| format!("=SUMPRODUCT((MOD(ROW({r}),2)=0)*(LEN({r})>0))")),
        range().prop_map(|r| format!("=SUM(IFERROR(HOUR(ABS({r})/24),1))")),
        (cell(), range())
            .prop_map(|(a, r)| format!("=IFERROR(ROUND(VLOOKUP({a},{r},1,FALSE)/3,1),-1)")),
        (range(), cell()).prop_map(|(r, a)| format!(
            "=IFERROR(SUM(SUBTOTAL(109,{r},OFFSET({a},{{0;1}},0))),-1)"
        )),
        (range(), cell()).prop_map(|(r, a)| format!("=SUM(IFERROR(ROUND({r}*1.115,{a}),0))")),
        (range(), cell())
            .prop_map(|(r, a)| format!("=CONCAT(IFERROR(CONCATENATE({r},{a}),\"!\"))")),
        range().prop_map(|r| format!("=SUM(IFERROR(RANK({r},$B$1:$B$6),0))")),
        range().prop_map(|r| format!(
            "=SUM(IFERROR(MROUND(+{r},2),0))+SUM(IFERROR(QUOTIENT({r},2),7))"
        )),
        range().prop_map(|r| format!("=CONCAT(IFERROR(REPT(\"a\",{r}),\"!\"))")),
        (cell(), cell()).prop_map(|(a, b)| format!("=IFERROR(MOD(ABS({a}),ABS({b})+1),9)")),
        // Spills, so what it fills moves and hides with the rest.
        cell().prop_map(|a| format!("=IFERROR(POWER({a},{{1;2}}),0)")),
    ]
}

// One cell as a range, and a range to add that is read past what the formula names.
fn criteria_over_one_cell() -> impl Strategy<Value = String> {
    prop_oneof![
        (cell(), cell()).prop_map(|(a, b)| format!("=COUNTIF({a},\">2\")+COUNTIF({b},{a})")),
        (cell(), cell()).prop_map(|(a, b)| format!("=SUMIF({a},\">2\",{b})")),
        (range(), cell()).prop_map(|(r, a)| format!("=SUMIF({r},\"<5\",{a})")),
        (cell(), range()).prop_map(|(a, r)| format!("=SUMIF({a},\"<5\",{r})")),
        (cell(), cell()).prop_map(|(a, b)| format!("=SUMIFS({b},{a},\">1\")+MAXIFS({b},{a},1)")),
        (range(), cell()).prop_map(|(r, a)| format!(
            "=IFERROR(AVERAGEIF({r},\">1\",INDEX($A$1:$D$6,MAX(1,MIN(6,{a})),2)),0)"
        )),
        range().prop_map(|r| format!("=COUNTIF(INDEX({r},1,1),\">2\")")),
        range().prop_map(|r| format!("=SUMIF({r},\">2\",OFFSET($B$1,1,0))")),
        (range(), cell()).prop_map(|(r, a)| format!("=LET(r,{r},SUMIF(r,\">2\",{a}))")),
        (range(), cell())
            .prop_map(|(r, a)| format!("=IFERROR(LAMBDA(r,AVERAGEIF(r,\">1\",{a}))({r}),0)")),
        (range(), range()).prop_map(|(r, s)| format!("=LET(s,{s},SUMIF({r},\"<5\",INDEX(s,1,1)))")),
        (cell(), cell()).prop_map(|(a, b)| format!("=IFERROR(SUMIF({a}#,\">0\",{b}),0)")),
        (range(), cell()).prop_map(|(r, a)| format!(
            "=LET(r,$A$1,s,{r},SUM(LET(r,s,SUMIF(r,{{\">2\",\"<1\"}},{a}))))"
        )),
        (cell(), cell()).prop_map(|(a, b)| format!("=IFERROR(LET(r,{a}#,SUMIF(r,\">0\",{b})),0)")),
        (range(), cell(), cell())
            .prop_map(|(r, a, b)| format!("=SUMIF({r},\">1\",IF({a}>2,{a},{b}))")),
        (cell(), cell()).prop_map(|(a, b)| format!("=LET(c,{a},COUNTIF(c,{b}))")),
    ]
}

// One value or one area for each position.
fn several_positions() -> impl Strategy<Value = String> {
    prop_oneof![
        range().prop_map(|r| format!("=SUM(IFERROR(INDEX($B$1:$B$6,{r}),0))")),
        cell().prop_map(|a| format!("=SUM(INDEX($A$1:$D$6,{{1;3}},{{2,4}}))+{a}")),
        range()
            .prop_map(|r| format!("=SUMPRODUCT(SUBTOTAL(109,OFFSET($B$1,ROW({r}),0)),ROW({r}))")),
        cell().prop_map(|a| format!("=SUM(SUMIF(OFFSET({a},{{0;1}},0,2),\">2\"))")),
        range().prop_map(|r| format!("=SUM(COUNTIF(OFFSET($A$1:$A$6,0,{{0,1}}),{r}))")),
        range()
            .prop_map(|r| format!("=MAX(OFFSET($C$1,ROW({r}),0))+SUM(N(OFFSET($A$1,ROW({r}),0)))")),
        range().prop_map(|r| format!("=COUNT(INDIRECT(\"B\"&ROW({r})))")),
        range().prop_map(|r| format!("=SUM(OFFSET($A$1,ROW({r}),0,2,2))")),
        (cell(), range()).prop_map(|(a, r)| format!("=SUM(IF({a}>2,OFFSET($A$1,ROW({r}),0),{r}))")),
        range().prop_map(|r| format!("=COUNTA(CHOOSE(1,OFFSET($A$1,ROW({r}),0)))")),
        cell().prop_map(|a| format!("=SUM(OFFSET({a},{{1}},0,2))+COUNT(OFFSET({a},{{0,1}},0))")),
        range().prop_map(|r| format!("=SUM(COUNTBLANK(OFFSET($A$1,ROW({r}),0,2,2)))")),
        range().prop_map(|r| format!("=SUM(INDEX($A$1:$D$6,{{1;3}},0))+COUNTA({r})")),
    ]
}

// Ranges that end where INDEX or a name points, and signs over whole ranges.
fn range_operands() -> impl Strategy<Value = String> {
    prop_oneof![
        (cell(), cell()).prop_map(|(a, b)| {
            let sheet = a.split_inclusive('!').next().filter(|sheet| *sheet != a);
            let sheet = sheet.unwrap_or_default();
            format!("=SUM({a}:INDEX({sheet}$A$1:$D$6,MAX(1,MIN(6,{b})),2))")
        }),
        range().prop_map(|r| format!("=SUM(-{r})")),
        range().prop_map(|r| format!("=SUM({r}%)")),
        range().prop_map(|r| format!("=SUMPRODUCT(--({r}>2))")),
        range().prop_map(|r| format!("=COUNT({r}*1)")),
        cell().prop_map(|a| format!("=--{a}")),
        range().prop_map(|r| format!("=ROWS(-{r})+COLUMNS(INDEX({r},1,1))+ROWS(total)")),
    ]
}

// Arguments evaluated as arrays, over every cell of a range or the one `@` picks.
fn array_argument() -> impl Strategy<Value = String> {
    prop_oneof![
        range().prop_map(|r| format!("=SUMPRODUCT(ABS({r}))")),
        range().prop_map(|r| format!("=SUMPRODUCT(ABS(@{r}))")),
        range().prop_map(|r| format!("=MAX(INDEX(ABS({r}),0))")),
        range().prop_map(|r| format!("=SUMPRODUCT(IF({r}>2,ABS({r}),0))")),
        // Stored as dynamic arrays, though they give one value.
        range().prop_map(|r| format!("=SUM(ABS({r}))")),
        range().prop_map(|r| format!("=SUM({r}*2)")),
        (range(), cell()).prop_map(|(r, a)| format!("=MAX(ABS({r}))+{a}")),
    ]
}

// Reference and information functions that read one cell, stored as plain formulas.
fn one_cell_reference() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("=INDIRECT(\"C3\")".to_string()),
        cell().prop_map(|a| format!("=CHOOSE(2,{a},INDIRECT(\"B2\"))")),
        cell().prop_map(|a| format!("=CELL(\"contents\",{a})")),
        range().prop_map(|r| format!("=INDEX({r},1,1)")),
        cell().prop_map(|a| format!("=INDEX($A$1:$A$6,MATCH({a},$B$1:$B$6,0))")),
    ]
}

// ROWS and COLUMNS of an array, which depends on the cells it is computed from.
fn array_dimensions() -> impl Strategy<Value = String> {
    prop_oneof![
        range().prop_map(|r| format!("=ROWS(UNIQUE({r}))")),
        range().prop_map(|r| format!("=COLUMNS(TRANSPOSE({r}))+ROWS({r}*2)")),
        cell().prop_map(|a| format!("=ROWS(SEQUENCE(MAX(1,MIN(3,{a}))))")),
    ]
}

fn rounded() -> impl Strategy<Value = String> {
    prop_oneof![
        (cell(), cell()).prop_map(|(a, b)| format!("=ROUND({a}*1.005,{b})")),
        cell().prop_map(|a| format!("=ROUNDUP({a}/8,2)-TRUNC({a}/8,1)")),
        cell().prop_map(|a| format!("=INT({a}*1.15)+MROUND({a}*1.15,0.1)")),
        cell().prop_map(|a| format!("=FIXED({a}*1.15,1)")),
    ]
}

// Date functions and date criteria, which read serials in the workbook's date system.
fn date_formula() -> impl Strategy<Value = String> {
    prop_oneof![
        cell().prop_map(|a| format!("=YEAR({a})+DAY(DATE(1904,1,{a}))")),
        cell().prop_map(|a| format!("=TEXT({a},\"yyyy-mm-dd\")")),
        range().prop_map(|r| format!("=COUNTIF({r},\">1/3/1904\")")),
        cell().prop_map(|a| format!("=EDATE({a},1)-WORKDAY({a},2)")),
        cell().prop_map(|a| format!("=DATEDIF({a},45352,\"md\")")),
    ]
}

// Exact lookups over fixed vectors, so later formulas search a vector earlier ones did.
fn exact_lookup() -> impl Strategy<Value = String> {
    prop_oneof![
        2 => cell().prop_map(|a| format!("=VLOOKUP({a},$A$1:$C$6,3,FALSE)")),
        2 => cell().prop_map(|a| format!("=MATCH({a},Sheet2!$B$1:$B$6,0)")),
        2 => cell().prop_map(|a| format!("=XLOOKUP({a},$A$1:$A$6,$D$1:$D$6,\"none\",0,-1)")),
        2 => cell().prop_map(|a| format!("=XLOOKUP({a},$A$1:$A$6,$C$1:$D$6,\"none\")")),
        1 => cell().prop_map(|a| {
            format!("=XLOOKUP({a},Sheet2!$A$1:$D$1,Sheet2!$A$2:$D$3,\"none\",0,-1)")
        }),
        1 => cell().prop_map(|a| format!("=HLOOKUP({a},Sheet2!$A$1:$D$2,2,FALSE)")),
    ]
}

// SUMIF and COUNTIF over areas large enough to keep their totals, reading the edited grid.
// Several read the same area with equality criteria, so later ones go through its index.
fn criteria_total() -> impl Strategy<Value = String> {
    prop_oneof![
        2 => cell().prop_map(|a| format!("=SUMIF($A$1:$A$1100,{a},$B$1:$B$1100)")),
        2 => Just("=SUMIF($A$1:$A$1100,\">2\",$C$1:$C$1100)".to_string()),
        2 => Just("=SUMIF(Sheet2!$A$1:$B$600,\"<1\",Sheet2!$C$1:$D$600)".to_string()),
        2 => Just(
            "=SUMIFS($B$1:$B$1100,$A$1:$A$1100,\"<>\",$C$1:$C$1100,\"<5\")".to_string()
        ),
        2 => cell().prop_map(|a| format!("=COUNTIF(Sheet2!$B$1:$B$1100,{a})")),
        2 => Just("=COUNTIFS($A$1:$A$1100,\"a*\",$B$1:$B$1100,\"\")".to_string()),
        2 => cell().prop_map(|a| format!("=IF({a}>0,SUMIF($A$1:$A$1100,\"<3\",$D$1:$D$1100),0)")),
        2 => cell().prop_map(|a| format!("=IF({a}<0,COUNTIF($C$1:$C$1100,\">=1\"),-1)")),
        2 => cell().prop_map(|a| format!("=SUMIFS($B$1:$B$1100,$A$1:$A$1100,{a})")),
        2 => cell().prop_map(|a| {
            format!("=COUNTIFS($A$1:$A$1100,{a},$C$1:$C$1100,\">0\")")
        }),
        2 => cell().prop_map(|a| format!("=AVERAGEIFS($C$1:$C$1100,$A$1:$A$1100,{a})")),
        2 => Just("=COUNTIFS($A$1:$A$1100,\"b\",$B$1:$B$1100,\"<3\")".to_string()),
        1 => Just("=SUMIF($A$1:$A$1100,\">0\",$B$1:$B$1200)".to_string()),
        1 => Just("=SUMIF($A$1:$A$1100,\">1/3/1904\",$C$1:$C$1100)".to_string()),
        1 => Just("=SUMIF(A:A,\"<3\",B:B)+COUNTIF(B:B,\"<>\")".to_string()),
    ]
}

// Aggregates over ranges long enough to keep what they read, several from the same first cell
// so one continues where another ended.
fn long_aggregate() -> impl Strategy<Value = String> {
    let function = prop::sample::select(vec!["SUM", "AVERAGE", "MIN", "MAX", "COUNT", "COUNTA"]);
    let range = prop::sample::select(vec![
        "$A$1:$A$1100",
        "$A$1:$A$1200",
        "$A$1:$B$600",
        "Sheet2!$B$1:$B$1100",
        "$C$1:$C$1050,$C$1:$C$1100",
    ]);
    prop_oneof![
        6 => (function, range).prop_map(|(f, r)| format!("={f}({r})")),
        2 => cell().prop_map(|a| format!("={a}/SUM($A$1:$A$1100)")),
        1 => Just("=SUM(A:A)-SUM(Sheet2!A:B)".to_string()),
    ]
}

// Decimals whose sums round differently in different orders, so a total updated by delta
// that drifted from a full read would show.
fn decimal() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("0.1".to_string()),
        Just("0.2".to_string()),
        Just("-0.3".to_string()),
        Just("679.8711".to_string()),
        Just("1000000000000000.3".to_string()),
        Just("-1000000000000000".to_string()),
        Just("=1/0".to_string()),
    ]
}

fn input() -> impl Strategy<Value = String> {
    prop_oneof![
        5 => (-9i32..10).prop_map(|n| n.to_string()),
        3 => decimal(),
        1 => "[a-c]{1,2}",
        1 => Just(String::new()),
        1 => Just("1/5/1904".to_string()),
        4 => formula(),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let row = 1..=ROWS;
    let column = 1..=COLUMNS;
    prop_oneof![
        10 => (0..SHEETS, row.clone(), column.clone(), input())
            .prop_map(|(s, r, c, v)| Op::Set(s, r, c, v)),
        3 => (
            0..SHEETS,
            prop::collection::vec((row.clone(), column.clone(), input()), 1..8)
        )
            .prop_map(|(s, inputs)| Op::SetScattered(s, inputs)),
        // Beside the grid, so the totals do not read their own cell.
        4 => (0..SHEETS, row.clone(), criteria_total())
            .prop_map(|(s, r, v)| Op::Set(s, r, COLUMNS + 1, v)),
        4 => (0..SHEETS, row.clone(), long_aggregate())
            .prop_map(|(s, r, v)| Op::Set(s, r, COLUMNS + 1, v)),
        2 => (
            0..SHEETS,
            row.clone(),
            column.clone(),
            (1..3usize, 1..3usize).prop_flat_map(|(height, width)| {
                prop::collection::vec(prop::collection::vec(input(), width), height)
            })
        )
            .prop_map(|(s, r, c, rows)| Op::Paste(s, r, c, rows)),
        1 => prop::collection::vec(
            (
                0..SHEETS,
                row.clone(),
                column.clone(),
                (1..3usize, 1..3usize).prop_flat_map(|(height, width)| {
                    prop::collection::vec(prop::collection::vec(input(), width), height)
                })
            ),
            1..4
        )
        .prop_map(Op::GroupedPastes),
        2 => (0..SHEETS, row.clone(), column.clone(), 0..3i32, 0..3i32)
            .prop_map(|(s, r, c, h, w)| Op::Clear(s, r, c, h + 1, w + 1)),
        1 => (
            (0..SHEETS, row.clone(), column.clone(), 1..3i32, 1..3i32),
            (0..SHEETS, row.clone(), column.clone()),
            any::<bool>()
        )
            .prop_map(|(from, to, cut)| Op::CopyPaste { from, to, cut }),
        1 => (0..SHEETS, row.clone()).prop_map(|(s, r)| Op::InsertRow(s, r)),
        1 => (0..SHEETS, 1..=COLUMNS).prop_map(|(s, c)| Op::InsertColumn(s, c)),
        1 => (0..SHEETS, row.clone()).prop_map(|(s, r)| Op::DeleteRow(s, r)),
        1 => (0..SHEETS, column.clone()).prop_map(|(s, c)| Op::DeleteColumn(s, c)),
        1 => (0..SHEETS, row.clone(), any::<bool>())
            .prop_map(|(s, r, hidden)| Op::HideRow(s, r, hidden)),
        1 => (0..SHEETS, row, 0..3i32, any::<bool>())
            .prop_map(|(s, r, more, hidden)| Op::HideRows(s, r, r + more, hidden)),
        1 => (0..SHEETS, prop::collection::vec((1..=ROWS, any::<bool>()), 1..5))
            .prop_map(|(s, rows)| Op::HideScattered(s, rows)),
        1 => (0..SHEETS, 1..ROWS, prop::collection::vec(any::<bool>(), ROWS as usize))
            .prop_map(|(s, header, hides)| Op::Filter(s, header, hides)),
        1 => (0..SHEETS).prop_map(Op::Unfilter),
        1 => range().prop_map(Op::DefineName),
        2 => name_formula().prop_map(|formula| Op::DefineFormula("computed", formula)),
        1 => prop::sample::select(vec!["=0.5", "=2", "=Sheet1!$D$5"])
            .prop_map(|formula| Op::DefineFormula("rate", formula.to_string())),
        1 => prop::sample::select(vec!["=Sheet1!XFD1+1", "=Sheet2!A2", "=Sheet1!B1048575*rate"])
            .prop_map(|formula| Op::DefineFormula("near", formula.to_string())),
        1 => Just(Op::DefineFormula("outer", "=SUM(computed,total)+1".to_string())),
        2 => (0..SHEETS, 0..RULE_KINDS).prop_map(|(s, kind)| Op::AddRule(s, kind)),
        1 => (0..SHEETS, 0..RULE_KINDS).prop_map(|(s, kind)| Op::TrimRule(s, kind)),
        // Inside the grid, so a removal never takes away the totals beside it.
        1 => (
            (0..SHEETS, 1..=ROWS, 1..=COLUMNS, 1..=ROWS)
                .prop_flat_map(|(s, r, c, h)| (Just((s, r, c, h)), 1..=COLUMNS + 1 - c)),
            0..COLUMNS,
            0..2i32
        )
            .prop_map(|(((s, r, c, h), w), key, header_rows)| Op::RemoveDuplicates {
                area: (s, r, c, h, w),
                key,
                header_rows,
            }),
        2 => (
            (0..SHEETS, 1..=ROWS, 1..=COLUMNS, 1..=ROWS)
                .prop_flat_map(|(s, r, c, h)| (Just((s, r, c, h)), 1..=COLUMNS + 1 - c)),
            prop::collection::vec(0..4u8, ROWS as usize),
            prop::collection::vec(prop::bool::weighted(0.2), ROWS as usize)
        )
            .prop_map(|(((s, r, c, h), w), keys, stay)| Op::ReorderRows {
                area: (s, r, c, h, w),
                keys,
                stay,
            }),
        5 => (
            (0..SHEETS, 1..=ROWS, 1..=COLUMNS + 1),
            (1..=ROWS, 1..=COLUMNS + 1, 1..=ROWS, 1..=2),
            any::<bool>()
        )
            .prop_map(|(from, area, with_style)| Op::Fill { from, area, with_style }),
        2 => Just(Op::Undo),
        1 => Just(Op::Redo),
    ]
}

// With the edits of the sheets themselves, which a circle can read.
fn op_with_sheets() -> impl Strategy<Value = Op> {
    prop_oneof![
        20 => op(),
        1 => Just(Op::AddSheet),
        1 => (0..SHEETS, prop::sample::select(vec!["Sheet2", "Other"]))
            .prop_map(|(sheet, name)| Op::RenameSheet(sheet, name)),
        1 => (0..SHEETS).prop_map(|sheet| Op::MoveSheet(sheet, SHEETS - 1 - sheet)),
    ]
}

// Each row of `area` that does not stay, paired with the row its key sends it to.
fn row_moves(area: &Area, keys: &[u8], stay: &[bool]) -> Vec<(i32, i32)> {
    let rows: Vec<i32> = (area.row..area.row + area.height)
        .filter(|row| !stay[usize::try_from(row - area.row).unwrap()])
        .collect();
    let mut sources = rows.clone();
    sources.sort_by_key(|row| keys[usize::try_from(row - area.row).unwrap()]);
    sources.into_iter().zip(rows).collect()
}

fn red_format() -> Dxf {
    Dxf {
        fill: Some(Fill {
            color: Color::Rgb("#FF0000".to_string()),
        }),
        font: None,
        border: None,
        num_fmt: None,
        alignment: None,
    }
}

fn scale_between(thresholds: [(CfvoFormulaType, &str); 2]) -> CfRuleInput {
    let thresholds = thresholds
        .into_iter()
        .zip(["#FF0000", "#00FF00"])
        .map(|((kind, formula), color)| ColorScaleThreshold {
            cfvo: Cfvo::Formula(kind, formula.to_string()),
            color: Color::Rgb(color.to_string()),
        })
        .collect();
    CfRuleInput::ColorScale { thresholds }
}

// Rules of the kinds that differ in what they read: the cell alone, the whole range, a
// formula over the grid, and thresholds read from cells.
fn rule(kind: u8) -> (&'static str, CfRuleInput) {
    let cell_is = |operator, formula: &str, formula2: Option<&str>| CfRuleInput::CellIs {
        operator,
        formula: formula.to_string(),
        formula2: formula2.map(str::to_string),
        format: red_format(),
        stop_if_true: kind.is_multiple_of(2),
    };
    match kind % RULE_KINDS {
        0 => (
            "A1:D6",
            CfRuleInput::ColorScale {
                thresholds: vec![
                    ColorScaleThreshold {
                        cfvo: Cfvo::Min,
                        color: Color::Rgb("#FF0000".to_string()),
                    },
                    ColorScaleThreshold {
                        cfvo: Cfvo::Max,
                        color: Color::Rgb("#00FF00".to_string()),
                    },
                ],
            },
        ),
        1 => ("A1:B6", cell_is(ValueOperator::GreaterThan, "2", None)),
        2 => (
            "A1:D6",
            CfRuleInput::Formula {
                formula: "=B1>2".to_string(),
                format: red_format(),
                stop_if_true: false,
            },
        ),
        3 => (
            "B1:C6",
            CfRuleInput::Formula {
                formula: "=SUM(Sheet2!$A$1:$A$3)>3".to_string(),
                format: red_format(),
                stop_if_true: false,
            },
        ),
        4 => (
            "A1:D6",
            CfRuleInput::Text {
                operator: TextOperator::Contains,
                value: "a".to_string(),
                format: red_format(),
                stop_if_true: false,
            },
        ),
        5 => (
            "C1:D6",
            CfRuleInput::AboveAverage {
                format: red_format(),
                stop_if_true: false,
            },
        ),
        6 => (
            "A1:A6",
            CfRuleInput::DuplicateValues {
                format: red_format(),
                stop_if_true: false,
            },
        ),
        7 => (
            "A1:D6",
            cell_is(ValueOperator::Between, "=$E$1", Some("=$E$2")),
        ),
        8 => (
            "A1:D6",
            CfRuleInput::Top10 {
                rank: 2,
                percent: false,
                format: red_format(),
                stop_if_true: false,
            },
        ),
        // Blanks count as 0, so the rule formats the empty cells of its range.
        10 => ("A1:D6", cell_is(ValueOperator::LessThan, "5", None)),
        // Text is above every number.
        11 => ("A1:D6", cell_is(ValueOperator::GreaterThan, "\"b\"", None)),
        // A blank does not contain the text, so it is formatted.
        12 => (
            "B1:C6",
            CfRuleInput::Text {
                operator: TextOperator::DoesNotContain,
                value: "a".to_string(),
                format: red_format(),
                stop_if_true: false,
            },
        ),
        13 => ("A1:D6", cell_is(ValueOperator::Equal, "=Sheet1!$E$1", None)),
        // Hiding a row changes what these give without changing any cell.
        14 => (
            "B1:C6",
            CfRuleInput::Formula {
                formula: "=SUBTOTAL(109,$A$1:$A$6)>4".to_string(),
                format: red_format(),
                stop_if_true: false,
            },
        ),
        15 => (
            "A1:D6",
            cell_is(
                ValueOperator::GreaterThan,
                "=SUBTOTAL(109,$A$1:$D$6)/8",
                None,
            ),
        ),
        // Rows hidden on the sheet these read, on either sheet, change them; other rows do
        // not.
        16 => (
            "A1:D6",
            CfRuleInput::Formula {
                formula: "=SUBTOTAL(109,Sheet2!$A$1:$A$6)>4".to_string(),
                format: red_format(),
                stop_if_true: false,
            },
        ),
        17 => (
            "A1:D6",
            cell_is(
                ValueOperator::Between,
                "=SUBTOTAL(109,Sheet2!$A$1:$B$6)/8",
                Some("=SUBTOTAL(109,$A$1:$D$6)/2"),
            ),
        ),
        18 => (
            "A1:D6",
            CfRuleInput::Formula {
                formula: "=A1>AVERAGE($A$1:$A$1100)".to_string(),
                format: red_format(),
                stop_if_true: false,
            },
        ),
        19 => (
            "B1:D6",
            cell_is(ValueOperator::GreaterThan, "=SUM(Sheet2!$A:$A)/4", None),
        ),
        20 => (
            "A1:D6",
            scale_between([
                (CfvoFormulaType::Number, "=$E$1"),
                (CfvoFormulaType::Percentile, "=Sheet2!$E$2*10"),
            ]),
        ),
        21 => (
            "B1:C6",
            scale_between([
                (CfvoFormulaType::Percent, "=Sheet1!$A$1"),
                (CfvoFormulaType::Formula, "=$D$2"),
            ]),
        ),
        // Volatile, and a range of one cell.
        22 => (
            "A1:D6",
            scale_between([
                (CfvoFormulaType::Number, "=OFFSET($D$1,1,0)"),
                (CfvoFormulaType::Percent, "=INDIRECT(\"Sheet2!A2\")"),
            ]),
        ),
        _ => (
            "A1:D6",
            CfRuleInput::Blanks {
                format: red_format(),
                stop_if_true: false,
            },
        ),
    }
}

fn tsv(rows: &[Vec<String>]) -> String {
    let mut writer = csv::WriterBuilder::new()
        .delimiter(b'\t')
        .from_writer(Vec::new());
    for row in rows {
        writer.write_record(row).unwrap();
    }
    String::from_utf8(writer.into_inner().unwrap()).unwrap()
}

fn select(model: &mut UserModel, sheet: u32, row: i32, column: i32, height: i32, width: i32) {
    model.set_selected_sheet(sheet).unwrap();
    model.set_selected_cell(row, column).unwrap();
    model
        .set_selected_range(row, column, row + height - 1, column + width - 1)
        .unwrap();
}

fn paste(
    model: &mut UserModel,
    sheet: u32,
    row: i32,
    column: i32,
    rows: &[Vec<String>],
) -> Result<(), String> {
    let height = i32::try_from(rows.len()).unwrap();
    let width = i32::try_from(rows[0].len()).unwrap();
    select(model, sheet, row, column, height, width);
    let area = Area {
        sheet,
        row,
        column,
        width,
        height,
    };
    model.paste_csv_string(&area, &tsv(rows))
}

fn grouped_pastes(
    model: &mut UserModel,
    pastes: &[(u32, i32, i32, Vec<Vec<String>>)],
) -> Result<(), String> {
    model.begin_edit_group()?;
    let pasted = pastes
        .iter()
        .try_for_each(|(sheet, row, column, rows)| paste(model, *sheet, *row, *column, rows));
    model.end_edit_group()?;
    pasted
}

fn copy_paste(
    model: &mut UserModel,
    from: (u32, i32, i32, i32, i32),
    to: (u32, i32, i32),
    cut: bool,
) -> Result<(), String> {
    let (sheet, row, column, height, width) = from;
    select(model, sheet, row, column, height, width);
    let payload = serde_json::to_value(model.copy_to_clipboard().unwrap()).unwrap();
    let data: ClipboardData = serde_json::from_value(payload["data"].clone()).unwrap();
    let source_range: (i32, i32, i32, i32) =
        serde_json::from_value(payload["range"].clone()).unwrap();
    select(model, to.0, to.1, to.2, 1, 1);
    model.paste_from_clipboard(sheet, source_range, &data, cut)
}

fn name_formula() -> impl Strategy<Value = String> {
    prop::sample::select(vec![
        "=0.5",
        "=\"a\"",
        "={1,2;3,4}",
        "=SUM(Sheet1!$A$1:$B$3)*2",
        "=SUM(Sheet1!$A$1:$A$3*Sheet2!$B$1:$B$3)",
        "=SUBTOTAL(109,Sheet1!$A$1:$C$6)",
        "=OFFSET(Sheet1!$A$1,1,0,2,1)",
        "=SUM(Sheet2!$A$1:INDEX(Sheet2!$A$1:$B$6,3,2))",
        "=Sheet1!A1:INDEX(Sheet1!$A$1:$D$6,2,2)",
        "=IF(Sheet2!$B$2>1,Sheet1!$C$2,total)",
        "=Sheet1!A1048576*2",
        "=IF(Sheet1!A1048576>1,Sheet1!$A$1:$A$2,near)",
        "=SUM(near,rate)",
        "=rate*2",
        "=outer+1",
        "=ROW()+COLUMN()",
    ])
    .prop_map(str::to_string)
}

fn define_name(model: &mut UserModel, range: &str) -> Result<(), String> {
    let formula = if range.contains('!') {
        range.to_string()
    } else {
        format!("Sheet1!{range}")
    };
    define(model, "total", &formula)
}

fn define(model: &mut UserModel, name: &str, formula: &str) -> Result<(), String> {
    if model
        .get_defined_name_list()
        .iter()
        .any(|(defined, _, _)| defined == name)
    {
        model.update_defined_name(name, None, name, None, formula)
    } else {
        model.new_defined_name(name, None, formula)
    }
}

fn filter(model: &mut UserModel, sheet: u32, header: i32, hides: &[bool]) -> Result<(), String> {
    let rows: Vec<i32> = (header + 1..=ROWS)
        .zip(hides)
        .filter(|(_, hide)| **hide)
        .map(|(row, _)| row)
        .collect();
    let hidden: Vec<(i32, bool)> = rows.iter().map(|row| (*row, true)).collect();
    let filter = AutoFilter {
        first_row: header,
        first_column: 1,
        last_row: ROWS,
        last_column: COLUMNS,
        columns: vec![FilterColumn {
            column: 0,
            criteria: FilterCriteria::Values {
                values: vec!["1".to_string()],
                blank: false,
            },
            hidden_button: false,
            show_button: true,
        }],
        filtered_rows: rows,
        kept_rows: Vec::new(),
        sort_state: None,
        extensions: String::new(),
    };
    model.begin_edit_group()?;
    let written = model
        .set_auto_filter(sheet, Some(filter))
        .and_then(|()| model.set_scattered_rows_hidden(sheet, &hidden));
    model.end_edit_group()?;
    written
}

fn unfilter(model: &mut UserModel, sheet: u32) -> Result<(), String> {
    let Some(filter) = model.get_auto_filter(sheet)?.cloned() else {
        return Ok(());
    };
    let shown: Vec<(i32, bool)> = filter
        .filtered_rows
        .iter()
        .map(|row| (*row, false))
        .collect();
    model.begin_edit_group()?;
    let written = model
        .set_auto_filter(sheet, None)
        .and_then(|()| model.set_scattered_rows_hidden(sheet, &shown));
    model.end_edit_group()?;
    written
}

// Whether the engine accepted the operation; a refused one (a paste over part of an
// array) leaves the model as it was.
fn apply(model: &mut UserModel, op: &Op) -> bool {
    let result = match op {
        Op::Set(sheet, row, column, value) => model.set_user_input(*sheet, *row, *column, value),
        Op::SetScattered(sheet, inputs) => model
            .set_user_inputs(*sheet, inputs.iter().cloned())
            .map(|_| ()),
        Op::Paste(sheet, row, column, rows) => paste(model, *sheet, *row, *column, rows),
        Op::GroupedPastes(pastes) => grouped_pastes(model, pastes),
        Op::Clear(sheet, row, column, height, width) => model.range_clear_contents(&Area {
            sheet: *sheet,
            row: *row,
            column: *column,
            width: *width,
            height: *height,
        }),
        Op::CopyPaste { from, to, cut } => copy_paste(model, *from, *to, *cut),
        Op::InsertRow(sheet, row) => model.insert_rows(*sheet, *row, 1),
        Op::DeleteRow(sheet, row) => model.delete_rows(*sheet, *row, 1),
        Op::InsertColumn(sheet, column) => model.insert_columns(*sheet, *column, 1),
        Op::DeleteColumn(sheet, column) => model.delete_columns(*sheet, *column, 1),
        Op::HideRow(sheet, row, hidden) => model.set_rows_hidden(*sheet, *row, *row, *hidden),
        Op::HideRows(sheet, first, last, hidden) => {
            model.set_rows_hidden_in_bulk(*sheet, *first, *last, *hidden)
        }
        Op::HideScattered(sheet, rows) => model.set_scattered_rows_hidden(*sheet, rows),
        Op::Filter(sheet, header, hides) => filter(model, *sheet, *header, hides),
        Op::Unfilter(sheet) => unfilter(model, *sheet),
        Op::DefineName(range) => define_name(model, range),
        Op::DefineFormula(name, formula) => define(model, name, formula),
        Op::AddRule(sheet, kind) => {
            let (range, rule) = rule(*kind);
            model.add_conditional_formatting(*sheet, range, rule)
        }
        // A sheet without a rule gets one, so the step is never refused.
        Op::TrimRule(sheet, kind) => {
            let rules = model.get_conditional_formatting_list(*sheet).unwrap();
            if rules.is_empty() {
                let (range, rule) = rule(*kind);
                model.add_conditional_formatting(*sheet, range, rule)
            } else {
                let ranges = ["B2:C5", "A3:D6 A1", "D1:D6"];
                let range = ranges[usize::from(*kind) % ranges.len()];
                model.set_conditional_formatting_range(*sheet, 0, range)
            }
        }
        Op::RemoveDuplicates {
            area: (sheet, row, column, height, width),
            key,
            header_rows,
        } => model
            .remove_duplicate_rows(
                &Area {
                    sheet: *sheet,
                    row: *row,
                    column: *column,
                    width: *width,
                    height: *height,
                },
                (*header_rows).min(*height),
                &[*column + key % width],
            )
            .map(|_| ())
            .map_err(|error| error.to_string()),
        Op::ReorderRows {
            area: (sheet, row, column, height, width),
            keys,
            stay,
        } => {
            let area = Area {
                sheet: *sheet,
                row: *row,
                column: *column,
                width: *width,
                height: *height,
            };
            model.reorder_rows(&area, &row_moves(&area, keys, stay))
        }
        // One the cells cannot share changes nothing.
        Op::Fill {
            from: (sheet, row, column),
            area: (first_row, first_column, height, width),
            with_style,
        } => {
            let area = Area {
                sheet: *sheet,
                row: *first_row,
                column: *first_column,
                width: *width,
                height: *height,
            };
            let filled = if *with_style {
                model.fill_formula_and_style((*row, *column), &area)
            } else {
                model.fill_formula((*row, *column), &area)
            };
            filled.map(|_| ())
        }
        Op::AddSheet => model.new_sheet(),
        Op::RenameSheet(sheet, name) => model.rename_sheet(*sheet, name),
        Op::MoveSheet(sheet, to) => model.move_sheet(*sheet, *to),
        Op::Undo => model.undo(),
        Op::Redo => model.redo(),
    };
    result.is_ok()
}

fn values(model: &UserModel) -> Vec<(u32, i32, i32, CellValue)> {
    let mut values = Vec::new();
    for sheet in 0..SHEETS {
        for row in 1..=COMPARED_ROWS {
            for column in 1..=COMPARED_COLUMNS {
                let value = model
                    .get_model()
                    .get_cell_value_by_index(sheet, row, column)
                    .unwrap();
                values.push((sheet, row, column, value));
            }
        }
    }
    values
}

fn styles(model: &UserModel) -> Vec<String> {
    let mut styles = Vec::new();
    for sheet in 0..SHEETS {
        for row in 1..=COMPARED_ROWS {
            for column in 1..=COMPARED_COLUMNS {
                let style = model
                    .get_model()
                    .get_extended_style_for_cell(sheet, row, column)
                    .unwrap();
                styles.push(serde_json::to_string(&style).unwrap());
            }
        }
    }
    styles
}

fn evaluated_from_scratch(model: &UserModel) -> UserModel<'static> {
    let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    fresh.evaluate();
    assert_eq!(fresh.get_model().last_recalculation(), Recalculation::Full);
    fresh
}

// Built on the model, so that undo cannot remove the second sheet.
fn two_sheets(date_system: DateSystem) -> UserModel<'static> {
    let mut model = Model::new_empty("book", "en", "UTC", "en").unwrap();
    model.workbook.settings.date_system = date_system;
    model.new_sheet();
    UserModel::from_model(model)
}

// Two sheets as a file gives them, with cells that read other workbooks and keep its values.
fn two_sheets_with_links(date_system: DateSystem) -> UserModel<'static> {
    let mut seed = Model::new_empty("book", "en", "UTC", "en").unwrap();
    seed.workbook.settings.date_system = date_system;
    seed.new_sheet();
    seed.workbook.defined_names.push(DefinedName {
        name: "linked".to_string(),
        formula: "'[2]My Sheet'!$A$1:$A$3".to_string(),
        sheet_id: None,
        attributes: Vec::new(),
    });
    for (sheet, row, column, formula, value) in [
        (0, 1, 1, "=[1]Sheet1!A1", 1.5),
        (0, 2, 1, "='[2]My Sheet'!$A$1*2+B1", 7.0),
        (0, 3, 2, "=SUM(linked)+A1", 4.0),
        (1, 2, 2, "=[1]Sheet1!B2+Sheet1!A1", 0.1),
        (1, 1, 1, "=SUM(Sheet1!A1:B3)*2", 0.0),
    ] {
        seed.set_user_input(sheet, row, column, formula.to_string())
            .unwrap();
        let cells = &mut seed.workbook.worksheets[sheet as usize].sheet_data;
        let cell = cells.get_mut(row, column).unwrap();
        *cell.formula_value_mut().unwrap() = FormulaValue::Number(value);
    }
    let mut model = Model::from_workbook(seed.workbook, "en").unwrap();
    model.evaluate_opened().unwrap();
    UserModel::from_model(model)
}

// The circles of a file, whose values solve them, so that evaluating any of their cells alone
// gives what it holds: Sheet1!A1 with Sheet2!B2, and Sheet1!B3 with Sheet1!B4.
const CIRCLES: [(u32, i32, i32, &str, f64); 4] = [
    (0, 1, 1, "=Sheet2!B2*0.5+SUM(D:D)", 5.0),
    (1, 2, 2, "=N(Sheet1!A1)+Sheet2!D3", 6.0),
    (0, 3, 2, "=B4*0.5+base+C2+tabs-2", 8.0),
    (0, 4, 2, "=B3", 8.0),
];

fn two_sheets_with_circles(date_system: DateSystem) -> UserModel<'static> {
    let mut seed = Model::new_empty("book", "en", "UTC", "en").unwrap();
    seed.workbook.settings.date_system = date_system;
    seed.new_sheet();
    seed.new_defined_name("base", None, "=Sheet1!$C$5").unwrap();
    seed.new_defined_name("tabs", None, "=SHEETS()").unwrap();
    for (sheet, row, column, input) in [
        (0, 4, 4, "2"),
        (0, 5, 3, "4"),
        (1, 3, 4, "=1"),
        (1, 1, 1, "=SUM(Sheet1!A1:B4)*2"),
    ] {
        seed.set_user_input(sheet, row, column, input.to_string())
            .unwrap();
    }
    for (sheet, row, column, formula, value) in CIRCLES {
        seed.set_user_input(sheet, row, column, formula.to_string())
            .unwrap();
        let cells = &mut seed.workbook.worksheets[sheet as usize].sheet_data;
        let cell = cells.get_mut(row, column).unwrap();
        *cell.formula_value_mut().unwrap() = FormulaValue::Number(value);
    }
    let mut model = Model::from_workbook(seed.workbook, "en").unwrap();
    model.evaluate_opened().unwrap();
    UserModel::from_model(model)
}

fn circular_values(model: &UserModel) -> Vec<(u32, i32, i32)> {
    let sheets = &model.get_model().workbook.worksheets;
    (0u32..)
        .zip(sheets)
        .flat_map(|(sheet, worksheet)| {
            worksheet
                .sheet_data
                .iter()
                .filter(|(_, _, cell)| cell.is_circular_value())
                .map(move |(row, column, _)| (sheet, row, column))
        })
        .collect()
}

// Each kept value is still what its formula gives with everything else as it is.
fn assert_kept_values_hold(model: &UserModel, op: &Op) -> Result<(), TestCaseError> {
    for (sheet, row, column) in circular_values(model) {
        let mut book = model.get_model().workbook.clone();
        let cell = book.worksheets[sheet as usize]
            .sheet_data
            .get_mut(row, column)
            .unwrap();
        let value = cell.formula_value_mut().unwrap();
        let kept = value.number().unwrap();
        *value = FormulaValue::Unevaluated;
        let mut alone = Model::from_workbook(book, "en").unwrap();
        alone.evaluate();
        let given = alone.get_cell_value_by_index(sheet, row, column).unwrap();
        prop_assert!(
            matches!(given, CellValue::Number(given) if (given - kept).abs() < 1e-9),
            "{kept} kept and {given:?} given in {:?} after {op:?}",
            (sheet, row, column)
        );
    }
    Ok(())
}

fn keeps_a_value(model: &UserModel) -> bool {
    let sheets = &model.get_model().workbook.worksheets;
    sheets.iter().any(|sheet| {
        sheet
            .sheet_data
            .iter()
            .any(|(_, _, cell)| cell.is_cached_value())
    })
}

fn assert_as_from_scratch(model: &UserModel, op: &Op) -> Result<(), TestCaseError> {
    let fresh = evaluated_from_scratch(model);
    prop_assert_eq!(values(model), values(&fresh), "after {:?}", op);
    prop_assert_eq!(styles(model), styles(&fresh), "styles after {:?}", op);
    Ok(())
}

// The lookup is evaluated before the spill of the other sheet, and reads it only through A1.
#[test]
fn a_spill_reaches_the_formulas_a_lookup_read_before_it() {
    for (reader, value) in [
        ("=TEXTJOIN(\",\",FALSE,Sheet2!B1:B6)", "2,,,,,"),
        ("=CONCAT(Sheet2!B1:B6)", "2"),
        ("=LARGE(Sheet2!B1:B6,1)", "2"),
        ("=VLOOKUP(2,Sheet2!B1:B6,1,FALSE)", "2"),
    ] {
        let lookup = "=XLOOKUP(C1,$A$1:$A$6,$C$1:$D$6,\"none\")";
        let mut model = two_sheets(DateSystem::Date1900);
        for op in [
            Op::SetScattered(0, vec![(1, 1, reader.to_string())]),
            Op::Paste(0, 1, 2, vec![vec![lookup.to_string()]]),
            Op::Paste(1, 1, 1, vec![vec!["=SEQUENCE(1,2)".to_string()]]),
        ] {
            assert!(apply(&mut model, &op));
        }
        let mut fresh = evaluated_from_scratch(&model);
        for _ in 0..2 {
            for model in [&model, &fresh] {
                let shown = model.get_formatted_cell_value(0, 1, 1).unwrap();
                assert_eq!(shown, value, "{reader}");
            }
            assert_eq!(values(&model), values(&fresh), "{reader}");
            fresh.evaluate();
        }
    }
}

#[test]
fn incremental_recalculation_matches_a_full_evaluation() {
    let config = Config {
        cases: 1000,
        failure_persistence: None,
        ..Config::default()
    };
    let mut runner =
        TestRunner::new_with_rng(config, TestRng::deterministic_rng(RngAlgorithm::ChaCha));
    let steps = std::cell::Cell::new(0u32);
    let accepted = std::cell::Cell::new(0u32);
    let incremental = std::cell::Cell::new(0u32);
    let date_system = prop::sample::select(vec![DateSystem::Date1900, DateSystem::Date1904]);
    let cases = (prop::collection::vec(op(), 1..25), date_system);
    let result = runner.run(&cases, |(ops, date_system)| {
        let mut model = two_sheets(date_system);
        for op in &ops {
            if apply(&mut model, op) {
                accepted.set(accepted.get() + 1);
            }
            steps.set(steps.get() + 1);
            if model.get_model().last_recalculation() == Recalculation::Incremental {
                incremental.set(incremental.get() + 1);
            }
            assert_as_from_scratch(&model, op)?;
        }
        Ok(())
    });
    if let Err(failure) = result {
        panic!("{failure}");
    }
    // Stderr is not captured by libtest, so the margins of the checks below show on every run.
    writeln!(
        std::io::stderr(),
        "accepted {} of {} operations; incremental {} of {} steps",
        accepted.get(),
        steps.get(),
        incremental.get(),
        steps.get()
    )
    .unwrap();
    // Measured: 12185 of 12185, so 80% leaves a margin for new operations.
    assert!(
        accepted.get() * 5 > steps.get() * 4,
        "only {} of {} operations were accepted",
        accepted.get(),
        steps.get()
    );
    // The fast path must be what is under test, not the fallback. Measured: 8584 of 12185
    // (70%), so half leaves the same margin.
    assert!(
        incremental.get() * 2 > steps.get(),
        "only {} of {} steps were incremental",
        incremental.get(),
        steps.get()
    );
}

#[test]
fn the_cells_that_read_a_kept_link_match_a_full_evaluation() {
    let config = Config {
        cases: 300,
        failure_persistence: None,
        ..Config::default()
    };
    let mut runner =
        TestRunner::new_with_rng(config, TestRng::deterministic_rng(RngAlgorithm::ChaCha));
    let steps = std::cell::Cell::new(0u32);
    let kept = std::cell::Cell::new(0u32);
    let date_system = prop::sample::select(vec![DateSystem::Date1900, DateSystem::Date1904]);
    let cases = (prop::collection::vec(op(), 1..25), date_system);
    let result = runner.run(&cases, |(ops, date_system)| {
        let mut model = two_sheets_with_links(date_system);
        for op in &ops {
            apply(&mut model, op);
            steps.set(steps.get() + 1);
            kept.set(kept.get() + u32::from(keeps_a_value(&model)));
            assert_as_from_scratch(&model, op)?;
        }
        Ok(())
    });
    if let Err(failure) = result {
        panic!("{failure}");
    }
    // The operations overwrite the links in time, so this is what keeps them under test.
    assert!(
        kept.get() * 2 > steps.get(),
        "only {} of {} steps had a kept value",
        kept.get(),
        steps.get()
    );
}

#[test]
fn the_values_kept_for_circles_match_a_full_evaluation_and_come_back_with_undo() {
    let config = Config {
        cases: 300,
        failure_persistence: None,
        ..Config::default()
    };
    let mut runner =
        TestRunner::new_with_rng(config, TestRng::deterministic_rng(RngAlgorithm::ChaCha));
    let steps = std::cell::Cell::new(0u32);
    let kept = std::cell::Cell::new(0u32);
    let ended = std::cell::Cell::new(0u32);
    let date_system = prop::sample::select(vec![DateSystem::Date1900, DateSystem::Date1904]);
    let cases = (prop::collection::vec(op_with_sheets(), 1..12), date_system);
    let result = runner.run(&cases, |(ops, date_system)| {
        let mut model = two_sheets_with_circles(date_system);
        let before = values(&model);
        prop_assert_eq!(circular_values(&model).len(), CIRCLES.len());
        for op in &ops {
            apply(&mut model, op);
            steps.set(steps.get() + 1);
            match circular_values(&model).len() {
                0 => {}
                all if all >= CIRCLES.len() => kept.set(kept.get() + 1),
                _ => ended.set(ended.get() + 1),
            }
            assert_as_from_scratch(&model, op)?;
            assert_kept_values_hold(&model, op)?;
        }
        while model.can_undo() {
            model.undo().unwrap();
        }
        prop_assert_eq!(values(&model), before);
        prop_assert_eq!(circular_values(&model).len(), CIRCLES.len());
        Ok(())
    });
    if let Err(failure) = result {
        panic!("{failure}");
    }
    writeln!(
        std::io::stderr(),
        "of {} steps, {} kept both circles and {} one",
        steps.get(),
        kept.get(),
        ended.get()
    )
    .unwrap();
    // Not measured yet: low enough to only tell that both states are under test.
    assert!(kept.get() * 20 > steps.get() && ended.get() * 20 > steps.get());
}

// A criteria total is kept from 1024 cells, and a delta from at most an eighth of its cells
// changing, so one edit at a time over this many rows always qualifies.
const DELTA_ROWS: i32 = 1100;
const DELTA_TOTALS_COLUMN: i32 = 5;
const FORMULA_INPUT: &str = "=B*2";

const DELTA_TOTALS: [&str; 7] = [
    "=SUMIF($A$1:$A$1100,\"a\",$B$1:$B$1100)",
    "=SUMIF($A$1:$A$1100,\">2\",$C$1:$C$1100)",
    "=COUNTIF($A$1:$A$1100,F1)",
    "=COUNTIF($B$1:$B$1100,\"<>\")",
    "=SUMIFS($C$1:$C$1100,$A$1:$A$1100,\"<5\",$B$1:$B$1100,\">=0\")",
    "=COUNTIFS($A$1:$A$1100,\"a*\",$B$1:$B$1100,\"\")",
    "=SUMIFS($B$1:$B$1100,$A$1:$A$1100,\"<>b\")",
];

const CRITERION_COLUMN: i32 = 6;

#[derive(Clone, Debug)]
struct DeltaEdit {
    row: i32,
    column: i32,
    value: String,
}

// Values that make a cell start or stop matching the criteria above, and none that a
// total cannot keep: no error, and no sum that overflows the exact accumulator.
fn delta_value() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => (-3i32..9).prop_map(|n| n.to_string()),
        2 => prop::sample::select(vec!["0.1", "0.2", "-0.3", "679.8711"]).prop_map(str::to_string),
        4 => prop::sample::select(vec!["a", "ab", "b", "A", "a1"]).prop_map(str::to_string),
        1 => Just(String::new()),
        1 => Just(FORMULA_INPUT.to_string()),
    ]
}

// A formula reads the cell to its left, so it only goes in C and no cycle can form.
fn delta_cell_edit() -> impl Strategy<Value = DeltaEdit> {
    (1..=DELTA_ROWS, 1..=3, delta_value()).prop_map(|(row, column, value)| {
        let value = match (value.as_str(), column) {
            (FORMULA_INPUT, 3) => format!("=B{row}*2"),
            (FORMULA_INPUT, _) => "7".to_string(),
            _ => value,
        };
        DeltaEdit { row, column, value }
    })
}

// The error makes the criterion of a total unkeyable, so it is read in full every time.
fn criterion_edit() -> impl Strategy<Value = DeltaEdit> {
    prop::sample::select(vec![
        "a", "b", "ab", "a*", "*b", ">2", "<=3", "<>a", "3", "0", "", "=1/0",
    ])
    .prop_map(|value| DeltaEdit {
        row: 1,
        column: CRITERION_COLUMN,
        value: value.to_string(),
    })
}

fn delta_edit() -> impl Strategy<Value = DeltaEdit> {
    prop_oneof![
        8 => delta_cell_edit(),
        2 => criterion_edit(),
    ]
}

fn delta_workbook() -> UserModel<'static> {
    let mut model = UserModel::new_empty("book", "en", "UTC", "en").unwrap();
    model.pause_evaluation();
    for row in 1..=DELTA_ROWS {
        let label = match row % 4 {
            0 => "a".to_string(),
            1 => "b".to_string(),
            2 => (row % 7).to_string(),
            _ => "ab".to_string(),
        };
        model.set_user_input(0, row, 1, &label).unwrap();
        let amount = format!("{}.{}", row % 97, row % 13);
        model.set_user_input(0, row, 2, &amount).unwrap();
        model
            .set_user_input(0, row, 3, &format!("=B{row}*2"))
            .unwrap();
    }
    model.set_user_input(0, 1, CRITERION_COLUMN, "a").unwrap();
    for (row, formula) in (1..).zip(DELTA_TOTALS) {
        model
            .set_user_input(0, row, DELTA_TOTALS_COLUMN, formula)
            .unwrap();
    }
    model.resume_evaluation();
    model.evaluate();
    model
}

fn delta_totals(model: &UserModel) -> Vec<CellValue> {
    (1..)
        .take(DELTA_TOTALS.len())
        .map(|row| {
            model
                .get_model()
                .get_cell_value_by_index(0, row, DELTA_TOTALS_COLUMN)
                .unwrap()
        })
        .collect()
}

// A changed cell of an area updates every kept total that reads it by delta. A changed
// criterion cell keys a different total, which is read in full and shifts no delta.
#[test]
fn criteria_totals_updated_by_delta_match_a_full_evaluation() {
    let config = Config {
        cases: 40,
        failure_persistence: None,
        ..Config::default()
    };
    let mut runner =
        TestRunner::new_with_rng(config, TestRng::deterministic_rng(RngAlgorithm::ChaCha));
    let cell_edits = std::cell::Cell::new(0u32);
    let criterion_edits = std::cell::Cell::new(0u32);
    let cases = prop::collection::vec(delta_edit(), 1..8);
    let result = runner.run(&cases, |edits| {
        let mut model = delta_workbook();
        for edit in &edits {
            let before = model.get_model().criteria_deltas();
            let unchanged = model.get_cell_content(0, edit.row, edit.column).unwrap() == edit.value;
            model
                .set_user_input(0, edit.row, edit.column, &edit.value)
                .unwrap();
            if !unchanged {
                prop_assert_eq!(
                    model.get_model().last_recalculation(),
                    Recalculation::Incremental,
                    "after {:?}",
                    edit
                );
                let after = model.get_model().criteria_deltas();
                if edit.column == CRITERION_COLUMN {
                    criterion_edits.set(criterion_edits.get() + 1);
                    prop_assert_eq!(after, before, "a delta after {:?}", edit);
                } else {
                    cell_edits.set(cell_edits.get() + 1);
                    prop_assert!(after > before, "no delta after {:?}", edit);
                }
            }
            let fresh = evaluated_from_scratch(&model);
            prop_assert_eq!(
                delta_totals(&model),
                delta_totals(&fresh),
                "after {:?}",
                edit
            );
        }
        Ok(())
    });
    if let Err(failure) = result {
        panic!("{failure}");
    }
    writeln!(
        std::io::stderr(),
        "{} cell edits updated criteria totals by delta; {} criterion edits did not",
        cell_edits.get(),
        criterion_edits.get()
    )
    .unwrap();
    // Measured: 129 and 35, so 80% leaves a margin for new values.
    assert!(
        cell_edits.get() >= 103,
        "only {} cell edits",
        cell_edits.get()
    );
    assert!(
        criterion_edits.get() >= 28,
        "only {} criterion edits",
        criterion_edits.get()
    );
}

const FALLBACK_ROWS: i32 = 6;
const FALLBACK_TOTAL: &str = "=SUMIF($A$1:$A$1100,\"a\",$C$1:$C$1100)";
const HUGE: &str = "1.7e308";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Amount {
    Number,
    Huge,
    Error,
    Other,
}

impl Amount {
    fn of(input: &str) -> Amount {
        match input {
            HUGE => Amount::Huge,
            "x" | "" => Amount::Other,
            _ if input.starts_with('=') => Amount::Error,
            _ => Amount::Number,
        }
    }
}

// Every row matches the criterion, so each edit of C reaches the one total. An error in the
// sum area, or two values whose sum overflows, cannot be kept in a total.
fn keeps_a_total(amounts: &[Amount]) -> bool {
    let huge = amounts
        .iter()
        .filter(|&&amount| amount == Amount::Huge)
        .count();
    huge < 2 && !amounts.contains(&Amount::Error)
}

fn fallback_value() -> impl Strategy<Value = (i32, String)> {
    let value = prop_oneof![
        4 => prop::sample::select(vec!["0.1", "-0.3", "679.8711", "5"]),
        3 => Just(HUGE),
        3 => prop::sample::select(vec!["=1/0", "=NA()"]),
        1 => prop::sample::select(vec!["x", ""]),
    ];
    (1..=FALLBACK_ROWS, value).prop_map(|(row, value)| (row, value.to_string()))
}

fn fallback_workbook() -> UserModel<'static> {
    let mut model = UserModel::new_empty("book", "en", "UTC", "en").unwrap();
    model.pause_evaluation();
    for row in 1..=DELTA_ROWS {
        model.set_user_input(0, row, 1, "a").unwrap();
        model.set_user_input(0, row, 3, "1.5").unwrap();
    }
    model.set_user_input(0, 1, 5, FALLBACK_TOTAL).unwrap();
    model.resume_evaluation();
    model.evaluate();
    model
}

fn fallback_total(model: &UserModel) -> CellValue {
    model.get_model().get_cell_value_by_index(0, 1, 5).unwrap()
}

#[test]
fn criteria_totals_that_cannot_be_kept_are_read_in_full_and_match_a_full_evaluation() {
    let config = Config {
        cases: 100,
        failure_persistence: None,
        ..Config::default()
    };
    let mut runner =
        TestRunner::new_with_rng(config, TestRng::deterministic_rng(RngAlgorithm::ChaCha));
    let by_delta = std::cell::Cell::new(0u32);
    let in_full = std::cell::Cell::new(0u32);
    let cases = prop::collection::vec(fallback_value(), 1..16);
    let result = runner.run(&cases, |edits| {
        let mut model = fallback_workbook();
        let mut amounts = vec![Amount::Number; FALLBACK_ROWS as usize];
        for (row, value) in &edits {
            let before = model.get_model().criteria_deltas();
            let unchanged = model.get_cell_content(0, *row, 3).unwrap() == *value;
            let kept_before = keeps_a_total(&amounts);
            model.set_user_input(0, *row, 3, value).unwrap();
            amounts[*row as usize - 1] = Amount::of(value);
            if !unchanged {
                prop_assert_eq!(
                    model.get_model().last_recalculation(),
                    Recalculation::Incremental,
                    "after {} in C{}",
                    value,
                    row
                );
                let by_delta_now = kept_before && keeps_a_total(&amounts);
                let expected = before + u64::from(by_delta_now);
                prop_assert_eq!(
                    model.get_model().criteria_deltas(),
                    expected,
                    "after {} in C{}, expecting a delta: {}",
                    value,
                    row,
                    by_delta_now
                );
                let counter = if by_delta_now { &by_delta } else { &in_full };
                counter.set(counter.get() + 1);
            }
            let fresh = evaluated_from_scratch(&model);
            prop_assert_eq!(
                fallback_total(&model),
                fallback_total(&fresh),
                "after {} in C{}",
                value,
                row
            );
        }
        Ok(())
    });
    if let Err(failure) = result {
        panic!("{failure}");
    }
    writeln!(
        std::io::stderr(),
        "{} edits updated the total by delta; {} read it in full",
        by_delta.get(),
        in_full.get()
    )
    .unwrap();
    // Measured: 186 and 538, so 80% leaves a margin for new values.
    assert!(by_delta.get() >= 148, "only {} by delta", by_delta.get());
    assert!(in_full.get() >= 430, "only {} in full", in_full.get());
}
