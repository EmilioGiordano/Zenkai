use std::sync::Arc;

// The installed font families, read once per session off the UI thread.
#[derive(Clone, Debug, Default)]
pub(crate) enum SystemFonts {
    #[default]
    NotRead,
    Reading,
    Read(Arc<[String]>),
}

impl SystemFonts {
    pub(crate) fn names(&self) -> &[String] {
        match self {
            SystemFonts::Read(names) => names,
            SystemFonts::NotRead | SystemFonts::Reading => &[],
        }
    }

    // The system gave no list, which is different from not having it yet.
    pub(crate) fn is_empty_list(&self) -> bool {
        matches!(self, SystemFonts::Read(names) if names.is_empty())
    }
}

pub(crate) fn sorted(mut names: Vec<String>) -> Arc<[String]> {
    names.retain(|name| !name.trim().is_empty());
    names.sort_by_cached_key(|name| name.to_lowercase());
    names.dedup();
    names.into()
}

pub(crate) fn position(names: &[String], name: &str) -> Option<usize> {
    let wanted = name.trim().to_lowercase();
    names
        .iter()
        .position(|candidate| candidate.to_lowercase() == wanted)
}

// The first family that starts with what was typed, case ignored: what the field completes to.
pub(crate) fn completion(names: &[String], typed: &str) -> Option<usize> {
    let typed = typed.to_lowercase();
    if typed.is_empty() {
        return None;
    }
    names
        .iter()
        .position(|candidate| candidate.to_lowercase().starts_with(&typed))
}

#[cfg(test)]
mod tests {
    use super::{SystemFonts, completion, position, sorted};

    fn names() -> Vec<String> {
        ["Arial", "Calibri", "Cambria", "Candara", "consolas"]
            .map(String::from)
            .to_vec()
    }

    #[test]
    fn typing_completes_to_the_first_family_that_starts_with_it() {
        let names = names();
        assert_eq!(completion(&names, "ca"), Some(1));
        assert_eq!(completion(&names, "CAM"), Some(2));
        assert_eq!(completion(&names, "con"), Some(4));
        assert_eq!(completion(&names, "x"), None);
        assert_eq!(completion(&names, ""), None);
    }

    #[test]
    fn a_name_is_found_whatever_its_case() {
        let names = names();
        assert_eq!(position(&names, " calibri "), Some(1));
        assert_eq!(position(&names, "Calibr"), None);
    }

    #[test]
    fn the_list_is_sorted_ignoring_case_without_blanks_or_repeats() {
        let list = sorted(["b", "A", "", "a", "B", "  "].map(String::from).to_vec());
        assert_eq!(list.len(), 4);
        assert_eq!(list[0].to_lowercase(), "a");
        assert_eq!(list[3].to_lowercase(), "b");
    }

    #[test]
    fn an_empty_list_that_was_read_is_told_from_one_not_read_yet() {
        assert!(!SystemFonts::NotRead.is_empty_list());
        assert!(!SystemFonts::Reading.is_empty_list());
        assert!(SystemFonts::Read(sorted(Vec::new())).is_empty_list());
        assert!(!SystemFonts::Read(sorted(vec!["A".into()])).is_empty_list());
    }
}
