use std::io::{Cursor, Read, Write};
use std::time::Instant;

use ironcalc::base::cf_types::{CfRuleInput, Cfvo, ColorScaleThreshold};
use ironcalc::base::types::Color;
use proptest::prelude::*;
use zenkai_types::{
    CellPos, CellStyle, ColIdx, NumberFormat, Range, Rgb, RowIdx, SheetId, StyleChange,
};

use crate::error::EngineError;
use crate::file::open_xlsx;
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn style_2x2(book: &mut Workbook, sheet: SheetId) {
    book.apply_style(sheet, range("A1"), StyleChange::Bold(true))
        .unwrap();
    book.apply_style(sheet, range("B1"), StyleChange::Italic(true))
        .unwrap();
    book.apply_style(sheet, range("A2"), StyleChange::Fill(Some(Rgb(0xFF_EE_AA))))
        .unwrap();
    book.apply_style(
        sheet,
        range("B2"),
        StyleChange::NumberFormat(NumberFormat::Percent),
    )
    .unwrap();
}

#[test]
fn paint_format_tiles_2x2_onto_4x4_keeps_values_and_undoes_in_one_step() {
    let mut book = Workbook::new_empty().unwrap();
    let sheet = SheetId(0);
    style_2x2(&mut book, sheet);
    book.set_input(sheet, pos("D4"), "10").unwrap();
    book.set_input(sheet, pos("E5"), "=D4*3").unwrap();
    book.apply_style(sheet, range("D4"), StyleChange::Underline(true))
        .unwrap();
    let before_d4 = book.cell(sheet, pos("D4")).style;

    let src = [
        [
            book.cell(sheet, pos("A1")).style,
            book.cell(sheet, pos("B1")).style,
        ],
        [
            book.cell(sheet, pos("A2")).style,
            book.cell(sheet, pos("B2")).style,
        ],
    ];

    let painted = book
        .paint_format(sheet, range("A1:B2"), sheet, range("D4:G7"))
        .unwrap();
    assert_eq!(painted, range("D4:G7"));
    assert_eq!(book.input(sheet, pos("D4")), "10");
    assert_eq!(book.input(sheet, pos("E5")), "=D4*3");
    assert_eq!(book.cell(sheet, pos("E5")).text, "3000.00%");

    for dr in 0..4u32 {
        for dc in 0..4u16 {
            let at = CellPos::new(
                RowIdx::clamped(i64::from(3 + dr)),
                ColIdx::clamped(i64::from(3 + dc)),
            );
            assert_eq!(
                book.cell(sheet, at).style,
                src[(dr % 2) as usize][(dc % 2) as usize],
                "{at}"
            );
        }
    }

    book.undo().unwrap();
    assert_eq!(book.cell(sheet, pos("D4")).style, before_d4);
    assert!(!book.cell(sheet, pos("E4")).style.italic);
    assert_eq!(book.cell(sheet, pos("D5")).style.fill, None);
    assert_eq!(book.input(sheet, pos("D4")), "10");
    assert_eq!(book.input(sheet, pos("E5")), "=D4*3");

    book.redo().unwrap();
    assert_eq!(book.cell(sheet, pos("D4")).style, src[0][0]);
    assert_eq!(book.cell(sheet, pos("G7")).style, src[1][1]);
}

#[test]
fn paint_format_no_op_records_no_undo_step_or_format_edit() {
    let mut book = Workbook::new_empty().unwrap();
    let sheet = SheetId(0);
    let before = book.format_edits();
    book.paint_format(sheet, range("A1:B2"), sheet, range("D4:G7"))
        .unwrap();
    assert!(!book.model.can_undo());
    assert_eq!(book.format_edits().numbers, before.numbers);
    assert_eq!(book.format_edits().other, before.other);

    book.set_input(sheet, pos("A1"), "hello").unwrap();
    book.apply_style(sheet, range("A1"), StyleChange::Bold(true))
        .unwrap();
    let after_style = book.format_edits();
    book.paint_format(sheet, range("A1"), sheet, range("A1"))
        .unwrap();
    assert_eq!(book.format_edits().numbers, after_style.numbers);
    assert_eq!(book.format_edits().other, after_style.other);
    book.undo().unwrap();
    assert!(!book.cell(sheet, pos("A1")).style.bold);
    assert_eq!(book.input(sheet, pos("A1")), "hello");

    book.apply_style(sheet, range("A1"), StyleChange::Bold(true))
        .unwrap();
    let before_paint = book.format_edits();
    book.paint_format(sheet, range("A1"), sheet, range("C3"))
        .unwrap();
    let after_paint = book.format_edits();
    assert_eq!(after_paint.numbers, before_paint.numbers + 1);
    assert_eq!(after_paint.other, before_paint.other + 1);
}

#[test]
fn paint_format_refuses_past_sheet_edge_without_mutating() {
    let mut book = Workbook::new_empty().unwrap();
    let sheet = SheetId(0);
    let col_b = range("B1:B1048576");
    book.apply_style(sheet, col_b, StyleChange::Bold(true))
        .unwrap();
    let err = book
        .paint_format(sheet, col_b, sheet, range("D5"))
        .unwrap_err();
    assert!(matches!(err, EngineError::PastSheetEdge));
    assert!(!book.cell(sheet, pos("D5")).style.bold);
}

#[test]
fn paint_format_refuses_a_non_uniform_source_onto_whole_columns_without_mutating() {
    let mut book = Workbook::new_empty().unwrap();
    let sheet = SheetId(0);
    book.apply_style(sheet, range("B1"), StyleChange::Bold(true))
        .unwrap();
    book.apply_style(sheet, range("B2"), StyleChange::Italic(true))
        .unwrap();
    let err = book
        .paint_format(sheet, range("B1:B2"), sheet, range("D1:D1048576"))
        .unwrap_err();
    assert!(matches!(err, EngineError::PaintPatternNotSupported));
    assert!(!book.cell(sheet, pos("D1")).style.bold);
}

#[test]
fn paint_format_refuses_more_than_a_million_cells_without_mutating() {
    let mut book = Workbook::new_empty().unwrap();
    let sheet = SheetId(0);
    book.apply_style(sheet, range("A1"), StyleChange::Bold(true))
        .unwrap();
    let err = book
        .paint_format(sheet, range("A1"), sheet, range("B2:ALN1001"))
        .unwrap_err();
    assert!(matches!(err, EngineError::PaintTooManyCells));
    assert!(!book.cell(sheet, pos("B2")).style.bold);
}

#[test]
fn paint_format_leaves_conditional_formatting_merges_and_data_validation_untouched() {
    let mut book = Workbook::new_empty().unwrap();
    let sheet = SheetId(0);
    book.set_input(sheet, pos("A1"), "1").unwrap();
    book.set_input(sheet, pos("B1"), "2").unwrap();
    book.apply_style(sheet, range("A1"), StyleChange::Bold(true))
        .unwrap();
    book.apply_style(sheet, range("A1"), StyleChange::Fill(Some(Rgb(0xCC_EE_FF))))
        .unwrap();
    let cf_rule = CfRuleInput::ColorScale {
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
    };
    book.model
        .add_conditional_formatting(0, "A1:D4", cf_rule)
        .unwrap();
    let cf_before = book.model.get_conditional_formatting_list(0).unwrap();

    let base_bytes = book.to_xlsx().unwrap();
    let patched_bytes = inject_merge_and_validation(&base_bytes);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("painted.xlsx");
    std::fs::write(&path, &patched_bytes).unwrap();

    let mut opened = open_xlsx(&path).unwrap().workbook;
    let merges_before = opened.merged(sheet);
    assert_eq!(merges_before, vec![range("D1:E1")]);
    let cf_opened = opened.model.get_conditional_formatting_list(0).unwrap();
    assert_eq!(cf_opened.len(), cf_before.len());
    assert_eq!(cf_opened[0].range, "A1:D4");

    opened
        .paint_format(sheet, range("A1"), sheet, range("D1:E2"))
        .unwrap();
    assert_eq!(opened.merged(sheet), merges_before);
    let cf_after = opened.model.get_conditional_formatting_list(0).unwrap();
    assert_eq!(cf_after, cf_opened);
    assert!(opened.cell(sheet, pos("D1")).style.bold);
    assert_eq!(
        opened.cell(sheet, pos("E2")).style.fill,
        Some(Rgb(0xCC_EE_FF))
    );

    let snapshot = opened.save_snapshot(&path, SaveTarget::Document).unwrap();
    save_xlsx(snapshot).unwrap();
    let reopened = open_xlsx(&path).unwrap().workbook;
    assert!(reopened.cell(sheet, pos("D1")).style.bold);
    assert_eq!(
        reopened.cell(sheet, pos("E2")).style.fill,
        Some(Rgb(0xCC_EE_FF))
    );
    assert_eq!(reopened.merged(sheet), merges_before);
    assert_eq!(
        reopened.model.get_conditional_formatting_list(0).unwrap(),
        cf_opened
    );

    let saved_xml = read_sheet1_xml(&std::fs::read(&path).unwrap());
    assert!(saved_xml.contains("<dataValidations"), "{saved_xml}");
    assert!(saved_xml.contains("sqref=\"A1:D4\""), "{saved_xml}");
}

fn read_sheet1_xml(xlsx: &[u8]) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(xlsx)).unwrap();
    let mut xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn inject_merge_and_validation(xlsx: &[u8]) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(xlsx)).unwrap();
    let mut out = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut out);
        for index in 0..archive.len() {
            let mut file = archive.by_index(index).unwrap();
            let name = file.name().to_string();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).unwrap();
            if name == "xl/worksheets/sheet1.xml" {
                let xml = String::from_utf8(bytes).unwrap();
                let extra = r#"<mergeCells count="1"><mergeCell ref="D1:E1"/></mergeCells><dataValidations count="1"><dataValidation type="whole" operator="between" sqref="A1:D4"><formula1>1</formula1><formula2>10</formula2></dataValidation></dataValidations></worksheet>"#;
                bytes = xml.replacen("</worksheet>", extra, 1).into_bytes();
            }
            writer
                .start_file(name, zip::write::FileOptions::default())
                .unwrap();
            writer.write_all(&bytes).unwrap();
        }
        writer.finish().unwrap();
    }
    out.into_inner()
}

#[test]
fn whole_column_paint_on_million_row_sheet_uses_column_styles() {
    let mut book = Workbook::new_empty().unwrap();
    let sheet = SheetId(0);
    let col_b = range("B1:B1048576");
    let cols_dg = range("D1:G1048576");
    book.apply_style(sheet, col_b, StyleChange::Bold(true))
        .unwrap();
    book.apply_style(sheet, range("B5"), StyleChange::Italic(true))
        .unwrap();

    let started = Instant::now();
    let painted = book.paint_format(sheet, col_b, sheet, cols_dg).unwrap();
    let elapsed = started.elapsed();

    assert_eq!(painted, cols_dg);
    assert!(book.cell(sheet, pos("D1")).style.bold);
    assert!(book.cell(sheet, pos("G1048576")).style.bold);
    assert!(book.cell(sheet, pos("D5")).style.italic);
    assert!(!book.cell(sheet, pos("D6")).style.italic);
    // Stored as column styles plus the single styled row, never 4M cells.
    assert!(
        book.model
            .get_model()
            .workbook
            .worksheet(0)
            .unwrap()
            .sheet_data
            .row_count()
            <= 2
    );
    assert!(elapsed.as_millis() < 500, "took {elapsed:?}");
}

const SAMPLED_ROWS: [u32; 10] = [0, 1, 2, 3, 4, 5, 6, 7, 1_048_574, 1_048_575];
const SAMPLED_COLS: [u16; 10] = [0, 1, 2, 3, 4, 5, 6, 7, 16_382, 16_383];

fn cell_at(row: u32, col: u16) -> CellPos {
    CellPos::new(
        RowIdx::clamped(i64::from(row)),
        ColIdx::clamped(i64::from(col)),
    )
}

fn whole_rows(first: u32, last: u32) -> Range {
    Range::new(cell_at(first, 0), cell_at(last, ColIdx::LAST.get()))
}

fn whole_columns(first: u16, last: u16) -> Range {
    Range::new(cell_at(0, first), cell_at(RowIdx::LAST.get(), last))
}

fn sampled_styles(book: &Workbook, sheet: SheetId) -> Vec<CellStyle> {
    SAMPLED_ROWS
        .iter()
        .flat_map(|&row| {
            SAMPLED_COLS
                .iter()
                .map(move |&col| book.cell(sheet, cell_at(row, col)).style)
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn paint_format_matches_tiling_and_overlap_equals_non_overlap(
        sh in 1u32..=4,
        sw in 1u16..=4,
        th in 1u32..=6,
        tw in 1u16..=6,
        tr in 0u32..=3,
        tc in 0u16..=3,
        mask in prop::collection::vec(0u8..4, 16),
    ) {
        let mut book = Workbook::new_empty().unwrap();
        let sheet = SheetId(0);
        let source = Range::new(
            CellPos::default(),
            CellPos::new(RowIdx::clamped(i64::from(sh - 1)), ColIdx::clamped(i64::from(sw - 1))),
        );
        for dr in 0..sh {
            for dc in 0..sw {
                let at = CellPos::new(RowIdx::clamped(i64::from(dr)), ColIdx::clamped(i64::from(dc)));
                let variant = mask[(dr * 4 + u32::from(dc)) as usize];
                let change = match variant {
                    0 => continue,
                    1 => StyleChange::Bold(true),
                    2 => StyleChange::Italic(true),
                    _ => StyleChange::Fill(Some(Rgb(0xAA_CC_EE))),
                };
                book.apply_style(sheet, Range::single(at), change).unwrap();
            }
        }
        let mut snapshot = Vec::new();
        for dr in 0..sh {
            for dc in 0..sw {
                let at = CellPos::new(RowIdx::clamped(i64::from(dr)), ColIdx::clamped(i64::from(dc)));
                snapshot.push(book.cell(sheet, at).style);
            }
        }

        let target = Range::new(
            CellPos::new(RowIdx::clamped(i64::from(tr)), ColIdx::clamped(i64::from(tc))),
            CellPos::new(
                RowIdx::clamped(i64::from(tr + th - 1)),
                ColIdx::clamped(i64::from(tc + tw - 1)),
            ),
        );
        let painted = book.paint_format(sheet, source, sheet, target).unwrap();
        let exp_h = if th >= sh && th.is_multiple_of(sh) { th } else { sh };
        let exp_w = if tw >= sw && tw.is_multiple_of(sw) { tw } else { sw };
        prop_assert_eq!(painted.start, target.start);
        prop_assert_eq!(painted.rows(), exp_h);
        prop_assert_eq!(painted.cols(), exp_w);
        for dr in 0..exp_h {
            for dc in 0..exp_w {
                let at = CellPos::new(
                    RowIdx::clamped(i64::from(tr + dr)),
                    ColIdx::clamped(i64::from(tc + dc)),
                );
                let expected = &snapshot[((dr % sh) * u32::from(sw) + u32::from(dc % sw)) as usize];
                prop_assert_eq!(&book.cell(sheet, at).style, expected);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn whole_line_paints_match_tiling_at_sampled_cells_and_undo_exactly(
        styles in prop::collection::vec((0u8..3, 0u32..6, 0u16..6, 0u8..3), 0..10),
        paint_rows in any::<bool>(),
        source_first in 0u16..4,
        source_len in 1u16..=3,
        target_first in 0u16..6,
        target_len in 1u16..=6,
    ) {
        let mut book = Workbook::new_empty().unwrap();
        let sheet = SheetId(0);
        for (line, row, col, variant) in styles {
            let range = match line {
                0 => whole_rows(row, row),
                1 => whole_columns(col, col),
                _ => Range::single(cell_at(row, col)),
            };
            let change = match variant {
                0 => StyleChange::Bold(true),
                1 => StyleChange::Italic(true),
                _ => StyleChange::Fill(Some(Rgb(0xAA_CC_EE))),
            };
            book.apply_style(sheet, range, change).unwrap();
        }
        let source_last = source_first + source_len - 1;
        let target_last = target_first + target_len - 1;
        let (source, target) = if paint_rows {
            (
                whole_rows(u32::from(source_first), u32::from(source_last)),
                whole_rows(u32::from(target_first), u32::from(target_last)),
            )
        } else {
            (
                whole_columns(source_first, source_last),
                whole_columns(target_first, target_last),
            )
        };
        let before = sampled_styles(&book, sheet);
        let edits = book.format_edits().other;
        let painted = book.paint_format(sheet, source, sheet, target).unwrap();
        let after = sampled_styles(&book, sheet);

        let width = SAMPLED_COLS.len();
        for (ri, &row) in SAMPLED_ROWS.iter().enumerate() {
            for (ci, &col) in SAMPLED_COLS.iter().enumerate() {
                let (first_row, first_col) = (painted.start.row.get(), painted.start.col.get());
                let from = if paint_rows && (first_row..=painted.end.row.get()).contains(&row) {
                    let offset = (row - first_row) % u32::from(source_len);
                    (u32::from(source_first) + offset) as usize * width + ci
                } else if !paint_rows && (first_col..=painted.end.col.get()).contains(&col) {
                    let source_col = source_first + (col - first_col) % source_len;
                    ri * width + usize::from(source_col)
                } else {
                    ri * width + ci
                };
                prop_assert_eq!(&after[ri * width + ci], &before[from], "row {} col {}", row, col);
            }
        }

        if book.format_edits().other > edits {
            book.undo().unwrap();
            prop_assert_eq!(sampled_styles(&book, sheet), before);
            book.redo().unwrap();
            prop_assert_eq!(sampled_styles(&book, sheet), after);
        } else {
            prop_assert_eq!(after, before);
        }
    }
}
