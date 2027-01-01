use std::ops::RangeInclusive;

use gpui_kit::component::command::CommandState;
use gpui_kit::*;
use icu_normalizer::DecomposingNormalizerBorrowed;

// What is left of an accent once its letter is written apart from it.
const COMBINING_ACCENTS: RangeInclusive<char> = '\u{300}'..='\u{36f}';

fn without_accents(text: &str) -> String {
    DecomposingNormalizerBorrowed::new_nfd()
        .normalize(&text.to_lowercase())
        .chars()
        .filter(|letter| !COMBINING_ACCENTS.contains(letter))
        .collect()
}

struct Accented {
    typed: SharedString,
    plain: String,
}

/// What is typed in the search of a list, which finds its items with and without accents.
pub struct Query(Option<Accented>);

impl Query {
    pub fn of(list: &Entity<CommandState>, cx: &App) -> Query {
        Query::new(&list.read(cx).query(cx))
    }

    fn new(typed: &str) -> Query {
        let typed = typed.trim();
        Query((!typed.is_ascii()).then(|| Accented {
            typed: typed.to_string().into(),
            plain: without_accents(typed),
        }))
    }

    // The list only finds an item that holds what was typed, letter by letter. So an item gets its
    // texts without accents, and what was typed too when that is found once both lose theirs.
    pub fn keywords<'a>(&self, texts: impl IntoIterator<Item = &'a str>) -> Vec<SharedString> {
        let mut keywords = Vec::new();
        for text in texts {
            if text.is_ascii() && self.0.is_none() {
                continue;
            }
            let plain = without_accents(text);
            if let Some(Accented {
                typed,
                plain: wanted,
            }) = &self.0
                && plain.contains(wanted)
            {
                keywords.push(typed.clone());
            }
            keywords.push(plain.into());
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

    // As the list does.
    fn finds(text: &str, typed: &str) -> bool {
        let wanted = typed.trim().to_lowercase();
        let holds = |text: &str| text.to_lowercase().contains(&wanted);
        holds(text)
            || Query::new(typed)
                .keywords([text])
                .iter()
                .any(|text| holds(text))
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
            " página ",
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
    fn plain_texts_get_no_keywords_from_a_plain_query() {
        assert!(Query::new("open").keywords(["Open", "Save As"]).is_empty());
    }
}
