use zenkai_engine::RemovedRows;
use zenkai_i18n::t;

use super::target::Refusal;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Report {
    Removed {
        removed: u32,
        remaining: u32,
        some_hidden: bool,
    },
    NoneFound,
}

impl Report {
    pub(crate) fn of(rows: RemovedRows) -> Report {
        if rows.removed == 0 {
            return Report::NoneFound;
        }
        Report::Removed {
            removed: rows.removed,
            remaining: rows.remaining,
            some_hidden: rows.hidden_removed > 0,
        }
    }

    pub(crate) fn text(self) -> String {
        match self {
            Report::NoneFound => t!("dedupe.none_found").to_string(),
            Report::Removed {
                removed,
                remaining,
                some_hidden,
            } => {
                let removed = t!("dedupe.removed", count = removed);
                let remaining = t!("dedupe.remaining", count = remaining);
                let result = t!("dedupe.result", removed = removed, remaining = remaining);
                if some_hidden {
                    format!("{result}. {}", t!("dedupe.result_hidden"))
                } else {
                    result
                }
            }
        }
    }
}

pub(crate) fn refusal_text(refusal: Refusal) -> String {
    match refusal {
        Refusal::Empty => t!("dedupe.empty").to_string(),
        Refusal::Merged(range) => t!("dedupe.merged", range = range),
        Refusal::TooLarge => t!("dedupe.too_large").to_string(),
        Refusal::Array(range) => t!("dedupe.array", range = range),
        Refusal::TooManyCells => t!("dedupe.too_many_cells").to_string(),
    }
}

pub(crate) fn stale_text() -> &'static str {
    t!("dedupe.stale")
}

pub(crate) fn stale_inspect_text() -> &'static str {
    t!("dedupe.stale_inspect")
}

#[cfg(test)]
mod tests {
    use zenkai_engine::RemovedRows;
    use zenkai_i18n::{Arguments, Translator, embedded_catalog};
    use zenkai_types::{Language, Range};

    use super::{Report, refusal_text, stale_inspect_text, stale_text};
    use crate::dedupe::target::Refusal;

    fn rows(removed: u32, remaining: u32, hidden_removed: u32) -> RemovedRows {
        RemovedRows {
            removed,
            remaining,
            hidden_removed,
        }
    }

    #[test]
    fn nothing_removed_says_so_whatever_else_the_engine_counted() {
        assert_eq!(Report::of(rows(0, 5, 0)), Report::NoneFound);
        assert_eq!(Report::of(rows(0, 0, 0)), Report::NoneFound);
        assert_eq!(Report::NoneFound.text(), "No duplicate rows found.");
    }

    #[test]
    fn the_result_names_both_counts_and_how_to_undo() {
        assert_eq!(
            Report::of(rows(3, 5, 0)).text(),
            "3 duplicate rows removed, 5 unique rows remain. Ctrl+Z to undo"
        );
    }

    #[test]
    fn one_row_is_singular_for_each_count_alone() {
        assert_eq!(
            Report::of(rows(1, 1, 0)).text(),
            "1 duplicate row removed, 1 unique row remains. Ctrl+Z to undo"
        );
        assert_eq!(
            Report::of(rows(1, 7, 0)).text(),
            "1 duplicate row removed, 7 unique rows remain. Ctrl+Z to undo"
        );
        assert_eq!(
            Report::of(rows(2, 1, 0)).text(),
            "2 duplicate rows removed, 1 unique row remains. Ctrl+Z to undo"
        );
    }

    #[test]
    fn the_counts_carry_thousands_separators() {
        assert_eq!(
            Report::of(rows(1_200, 98_800, 0)).text(),
            "1,200 duplicate rows removed, 98,800 unique rows remain. Ctrl+Z to undo"
        );
    }

    #[test]
    fn a_removed_row_that_was_hidden_adds_its_own_sentence_last() {
        assert_eq!(
            Report::of(rows(3, 5, 2)).text(),
            "3 duplicate rows removed, 5 unique rows remain. Ctrl+Z to undo. Some of the removed rows were hidden."
        );
    }

    #[test]
    fn the_refusals_say_what_to_do_and_name_the_merged_range() {
        assert_eq!(
            refusal_text(Refusal::Empty),
            "Nothing to remove duplicates from. Select cells that contain data and try again."
        );
        assert_eq!(
            refusal_text(Refusal::Merged(Range::parse_a1("B2:C3").unwrap())),
            "Remove Duplicates does not work on merged cells (B2:C3). Unmerge them or select a range without them."
        );
        assert_eq!(
            refusal_text(Refusal::TooLarge),
            "This data block is too large to find automatically. Select the range and try again."
        );
        assert_eq!(
            refusal_text(Refusal::Array(Range::parse_a1("B2:B3").unwrap())),
            "Remove Duplicates cannot move part of an array formula (B2:B3). Select a range that does not cut through it."
        );
        assert_eq!(
            refusal_text(Refusal::TooManyCells),
            "There are too many cells to compare. Select fewer rows or fewer columns and try again."
        );
        assert_eq!(
            stale_inspect_text(),
            "The sheet changed while its data was being read, so Remove Duplicates did not open. Try again."
        );
        assert_eq!(
            stale_text(),
            "The sheet changed while the dialog was open, so nothing was removed. Open Remove Duplicates again."
        );
    }

    fn spanish() -> Translator {
        let load = |language| embedded_catalog(language).unwrap();
        Translator::new(
            Language::Spanish,
            load(Language::Spanish),
            load(Language::English),
        )
    }

    fn say(translator: &Translator, key: &'static str, count: u64) -> String {
        translator.format(
            key,
            &Arguments {
                count: Some(count),
                named: &[],
            },
        )
    }

    #[test]
    fn the_spanish_counts_follow_their_plurals() {
        let es = spanish();
        assert_eq!(say(&es, "dedupe.removed", 1), "Se quitó 1 fila duplicada");
        assert_eq!(
            say(&es, "dedupe.removed", 3),
            "Se quitaron 3 filas duplicadas"
        );
        assert_eq!(say(&es, "dedupe.remaining", 1), "queda 1 fila única");
        assert_eq!(say(&es, "dedupe.remaining", 5), "quedan 5 filas únicas");
        assert_eq!(
            say(&es, "dedupe.remaining", 1_500),
            "quedan 1.500 filas únicas"
        );
    }

    #[test]
    fn the_spanish_result_joins_the_counts_and_the_hidden_sentence_like_the_english_one() {
        let es = spanish();
        let result = es.format(
            "dedupe.result",
            &Arguments {
                count: None,
                named: &[
                    ("removed", "Se quitaron 3 filas duplicadas".to_string()),
                    ("remaining", "quedan 5 filas únicas".to_string()),
                ],
            },
        );
        assert_eq!(
            result,
            "Se quitaron 3 filas duplicadas, quedan 5 filas únicas. Ctrl+Z para deshacer"
        );
        assert_eq!(
            es.text("dedupe.result_hidden"),
            "Algunas de las filas quitadas estaban ocultas."
        );
        assert_eq!(
            es.text("dedupe.none_found"),
            "No se encontraron filas duplicadas."
        );
    }
}
