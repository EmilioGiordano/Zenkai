// Spec: a cut changes only the references that follow the cells it moves (#704) and those that
// read cells it overwrites (#713). Every other part of every formula stays as it was, and undo,
// redo, saving and opening keep it.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use proptest::prelude::*;
use rust_xlsxwriter::{ConditionalFormatFormula, Format, Formula, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, StyleChange};

const SHEET: SheetId = SheetId(0);
// Formulas start inside the first square and a cut can land anywhere in the second.
const SIDE: i64 = 5;
const REACH: i64 = 9;

type Place = (i64, i64);

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn pos((row, col): Place) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

fn name((row, col): Place, absolute: bool) -> String {
    let letter = char::from(b'A' + u8::try_from(col).unwrap());
    let sign = if absolute { "$" } else { "" };
    format!("{sign}{letter}{sign}{}", row + 1)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cut {
    first: Place,
    last: Place,
    target: Place,
}

impl Cut {
    fn holds(&self, (row, col): Place) -> bool {
        (self.first.0..=self.last.0).contains(&row) && (self.first.1..=self.last.1).contains(&col)
    }

    fn landed(&self, (row, col): Place) -> Place {
        (
            row + self.target.0 - self.first.0,
            col + self.target.1 - self.first.1,
        )
    }

    fn overwrites(&self, (row, col): Place) -> bool {
        self.holds((
            row + self.first.0 - self.target.0,
            col + self.first.1 - self.target.1,
        ))
    }

    // The range that reads what `range` did, none when only overwritten cells are left.
    fn after(&self, range: (Place, Place)) -> Option<(Place, Place)> {
        if *self == self.back_in_place() {
            return Some(range);
        }
        let cells = places(range);
        let (held, stay): (Vec<Place>, Vec<Place>) =
            cells.iter().partition(|cell| self.holds(**cell));
        let landed = held.iter().map(|cell| self.landed(*cell));
        if stay.is_empty() {
            return around(landed);
        }
        if held.is_empty() {
            let left = stay.iter().copied().filter(|cell| !self.overwrites(*cell));
            let runs_past_an_edge = edges(range).any(|(edge, outward)| {
                places(edge).iter().all(|&(row, col)| {
                    self.overwrites((row, col))
                        && self.overwrites((row + outward.0, col + outward.1))
                })
            });
            let left = around(left)?;
            return Some(if runs_past_an_edge { left } else { range });
        }
        let shift = (self.target.0 - self.first.0, self.target.1 - self.first.1);
        for (edge, outward) in edges(range) {
            let sideways = if outward.0 == 0 { shift.0 } else { shift.1 };
            if sideways != 0 || !places(edge).iter().all(|cell| self.holds(*cell)) {
                continue;
            }
            let is_past_this_edge = |(row, col): Place| {
                let ((top, left), (bottom, right)) = range;
                match outward {
                    (-1, _) => row < top,
                    (1, _) => row > bottom,
                    (_, -1) => col < left,
                    _ => col > right,
                }
            };
            let lands_on_it = cells.iter().any(|cell| self.overwrites(*cell));
            if lands_on_it || landed.clone().any(is_past_this_edge) {
                return around(landed.chain(stay.iter().copied()));
            }
        }
        Some(range)
    }

    fn back_in_place(&self) -> Cut {
        Cut {
            target: self.first,
            ..*self
        }
    }
}

fn places((first, last): (Place, Place)) -> Vec<Place> {
    (first.0..=last.0)
        .flat_map(|row| (first.1..=last.1).map(move |col| (row, col)))
        .collect()
}

fn around(cells: impl Iterator<Item = Place>) -> Option<(Place, Place)> {
    cells.fold(None, |around, (row, col)| {
        let (first, last) = around.unwrap_or(((row, col), (row, col)));
        Some((
            (first.0.min(row), first.1.min(col)),
            (last.0.max(row), last.1.max(col)),
        ))
    })
}

// The four edges of a range, each with the step that leaves the range through it.
fn edges((first, last): (Place, Place)) -> impl Iterator<Item = ((Place, Place), Place)> {
    [
        ((first, (first.0, last.1)), (-1, 0)),
        (((last.0, first.1), last), (1, 0)),
        ((first, (last.0, first.1)), (0, -1)),
        (((first.0, last.1), last), (0, 1)),
    ]
    .into_iter()
}

#[derive(Clone, Debug)]
enum Content {
    Number(i32),
    Reads(usize, Option<Place>, bool),
    Sums(usize, Option<(Place, Place)>),
}

const LOST: &str = "#REF!";

impl Content {
    fn text(&self) -> String {
        match *self {
            Content::Number(number) => number.to_string(),
            Content::Reads(shape, cell, absolute) => {
                let cell = cell.map_or(LOST.to_string(), |cell| name(cell, absolute));
                match shape {
                    0 => format!("={cell}*2*50%"),
                    1 => format!("=2*-{cell}"),
                    2 => format!("=IF({cell}=1,\"a\"\"b\",FALSE)"),
                    3 => format!("=LAMBDA(x,[y],IF(ISOMITTED(y),x,x+y))({cell})"),
                    _ => format!("=LET(a,{cell},(a+1)*2)"),
                }
            }
            Content::Sums(shape, range) => {
                let range = range.map_or(LOST.to_string(), |(first, last)| {
                    format!("{}:{}", name(first, false), name(last, false))
                });
                match shape {
                    0 => format!("=SUM({range},{{1,2}})"),
                    1 => format!("=SUM({{1,2;-3,4.5}},{range})"),
                    _ => format!("=COUNT({range},{{1;2}})%"),
                }
            }
        }
    }

    fn after(&self, cut: &Cut) -> Content {
        match *self {
            Content::Number(_) => self.clone(),
            Content::Reads(shape, cell, absolute) => {
                let cell = cell.and_then(|cell| cut.after((cell, cell)));
                Content::Reads(shape, cell.map(|(first, _)| first), absolute)
            }
            Content::Sums(shape, range) => {
                Content::Sums(shape, range.and_then(|range| cut.after(range)))
            }
        }
    }
}

type Cells = BTreeMap<Place, Content>;

fn cells_after(cells: &Cells, cut: &Cut) -> Cells {
    let mut after: Cells = cells
        .iter()
        .filter(|(place, _)| !cut.holds(**place) && !cut.overwrites(**place))
        .map(|(place, content)| (*place, content.after(cut)))
        .collect();
    after.extend(
        cells
            .iter()
            .filter(|(place, _)| cut.holds(**place))
            .map(|(place, content)| (cut.landed(*place), content.after(cut))),
    );
    after
}

fn place(side: i64) -> impl Strategy<Value = Place> {
    (0..side, 0..side)
}

fn corners(a: Place, b: Place) -> (Place, Place) {
    ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)))
}

// A formula only reads rows above its own, so the cells start without a cycle.
fn content() -> impl Strategy<Value = Content> {
    prop_oneof![
        (-9i32..9).prop_map(Content::Number),
        (0usize..5, place(SIDE), any::<bool>()).prop_map(|(shape, cell, absolute)| Content::Reads(
            shape,
            Some(cell),
            absolute
        )),
        (0usize..3, place(SIDE), place(SIDE)).prop_map(|(shape, a, b)| {
            let (first, (row, col)) = corners(a, b);
            Content::Sums(shape, Some((first, (row, col + 1))))
        }),
    ]
}

fn reads_above(row: i64, content: &Content) -> bool {
    match content {
        Content::Number(_) => true,
        Content::Reads(_, cell, _) => cell.is_some_and(|cell| cell.0 < row),
        Content::Sums(_, range) => range.is_some_and(|(_, last)| last.0 < row),
    }
}

fn cells() -> impl Strategy<Value = Cells> {
    prop::collection::btree_map(place(SIDE), content(), 4..20).prop_map(|cells| {
        cells
            .into_iter()
            .map(|(place, content)| {
                if reads_above(place.0, &content) {
                    (place, content)
                } else {
                    (place, Content::Number(1))
                }
            })
            .collect()
    })
}

fn cut() -> impl Strategy<Value = Cut> {
    (place(SIDE), place(SIDE), place(REACH - SIDE + 1)).prop_map(|(a, b, target)| {
        let (first, last) = corners(a, b);
        Cut {
            first,
            last,
            target,
        }
    })
}

fn book_with(cells: &Cells) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    // A copy stops at the last cell in use, so this keeps every cut whole.
    book.set_input(SHEET, pos((REACH + 5, REACH + 5)), "end")
        .unwrap();
    for (place, content) in cells {
        book.set_input(SHEET, pos(*place), &content.text()).unwrap();
    }
    book
}

fn inputs(book: &Workbook) -> BTreeMap<Place, String> {
    (0..REACH + SIDE)
        .flat_map(|row| (0..REACH + SIDE).map(move |col| (row, col)))
        .map(|place| (place, book.input(SHEET, pos(place))))
        .filter(|(_, input)| !input.is_empty())
        .collect()
}

fn values(book: &Workbook) -> Vec<String> {
    (0..REACH + SIDE)
        .flat_map(|row| (0..REACH + SIDE).map(move |col| (row, col)))
        .map(|place| book.cell(SHEET, pos(place)).text)
        .collect()
}

fn written(cells: &Cells) -> BTreeMap<Place, String> {
    cells
        .iter()
        .map(|(place, content)| (*place, content.text()))
        .collect()
}

fn paste_cut(book: &mut Workbook, range: Range, sheet: SheetId, target: CellPos) {
    let copied = book.copy(SHEET, range).unwrap();
    book.paste(sheet, target, &copied, true).unwrap();
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn a_cut_changes_only_the_references_it_moves_or_overwrites(cells in cells(), cut in cut()) {
        let mut book = book_with(&cells);
        let before = written(&cells);
        prop_assert_eq!(&inputs(&book), &before);
        let shown = values(&book);

        paste_cut(&mut book, Range::new(pos(cut.first), pos(cut.last)), SHEET, pos(cut.target));
        let after = written(&cells_after(&cells, &cut));
        prop_assert_eq!(&inputs(&book), &after);

        book.undo().unwrap();
        prop_assert_eq!(&inputs(&book), &before);
        prop_assert_eq!(&values(&book), &shown);
        book.redo().unwrap();
        prop_assert_eq!(&inputs(&book), &after);
    }
}

fn sheet_xml(path: &Path) -> String {
    part(path, "xl/worksheets/sheet1.xml")
}

fn part(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut xml = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

#[test]
fn a_cut_in_an_opened_file_is_saved_with_its_formulas_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cut.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for row in 0..3u32 {
        sheet.write_number(row, 0, f64::from(row + 1)).unwrap();
    }
    sheet
        .write_formula(
            0,
            2,
            Formula::new("=SUM(LARGE(A1:A3,{1,2}))").set_result("5"),
        )
        .unwrap();
    sheet
        .write_formula(1, 2, Formula::new("=SUM({1,2;3,4})*2*50%").set_result("10"))
        .unwrap();
    // The writer drops a brace that ends the formula.
    sheet
        .write_array_formula(0, 3, 2, 4, "=(A1:A3*{1,2})")
        .unwrap();
    source.save(&path).unwrap();

    let mut book = open_xlsx(&path).unwrap().workbook;
    let expected =
        ["C1", "C2", "D1"].map(|cell| book.input(SHEET, at(cell)).replace("A1:A3", "H1:H3"));
    assert!(expected[0].contains("H1:H3"), "{}", expected[0]);
    let check = |book: &Workbook| {
        for (cell, input) in ["C1", "C2", "D1"].into_iter().zip(&expected) {
            assert_eq!(&book.input(SHEET, at(cell)), input);
        }
        assert_eq!(book.cell(SHEET, at("E3")).text, "6");
    };
    paste_cut(&mut book, Range::new(at("A1"), at("A3")), SHEET, at("H1"));
    check(&book);

    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    let xml = sheet_xml(&path);
    assert!(xml.contains("t=\"array\""), "{xml}");
    assert!(xml.contains("ref=\"D1:E3\""), "{xml}");
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        check(&open_xlsx_with(&path, reader).unwrap().workbook);
    }
}

#[test]
fn a_cut_array_formula_is_saved_whole_and_part_of_it_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("arrays.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for row in 0..3u32 {
        sheet.write_number(row, 0, f64::from(row + 1)).unwrap();
    }
    sheet.write_array_formula(0, 3, 2, 3, "=A1:A3*2").unwrap();
    source.save(&path).unwrap();

    let mut book = open_xlsx(&path).unwrap().workbook;
    let (before, shown) = (inputs(&book), values(&book));
    for (range, target) in [(("D1", "D2"), "F1"), (("A3", "A3"), "D2")] {
        let copied = book
            .copy(SHEET, Range::new(at(range.0), at(range.1)))
            .unwrap();
        let refused = book.paste(SHEET, at(target), &copied, true).unwrap_err();
        assert!(
            refused.to_string().contains("part of an array formula"),
            "{refused}"
        );
        assert_eq!(inputs(&book), before);
        assert_eq!(values(&book), shown);
        assert_eq!(book.undo_depth(), 0);
    }

    let check = |book: &Workbook| {
        assert_eq!(book.input(SHEET, at("F2")), "=A1:A3*2");
        for (cell, text) in [("F2", "2"), ("F3", "4"), ("F4", "6"), ("D1", "")] {
            assert_eq!(book.cell(SHEET, at(cell)).text, text, "{cell}");
        }
    };
    paste_cut(&mut book, Range::new(at("D1"), at("D3")), SHEET, at("F2"));
    check(&book);
    book.undo().unwrap();
    assert_eq!(inputs(&book), before);
    assert_eq!(values(&book), shown);
    book.redo().unwrap();
    check(&book);

    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    let xml = sheet_xml(&path);
    assert!(xml.contains("t=\"array\""), "{xml}");
    assert!(xml.contains("ref=\"F2:F4\""), "{xml}");
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        check(&open_xlsx_with(&path, reader).unwrap().workbook);
    }
}

#[test]
fn a_cut_to_another_sheet_keeps_every_formula_on_the_cells_it_read() {
    let mut book = Workbook::new_empty().unwrap();
    let other = book.add_sheet().unwrap();
    for (cell, input) in [
        ("A1", "7"),
        ("B1", "=SUM(A1,{1,2})+C1"),
        ("C1", "1"),
        ("D1", "=A1*50%"),
    ] {
        book.set_input(SHEET, at(cell), input).unwrap();
    }

    paste_cut(&mut book, Range::new(at("A1"), at("B1")), other, at("C3"));
    let moved = |book: &Workbook| {
        assert_eq!(book.input(other, at("D3")), "=SUM(C3,{1,2})+Sheet1!C1");
        assert_eq!(book.cell(other, at("D3")).text, "11");
        assert_eq!(book.input(SHEET, at("D1")), "=Sheet2!C3*50%");
        assert_eq!(book.cell(SHEET, at("D1")).text, "3.5");
    };
    moved(&book);
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, at("B1")), "=SUM(A1,{1,2})+C1");
    assert_eq!(book.input(SHEET, at("D1")), "=A1*50%");
    assert_eq!(book.cell(SHEET, at("D1")).text, "3.5");
    book.redo().unwrap();
    moved(&book);
}

#[test]
fn a_conditional_format_cut_to_another_sheet_is_saved_in_both() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rule.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for row in 0..5 {
        sheet.write_number(row, 0, f64::from(row) + 1.0).unwrap();
    }
    let rule = ConditionalFormatFormula::new()
        .set_rule("=A1>$A$2")
        .set_format(Format::new().set_bold());
    sheet.add_conditional_format(0, 0, 4, 0, &rule).unwrap();
    source.add_worksheet();
    source.save(&path).unwrap();

    let mut book = open_xlsx(&path).unwrap().workbook;
    paste_cut(
        &mut book,
        Range::new(at("A2"), at("A3")),
        SheetId(1),
        at("C2"),
    );
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    let left = part(&path, "xl/worksheets/sheet1.xml");
    assert!(left.contains("sqref=\"A1 A4:A5\""), "{left}");
    assert!(left.contains("A1&gt;Sheet2!$C$2"), "{left}");
    let moved = part(&path, "xl/worksheets/sheet2.xml");
    assert!(moved.contains("sqref=\"C2:C3\""), "{moved}");
    assert!(moved.contains("C2&gt;$A$2"), "{moved}");
}

fn columns(first: &str, last: &str) -> Range {
    Range::new(at(&format!("{first}1")), at(&format!("{last}1048576")))
}

fn row(number: u32) -> Range {
    Range::new(at(&format!("A{number}")), at(&format!("XFD{number}")))
}

fn book_of(cells: &[(&str, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, input) in cells {
        book.set_input(SHEET, at(cell), input).unwrap();
    }
    book
}

fn assert_inputs(book: &Workbook, sheet: SheetId, expected: &[(&str, &str)]) {
    for (cell, input) in expected {
        assert_eq!(book.input(sheet, at(cell)), *input, "{cell}");
    }
}

// As in Excel (#721): the column moves whole, so what reads all of it, or a cell under its last
// one, follows it, and nothing stays in the column it lands on.
#[test]
fn a_column_cut_whole_takes_the_references_to_all_of_it() {
    let before = [
        ("A1", "1"),
        ("A2", "2"),
        ("A5", "=ROWS(A:A)"),
        ("D9", "9"),
        ("F1", "=SUM(A1:A3)"),
        ("F2", "=ROWS(A:A)"),
        ("F3", "=A100"),
        ("F4", "=ROWS(B:B)"),
    ];
    let after = [
        ("A1", ""),
        ("A5", ""),
        ("D1", "1"),
        ("D2", "2"),
        ("D5", "=ROWS(D:D)"),
        ("D9", ""),
        ("F1", "=SUM(D1:D3)"),
        ("F2", "=ROWS(D:D)"),
        ("F3", "=D100"),
        ("F4", "=ROWS(B:B)"),
    ];
    let mut book = book_of(&before);
    paste_cut(&mut book, columns("A", "A"), SHEET, at("D1"));
    assert_inputs(&book, SHEET, &after);
    assert_eq!(book.cell(SHEET, at("F1")).text, "3");
    book.undo().unwrap();
    assert_inputs(&book, SHEET, &before);
    book.redo().unwrap();
    assert_inputs(&book, SHEET, &after);
}

#[test]
fn a_row_cut_whole_takes_the_references_to_all_of_it() {
    let mut book = book_of(&[("A1", "1"), ("B1", "2"), ("G8", "9"), ("F5", "=SUM(1:1)")]);
    paste_cut(&mut book, row(1), SHEET, at("A8"));
    let after = [("A8", "1"), ("G8", ""), ("F5", "=SUM(8:8)")];
    assert_inputs(&book, SHEET, &after);
    assert_eq!(book.cell(SHEET, at("F5")).text, "3");
}

#[test]
fn a_column_cut_whole_to_another_sheet_leaves_nothing_of_the_one_there() {
    let mut book = book_of(&[("A1", "1"), ("A2", "2"), ("F1", "=SUM(A:A)")]);
    let other = book.add_sheet().unwrap();
    for (cell, input) in [("D1", "7"), ("D9", "9"), ("E9", "8")] {
        book.set_input(other, at(cell), input).unwrap();
    }
    let kept = Range::new(at("D9"), at("E9"));
    book.apply_style(other, kept, StyleChange::Bold(true))
        .unwrap();
    let bold = |book: &Workbook, cell: &str| book.cell(other, at(cell)).style.bold;

    paste_cut(&mut book, columns("A", "A"), other, at("D1"));
    let after = [("D1", "1"), ("D2", "2"), ("D9", ""), ("E9", "8")];
    assert_inputs(&book, other, &after);
    assert_inputs(&book, SHEET, &[("A1", ""), ("F1", "=SUM(Sheet2!D:D)")]);
    assert_eq!(book.cell(SHEET, at("F1")).text, "3");
    assert!(!bold(&book, "D9") && bold(&book, "E9"));

    book.undo().unwrap();
    assert_inputs(&book, other, &[("D1", "7"), ("D2", ""), ("D9", "9")]);
    assert_inputs(&book, SHEET, &[("A1", "1"), ("F1", "=SUM(A:A)")]);
    assert!(bold(&book, "D9"));
    book.redo().unwrap();
    assert_inputs(&book, other, &after);
}

#[test]
fn columns_cut_whole_to_the_left_leave_nothing_of_the_ones_there() {
    let mut book = book_of(&[("B1", "2"), ("D1", "4"), ("E1", "5"), ("F1", "6")]);
    paste_cut(&mut book, columns("F", "Z"), SHEET, at("A1"));
    let after = [("A1", "6"), ("B1", ""), ("D1", ""), ("E1", ""), ("F1", "")];
    assert_inputs(&book, SHEET, &after);
    book.undo().unwrap();
    assert_inputs(&book, SHEET, &[("A1", ""), ("B1", "2"), ("F1", "6")]);
}

#[test]
fn a_column_cut_whole_lands_only_from_the_first_row() {
    let mut book = book_of(&[("A1", "1"), ("F1", "=SUM(A:A)")]);
    let copied = book.copy(SHEET, columns("A", "A")).unwrap();
    assert!(book.paste(SHEET, at("D2"), &copied, true).is_err());
    assert_inputs(
        &book,
        SHEET,
        &[("A1", "1"), ("D2", ""), ("F1", "=SUM(A:A)")],
    );
}

#[test]
fn a_name_of_a_whole_column_follows_its_cut_into_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("name.xlsx");
    let mut source = Source::new();
    source.add_worksheet().write_number(0, 0, 1.0).unwrap();
    source.define_name("All", "=Sheet1!$A:$A").unwrap();
    source.save(&path).unwrap();

    let mut book = open_xlsx(&path).unwrap().workbook;
    paste_cut(&mut book, columns("A", "A"), SHEET, at("D1"));
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    let workbook = part(&path, "xl/workbook.xml");
    assert!(workbook.contains(">Sheet1!$D:$D<"), "{workbook}");
}

#[test]
fn a_name_of_a_whole_row_follows_its_cut_and_still_reads_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("name.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    sheet.write_number(0, 0, 1.0).unwrap();
    sheet
        .write_formula(4, 0, Formula::new("=SUM(All)"))
        .unwrap();
    source.define_name("All", "=Sheet1!$1:$1").unwrap();
    source.save(&path).unwrap();

    let mut book = open_xlsx(&path).unwrap().workbook;
    paste_cut(&mut book, row(1), SHEET, at("A8"));
    book.set_input(SHEET, at("B8"), "2").unwrap();
    assert_eq!(book.cell(SHEET, at("A5")).text, "3");
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    let workbook = part(&path, "xl/workbook.xml");
    assert!(workbook.contains(">Sheet1!$8:$8<"), "{workbook}");
}

// Whether a cell the column has no entry for shows as bold, and the width of the column.
fn look(book: &Workbook, sheet: SheetId, column: &str) -> (bool, Option<f32>) {
    let bold = book.cell(sheet, at(&format!("{column}20"))).style.bold;
    let col = at(&format!("{column}1")).col;
    let sizes = book.sizes(sheet);
    let width = sizes
        .columns
        .iter()
        .find(|span| (span.first..=span.last).contains(&col))
        .map(|span| span.width);
    (bold, width)
}

#[test]
fn the_width_and_the_format_of_a_column_go_with_its_cut() {
    for same_sheet in [true, false] {
        let mut book = book_of(&[("A1", "1")]);
        let target = if same_sheet {
            SHEET
        } else {
            book.add_sheet().unwrap()
        };
        book.set_column_width(SHEET, at("A1").col, 150.0).unwrap();
        book.apply_style(SHEET, columns("A", "A"), StyleChange::Bold(true))
            .unwrap();
        book.set_column_width(target, at("D1").col, 40.0).unwrap();
        paste_cut(&mut book, columns("A", "A"), target, at("D1"));
        assert_eq!(look(&book, target, "D"), (true, Some(150.0)));
        assert_eq!(look(&book, SHEET, "A"), (false, None));
        book.undo().unwrap();
        assert_eq!(look(&book, target, "D"), (false, Some(40.0)));
        assert_eq!(look(&book, SHEET, "A"), (true, Some(150.0)));
        book.redo().unwrap();
        assert_eq!(look(&book, target, "D"), (true, Some(150.0)));
        assert_eq!(look(&book, SHEET, "A"), (false, None));
    }
}

#[test]
fn the_height_and_the_format_of_a_row_go_with_its_cut() {
    let mut book = book_of(&[("A1", "1")]);
    book.set_row_height(SHEET, at("A1").row, 50.0).unwrap();
    book.apply_style(SHEET, row(1), StyleChange::Bold(true))
        .unwrap();
    paste_cut(&mut book, row(1), SHEET, at("A8"));
    let bold = |book: &Workbook, cell: &str| book.cell(SHEET, at(cell)).style.bold;
    let heights = |book: &Workbook| {
        let rows = book.sizes(SHEET).rows.into_iter();
        rows.map(|(row, height)| (row.get() + 1, height))
            .collect::<Vec<_>>()
    };
    assert!(bold(&book, "H8") && !bold(&book, "H1"));
    assert_eq!(heights(&book), [(8, 50.0)]);
    book.undo().unwrap();
    assert!(!bold(&book, "H8") && bold(&book, "H1"));
    assert_eq!(heights(&book), [(1, 50.0)]);
}

#[test]
fn columns_cut_whole_onto_themselves_and_the_next_one_move_together() {
    let before = [
        ("A1", "1"),
        ("B1", "=A1+1"),
        ("C1", "3"),
        ("D1", "4"),
        ("H1", "=SUM(A:C)"),
    ];
    let mut book = book_of(&before);
    paste_cut(&mut book, columns("A", "C"), SHEET, at("B1"));
    let after = [
        ("A1", ""),
        ("B1", "1"),
        ("C1", "=B1+1"),
        ("D1", "3"),
        ("H1", "=SUM(B:D)"),
    ];
    assert_inputs(&book, SHEET, &after);
    assert_eq!(book.cell(SHEET, at("H1")).text, "6");
    book.undo().unwrap();
    assert_inputs(&book, SHEET, &before);
    book.redo().unwrap();
    assert_inputs(&book, SHEET, &after);
}

// The array is wholly in the column that is replaced, and reaches past what lands on it. The rule
// stays, as Excel keeps it under cut cells that bring none (#721).
#[test]
fn an_array_of_the_column_a_cut_lands_on_is_gone_and_a_rule_stays() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("array.xlsx");
    let mut source = Source::new();
    let first = source.add_worksheet();
    first.write_number(0, 0, 1.0).unwrap();
    first.write_number(1, 0, 2.0).unwrap();
    let second = source.add_worksheet();
    second
        .write_array_formula(1, 3, 4, 3, "{=ROW(A2:A5)}")
        .unwrap();
    let rule = ConditionalFormatFormula::new()
        .set_rule("=D2>9")
        .set_format(Format::new().set_bold());
    second.add_conditional_format(1, 3, 8, 3, &rule).unwrap();
    source.save(&path).unwrap();

    let mut book = open_xlsx(&path).unwrap().workbook;
    let other = SheetId(1);
    let array = book.input(other, at("D2"));
    assert!(!array.is_empty());
    paste_cut(&mut book, columns("A", "A"), other, at("D1"));
    let after = [("D1", "1"), ("D2", "2"), ("D3", ""), ("D5", "")];
    assert_inputs(&book, other, &after);
    let copy = dir.path().join("copy.xlsx");
    save_xlsx(book.save_snapshot(&copy, SaveTarget::Copy).unwrap()).unwrap();
    let saved = part(&copy, "xl/worksheets/sheet2.xml");
    assert!(saved.contains("sqref=\"D2:D9\""), "{saved}");

    book.undo().unwrap();
    assert_eq!(book.input(other, at("D2")), array);
    assert_eq!(book.cell(other, at("D5")).text, "5");
    assert_eq!(book.input(SHEET, at("A2")), "2");
}
