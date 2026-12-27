// The fonts inside the texts of the opened file. The model keeps only the letters, so a save takes
// them from here when it writes the text as a shared string.

use std::collections::{BTreeMap, BTreeSet};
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

    pub(crate) fn numbers(&self) -> BTreeSet<usize> {
        self.0.keys().copied().collect()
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
