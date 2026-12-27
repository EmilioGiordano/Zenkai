// Structured fuzzing of the links and images of a Markdown document, whose text comes from
// outside: whatever a target says, what is accepted is a web address or a plain local file.
use std::path::{Component, Path};

use proptest::prelude::*;

use crate::files::{is_openable, is_remote_or_device};
use crate::markdown_images::{image_path, image_urls};
use crate::markdown_links::{
    LinkTarget, classify_link, host_of, is_invisible_or_bidi, names_a_device, shown_target,
};
use crate::text_document::DocumentKind;

const PIECES: &[&str] = &[
    "/",
    "\\",
    "//",
    "\\\\",
    "..",
    ".",
    ":",
    "C:",
    "%43%3A",
    "%2F",
    "%5C",
    "%2e%2e",
    "%00",
    "%",
    "%é",
    "%FF",
    "?",
    "#",
    "@",
    " ",
    "\t",
    "\n",
    "http://",
    "HTTPS://",
    "file:",
    "javascript:",
    "\\\\?\\",
    "\\\\.\\",
    "UNC\\",
    "host",
    "share",
    "NUL",
    "con",
    "COM1",
    "LPT\u{b9}",
    "a",
    "ñ",
    "\u{202e}",
    "\u{200b}",
    "\u{feff}",
    ".xlsx",
    ".md",
    ".png",
    ".PNG",
    ".svg",
    ".exe",
    "![",
    "](",
    ")",
    "[a]: ",
    "<",
    ">",
];

fn text() -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(PIECES.to_vec()), 0..14)
        .prop_map(|pieces| pieces.concat())
}

fn target() -> impl Strategy<Value = String> {
    let endings = vec!["", ".xlsx", ".md", ".png"];
    (text(), prop::sample::select(endings)).prop_map(|(text, ending)| format!("{text}{ending}"))
}

fn folder() -> &'static Path {
    if cfg!(windows) {
        Path::new("C:\\docs")
    } else {
        Path::new("/docs")
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 6000, ..ProptestConfig::default() })]

    #[test]
    fn a_link_opens_the_web_or_a_local_file_the_app_reads(url in target()) {
        match classify_link(&url, Some(folder())) {
            LinkTarget::Web(address) => {
                let lowered = address.to_ascii_lowercase();
                prop_assert!(lowered.starts_with("http:") || lowered.starts_with("https:"));
            }
            LinkTarget::File(path) => {
                prop_assert!(!is_remote_or_device(&path) && !names_a_device(&path), "{path:?}");
                prop_assert!(
                    is_openable(&path) || DocumentKind::of(&path) == DocumentKind::Markdown,
                    "{path:?}"
                );
            }
            LinkTarget::Anchor | LinkTarget::Refused => {}
        }
    }

    #[test]
    fn an_image_is_always_inside_the_folder_of_the_document(url in target()) {
        if let Some(path) = image_path(&url, Some(folder())) {
            let inside = path.strip_prefix(folder());
            prop_assert!(inside.is_ok(), "{path:?}");
            prop_assert!(
                inside.unwrap().components().all(|part| matches!(part, Component::Normal(_))),
                "{path:?}"
            );
            prop_assert!(!names_a_device(&path), "{path:?}");
        }
    }

    #[test]
    fn the_images_of_any_text_are_pieces_of_it(text in text()) {
        for url in image_urls(&text) {
            prop_assert!(text.contains(url));
        }
    }

    #[test]
    fn what_is_shown_of_a_link_hides_nothing(url in target()) {
        let shown = shown_target(&url);
        prop_assert!(shown.chars().count() <= 81);
        prop_assert!(!shown.chars().any(is_invisible_or_bidi));
        prop_assert!(!host_of(&url).chars().any(is_invisible_or_bidi));
    }
}
