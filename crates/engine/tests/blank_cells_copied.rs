// Spec: a copied block lands whole. Its blank cells past the used area of the sheet clear the
// cells they land on, as its other blank cells do (#1211).
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use zenkai_engine::{Blanks, Engine, EngineError, Orientation, PasteContent, Workbook};
use zenkai_types::{CellPos, Range, SheetId, StyleChange};

const DATA: SheetId = SheetId(0);

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn range(text: &str) -> Range {
    Range::parse_a1(text).unwrap()
}

// A1:D6 holds its own addresses, in bold, and F5 and F6 hold 5 and 6. Nothing is below row 6.
fn book() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = (1..=6)
        .map(|row| {
            ["a", "b", "c", "d"]
                .map(|col| format!("{col}{row}"))
                .to_vec()
        })
        .collect();
    book.set_inputs(DATA, at("A1"), &rows).unwrap();
    book.apply_style(DATA, range("A1:D6"), StyleChange::Bold(true))
        .unwrap();
    book.set_input(DATA, at("F5"), "5").unwrap();
    book.set_input(DATA, at("F6"), "6").unwrap();
    book
}

fn texts(book: &Workbook, cells: &str) -> Vec<String> {
    range(cells)
        .positions()
        .map(|pos| book.cell(DATA, pos).text)
        .collect()
}

fn is_bold(book: &Workbook, cell: &str) -> bool {
    book.cell(DATA, at(cell)).style.bold
}

fn whole(book: &Workbook) -> Vec<(String, bool)> {
    range("A1:H8")
        .positions()
        .map(|pos| {
            let cell = book.cell(DATA, pos);
            (book.input(DATA, pos), cell.style.bold)
        })
        .collect()
}

// Runs `paste`, and asks that one undo takes it back whole and that redo brings it again.
fn in_one_step(book: &mut Workbook, paste: impl FnOnce(&mut Workbook)) {
    let (before, depth) = (whole(book), book.undo_depth());
    paste(book);
    let after = whole(book);
    assert_eq!(book.undo_depth(), depth + 1);
    book.undo().unwrap();
    assert_eq!(whole(book), before);
    book.redo().unwrap();
    assert_eq!(whole(book), after);
}

fn special(
    book: &mut Workbook,
    source: &str,
    target: &str,
    content: PasteContent,
    orientation: Orientation,
    blanks: Blanks,
) {
    let copied = book.copy(DATA, range(source)).unwrap();
    book.paste_special(DATA, range(target), &copied, content, orientation, blanks)
        .unwrap();
}

#[test]
fn blank_cells_from_beside_the_data_clear_where_they_land() {
    let mut book = book();
    in_one_step(&mut book, |book| {
        let copied = book.copy(DATA, range("J1:L4")).unwrap();
        book.paste(DATA, at("A1"), &copied, false).unwrap();
    });
    assert!(texts(&book, "A1:C4").iter().all(String::is_empty));
    assert!(!is_bold(&book, "A1") && !is_bold(&book, "C4"));
    assert_eq!(texts(&book, "D1:D4"), ["d1", "d2", "d3", "d4"]);
    assert_eq!(texts(&book, "A5:C5"), ["a5", "b5", "c5"]);
    assert!(is_bold(&book, "D4") && is_bold(&book, "A5"));
}

#[test]
fn a_block_that_ends_past_the_data_lands_whole_from_any_sheet() {
    for other_sheet in [false, true] {
        let mut book = book();
        let source = if other_sheet {
            let other = book.add_sheet().unwrap();
            book.set_input(other, at("F5"), "5").unwrap();
            book.set_input(other, at("F6"), "6").unwrap();
            other
        } else {
            DATA
        };
        in_one_step(&mut book, |book| {
            let copied = book.copy(source, range("F5:G8")).unwrap();
            book.paste(DATA, at("A1"), &copied, false).unwrap();
        });
        assert_eq!(texts(&book, "A1:A5"), ["5", "6", "", "", "a5"]);
        assert_eq!(texts(&book, "B1:B5"), ["", "", "", "", "b5"]);
        assert_eq!(texts(&book, "C1:C4"), ["c1", "c2", "c3", "c4"]);
        assert!(!is_bold(&book, "A4") && is_bold(&book, "A5"));
    }
}

#[test]
fn a_cut_that_ends_past_the_data_lands_whole_and_its_references_follow() {
    let mut book = book();
    book.set_input(DATA, at("H1"), "=SUM(F5:F8)").unwrap();
    book.set_input(DATA, at("H2"), "=F8").unwrap();
    in_one_step(&mut book, |book| {
        let copied = book.copy(DATA, range("F5:F8")).unwrap();
        book.paste(DATA, at("A2"), &copied, true).unwrap();
    });
    assert_eq!(texts(&book, "A1:A6"), ["a1", "5", "6", "", "", "a6"]);
    assert_eq!(texts(&book, "F5:F6"), ["", ""]);
    assert_eq!(book.input(DATA, at("H1")), "=SUM(A2:A5)");
    assert_eq!(book.input(DATA, at("H2")), "=A5");
    assert_eq!(book.cell(DATA, at("H1")).text, "11");
}

#[test]
fn a_cut_lands_over_its_own_cells() {
    let mut book = book();
    in_one_step(&mut book, |book| {
        let copied = book.copy(DATA, range("A3:A8")).unwrap();
        book.paste(DATA, at("A2"), &copied, true).unwrap();
    });
    assert_eq!(
        texts(&book, "A1:A7"),
        ["a1", "a3", "a4", "a5", "a6", "", ""]
    );
    assert!(is_bold(&book, "A5") && !is_bold(&book, "A6"));
}

#[test]
fn a_cut_that_does_not_fit_whole_is_refused() {
    let mut book = book();
    let before = whole(&book);
    let copied = book.copy(DATA, range("F5:F8")).unwrap();
    let pasted = book.paste(DATA, at("A1048574"), &copied, true);
    assert!(matches!(pasted, Err(EngineError::PastSheetEdge)));
    assert_eq!(whole(&book), before);
}

#[test]
fn a_block_repeats_with_the_size_it_was_copied_with() {
    for content in [PasteContent::All, PasteContent::Formulas] {
        let mut book = book();
        in_one_step(&mut book, |book| {
            let (as_copied, paste) = (Orientation::AsCopied, Blanks::Paste);
            special(book, "F5:F7", "A1:B6", content, as_copied, paste);
        });
        for column in ["A1:A6", "B1:B6"] {
            assert_eq!(texts(&book, column), ["5", "6", "", "5", "6", ""]);
        }
        assert_eq!(texts(&book, "C3"), ["c3"]);
        assert_eq!(is_bold(&book, "A3"), content == PasteContent::Formulas);
    }
}

#[test]
fn one_cell_of_data_in_a_block_does_not_fill_the_rest_of_it() {
    let mut book = book();
    book.set_input(DATA, at("F6"), "=F5*2").unwrap();
    let (as_copied, paste) = (Orientation::AsCopied, Blanks::Paste);
    special(
        &mut book,
        "F6:F8",
        "B2:B4",
        PasteContent::All,
        as_copied,
        paste,
    );
    assert_eq!(book.input(DATA, at("B2")), "=B1*2");
    assert_eq!(texts(&book, "B3:B5"), ["", "", "b5"]);
}

#[test]
fn a_block_turned_over_clears_past_its_data_and_only_what_it_covers() {
    let mut book = book();
    in_one_step(&mut book, |book| {
        let (turned, paste) = (Orientation::Transposed, Blanks::Paste);
        special(book, "F5:F7", "A1:C1", PasteContent::All, turned, paste);
    });
    assert_eq!(texts(&book, "A1:D1"), ["5", "6", "", "d1"]);
    assert!(!is_bold(&book, "C1") && is_bold(&book, "D1") && is_bold(&book, "C2"));
}

#[test]
fn formats_alone_and_skipped_blanks_keep_the_contents() {
    let mut book = book();
    let as_copied = Orientation::AsCopied;
    let (formats, all) = (PasteContent::Formats, PasteContent::All);
    special(
        &mut book,
        "F5:F8",
        "A1:A4",
        formats,
        as_copied,
        Blanks::Paste,
    );
    assert_eq!(texts(&book, "A1:A4"), ["a1", "a2", "a3", "a4"]);
    assert!(!is_bold(&book, "A4") && is_bold(&book, "A5"));
    special(&mut book, "F5:F8", "B1:B4", all, as_copied, Blanks::Skip);
    assert_eq!(texts(&book, "B1:B4"), ["5", "6", "b3", "b4"]);
    assert!(is_bold(&book, "B4"));
}

#[test]
fn formats_that_skip_blanks_stay_past_the_data() {
    for (orientation, target, last) in [
        (Orientation::AsCopied, "B1:B4", "B4"),
        (Orientation::Transposed, "A1:D1", "D1"),
    ] {
        let mut book = book();
        let (formats, skip) = (PasteContent::Formats, Blanks::Skip);
        special(&mut book, "F5:F8", target, formats, orientation, skip);
        assert!(!is_bold(&book, &target[..2]));
        assert!(is_bold(&book, last), "{target}");
    }
}

#[test]
fn a_text_with_a_quote_keeps_it_under_the_formats_of_a_blank_cell() {
    let mut book = book();
    book.set_input(DATA, at("A4"), "'=1+1").unwrap();
    in_one_step(&mut book, |book| {
        let (as_copied, paste) = (Orientation::AsCopied, Blanks::Paste);
        special(
            book,
            "F5:F8",
            "A1:A4",
            PasteContent::Formats,
            as_copied,
            paste,
        );
    });
    assert!(!is_bold(&book, "A4"));
    assert_eq!(book.input(DATA, at("A4")), "'=1+1");
}

#[test]
fn blank_cells_over_part_of_an_array_are_refused_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("array.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet
        .write_array_formula(3, 0, 5, 0, "=ROW(A1:A3)")
        .unwrap();
    for row in [4, 5] {
        sheet.write_number(row, 5, f64::from(row + 1)).unwrap();
    }
    source.save(&path).unwrap();
    for cut in [false, true] {
        let mut book = zenkai_engine::open_xlsx(&path).unwrap().workbook;
        let (before, depth) = (whole(&book), book.undo_depth());
        let copied = book.copy(DATA, range("F5:F8")).unwrap();
        assert!(book.paste(DATA, at("A1"), &copied, cut).is_err());
        assert_eq!(whole(&book), before, "cut: {cut}");
        assert_eq!(book.undo_depth(), depth);
    }
}

#[test]
fn a_whole_column_clears_what_is_below_its_data() {
    for cut in [false, true] {
        let mut book = book();
        let other = book.add_sheet().unwrap();
        book.set_input(other, at("C1"), "one").unwrap();
        in_one_step(&mut book, |book| {
            let copied = book.copy(other, range("C1:C1048576")).unwrap();
            book.paste(DATA, at("B1"), &copied, cut).unwrap();
        });
        assert_eq!(texts(&book, "B1:B6"), ["one", "", "", "", "", ""]);
        assert!(!is_bold(&book, "B6"), "cut: {cut}");
        assert_eq!(texts(&book, "A6:C6"), ["a6", "", "c6"]);
    }
}

fn is_italic(book: &Workbook, cell: &str) -> bool {
    book.cell(DATA, at(cell)).style.italic
}

// The book above, with the whole column F in italics.
fn book_with_an_italic_column() -> Workbook {
    let mut book = book();
    book.apply_style(DATA, range("F1:F1048576"), StyleChange::Italic(true))
        .unwrap();
    book
}

// Measured in Excel, as the tests below.
#[test]
fn blank_cells_bring_the_format_of_their_column() {
    for cut in [false, true] {
        let mut book = book_with_an_italic_column();
        in_one_step(&mut book, |book| {
            let copied = book.copy(DATA, range("F5:F8")).unwrap();
            book.paste(DATA, at("B1"), &copied, cut).unwrap();
        });
        assert_eq!(texts(&book, "B1:B5"), ["5", "6", "", "", "b5"]);
        for cell in ["B3", "B4"] {
            assert!(is_italic(&book, cell) && !is_bold(&book, cell), "{cell}");
        }
        assert!(!is_italic(&book, "B5") && is_bold(&book, "B5"));
    }
}

#[test]
fn blank_cells_bring_the_format_of_their_row() {
    let mut book = book();
    book.apply_style(DATA, range("A8:XFD8"), StyleChange::Italic(true))
        .unwrap();
    let copied = book.copy(DATA, range("J7:J8")).unwrap();
    book.paste(DATA, at("B1"), &copied, false).unwrap();
    assert!(!is_italic(&book, "B1") && !is_bold(&book, "B1"));
    assert!(is_italic(&book, "B2") && !is_bold(&book, "B2"));
}

#[test]
fn blank_cells_lose_the_format_of_the_column_they_land_on() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(DATA, at("F1"), "1").unwrap();
    book.apply_style(DATA, range("A1:A1048576"), StyleChange::Bold(true))
        .unwrap();
    let copied = book.copy(DATA, range("F1:F4")).unwrap();
    book.paste(DATA, at("A1"), &copied, false).unwrap();
    assert!(!is_bold(&book, "A4"));
    assert!(is_bold(&book, "A5"));
}

#[test]
fn a_copy_keeps_its_blank_formats_after_a_paste_over_it() {
    let mut book = book_with_an_italic_column();
    let copied = book.copy(DATA, range("F5:F8")).unwrap();
    book.set_input(DATA, at("J1"), "j1").unwrap();
    let plain = book.copy(DATA, range("J5:J8")).unwrap();
    book.paste(DATA, at("F5"), &plain, false).unwrap();
    assert!(!is_italic(&book, "F8"));
    book.paste(DATA, at("B1"), &copied, false).unwrap();
    assert!(is_italic(&book, "B3") && is_italic(&book, "B4"));
}

#[test]
fn turned_over_blank_cells_and_formats_alone_bring_them_too() {
    let (all, formats) = (PasteContent::All, PasteContent::Formats);
    for content in [all, formats] {
        for (orientation, target, last) in [
            (Orientation::AsCopied, "B1", "B4"),
            (Orientation::Transposed, "A2", "D2"),
        ] {
            let mut book = book_with_an_italic_column();
            special(
                &mut book,
                "F5:F8",
                target,
                content,
                orientation,
                Blanks::Paste,
            );
            assert!(is_italic(&book, last) && !is_bold(&book, last), "{target}");
            let kept = !book.cell(DATA, at(last)).text.is_empty();
            assert_eq!(kept, content == formats, "{target}");
        }
    }
}

#[test]
fn a_block_over_a_selection_brings_its_blank_formats_to_every_repetition() {
    let mut book = book_with_an_italic_column();
    in_one_step(&mut book, |book| {
        let as_copied = Orientation::AsCopied;
        special(
            book,
            "F6:F7",
            "A1:B4",
            PasteContent::All,
            as_copied,
            Blanks::Paste,
        );
    });
    for (cell, text) in [("A1", "6"), ("A2", ""), ("B3", "6"), ("B4", "")] {
        assert_eq!(book.cell(DATA, at(cell)).text, text);
        assert!(is_italic(&book, cell), "{cell}");
    }
}

#[test]
fn a_whole_column_pasted_brings_its_format_to_the_end() {
    for from_the_dialog in [false, true] {
        let mut book = book_with_an_italic_column();
        in_one_step(&mut book, |book| {
            let column = "F1:F1048576";
            if from_the_dialog {
                let (all, as_copied) = (PasteContent::All, Orientation::AsCopied);
                special(book, column, "B1", all, as_copied, Blanks::Paste);
            } else {
                let copied = book.copy(DATA, range(column)).unwrap();
                book.paste(DATA, at("B1"), &copied, false).unwrap();
            }
        });
        assert_eq!(texts(&book, "B1:B6"), ["", "", "", "", "5", "6"]);
        for cell in ["B1", "B6", "B7", "B1048576"] {
            assert!(is_italic(&book, cell) && !is_bold(&book, cell), "{cell}");
        }
        assert!(!is_italic(&book, "A7") && !is_italic(&book, "C7"));
    }
}

#[test]
fn the_formats_of_a_whole_column_go_to_its_end_and_leave_the_contents() {
    let mut book = book();
    let other = book.add_sheet().unwrap();
    for cell in ["C1", "C2"] {
        book.set_input(other, at(cell), "x").unwrap();
    }
    let column = range("C1:C1048576");
    book.apply_style(other, column, StyleChange::Italic(true))
        .unwrap();
    // One beside the cells the copy holds and one below them.
    for quoted in ["B2", "B30"] {
        book.set_input(DATA, at(quoted), "'=1+1").unwrap();
    }
    let copied = book.copy(other, column).unwrap();
    in_one_step(&mut book, |book| {
        let (formats, as_copied) = (PasteContent::Formats, Orientation::AsCopied);
        book.paste_special(
            DATA,
            range("B1"),
            &copied,
            formats,
            as_copied,
            Blanks::Paste,
        )
        .unwrap();
    });
    assert_eq!(texts(&book, "B3:B6"), ["b3", "b4", "b5", "b6"]);
    for quoted in ["B2", "B30"] {
        assert_eq!(book.input(DATA, at(quoted)), "'=1+1");
    }
    for cell in ["B1", "B2", "B6", "B7", "B30", "B1048576"] {
        assert!(is_italic(&book, cell) && !is_bold(&book, cell), "{cell}");
    }
}

#[test]
fn the_formulas_of_a_whole_column_clear_to_the_end_and_leave_the_formats() {
    let mut book = book();
    let other = book.add_sheet().unwrap();
    book.set_input(other, at("C1"), "one").unwrap();
    let copied = book.copy(other, range("C1:C1048576")).unwrap();
    let (content, as_copied) = (PasteContent::Formulas, Orientation::AsCopied);
    book.paste_special(
        DATA,
        range("B1"),
        &copied,
        content,
        as_copied,
        Blanks::Paste,
    )
    .unwrap();
    assert_eq!(texts(&book, "B1:B6"), ["one", "", "", "", "", ""]);
    assert!(is_bold(&book, "B1") && is_bold(&book, "B6"));
}
