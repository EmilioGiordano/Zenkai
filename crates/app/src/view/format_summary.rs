use zenkai_engine::{EngineError, Workbook};
use zenkai_types::{AlignmentSummary, FontSummary, Range, SheetId, Uniform};

use super::areas::{Budget, total_cells};

// What several areas may add up to before the settings open blank, which applies nothing on
// OK. Whole rows and columns count at full size and the areas are limited in number, because
// the engine reads each area on its own, with a fresh budget, while the read lock is held.
const MAX_SUMMARY_CELLS: u64 = 500_000;
const MAX_SUMMARY_AREAS: usize = 64;

// What the selection has as a whole: a setting is only the same when every area has the same
// value, so OK reaches the areas whose value differs from the first one's.
pub(super) fn font_across_areas(
    workbook: &Workbook,
    sheet: SheetId,
    areas: &[Range],
) -> Result<Option<FontSummary>, EngineError> {
    across_areas(
        areas,
        |area| workbook.font_summary(sheet, area),
        |first, second| FontSummary {
            name: join(first.name, second.name),
            size: join(first.size, second.size),
            bold: join(first.bold, second.bold),
            italic: join(first.italic, second.italic),
            underline: join(first.underline, second.underline),
            strike: join(first.strike, second.strike),
            color: join(first.color, second.color),
        },
    )
}

pub(super) fn alignment_across_areas(
    workbook: &Workbook,
    sheet: SheetId,
    areas: &[Range],
) -> Result<Option<AlignmentSummary>, EngineError> {
    across_areas(
        areas,
        |area| workbook.alignment_summary(sheet, area),
        |first, second| AlignmentSummary {
            horizontal: join(first.horizontal, second.horizontal),
            vertical: join(first.vertical, second.vertical),
            wrap: join(first.wrap, second.wrap),
            shrink: join(first.shrink, second.shrink),
            rotation: join(first.rotation, second.rotation),
        },
    )
}

fn across_areas<T>(
    areas: &[Range],
    read: impl Fn(Range) -> Result<Option<T>, EngineError>,
    combine: impl Fn(T, T) -> T,
) -> Result<Option<T>, EngineError> {
    if areas.len() > 1
        && (areas.len() > MAX_SUMMARY_AREAS
            || total_cells(areas, Budget::Filled) > MAX_SUMMARY_CELLS)
    {
        return Ok(None);
    }
    let mut summary = None;
    for area in areas {
        let Some(seen) = read(*area)? else {
            return Ok(None);
        };
        summary = Some(match summary {
            None => seen,
            Some(so_far) => combine(so_far, seen),
        });
    }
    Ok(summary)
}

fn join<T: PartialEq>(first: Uniform<T>, second: Uniform<T>) -> Uniform<T> {
    match second {
        Uniform::Same(value) => first.with(value),
        Uniform::Mixed => Uniform::Mixed,
    }
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{Engine, Workbook};
    use zenkai_types::{
        CellPos, FontName, FontSize, HAlign, Range, SheetId, StyleChange, Uniform, VAlign,
    };

    use super::{alignment_across_areas, font_across_areas, join};

    const SHEET: SheetId = SheetId(0);

    fn area(text: &str) -> Range {
        Range::parse_a1(text).unwrap()
    }

    fn style(book: &mut Workbook, cells: &str, changes: Vec<StyleChange>) {
        for change in changes {
            book.apply_style(SHEET, area(cells), change).unwrap();
        }
    }

    fn font(name: &str, points: f64) -> Vec<StyleChange> {
        vec![
            StyleChange::FontName(FontName::new(name).unwrap()),
            StyleChange::FontSize(FontSize::from_points(points).unwrap()),
        ]
    }

    #[test]
    fn two_values_join_as_same_only_when_they_are_equal() {
        assert_eq!(join(Uniform::Same(1), Uniform::Same(1)), Uniform::Same(1));
        assert_eq!(join(Uniform::Same(1), Uniform::Same(2)), Uniform::Mixed);
        assert_eq!(join(Uniform::Same(1), Uniform::Mixed), Uniform::Mixed);
        assert_eq!(join(Uniform::Mixed, Uniform::Same(1)), Uniform::Mixed);
    }

    #[test]
    fn fonts_that_differ_between_areas_open_mixed() {
        let mut book = Workbook::new_empty().unwrap();
        style(&mut book, "A1:A2", font("Arial", 14.0));
        style(&mut book, "C1:C2", font("Calibri", 11.0));
        let summary = font_across_areas(&book, SHEET, &[area("A1:A2"), area("C1:C2")])
            .unwrap()
            .unwrap();
        assert_eq!(summary.name, Uniform::Mixed);
        assert_eq!(summary.size, Uniform::Mixed);
    }

    #[test]
    fn fonts_that_agree_between_areas_open_as_they_are() {
        let mut book = Workbook::new_empty().unwrap();
        style(&mut book, "A1:A2", font("Arial", 14.0));
        style(&mut book, "C1:C2", font("Arial", 14.0));
        let summary = font_across_areas(&book, SHEET, &[area("A1:A2"), area("C1:C2")])
            .unwrap()
            .unwrap();
        assert_eq!(summary.name, Uniform::Same("Arial".to_string()));
        assert_eq!(
            summary.size,
            Uniform::Same(FontSize::from_points(14.0).unwrap())
        );
    }

    #[test]
    fn alignment_that_differs_between_areas_opens_mixed() {
        let mut book = Workbook::new_empty().unwrap();
        style(
            &mut book,
            "A1:A2",
            vec![
                StyleChange::Align(HAlign::Center),
                StyleChange::VAlign(VAlign::Top),
            ],
        );
        style(&mut book, "C1:C2", vec![StyleChange::Align(HAlign::Center)]);
        let summary = alignment_across_areas(&book, SHEET, &[area("A1:A2"), area("C1:C2")])
            .unwrap()
            .unwrap();
        assert_eq!(summary.horizontal, Uniform::Same(HAlign::Center));
        assert_eq!(summary.vertical, Uniform::Mixed);
    }

    #[test]
    fn several_areas_past_the_shared_cap_open_blank() {
        let book = Workbook::new_empty().unwrap();
        let areas = [area("A1:A300000"), area("C1:C300000")];
        assert_eq!(font_across_areas(&book, SHEET, &areas).unwrap(), None);
        assert_eq!(alignment_across_areas(&book, SHEET, &areas).unwrap(), None);
        assert!(
            font_across_areas(&book, SHEET, &areas[..1])
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn a_whole_column_beside_another_area_opens_blank() {
        let book = Workbook::new_empty().unwrap();
        let areas = [area("A1:A2"), area("C1:C1048576")];
        assert_eq!(font_across_areas(&book, SHEET, &areas).unwrap(), None);
        assert_eq!(alignment_across_areas(&book, SHEET, &areas).unwrap(), None);
    }

    #[test]
    fn many_small_areas_open_blank_but_a_few_are_summarised() {
        let book = Workbook::new_empty().unwrap();
        let cells = |count: usize| -> Vec<Range> {
            (1..=count).map(|row| area(&format!("A{row}"))).collect()
        };
        assert_eq!(font_across_areas(&book, SHEET, &cells(65)).unwrap(), None);
        assert_eq!(
            alignment_across_areas(&book, SHEET, &cells(65)).unwrap(),
            None
        );
        assert!(
            font_across_areas(&book, SHEET, &cells(64))
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn one_area_reads_as_the_engine_summarises_it() {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, CellPos::parse_a1("A1").unwrap(), "x")
            .unwrap();
        style(&mut book, "A1:A2", font("Arial", 14.0));
        let one = area("A1:A2");
        assert_eq!(
            font_across_areas(&book, SHEET, &[one]).unwrap(),
            book.font_summary(SHEET, one).unwrap()
        );
    }
}
