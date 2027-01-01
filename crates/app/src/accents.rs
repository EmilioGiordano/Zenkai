use std::ops::RangeInclusive;

use gpui_kit::component::command::CommandState;
use gpui_kit::*;
use icu_normalizer::{ComposingNormalizerBorrowed, DecomposingNormalizerBorrowed};

// What is left of an accent once its letter is written apart from it.
const COMBINING_ACCENTS: RangeInclusive<char> = '\u{300}'..='\u{36f}';

// Unicode takes these for letters of their own, and people leave their strokes out as accents.
fn without_stroke(letter: char) -> char {
    match letter {
        'đ' => 'd',
        'ı' => 'i',
        'ł' => 'l',
        'ø' => 'o',
        _ => letter,
    }
}

fn without_accents(text: &str) -> String {
    let plain: String = DecomposingNormalizerBorrowed::new_nfd()
        .normalize(&text.to_lowercase())
        .chars()
        .filter(|letter| !COMBINING_ACCENTS.contains(letter))
        .map(without_stroke)
        .collect();
    // The marks that stay make another letter, as が from か, so they join theirs again.
    ComposingNormalizerBorrowed::new_nfc()
        .normalize(&plain)
        .into_owned()
}

// What is typed to find a command, a setting, a file or a chat, whatever the case and the accents of
// both. Searches in the cells do not come here: they match as in Excel.
pub struct Query {
    typed: SharedString,
    plain: String,
}

impl Query {
    pub fn new(typed: &str) -> Query {
        Query {
            typed: typed.to_string().into(),
            plain: without_accents(typed),
        }
    }

    pub fn of(list: &Entity<CommandState>, cx: &App) -> Query {
        Query::new(list.read(cx).query(cx).trim())
    }

    pub fn is_empty(&self) -> bool {
        self.plain.is_empty()
    }

    pub fn is_in(&self, text: &str) -> bool {
        self.is_empty() || without_accents(text).contains(&self.plain)
    }

    pub fn starts(&self, text: &str) -> bool {
        without_accents(text).starts_with(&self.plain)
    }

    // A `CommandState` only finds an item that holds what was typed, letter by letter. So an item
    // gets its texts without accents, and what was typed too when one of them holds it.
    pub fn keywords<'a>(&self, texts: impl IntoIterator<Item = &'a str>) -> Vec<SharedString> {
        let mut keywords = Vec::new();
        for text in texts {
            if !text.is_ascii() {
                keywords.push(without_accents(text).into());
            }
            if !self.typed.is_ascii() && self.is_in(text) {
                keywords.push(self.typed.clone());
            }
        }
        keywords
    }
}

// The list picks where to scroll before the keywords of a text typed with accents reach it, and
// they may add rows above the highlighted one. They are in the next frame, so the one after it
// scrolls again.
pub fn reveal_highlight(
    list: &Entity<CommandState>,
) -> impl Fn(&str, &mut Window, &mut App) + use<> {
    let list = list.downgrade();
    move |query, window, _| {
        if query.is_ascii() {
            return;
        }
        let list = list.clone();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| {
                let revealed = list.update(cx, |list, cx| {
                    let Some(highlighted) = list.selected_index() else {
                        return;
                    };
                    // Only a change of the highlight scrolls.
                    list.set_selected_index(None, window, cx);
                    list.set_selected_index(Some(highlighted), window, cx);
                });
                if let Err(error) = revealed {
                    tracing::debug!(%error, "the search closed before its rows were drawn");
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Query, without_accents};

    // Both ways to search: the one of the app, and a list that gets the keywords.
    #[track_caller]
    fn finds(text: &str, typed: &str) -> bool {
        let query = Query::new(typed);
        let wanted = typed.to_lowercase();
        let holds = |text: &str| text.to_lowercase().contains(&wanted);
        let listed = holds(text) || query.keywords([text]).iter().any(|text| holds(text));
        assert_eq!(listed, query.is_in(text), "{typed}");
        listed
    }

    #[test]
    fn a_letter_loses_its_accents_in_any_language() {
        for (text, plain) in [
            ("Mostrar Fórmulas", "mostrar formulas"),
            ("AÑO", "ano"),
            ("Übersicht", "ubersicht"),
            ("Čeština", "cestina"),
            ("Tiếng Việt", "tieng viet"),
            ("İstanbul", "istanbul"),
            ("Ελλάδα", "ελλαδα"),
            ("cafe\u{301}", "cafe"),
            ("Łódź", "lodz"),
            ("Đà Nẵng", "da nang"),
            ("Øresund", "oresund"),
            ("ガ", "ガ"),
            ("각", "각"),
        ] {
            assert_eq!(without_accents(text), plain);
        }
    }

    #[test]
    fn a_text_is_found_with_all_some_or_none_of_its_accents() {
        for typed in [
            "Configuración de página",
            "configuracion de pagina",
            "configuracion de página",
            "CONFIGURACIÓN DE PAGINA",
            "pa\u{301}gina",
        ] {
            assert!(finds("Configuración de página", typed), "{typed}");
        }
        assert!(!finds(
            "Configuración de página",
            "configuracion de paginas"
        ));
    }

    #[test]
    fn a_text_without_accents_is_found_by_one_typed_with_them() {
        assert!(finds("informacion.xlsx", "información"));
        assert!(finds("informacio\u{301}n.xlsx", "información"));
        assert!(!finds("informe.xlsx", "información"));
    }

    #[test]
    fn a_letter_with_another_mark_is_not_found_by_its_first_part() {
        assert!(!finds("が", "か"));
        assert!(!finds("각", "가"));
    }

    #[test]
    fn a_text_starts_with_a_query_whatever_the_accents_of_both() {
        assert!(Query::new("ano").starts("Año 2026"));
        assert!(Query::new("Año").starts("ano 2026"));
        assert!(!Query::new("2026").starts("Año 2026"));
    }

    #[test]
    fn plain_texts_get_no_keywords_from_a_plain_query() {
        assert!(Query::new("open").keywords(["Open", "Save As"]).is_empty());
    }
}
