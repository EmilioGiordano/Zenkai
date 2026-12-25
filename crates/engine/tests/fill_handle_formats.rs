// Issue 797: the fill handle gives every cell the whole format of the source cell it repeats,
// as Excel does, and continues a lone dollar amount by one.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use zenkai_engine::{
    Engine, FillDirection, FillMode, FillOutlook, FilledDown, SaveTarget, Workbook, open_xlsx,
    save_xlsx,
};
use zenkai_types::{
    BorderPreset, CellPos, CellStyle, ColIdx, FontSize, HAlign, Range, Rgb, RowIdx, SheetId,
    ShownValues, StyleChange, ValueKind,
};

const SHEET: SheetId = SheetId(0);
const YELLOW: Rgb = Rgb(0x00FF_FF00);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn typed(cells: &[(&str, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (a1, text) in cells {
        book.set_input(SHEET, at(a1), text).unwrap();
    }
    book
}

fn extend(book: &mut Workbook, source: &str, target: &str, mode: FillMode) {
    book.extend(SHEET, range(source), range(target), mode)
        .unwrap();
}

fn shown(book: &Workbook, cells: &str) -> Vec<String> {
    range(cells)
        .positions()
        .map(|pos| book.cell(SHEET, pos).text)
        .collect()
}

fn style(book: &Workbook, a1: &str) -> CellStyle {
    book.cell(SHEET, at(a1)).style
}

fn paint(book: &mut Workbook, cells: &str, changes: Vec<StyleChange>) {
    for change in changes {
        book.apply_style(SHEET, range(cells), change).unwrap();
    }
}

#[test]
fn percents_and_dollars_fill_down_as_in_excel() {
    for (cells, expected) in [
        (vec!["10%"], ["10%", "10%", "10%", "10%", "10%"]),
        (vec!["10%", "20%"], ["10%", "20%", "30%", "40%", "50%"]),
        (vec!["$10"], ["$10", "$11", "$12", "$13", "$14"]),
        (vec!["$10", "$20"], ["$10", "$20", "$30", "$40", "$50"]),
        (
            vec!["$10.50"],
            ["$10.50", "$11.50", "$12.50", "$13.50", "$14.50"],
        ),
    ] {
        let mut book = Workbook::new_empty().unwrap();
        for (row, text) in (0..).zip(&cells) {
            let pos = CellPos::new(RowIdx::clamped(row), ColIdx::clamped(0));
            book.set_input(SHEET, pos, text).unwrap();
        }
        let source = format!("A1:A{}", cells.len());
        extend(&mut book, &source, "A1:A5", FillMode::Auto);
        assert_eq!(shown(&book, "A1:A5"), expected, "{cells:?}");
        assert_eq!(style(&book, "A5"), style(&book, "A1"), "{cells:?}");
        assert_eq!(book.cell(SHEET, at("A5")).kind, ValueKind::Number);
    }
}

#[test]
fn percents_and_dollars_fill_up_right_and_left_too() {
    let mut book = typed(&[("D4", "10%"), ("D5", "20%"), ("H4", "$10")]);
    extend(&mut book, "D4:D5", "D2:D5", FillMode::Auto);
    assert_eq!(shown(&book, "D2:D5"), ["-10%", "0%", "10%", "20%"]);
    extend(&mut book, "D4", "D4:F4", FillMode::Auto);
    assert_eq!(shown(&book, "D4:F4"), ["10%", "10%", "10%"]);
    extend(&mut book, "D4", "B4:D4", FillMode::Auto);
    assert_eq!(shown(&book, "B4:D4"), ["10%", "10%", "10%"]);

    extend(&mut book, "H4", "H2:H4", FillMode::Auto);
    assert_eq!(shown(&book, "H2:H4"), ["$8", "$9", "$10"]);
    extend(&mut book, "H4", "H4:J4", FillMode::Auto);
    assert_eq!(shown(&book, "H4:J4"), ["$10", "$11", "$12"]);
    extend(&mut book, "I4:J4", "I4:L4", FillMode::Auto);
    assert_eq!(shown(&book, "I4:L4"), ["$11", "$12", "$13", "$14"]);
}

#[test]
fn a_double_click_fills_percents_and_dollars_beside_data() {
    for (text, expected) in [("10%", ["10%", "10%"]), ("$10", ["$11", "$12"])] {
        let mut book = typed(&[("A1", "x"), ("A2", "x"), ("A3", "x"), ("B1", text)]);
        let filled = book
            .fill_down_to_data(SHEET, range("B1"), FillMode::Auto)
            .unwrap();
        assert!(matches!(filled, FilledDown::Filled { .. }));
        assert_eq!(shown(&book, "B2:B3"), expected);
        assert_eq!(shown(&book, "B4"), [""]);
    }
}

#[test]
fn a_lone_dollar_amount_counts_and_the_modifier_copies_it() {
    let mut book = typed(&[("A1", "$10"), ("B1", "10%"), ("C1", "€10")]);
    let outlook = |book: &Workbook, a1| book.fill_outlook(SHEET, range(a1), FillDirection::Down);
    assert_eq!(outlook(&book, "A1"), FillOutlook::Series);
    assert_eq!(outlook(&book, "B1"), FillOutlook::Copies);
    assert_eq!(outlook(&book, "C1"), FillOutlook::Copies);
    extend(&mut book, "A1:C1", "A1:C3", FillMode::Copy);
    assert_eq!(shown(&book, "A3:C3"), ["$10", "10%", "€10"]);
}

#[test]
fn a_formula_keeps_its_whole_format_shared_or_not() {
    let mut book = typed(&[("A1", "0.5"), ("A2", "0.25"), ("B1", "=A1"), ("C1", "=A1")]);
    book.set_input(SHEET, at("D1"), "=A1048576").unwrap();
    for cell in ["B1", "D1"] {
        book.set_number_format(SHEET, range(cell), "0%").unwrap();
        paint(&mut book, cell, vec![StyleChange::Fill(Some(YELLOW))]);
    }
    extend(&mut book, "B1:D1", "B1:D2", FillMode::Auto);
    assert_eq!(shown(&book, "B2:C2"), ["25%", "0.25"]);
    for (filled, source) in [("B2", "B1"), ("C2", "C1"), ("D2", "D1")] {
        assert_eq!(style(&book, filled), style(&book, source), "{filled}");
        assert!(book.input(SHEET, at(filled)).starts_with('='), "{filled}");
    }
}

#[test]
fn fonts_and_fills_are_repeated_cell_by_cell() {
    let mut book = typed(&[("A3", "1"), ("A4", "2"), ("B3", "x"), ("B4", "=A4")]);
    paint(
        &mut book,
        "A3",
        vec![
            StyleChange::Bold(true),
            StyleChange::FontSize(FontSize::from_whole_points(14)),
            StyleChange::Fill(Some(YELLOW)),
        ],
    );
    paint(
        &mut book,
        "A4:B4",
        vec![
            StyleChange::Italic(true),
            StyleChange::Align(HAlign::Center),
        ],
    );
    let before: Vec<_> = range("A1:B9")
        .positions()
        .map(|pos| book.cell(SHEET, pos))
        .collect();
    extend(&mut book, "A3:B4", "A3:B7", FillMode::Auto);
    extend(&mut book, "A3:B4", "A1:B4", FillMode::Auto);
    assert_eq!(shown(&book, "A1:A7"), ["-1", "0", "1", "2", "3", "4", "5"]);
    for column in ["A", "B"] {
        for (row, source) in [(1, 3), (2, 4), (5, 3), (6, 4), (7, 3)] {
            let filled = style(&book, &format!("{column}{row}"));
            assert_eq!(
                filled,
                style(&book, &format!("{column}{source}")),
                "{column}{row}"
            );
        }
    }
    book.undo().unwrap();
    book.undo().unwrap();
    let after: Vec<_> = range("A1:B9")
        .positions()
        .map(|pos| book.cell(SHEET, pos))
        .collect();
    assert_eq!(after, before);
}

// The style a cell shows takes in the borders of its neighbours, so only one with all four sides
// is the same wherever it is filled.
#[test]
fn borders_are_copied() {
    let mut book = typed(&[("B2", "10%")]);
    let boxed = vec![StyleChange::Borders(BorderPreset::Outside)];
    paint(&mut book, "B2", boxed);
    extend(&mut book, "B2", "B2:B4", FillMode::Auto);
    for a1 in ["B3", "B4"] {
        let style = style(&book, a1);
        assert!(
            style.border_top && style.border_left && style.border_bottom && style.border_right,
            "{a1}: {style:?}"
        );
    }
}

#[test]
fn a_number_formatted_as_text_later_stays_a_number() {
    let mut book = typed(&[("A1", "5"), ("B1", "=2+3"), ("B2", "TRUE")]);
    book.set_number_format(SHEET, range("A1:B2"), "@").unwrap();
    extend(&mut book, "A1", "A1:A2", FillMode::Auto);
    extend(&mut book, "B1:B2", "B1:B4", FillMode::Auto);
    for (filled, source) in [("A2", "A1"), ("B3", "B1"), ("B4", "B2")] {
        let [filled, source] = [filled, source].map(|a1| book.cell(SHEET, at(a1)));
        assert_eq!(filled, source);
        assert_eq!(filled.style.num_fmt, "@");
    }
}

#[test]
fn blank_cells_take_what_the_targets_held_and_pass_their_format() {
    let mut book = typed(&[("A1", "10%"), ("A4", "old"), ("C1", ""), ("C2", "$5")]);
    paint(&mut book, "A2", vec![StyleChange::Fill(Some(YELLOW))]);
    extend(&mut book, "A1:A2", "A1:A6", FillMode::Auto);
    assert_eq!(shown(&book, "A1:A6"), ["10%", "", "10%", "", "10%", ""]);
    assert_eq!(style(&book, "A3").fill, None);
    assert_eq!(style(&book, "A4").fill, Some(YELLOW));
    assert_eq!(style(&book, "A6").num_fmt, "general");

    extend(&mut book, "C1", "C1:C3", FillMode::Auto);
    assert_eq!(shown(&book, "C1:C3"), ["", "", ""]);
    assert_eq!(style(&book, "C2").num_fmt, "general");
}

#[test]
fn a_text_that_looks_like_a_percent_stays_a_text() {
    let mut book = typed(&[("A1", "'10%"), ("C1", "'$10")]);
    book.set_number_format(SHEET, range("B1"), "@").unwrap();
    book.set_input(SHEET, at("B1"), "10%").unwrap();
    extend(&mut book, "A1:C1", "A1:C3", FillMode::Auto);
    assert_eq!(shown(&book, "A3:B3"), ["10%", "10%"]);
    for a1 in ["A2", "A3", "B2", "B3", "C2", "C3"] {
        assert_eq!(book.cell(SHEET, at(a1)).kind, ValueKind::Text, "{a1}");
    }
    assert_eq!(style(&book, "B3").num_fmt, "@");
    assert_eq!(style(&book, "A3").num_fmt, "general");
}

#[test]
fn what_the_targets_were_formatted_as_changes_neither_value_nor_format() {
    let mut book = typed(&[("A1", "10%"), ("B1", "$10"), ("C1", "'007"), ("D1", "5")]);
    book.set_number_format(SHEET, range("E1"), "@").unwrap();
    book.set_input(SHEET, at("E1"), "007").unwrap();
    book.set_number_format(SHEET, range("A2:D3"), "@").unwrap();
    book.set_number_format(SHEET, range("E2:E3"), "0%").unwrap();
    extend(&mut book, "A1:E1", "A1:E3", FillMode::Copy);
    assert_eq!(shown(&book, "A3:E3"), ["10%", "$10", "007", "5", "007"]);
    for column in ["A", "B", "C", "D", "E"] {
        let [source, filled] = [1, 3].map(|row| book.cell(SHEET, at(&format!("{column}{row}"))));
        assert_eq!(filled, source, "{column}");
    }
    extend(&mut book, "E1", "E1:E3", FillMode::Auto);
    assert_eq!(shown(&book, "E2:E3"), ["008", "009"]);
    assert_eq!(book.cell(SHEET, at("E3")).kind, ValueKind::Text);
}

#[test]
fn a_fill_is_one_undo_step_that_gives_the_old_formats_back() {
    let mut book = typed(&[("A1", "$10"), ("A2", "$20"), ("A3", "old")]);
    paint(&mut book, "A3", vec![StyleChange::Bold(true)]);
    let cells = |book: &Workbook| -> Vec<_> {
        range("A1:A6")
            .positions()
            .map(|pos| (book.input(SHEET, pos), book.cell(SHEET, pos)))
            .collect()
    };
    let before = cells(&book);
    extend(&mut book, "A1:A2", "A1:A5", FillMode::Auto);
    let filled = cells(&book);
    assert_eq!(shown(&book, "A3:A6"), ["$30", "$40", "$50", ""]);
    book.undo().unwrap();
    assert_eq!(cells(&book), before);
    book.redo().unwrap();
    assert_eq!(cells(&book), filled);
}

#[test]
fn filled_formats_survive_a_save_over_the_same_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = typed(&[("A1", "10%"), ("A2", "20%"), ("B1", "$10"), ("C1", "x")]);
    paint(
        &mut book,
        "C1",
        vec![
            StyleChange::Fill(Some(YELLOW)),
            StyleChange::Borders(BorderPreset::Outside),
        ],
    );
    std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();

    let mut book = open_xlsx(&path).unwrap().workbook;
    extend(&mut book, "A1:A2", "A1:A4", FillMode::Auto);
    extend(&mut book, "B1:C1", "B1:C4", FillMode::Auto);
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    let reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(shown(&reopened, "A1:A4"), ["10%", "20%", "30%", "40%"]);
    assert_eq!(shown(&reopened, "B1:B4"), ["$10", "$11", "$12", "$13"]);
    assert_eq!(style(&reopened, "C4"), style(&reopened, "C1"));
    assert_eq!(style(&reopened, "C4").fill, Some(YELLOW));
}

#[test]
fn rows_a_filter_hides_keep_their_format() {
    let mut book = typed(&[
        ("A1", "Name"),
        ("A2", "x"),
        ("A3", "x"),
        ("A4", "y"),
        ("A5", "x"),
        ("A6", "x"),
        ("C2", "10%"),
        ("C3", "$5"),
    ]);
    book.toggle_auto_filter(SHEET, range("A1:A6")).unwrap();
    let only_x = ShownValues {
        values: vec!["x".to_string()],
        blanks: false,
    };
    book.set_column_filter(SHEET, ColIdx::clamped(0), Some(only_x))
        .unwrap();
    extend(&mut book, "C2:C3", "C2:C6", FillMode::Copy);
    assert_eq!(shown(&book, "C2:C6"), ["10%", "$5", "", "$5", "10%"]);
    assert_eq!(style(&book, "C4").num_fmt, "general");
}

#[test]
fn a_fill_over_part_of_an_array_changes_no_format() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("array.xlsx");
    let mut file = rust_xlsxwriter::Workbook::new();
    file.add_worksheet()
        .write_array_formula(2, 1, 5, 1, "{=D3:D6*2}")
        .unwrap();
    file.save(&path).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(SHEET, at("A1"), "10%").unwrap();
    book.set_input(SHEET, at("B1"), "$10").unwrap();
    let before = shown(&book, "A1:B6");
    let depth = book.undo_depth();
    let filled = book.extend(SHEET, range("A1:B1"), range("A1:B4"), FillMode::Auto);
    assert!(filled.is_err());
    assert_eq!(shown(&book, "A1:B6"), before);
    assert_eq!(style(&book, "A2").num_fmt, "general");
    assert_eq!(book.undo_depth(), depth);
}

#[test]
fn a_long_column_takes_its_formats_and_gives_them_back() {
    const LAST: i64 = 100_000;
    let mut book = typed(&[("A1", "10%"), ("A2", "20%"), ("B1", "$1"), ("C1", "7")]);
    paint(&mut book, "A2", vec![StyleChange::Fill(Some(YELLOW))]);
    let end = CellPos::new(RowIdx::clamped(LAST - 1), ColIdx::clamped(2));
    let target = Range::new(at("A1"), end);
    let first = range("A1:C2");
    book.extend(SHEET, first, target, FillMode::Copy).unwrap();
    for row in [3, 50_001, LAST - 1, LAST] {
        let source = 2 - row % 2;
        for column in ["A", "B", "C"] {
            assert_eq!(
                book.cell(SHEET, at(&format!("{column}{row}"))),
                book.cell(SHEET, at(&format!("{column}{source}"))),
                "{column}{row}"
            );
        }
    }
    book.undo().unwrap();
    assert_eq!(style(&book, "A100000").num_fmt, "general");
    assert_eq!(style(&book, "A3").num_fmt, "general");
}

fn content() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "",
        "10%",
        "$10",
        "5",
        "2.5",
        "'007",
        "'10%",
        "Item 1",
        "x",
        "3/15/2024",
        "10:30",
        "TRUE",
        "=$H$1+1",
        "=1/0",
    ])
}

fn format() -> impl Strategy<Value = Option<&'static str>> {
    prop::sample::select(vec![
        None,
        Some("0.00%"),
        Some("$#,##0.00"),
        Some("@"),
        Some("m/d/yyyy"),
        Some("general"),
    ])
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn every_filled_cell_has_the_format_of_the_cell_it_repeats(
        cells in prop::collection::vec((content(), format(), any::<bool>()), 1..4),
        targets in prop::collection::vec((content(), format()), 6),
        side in 0..4_i64,
        extra in 1..5_i64,
        mode in prop::sample::select(vec![FillMode::Auto, FillMode::Copy, FillMode::Series]),
    ) {
        // The source starts at offset 6 of the line, with room on both sides.
        let down = side < 2;
        let place = |offset: i64| if down {
            CellPos::new(RowIdx::clamped(offset), ColIdx::clamped(9))
        } else {
            CellPos::new(RowIdx::clamped(9), ColIdx::clamped(offset + 10))
        };
        let length = cells.len() as i64;
        let mut book = Workbook::new_empty().unwrap();
        for (offset, (text, code)) in (0..).zip(&targets) {
            let offset = if side % 2 == 0 { 6 + length + offset } else { offset };
            book.set_input(SHEET, place(offset), text).unwrap();
            if let Some(code) = code {
                book.set_number_format(SHEET, Range::single(place(offset)), code).unwrap();
            }
        }
        for (offset, (text, code, bold)) in (6..).zip(&cells) {
            let cell = Range::single(place(offset));
            book.set_input(SHEET, cell.start, text).unwrap();
            if let Some(code) = code {
                book.set_number_format(SHEET, cell, code).unwrap();
            }
            book.apply_style(SHEET, cell, StyleChange::Bold(*bold)).unwrap();
        }
        let line = |book: &Workbook| -> Vec<_> {
            (0..20)
                .map(|offset| (book.input(SHEET, place(offset)), book.cell(SHEET, place(offset))))
                .collect()
        };
        let before = line(&book);
        let source = Range::new(place(6), place(5 + length));
        let (first, last) = if side % 2 == 0 { (6, 5 + length + extra) } else { (6 - extra, 5 + length) };
        book.extend(SHEET, source, Range::new(place(first), place(last)), mode).unwrap();
        let filled = line(&book);
        for offset in 0..20 {
            let index = offset as usize;
            if (first..=last).contains(&offset) {
                let from = (6 + (offset - 6).rem_euclid(length)) as usize;
                prop_assert_eq!(&filled[index].1.style, &before[from].1.style, "offset {}", offset);
                if mode == FillMode::Copy {
                    prop_assert_eq!(&filled[index], &before[from], "offset {}", offset);
                }
            } else {
                prop_assert_eq!(&filled[index], &before[index], "offset {}", offset);
            }
        }
        book.undo().unwrap();
        prop_assert_eq!(line(&book), before);
        book.redo().unwrap();
        prop_assert_eq!(line(&book), filled);
    }
}
