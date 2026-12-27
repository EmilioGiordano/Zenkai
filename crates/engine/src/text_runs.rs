// The fonts inside the texts of the opened file. The model keeps only the letters, so a save takes
// them from here when it writes the text as a shared string.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ironcalc::export::get_shared_string_item_xml;

use crate::unused_texts::fits;

// By the model's number of the string, which it never gives to another text, the content of the
// <si> element.
#[derive(Clone, Debug, Default)]
pub(crate) struct TextRuns(Arc<BTreeMap<usize, Arc<str>>>);

impl TextRuns {
    pub(crate) fn new(runs: BTreeMap<usize, Arc<str>>) -> TextRuns {
        TextRuns(Arc::new(runs))
    }

    // The model gives a typed text the number of the last string equal to it, which must not be
    // one with fonts.
    pub(crate) fn follow_with_plain(&self, texts: &mut Vec<String>) {
        let with_fonts = self.0.keys().filter_map(|number| texts.get(*number));
        let mut last: HashMap<&str, usize> = with_fonts.map(|text| (text.as_str(), 0)).collect();
        if last.is_empty() {
            return;
        }
        for (number, text) in texts.iter().enumerate() {
            if let Some(last) = last.get_mut(text.as_str()) {
                *last = number;
            }
        }
        let mut numbers: Vec<usize> = last.into_values().collect();
        numbers.retain(|number| self.0.contains_key(number));
        numbers.sort_unstable();
        let plain: Vec<String> = numbers
            .iter()
            .map(|number| texts[*number].clone())
            .collect();
        texts.extend(plain);
    }

    // Whether any string from number `first` on has them.
    pub(crate) fn any_from(&self, first: usize) -> bool {
        self.0.range(first..).next().is_some()
    }

    // The <si> elements of `texts`, the first of them number `first`, for a part that holds
    // `other_bytes` more and may take `limit`: past it they go without the fonts, to be saved.
    pub(crate) fn items_of(
        &self,
        texts: &[String],
        first: usize,
        other_bytes: u64,
        limit: u64,
    ) -> String {
        if self.any_from(first) {
            let items: String = (first..)
                .zip(texts)
                .map(|(number, text)| match self.0.get(&number) {
                    Some(runs) => format!("<si>{runs}</si>"),
                    None => get_shared_string_item_xml(text),
                })
                .collect();
            if fits(&items, other_bytes, limit) {
                return items;
            }
            tracing::warn!("the fonts inside the texts do not fit; the texts are saved plain");
        }
        texts
            .iter()
            .map(|text| get_shared_string_item_xml(text))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_text_follows_only_those_whose_last_one_has_fonts() {
        let runs = TextRuns::new(
            [0, 1, 3, 4]
                .map(|number| (number, Arc::<str>::from("runs")))
                .into(),
        );
        let read = ["a", "b", "a", "c", "c", "d"].map(String::from);
        let mut texts = read.to_vec();
        runs.follow_with_plain(&mut texts);
        assert_eq!(texts[..read.len()], read);
        assert_eq!(texts[read.len()..], ["b", "c"]);
        let followed = texts.clone();
        runs.follow_with_plain(&mut texts);
        assert_eq!(texts, followed);
    }
}
