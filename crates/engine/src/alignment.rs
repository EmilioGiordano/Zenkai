use ironcalc::base::types::Alignment;
use zenkai_types::{AlignmentSummary, Range, SheetId, Uniform};

use crate::error::EngineError;
use crate::fonts::{MAX_SUMMARY_STEPS, style_indexes};
use crate::workbook::{Workbook, h_align_of, rotation_of, v_align_of};

impl Workbook {
    // Read off the UI thread when Format Cells opens. `None` when the selection needs more
    // than MAX_SUMMARY_STEPS to read or a cell format is corrupt; every setting then opens
    // blank. Cells without an alignment record read as the defaults.
    pub fn alignment_summary(
        &self,
        sheet: SheetId,
        range: Range,
    ) -> Result<Option<AlignmentSummary>, EngineError> {
        let workbook = &self.model.get_model().workbook;
        let worksheet = workbook
            .worksheet(sheet.0)
            .map_err(|_| EngineError::UnknownSheet(sheet))?;
        let Some(indexes) = style_indexes(worksheet, range, MAX_SUMMARY_STEPS) else {
            return Ok(None);
        };
        let mut summary: Option<AlignmentSummary> = None;
        for index in indexes {
            let Ok(at) = usize::try_from(index) else {
                tracing::warn!(index, "cell format names no style");
                return Ok(None);
            };
            let Some(format) = workbook.styles.cell_xfs.get(at) else {
                tracing::warn!(index, "cell format names no style");
                return Ok(None);
            };
            let alignment = format.alignment.as_ref();
            summary = Some(match summary {
                None => summary_of(alignment),
                Some(seen) => joined(seen, alignment),
            });
        }
        Ok(summary)
    }
}

fn summary_of(alignment: Option<&Alignment>) -> AlignmentSummary {
    AlignmentSummary {
        horizontal: Uniform::Same(h_align_of(alignment)),
        vertical: Uniform::Same(v_align_of(alignment)),
        wrap: Uniform::Same(alignment.is_some_and(|a| a.wrap_text)),
        shrink: Uniform::Same(alignment.is_some_and(|a| a.shrink_to_fit)),
        rotation: Uniform::Same(rotation_of(alignment.and_then(|a| a.text_rotation))),
    }
}

fn joined(seen: AlignmentSummary, alignment: Option<&Alignment>) -> AlignmentSummary {
    AlignmentSummary {
        horizontal: seen.horizontal.with(h_align_of(alignment)),
        vertical: seen.vertical.with(v_align_of(alignment)),
        wrap: seen.wrap.with(alignment.is_some_and(|a| a.wrap_text)),
        shrink: seen
            .shrink
            .with(alignment.is_some_and(|a| a.shrink_to_fit)),
        rotation: seen
            .rotation
            .with(rotation_of(alignment.and_then(|a| a.text_rotation))),
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, HAlign, Rotation, StyleChange, VAlign};

    use super::*;

    fn at(text: &str) -> CellPos {
        CellPos::parse_a1(text).unwrap()
    }

    #[test]
    fn a_uniform_selection_summarises_and_a_split_one_mixes() {
        let sheet = SheetId(0);
        let mut book = Workbook::new_empty().unwrap();
        let range = Range::parse_a1("A1:B2").unwrap();
        book.apply_style(sheet, range, StyleChange::Wrap(true))
            .unwrap();
        book.apply_style(
            sheet,
            range,
            StyleChange::Rotation(Rotation::Degrees(45)),
        )
        .unwrap();
        let summary = book.alignment_summary(sheet, range).unwrap().unwrap();
        assert_eq!(summary.horizontal, Uniform::Same(HAlign::General));
        assert_eq!(summary.vertical, Uniform::Same(VAlign::Bottom));
        assert_eq!(summary.wrap, Uniform::Same(true));
        assert_eq!(summary.shrink, Uniform::Same(false));
        assert_eq!(summary.rotation, Uniform::Same(Rotation::Degrees(45)));
        book.apply_style(
            sheet,
            Range::single(at("B2")),
            StyleChange::VAlign(VAlign::Top),
        )
        .unwrap();
        let summary = book.alignment_summary(sheet, range).unwrap().unwrap();
        assert_eq!(summary.vertical, Uniform::Mixed);
        assert_eq!(summary.wrap, Uniform::Same(true));
        assert_eq!(summary.rotation, Uniform::Same(Rotation::Degrees(45)));
    }
}
