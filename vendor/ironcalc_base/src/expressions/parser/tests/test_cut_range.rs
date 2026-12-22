#![allow(clippy::unwrap_used)]

use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::expressions::parser::cut_range::{after_cut, AfterCut};
use crate::expressions::types::Area;
use crate::expressions::utils::{number_to_column, parse_reference_a1};

// The block that is cut, the cell it is pasted on, and the readers that change.
type Cut = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

const READERS: [&str; 12] = [
    "C3:F8", "C3:C8", "C3:F3", "D4:E5", "C3:D8", "E3:F8", "C:F", "3:8", "C3", "F8", "C4:F8",
    "C3:F7",
];

// What Excel 2021 makes of READERS. One that is not listed stays as it was.
const ON_THE_SAME_SHEET: [Cut; 45] = [
    ("C3:C8", "G3", &[("C3:C8", "G3:G8"), ("C3", "G3")]),
    (
        "C3:C8",
        "E3",
        &[
            ("C3:F8", "D3:F8"),
            ("C3:C8", "E3:E8"),
            ("C3:F3", "D3:F3"),
            ("C3", "E3"),
            ("C4:F8", "D4:F8"),
            ("C3:F7", "D3:F7"),
        ],
    ),
    (
        "C3:C8",
        "F3",
        &[
            ("C3:F8", "D3:F8"),
            ("C3:C8", "F3:F8"),
            ("C3:F3", "D3:F3"),
            ("C3", "F3"),
            ("F8", "#REF!"),
            ("C4:F8", "D4:F8"),
            ("C3:F7", "D3:F7"),
        ],
    ),
    (
        "C3:C8",
        "B3",
        &[
            ("C3:F8", "B3:F8"),
            ("C3:C8", "B3:B8"),
            ("C3:F3", "B3:F3"),
            ("C3:D8", "B3:D8"),
            ("C3", "B3"),
            ("C4:F8", "B4:F8"),
            ("C3:F7", "B3:F7"),
        ],
    ),
    (
        "C3:C8",
        "A3",
        &[
            ("C3:F8", "A3:F8"),
            ("C3:C8", "A3:A8"),
            ("C3:F3", "A3:F3"),
            ("C3:D8", "A3:D8"),
            ("C3", "A3"),
            ("C4:F8", "A4:F8"),
            ("C3:F7", "A3:F7"),
        ],
    ),
    ("C3:C8", "C4", &[("C3:C8", "C4:C9"), ("C3", "C4")]),
    ("C3:C8", "D4", &[("C3:C8", "D4:D9"), ("C3", "D4")]),
    (
        "F3:F8",
        "E3",
        &[
            ("C3:F8", "C3:E8"),
            ("C3:F3", "C3:E3"),
            ("E3:F8", "E3:E8"),
            ("F8", "E8"),
            ("C4:F8", "C4:E8"),
            ("C3:F7", "C3:E7"),
        ],
    ),
    (
        "F3:F8",
        "H3",
        &[
            ("C3:F8", "C3:H8"),
            ("C3:F3", "C3:H3"),
            ("E3:F8", "E3:H8"),
            ("F8", "H8"),
            ("C4:F8", "C4:H8"),
            ("C3:F7", "C3:H7"),
        ],
    ),
    (
        "F3:F8",
        "C3",
        &[
            ("C3:F8", "C3:E8"),
            ("C3:C8", "#REF!"),
            ("C3:F3", "C3:E3"),
            ("C3", "#REF!"),
            ("F8", "C8"),
            ("C4:F8", "C4:E8"),
            ("C3:F7", "C3:E7"),
        ],
    ),
    ("F3:F8", "B3", &[("F8", "B8")]),
    (
        "C3:F3",
        "C5",
        &[
            ("C3:F8", "C4:F8"),
            ("C3:C8", "C4:C8"),
            ("C3:F3", "C5:F5"),
            ("C3:D8", "C4:D8"),
            ("E3:F8", "E4:F8"),
            ("C3", "C5"),
            ("C3:F7", "C4:F7"),
        ],
    ),
    (
        "C3:F3",
        "C1",
        &[
            ("C3:F8", "C1:F8"),
            ("C3:C8", "C1:C8"),
            ("C3:F3", "C1:F1"),
            ("C3:D8", "C1:D8"),
            ("E3:F8", "E1:F8"),
            ("C3", "C1"),
            ("C3:F7", "C1:F7"),
        ],
    ),
    (
        "C8:F8",
        "C6",
        &[
            ("C3:F8", "C3:F7"),
            ("C3:C8", "C3:C7"),
            ("C3:D8", "C3:D7"),
            ("E3:F8", "E3:F7"),
            ("F8", "F6"),
            ("C4:F8", "C4:F7"),
        ],
    ),
    (
        "C8:F8",
        "C10",
        &[
            ("C3:F8", "C3:F10"),
            ("C3:C8", "C3:C10"),
            ("C3:D8", "C3:D10"),
            ("E3:F8", "E3:F10"),
            ("F8", "F10"),
            ("C4:F8", "C4:F10"),
        ],
    ),
    (
        "C3:D8",
        "E3",
        &[
            ("C3:F8", "E3:F8"),
            ("C3:C8", "E3:E8"),
            ("C3:F3", "E3:F3"),
            ("D4:E5", "E4:F5"),
            ("C3:D8", "E3:F8"),
            ("E3:F8", "#REF!"),
            ("C3", "E3"),
            ("F8", "#REF!"),
            ("C4:F8", "E4:F8"),
            ("C3:F7", "E3:F7"),
        ],
    ),
    (
        "C3:D8",
        "F3",
        &[
            ("C3:F8", "E3:G8"),
            ("C3:C8", "F3:F8"),
            ("C3:F3", "E3:G3"),
            ("C3:D8", "F3:G8"),
            ("E3:F8", "E3:E8"),
            ("C3", "F3"),
            ("F8", "#REF!"),
            ("C4:F8", "E4:G8"),
            ("C3:F7", "E3:G7"),
        ],
    ),
    (
        "B2:C9",
        "E2",
        &[
            ("C3:F8", "D3:F8"),
            ("C3:C8", "F3:F8"),
            ("C3:F3", "D3:F3"),
            ("D4:E5", "D4:D5"),
            ("E3:F8", "#REF!"),
            ("C3", "F3"),
            ("F8", "#REF!"),
            ("C4:F8", "D4:F8"),
            ("C3:F7", "D3:F7"),
        ],
    ),
    ("A3:A8", "F3", &[("F8", "#REF!")]),
    (
        "A3:B8",
        "F3",
        &[
            ("C3:F8", "C3:E8"),
            ("C3:F3", "C3:E3"),
            ("E3:F8", "E3:E8"),
            ("F8", "#REF!"),
            ("C4:F8", "C4:E8"),
            ("C3:F7", "C3:E7"),
        ],
    ),
    ("A3:A8", "C3", &[("C3:C8", "#REF!"), ("C3", "#REF!")]),
    (
        "A3:B8",
        "B3",
        &[
            ("C3:F8", "D3:F8"),
            ("C3:C8", "#REF!"),
            ("C3:F3", "D3:F3"),
            ("C3:D8", "D3:D8"),
            ("C3", "#REF!"),
            ("C4:F8", "D4:F8"),
            ("C3:F7", "D3:F7"),
        ],
    ),
    ("A2:A9", "F2", &[("F8", "#REF!")]),
    ("A1:D1", "C8", &[("F8", "#REF!")]),
    (
        "A1:D2",
        "C8",
        &[
            ("C3:F8", "C3:F7"),
            ("C3:C8", "C3:C7"),
            ("C3:D8", "C3:D7"),
            ("E3:F8", "E3:F7"),
            ("F8", "#REF!"),
            ("C4:F8", "C4:F7"),
        ],
    ),
    ("A1:D1", "C3", &[("C3:F3", "#REF!"), ("C3", "#REF!")]),
    (
        "A1:D2",
        "C2",
        &[
            ("C3:F8", "C4:F8"),
            ("C3:C8", "C4:C8"),
            ("C3:F3", "#REF!"),
            ("C3:D8", "C4:D8"),
            ("E3:F8", "E4:F8"),
            ("C3", "#REF!"),
            ("C3:F7", "C4:F7"),
        ],
    ),
    ("C3:C5", "H3", &[("C3", "H3")]),
    ("D4:E5", "D5", &[("D4:E5", "D5:E6")]),
    ("E4:E8", "C3", &[("C3", "#REF!")]),
    (
        "E3:F8",
        "B3",
        &[
            ("C3:F8", "B3:D8"),
            ("C3:C8", "#REF!"),
            ("C3:F3", "B3:D3"),
            ("C3:D8", "D3:D8"),
            ("E3:F8", "B3:C8"),
            ("C3", "#REF!"),
            ("F8", "C8"),
            ("C4:F8", "B4:D8"),
            ("C3:F7", "B3:D7"),
        ],
    ),
    (
        "E3:F8",
        "C3",
        &[
            ("C3:F8", "C3:D8"),
            ("C3:C8", "#REF!"),
            ("C3:F3", "C3:D3"),
            ("D4:E5", "C4:D5"),
            ("C3:D8", "#REF!"),
            ("E3:F8", "C3:D8"),
            ("C3", "#REF!"),
            ("F8", "D8"),
            ("C4:F8", "C4:D8"),
            ("C3:F7", "C3:D7"),
        ],
    ),
    (
        "E3:F8",
        "D3",
        &[
            ("C3:F8", "C3:E8"),
            ("C3:F3", "C3:E3"),
            ("D4:E5", "D4:D5"),
            ("C3:D8", "C3:C8"),
            ("E3:F8", "D3:E8"),
            ("F8", "E8"),
            ("C4:F8", "C4:E8"),
            ("C3:F7", "C3:E7"),
        ],
    ),
    ("E3:F8", "A3", &[("E3:F8", "A3:B8"), ("F8", "B8")]),
    (
        "C7:F8",
        "C2",
        &[
            ("C3:F8", "C2:F6"),
            ("C3:C8", "C2:C6"),
            ("C3:F3", "#REF!"),
            ("C3:D8", "C2:D6"),
            ("E3:F8", "E2:F6"),
            ("C3", "#REF!"),
            ("F8", "F3"),
            ("C3:F7", "C2:F6"),
        ],
    ),
    // Excel makes the last one C3:F4, which loses two rows that were not cut.
    (
        "C7:F8",
        "C4",
        &[
            ("C3:F8", "C3:F6"),
            ("C3:C8", "C3:C6"),
            ("D4:E5", "#REF!"),
            ("C3:D8", "C3:D6"),
            ("E3:F8", "E3:F6"),
            ("F8", "F5"),
            ("C4:F8", "C4:F6"),
            ("C3:F7", "C3:F6"),
        ],
    ),
    (
        "C3:F4",
        "C7",
        &[
            ("C3:F8", "C5:F8"),
            ("C3:C8", "C5:C8"),
            ("C3:F3", "C7:F7"),
            ("C3:D8", "C5:D8"),
            ("E3:F8", "E5:F8"),
            ("C3", "C7"),
            ("F8", "#REF!"),
            ("C4:F8", "C5:F8"),
            ("C3:F7", "C5:F8"),
        ],
    ),
    (
        "C3:F4",
        "C8",
        &[
            ("C3:F8", "C5:F9"),
            ("C3:C8", "C5:C9"),
            ("C3:F3", "C8:F8"),
            ("C3:D8", "C5:D9"),
            ("E3:F8", "E5:F9"),
            ("C3", "C8"),
            ("F8", "#REF!"),
            ("C4:F8", "C5:F9"),
        ],
    ),
    (
        "D3:F8",
        "B3",
        &[
            ("C3:F8", "B3:D8"),
            ("C3:C8", "#REF!"),
            ("C3:F3", "B3:D3"),
            ("D4:E5", "B4:C5"),
            ("C3:D8", "B3:C8"),
            ("E3:F8", "C3:D8"),
            ("C3", "#REF!"),
            ("F8", "D8"),
            ("C4:F8", "B4:D8"),
            ("C3:F7", "B3:D7"),
        ],
    ),
    (
        "C3:E8",
        "F3",
        &[
            ("C3:F8", "F3:H8"),
            ("C3:C8", "F3:F8"),
            ("C3:F3", "F3:H3"),
            ("D4:E5", "G4:H5"),
            ("C3:D8", "F3:G8"),
            ("E3:F8", "F3:H8"),
            ("C3", "F3"),
            ("F8", "#REF!"),
            ("C4:F8", "F4:H8"),
            ("C3:F7", "F3:H7"),
        ],
    ),
    ("C:C", "H1", &[("C3:C8", "H3:H8"), ("C3", "H3")]),
    (
        "F:F",
        "D1",
        &[
            ("C3:F8", "C3:E8"),
            ("C3:F3", "C3:E3"),
            ("C:F", "C:E"),
            ("F8", "D8"),
            ("C4:F8", "C4:E8"),
            ("C3:F7", "C3:E7"),
        ],
    ),
    (
        "C:C",
        "E1",
        &[
            ("C3:F8", "D3:F8"),
            ("C3:C8", "E3:E8"),
            ("C3:F3", "D3:F3"),
            ("C:F", "D:F"),
            ("C3", "E3"),
            ("C4:F8", "D4:F8"),
            ("C3:F7", "D3:F7"),
        ],
    ),
    (
        "3:3",
        "A5",
        &[
            ("C3:F8", "C4:F8"),
            ("C3:C8", "C4:C8"),
            ("C3:F3", "C5:F5"),
            ("C3:D8", "C4:D8"),
            ("E3:F8", "E4:F8"),
            ("3:8", "4:8"),
            ("C3", "C5"),
            ("C3:F7", "C4:F7"),
        ],
    ),
    (
        "8:8",
        "A5",
        &[
            ("C3:F8", "C3:F7"),
            ("C3:C8", "C3:C7"),
            ("C3:D8", "C3:D7"),
            ("E3:F8", "E3:F7"),
            ("3:8", "3:7"),
            ("F8", "F5"),
            ("C4:F8", "C4:F7"),
        ],
    ),
];

// The same for a cut to another sheet, where a range that moves whole is read there.
const TO_ANOTHER_SHEET: [Cut; 10] = [
    (
        "C3:C8",
        "A1",
        &[
            ("C3:F8", "D3:F8"),
            ("C3:C8", "A1:A6"),
            ("C3:F3", "D3:F3"),
            ("C3:D8", "D3:D8"),
            ("C3", "A1"),
            ("C4:F8", "D4:F8"),
            ("C3:F7", "D3:F7"),
        ],
    ),
    (
        "C3:D8",
        "A1",
        &[
            ("C3:F8", "E3:F8"),
            ("C3:C8", "A1:A6"),
            ("C3:F3", "E3:F3"),
            ("D4:E5", "E4:E5"),
            ("C3:D8", "A1:B6"),
            ("C3", "A1"),
            ("C4:F8", "E4:F8"),
            ("C3:F7", "E3:F7"),
        ],
    ),
    (
        "C3:F8",
        "A1",
        &[
            ("C3:F8", "A1:D6"),
            ("C3:C8", "A1:A6"),
            ("C3:F3", "A1:D1"),
            ("D4:E5", "B2:C3"),
            ("C3:D8", "A1:B6"),
            ("E3:F8", "C1:D6"),
            ("C3", "A1"),
            ("F8", "D6"),
            ("C4:F8", "A2:D6"),
            ("C3:F7", "A1:D5"),
        ],
    ),
    (
        "B2:G9",
        "A1",
        &[
            ("C3:F8", "B2:E7"),
            ("C3:C8", "B2:B7"),
            ("C3:F3", "B2:E2"),
            ("D4:E5", "C3:D4"),
            ("C3:D8", "B2:C7"),
            ("E3:F8", "D2:E7"),
            ("C3", "B2"),
            ("F8", "E7"),
            ("C4:F8", "B3:E7"),
            ("C3:F7", "B2:E6"),
        ],
    ),
    (
        "C8:F8",
        "A1",
        &[
            ("C3:F8", "C3:F7"),
            ("C3:C8", "C3:C7"),
            ("C3:D8", "C3:D7"),
            ("E3:F8", "E3:F7"),
            ("F8", "D1"),
            ("C4:F8", "C4:F7"),
        ],
    ),
    (
        "C:C",
        "A1",
        &[
            ("C3:F8", "D3:F8"),
            ("C3:C8", "A3:A8"),
            ("C3:F3", "D3:F3"),
            ("C3:D8", "D3:D8"),
            ("C:F", "D:F"),
            ("C3", "A3"),
            ("C4:F8", "D4:F8"),
            ("C3:F7", "D3:F7"),
        ],
    ),
    (
        "F:F",
        "A1",
        &[
            ("C3:F8", "C3:E8"),
            ("C3:F3", "C3:E3"),
            ("E3:F8", "E3:E8"),
            ("C:F", "C:E"),
            ("F8", "A8"),
            ("C4:F8", "C4:E8"),
            ("C3:F7", "C3:E7"),
        ],
    ),
    (
        "3:3",
        "A1",
        &[
            ("C3:F8", "C4:F8"),
            ("C3:C8", "C4:C8"),
            ("C3:F3", "C1:F1"),
            ("C3:D8", "C4:D8"),
            ("E3:F8", "E4:F8"),
            ("3:8", "4:8"),
            ("C3", "C1"),
            ("C3:F7", "C4:F7"),
        ],
    ),
    (
        "8:8",
        "A1",
        &[
            ("C3:F8", "C3:F7"),
            ("C3:C8", "C3:C7"),
            ("C3:D8", "C3:D7"),
            ("E3:F8", "E3:F7"),
            ("3:8", "3:7"),
            ("F8", "F1"),
            ("C4:F8", "C4:F7"),
        ],
    ),
    (
        "C:F",
        "A1",
        &[
            ("C3:F8", "A3:D8"),
            ("C3:C8", "A3:A8"),
            ("C3:F3", "A3:D3"),
            ("D4:E5", "B4:C5"),
            ("C3:D8", "A3:B8"),
            ("E3:F8", "C3:D8"),
            ("C:F", "A:D"),
            ("C3", "A3"),
            ("F8", "D8"),
            ("C4:F8", "A4:D8"),
            ("C3:F7", "A3:D7"),
        ],
    ),
];

// The same for a cut from another sheet onto the one with the readers.
const FROM_ANOTHER_SHEET: [Cut; 4] = [
    ("A1:A6", "C3", &[("C3:C8", "#REF!"), ("C3", "#REF!")]),
    (
        "A1:D6",
        "C3",
        &[
            ("C3:F8", "#REF!"),
            ("C3:C8", "#REF!"),
            ("C3:F3", "#REF!"),
            ("D4:E5", "#REF!"),
            ("C3:D8", "#REF!"),
            ("E3:F8", "#REF!"),
            ("C3", "#REF!"),
            ("F8", "#REF!"),
            ("C4:F8", "#REF!"),
            ("C3:F7", "#REF!"),
        ],
    ),
    ("A1:B2", "C8", &[("C3:C8", "C3:C7"), ("C3:D8", "C3:D7")]),
    ("A1", "C3", &[("C3", "#REF!")]),
];

fn area(sheet: u32, text: &str) -> Area {
    let (first, last) = text.split_once(':').unwrap_or((text, text));
    // `C:F` and `3:8` leave out the rows or the columns.
    let end = |text: &str, row: i32, column: &str| {
        let text = if text.chars().all(|c| c.is_ascii_digit()) {
            format!("{column}{text}")
        } else if text.chars().all(|c| c.is_ascii_uppercase()) {
            format!("{text}{row}")
        } else {
            text.to_string()
        };
        parse_reference_a1(&text).unwrap()
    };
    let (first, last) = (end(first, 1, "A"), end(last, LAST_ROW, "XFD"));
    Area {
        sheet,
        row: first.row,
        column: first.column,
        width: last.column - first.column + 1,
        height: last.row - first.row + 1,
    }
}

fn text(area: &Area) -> String {
    let column = |column: i32| number_to_column(column).unwrap();
    let (last_row, last_column) = (area.row + area.height - 1, area.column + area.width - 1);
    if area.height == LAST_ROW {
        return format!("{}:{}", column(area.column), column(last_column));
    }
    if area.width == LAST_COLUMN {
        return format!("{}:{last_row}", area.row);
    }
    let first = format!("{}{}", column(area.column), area.row);
    if (area.height, area.width) == (1, 1) {
        return first;
    }
    format!("{first}:{}{last_row}", column(last_column))
}

fn assert_as_excel(cut_sheet: u32, target_sheet: u32, cuts: &[Cut]) {
    for (cut, onto, changed) in cuts {
        let cut_area = area(cut_sheet, cut);
        let target = Area {
            width: cut_area.width,
            height: cut_area.height,
            ..area(target_sheet, onto)
        };
        for reader in READERS {
            let read = area(0, reader);
            let after = match after_cut(&read, &cut_area, &target) {
                AfterCut::Stays => reader.to_string(),
                AfterCut::Moves => text(&Area {
                    row: read.row + target.row - cut_area.row,
                    column: read.column + target.column - cut_area.column,
                    ..read
                }),
                AfterCut::Becomes(area) => {
                    assert_eq!(area.sheet, 0);
                    text(&area)
                }
                AfterCut::Lost => "#REF!".to_string(),
            };
            let changed = changed.iter().find(|(read, _)| *read == reader);
            let expected = changed.map_or(reader, |(_, after)| *after);
            assert_eq!(after, expected, "{reader}, {cut} onto {onto}");
        }
    }
}

#[test]
fn a_cut_changes_the_same_ranges_as_excel() {
    assert_as_excel(0, 0, &ON_THE_SAME_SHEET);
}

#[test]
fn a_cut_to_another_sheet_changes_the_same_ranges_as_excel() {
    assert_as_excel(0, 1, &TO_ANOTHER_SHEET);
}

#[test]
fn a_cut_from_another_sheet_overwrites_the_same_ranges_as_excel() {
    assert_as_excel(1, 0, &FROM_ANOTHER_SHEET);
}
