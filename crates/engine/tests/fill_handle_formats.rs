// Issue 797: the fill handle gives every cell the whole format of the source cell it repeats,
// as Excel does, and continues a lone dollar amount by one.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use zenkai_engine::{
    Engine, FillDirection, FillMode, FillOutlook, FilledDown, SaveTarget, Workbook, open_xlsx,
    save_xlsx,
};
use zenkai_types::{
    BorderPreset, CellPos, CellStyle, CellView, ColIdx, FontSize, HAlign, Range, Rgb, RowIdx,
    SheetId, ShownValues, StyleChange, ValueKind,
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

fn along(across: bool, line: &str) -> Range {
    let area = range(line);
    if !across {
        return area;
    }
    let turned = |pos: CellPos| {
        CellPos::new(
            RowIdx::clamped(i64::from(pos.col.get())),
            ColIdx::clamped(i64::from(pos.row.get())),
        )
    };
    Range::new(turned(area.start), turned(area.end))
}

// The formula takes the format of the cells it reads when it is typed. Set to General later, its
// copies are General too, in every direction and whether or not they share the formula.
#[test]
fn a_general_formula_over_formatted_cells_stays_general() {
    for (late, early) in [("1/10/2026", "1/2/2026"), ("20%", "10%"), ("$20", "$10")] {
        for (across, source, target) in [
            (false, "C3:C4", "C3:C7"),
            (false, "C3:C4", "C1:C4"),
            (false, "C3", "C3:C7"),
            (false, "C3", "C1:C3"),
            (true, "C3:C4", "C3:C7"),
            (true, "C3:C4", "C1:C4"),
            (true, "C3", "C3:C7"),
            (true, "C3", "C1:C3"),
        ] {
            for added in ["", "+SUM({0})"] {
                let mut book = Workbook::new_empty().unwrap();
                for (cells, text) in [("A1:A7", early), ("B1:B7", late)] {
                    for pos in along(across, cells).positions() {
                        book.set_input(SHEET, pos, text).unwrap();
                    }
                }
                for cell in ["3", "4"] {
                    let [read_early, read_late, held] = ["A", "B", "C"]
                        .map(|column| along(across, &format!("{column}{cell}")).start);
                    let formula = format!("={read_late}-{read_early}{added}");
                    book.set_input(SHEET, held, &formula).unwrap();
                }
                let (source, target) = (along(across, source), along(across, target));
                assert_ne!(book.cell(SHEET, source.start).style.num_fmt, "general");
                book.set_number_format(SHEET, along(across, "C3:C4"), "general")
                    .unwrap();
                let held = book.cell(SHEET, source.start);
                book.extend(SHEET, source, target, FillMode::Auto).unwrap();
                for pos in target.positions() {
                    let filled = book.cell(SHEET, pos);
                    assert_eq!(filled, held, "{pos} from {source}, {late} {added}");
                }
            }
        }
    }
}

fn everything(book: &Workbook, cells: &str) -> Vec<(String, CellView)> {
    range(cells)
        .positions()
        .map(|pos| (book.input(SHEET, pos), book.cell(SHEET, pos)))
        .collect()
}

#[test]
fn a_refused_fill_changes_neither_the_cells_nor_the_undo_list() {
    // As long as Excel allows: the copy in row 11 reads C11, one character more.
    let longest = format!("=\"{}\"&C9", "x".repeat(8_192 - 6));
    let mut book = typed(&[("A8", "10%"), ("A9", "20%"), ("B8", "x"), ("B11", "old")]);
    book.set_input(SHEET, at("B9"), &longest).unwrap();
    paint(&mut book, "A10:B11", vec![StyleChange::Italic(true)]);
    book.set_input(SHEET, at("E1"), "undone").unwrap();
    book.undo().unwrap();
    let before = everything(&book, "A8:B12");
    let depth = book.undo_depth();
    let refused = book.extend(SHEET, range("A8:B9"), range("A8:B11"), FillMode::Auto);
    assert!(refused.is_err());
    assert_eq!(everything(&book, "A8:B12"), before);
    assert_eq!(book.undo_depth(), depth);
    book.redo().unwrap();
    assert_eq!(book.input(SHEET, at("E1")), "undone");

    let fits = book.extend(SHEET, range("B8:B9"), range("B6:B9"), FillMode::Auto);
    assert!(fits.is_ok(), "the source itself is within the limit");
}

#[test]
fn formats_of_rows_and_columns_are_passed_on_and_covered() {
    let mut book = typed(&[("A1", "0.1"), ("C1", "x"), ("E1", "0.5")]);
    let whole = |first: &str, last: &str| Range::new(at(first), at(last));
    for column in [whole("A1", "A1048576"), whole("E1", "E1048576")] {
        book.set_number_format(SHEET, column, "0%").unwrap();
    }
    book.apply_style(SHEET, whole("A5", "XFD5"), StyleChange::Bold(true))
        .unwrap();
    let before = everything(&book, "A1:H7");

    extend(&mut book, "A1", "A1:B1", FillMode::Auto);
    assert_eq!(shown(&book, "A1:B1"), ["10%", "10%"]);
    // E2 is not in the file: it shows the format of its column.
    extend(&mut book, "E1:E2", "E1:F2", FillMode::Auto);
    assert_eq!(style(&book, "F2").num_fmt, "0%");
    // C2 is General, so the cells it fills under a bold row are not bold.
    extend(&mut book, "C1:C2", "C1:C6", FillMode::Auto);
    assert_eq!(shown(&book, "C1:C6"), ["x", "", "x", "", "x", ""]);
    assert_eq!(style(&book, "C5"), style(&book, "C1"));
    assert!(style(&book, "D5").bold);
    // A5 is bold and has no value, and the cells below pass its row's format on.
    extend(&mut book, "A5", "A5:A7", FillMode::Auto);
    assert!(style(&book, "A7").bold);

    for _ in 0..4 {
        book.undo().unwrap();
    }
    assert_eq!(everything(&book, "A1:H7"), before);
    for _ in 0..4 {
        book.redo().unwrap();
    }
    assert_eq!(style(&book, "C5"), style(&book, "C1"));
    assert!(style(&book, "A7").bold);
}

#[test]
fn a_fill_over_merged_cells_writes_each_one_and_keeps_the_merge() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("merged.xlsx");
    let mut file = rust_xlsxwriter::Workbook::new();
    let plain = rust_xlsxwriter::Format::new();
    file.add_worksheet()
        .merge_range(2, 0, 3, 0, "old", &plain)
        .unwrap();
    file.save(&path).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(SHEET, at("A1"), "10%").unwrap();
    book.set_input(SHEET, at("A2"), "20%").unwrap();
    extend(&mut book, "A1:A2", "A1:A5", FillMode::Auto);
    assert_eq!(shown(&book, "A1:A5"), ["10%", "20%", "30%", "40%", "50%"]);
    assert_eq!(book.merged(SHEET), [range("A3:A4")]);
    book.undo().unwrap();
    assert_eq!(shown(&book, "A1:A5"), ["10%", "20%", "old", "", ""]);
    assert_eq!(book.merged(SHEET), [range("A3:A4")]);
}

#[test]
fn a_text_with_an_apostrophe_under_the_text_format_is_copied_whole() {
    for (cells, source, target) in [(1, "A1", "A1:A2"), (2, "A1:A2", "A1:A4")] {
        let mut book = Workbook::new_empty().unwrap();
        for pos in range("A1:A2").positions().take(cells) {
            book.set_input(SHEET, pos, "'007").unwrap();
            book.set_number_format(SHEET, Range::single(pos), "@")
                .unwrap();
        }
        let before = everything(&book, "A1:A4");
        extend(&mut book, source, target, FillMode::Copy);
        let filled = everything(&book, target);
        assert!(filled.iter().all(|cell| *cell == before[0]), "{filled:?}");
        book.undo().unwrap();
        assert_eq!(everything(&book, "A1:A4"), before);
        book.redo().unwrap();
        assert_eq!(everything(&book, target), filled);
    }
}

// What the text is, and what the formula bar shows.
fn texts(book: &Workbook, cells: &str) -> Vec<(String, String)> {
    range(cells)
        .positions()
        .map(|pos| {
            let cell = book.cell(SHEET, pos);
            assert_eq!(cell.kind, ValueKind::Text, "{pos}");
            (cell.text, book.input(SHEET, pos))
        })
        .collect()
}

#[test]
fn a_series_of_texts_keeps_the_apostrophe_apart_from_the_text() {
    // Typed in a General cell the apostrophe is a mark, also when the cell is Text later; typed
    // in a cell that is Text already it is part of the text.
    #[derive(Clone, Copy, Debug)]
    enum Format {
        General,
        TextLater,
        TextBefore,
    }
    for (format, mark) in [
        (Format::General, "'"),
        (Format::TextLater, "'"),
        (Format::TextBefore, ""),
    ] {
        for (typed, filled) in [
            (vec!["'007"], ["008", "009", "010"]),
            (vec!["'007", "'009"], ["011", "013", "015"]),
        ] {
            for mode in [FillMode::Auto, FillMode::Series] {
                let mut book = Workbook::new_empty().unwrap();
                for (pos, text) in range("A1:A2").positions().zip(&typed) {
                    if matches!(format, Format::TextBefore) {
                        book.set_number_format(SHEET, Range::single(pos), "@")
                            .unwrap();
                    }
                    book.set_input(SHEET, pos, text).unwrap();
                    if matches!(format, Format::TextLater) {
                        book.set_number_format(SHEET, Range::single(pos), "@")
                            .unwrap();
                    }
                }
                let last = typed.len();
                let source = format!("A1:A{last}");
                let rest = format!("A{}:A{}", last + 1, last + 3);
                let before = everything(&book, "A1:A6");
                extend(&mut book, &source, &format!("A1:A{}", last + 3), mode);
                let expected = filled.map(|digits| {
                    let input = format!("'{digits}");
                    let text = if mark.is_empty() {
                        input.clone()
                    } else {
                        digits.to_string()
                    };
                    (text, input)
                });
                assert_eq!(
                    texts(&book, &rest),
                    expected,
                    "{format:?} {typed:?} {mode:?}"
                );
                assert_eq!(style(&book, "A4"), style(&book, "A1"));
                let after = everything(&book, "A1:A6");
                book.undo().unwrap();
                assert_eq!(everything(&book, "A1:A6"), before);
                book.redo().unwrap();
                assert_eq!(everything(&book, "A1:A6"), after);
            }
        }
    }
}

#[test]
fn numbers_written_in_scientific_notation_keep_their_format() {
    for number in ["0.000001", "10000000000000000"] {
        for code in ["general", "0.000000"] {
            for source in ["A1", "A1:A2"] {
                for mode in [FillMode::Auto, FillMode::Copy, FillMode::Series] {
                    let mut book = typed(&[("A1", number), ("A2", number)]);
                    book.set_number_format(SHEET, range("A1:A2"), code).unwrap();
                    let first = book.cell(SHEET, at("A1"));
                    extend(&mut book, source, "A1:A4", mode);
                    for cell in ["A3", "A4"].map(|a1| book.cell(SHEET, at(a1))) {
                        assert_eq!(cell.style, first.style, "{number} {code} {source} {mode:?}");
                        if mode == FillMode::Copy {
                            assert_eq!(cell, first, "{number} {code} {source}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn values_of_a_spill_or_an_array_under_the_text_format_stay_values() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("array.xlsx");
    let mut file = rust_xlsxwriter::Workbook::new();
    file.add_worksheet()
        .write_array_formula(0, 1, 2, 1, "{=A1:A3}")
        .unwrap();
    file.save(&path).unwrap();
    let mut spilled = Workbook::new_empty().unwrap();
    spilled.set_input(SHEET, at("B1"), "=A1:A3").unwrap();
    for mut book in [spilled, open_xlsx(&path).unwrap().workbook] {
        for (a1, text) in [("A1", "1"), ("A2", "2"), ("A3", "TRUE")] {
            book.set_input(SHEET, at(a1), text).unwrap();
        }
        book.set_number_format(SHEET, range("B2:B3"), "@").unwrap();
        extend(&mut book, "B2:B3", "B2:C3", FillMode::Auto);
        let [number, logical] = ["C2", "C3"].map(|a1| book.cell(SHEET, at(a1)));
        assert_eq!((number.kind, number.number), (ValueKind::Number, Some(2.0)));
        assert_eq!(logical.kind, ValueKind::Boolean);
        assert_eq!([number.style.num_fmt, logical.style.num_fmt], ["@", "@"]);
    }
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
        "0.000001",
        "10000000000000000",
        "'007",
        "'10%",
        "Item 1",
        "x",
        "3/15/2024",
        "10:30",
        "TRUE",
        "=$H$1+1",
        "=$H$2",
        "=$H$2-$H$3",
        "=$H$4*2",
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

// What a cell holds whatever its number format, which also decides how a number reads.
fn held(book: &Workbook, pos: CellPos) -> (ValueKind, Option<f64>, Option<String>, Option<String>) {
    let (cell, input) = (book.cell(SHEET, pos), book.input(SHEET, pos));
    let is_number = cell.kind == ValueKind::Number && !input.starts_with('=');
    let text = (cell.kind == ValueKind::Text).then_some(cell.text);
    (cell.kind, cell.number, (!is_number).then_some(input), text)
}

// The mode that fills the same values when every format is General, as a lone dollar amount or
// whole date counts only by its format. `None` for the other numbers with a date or time among
// them, which have no such mode; `typed_dates_paths` and the date tests cover those.
fn mode_without_formats(book: &Workbook, source: Range, mode: FillMode) -> Option<FillMode> {
    let cells: Vec<CellView> = source
        .positions()
        .map(|pos| book.cell(SHEET, pos))
        .collect();
    let all_numbers = source.positions().zip(&cells).all(|(pos, cell)| {
        cell.kind == ValueKind::Number && !book.input(SHEET, pos).starts_with('=')
    });
    let is_moment = |cell: &CellView| cell.style.num_fmt.contains(['y', 'h']);
    if mode == FillMode::Copy || !all_numbers {
        return Some(mode);
    }
    if let [lone] = cells.as_slice() {
        let is_whole_date = lone
            .number
            .is_some_and(|n| n.fract() == 0.0 && (5.0..100_000.0).contains(&n));
        if lone.style.num_fmt.contains('$') || (is_moment(lone) && is_whole_date) {
            return Some(FillMode::Series);
        }
    }
    (!cells.iter().any(is_moment)).then_some(mode)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 192, ..ProptestConfig::default() })]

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
        let mut book = typed(&[("H1", "3"), ("H2", "3/15/2024"), ("H3", "10%"), ("H4", "$7")]);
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
        let general_mode = mode_without_formats(&book, source, mode);
        let mut general = typed(&[("H1", "3"), ("H2", "3/15/2024"), ("H3", "10%"), ("H4", "$7")]);
        for (offset, (text, ..)) in (6..).zip(&cells) {
            general.set_input(SHEET, place(offset), text).unwrap();
        }
        general.set_number_format(SHEET, source, "general").unwrap();
        let (first, last) = if side % 2 == 0 { (6, 5 + length + extra) } else { (6 - extra, 5 + length) };
        let target = Range::new(place(first), place(last));
        book.extend(SHEET, source, target, mode).unwrap();
        let filled = line(&book);
        if let Some(general_mode) = general_mode {
            general.extend(SHEET, source, target, general_mode).unwrap();
            for pos in target.positions() {
                prop_assert_eq!(held(&book, pos), held(&general, pos), "value of {}", pos);
            }
        }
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
