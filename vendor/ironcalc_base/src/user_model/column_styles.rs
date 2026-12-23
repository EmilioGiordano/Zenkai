use super::{history::Diff, UserModel};
use crate::types::{Col, Style};

impl UserModel<'_> {
    // Gives the columns from `first` on one style each, or takes theirs off, in one diff.
    pub(super) fn set_column_styles(
        &mut self,
        sheet: u32,
        first: i32,
        styles: Vec<Option<Style>>,
    ) -> Result<Diff, String> {
        let old = self.apply_column_styles(sheet, first, &styles)?;
        Ok(Diff::SetColumnStyles {
            sheet,
            first,
            styles,
            old,
        })
    }

    // Returns the column entries the sheet had.
    pub(super) fn apply_column_styles(
        &mut self,
        sheet: u32,
        first: i32,
        styles: &[Option<Style>],
    ) -> Result<Vec<Col>, String> {
        let workbook = &mut self.model.workbook;
        let indexes: Vec<Option<i32>> = styles
            .iter()
            .map(|style| {
                style
                    .as_ref()
                    .map(|style| workbook.styles.get_style_index_or_create(style))
            })
            .collect();
        let worksheet = workbook.worksheet_mut(sheet)?;
        let last = first.saturating_add(indexes.len() as i32 - 1);
        Ok(match worksheet.plan_column_styles(first, last, &indexes) {
            Some(new) => std::mem::replace(&mut worksheet.cols, new),
            None => worksheet.cols.clone(),
        })
    }
}
