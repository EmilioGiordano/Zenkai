// Month and day names a cell shows in the interface language. The engine's own locale stays
// English, which formulas, the saved file and copied text depend on.

use std::sync::OnceLock;

use ironcalc::base::locale::{Locale, get_default_locale};
use zenkai_types::{CellPos, Language, SheetId};

use crate::workbook::{Workbook, col_i32, row_i32};
use crate::yearless_date::SPANISH_MONTHS;

// Excel es-ES writes them in lowercase, the short ones without a dot.
const SPANISH_DAYS: [&str; 7] = [
    "domingo",
    "lunes",
    "martes",
    "miércoles",
    "jueves",
    "viernes",
    "sábado",
];
const SPANISH_SHORT_DAYS: [&str; 7] = ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"];

static SPANISH_NAMES: OnceLock<Locale> = OnceLock::new();

pub(crate) fn spanish_names() -> &'static Locale {
    SPANISH_NAMES.get_or_init(|| {
        let mut locale = get_default_locale().clone();
        let leading = |count: usize| move |name: &str| name.chars().take(count).collect::<String>();
        let dates = &mut locale.dates;
        dates.months = SPANISH_MONTHS.map(String::from).to_vec();
        dates.months_short = SPANISH_MONTHS.map(leading(3)).to_vec();
        dates.months_letter = SPANISH_MONTHS.map(leading(1)).to_vec();
        dates.day_names = SPANISH_DAYS.map(String::from).to_vec();
        dates.day_names_short = SPANISH_SHORT_DAYS.map(String::from).to_vec();
        locale
    })
}

// The names a cell shows in place of the English ones, if any.
pub(crate) fn names_of(language: Language) -> Option<&'static Locale> {
    match language {
        Language::English => None,
        Language::Spanish => Some(spanish_names()),
    }
}

impl Workbook {
    pub fn set_display_language(&mut self, language: Language) {
        self.display_language = language;
    }

    // What the grid shows of a cell: `formatted_text` with the interface language's names.
    pub(crate) fn shown_text(&self, sheet: SheetId, pos: CellPos) -> Option<String> {
        if self.display_language == Language::English {
            return self.formatted_text(sheet, pos);
        }
        match self.model.get_model().get_formatted_cell_value_with_locale(
            sheet.0,
            row_i32(pos.row),
            col_i32(pos.col),
            spanish_names(),
        ) {
            Ok(text) => Some(text),
            Err(error) => {
                tracing::warn!(%error, %pos, "could not read cell");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ironcalc::base::formatter::format::format_number;

    use super::*;

    // 46054 is Sunday 1 February 2026.
    const FEBRUARY_1_2026: f64 = 46054.0;

    #[test]
    fn spanish_names_are_excels() {
        let shown = |code: &str| format_number(FEBRUARY_1_2026, code, spanish_names()).text;
        assert_eq!(shown("d-mmm"), "1-feb");
        assert_eq!(shown("dd mmmm yyyy"), "01 febrero 2026");
        assert_eq!(shown("mmmmm"), "f");
        assert_eq!(shown("ddd d"), "dom 1");
        assert_eq!(shown("dddd"), "domingo");
        assert_eq!(
            format_number(FEBRUARY_1_2026 + 214.0, "d-mmm", spanish_names()).text,
            "3-sep"
        );
    }

    #[test]
    fn only_names_change() {
        for code in [
            "0.00",
            "#,##0.0",
            "d/m/yyyy",
            "yyyy-mm-dd",
            "0%",
            "$#,##0.00",
        ] {
            assert_eq!(
                format_number(1234.5, code, spanish_names()).text,
                format_number(1234.5, code, get_default_locale()).text,
                "{code}"
            );
        }
    }
}
