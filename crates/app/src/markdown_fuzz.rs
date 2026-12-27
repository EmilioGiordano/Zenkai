// Structured fuzzing of the links and images of a Markdown document, whose text comes from
// outside: whatever a target says, what is accepted is a web address or a plain local file.
use std::path::{Component, Path};

use proptest::prelude::*;

use crate::markdown_images::{image_path, image_urls};
use crate::markdown_links::{LinkTarget, classify_link, host_of, shown_target};

// What the pieces below can spell of each kind, written out so that the code is not its own judge.
const OPENED: [&str; 2] = ["xlsx", "md"];
const DEVICES: [&str; 4] = ["NUL", "CON", "COM1", "LPT\u{b9}"];
const DISGUISES: [char; 5] = ['\t', '\n', '\u{202e}', '\u{200b}', '\u{feff}'];
const MOST_IMAGES: usize = 256;
const MOST_SHOWN: usize = 80;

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
    "%3F%3F",
    "/%3F%3F/",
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

fn one_word(target: String) -> String {
    let word: String = target.split_whitespace().collect();
    format!("a{}", word.replace("![", ""))
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn has_a_device_or_a_stream(path: &Path) -> bool {
    path.components().any(|part| {
        let Component::Normal(name) = part else {
            return false;
        };
        let name = name.to_string_lossy().to_uppercase();
        let stem = name
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end_matches(' ');
        name.contains(':') || DEVICES.contains(&stem)
    })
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
                let written = path.to_string_lossy();
                prop_assert!(path.has_root(), "{path:?} depends on the folder of the app");
                prop_assert!(!written.starts_with("//") && !written.starts_with("\\\\"), "{path:?}");
                prop_assert!(!cfg!(windows) || !written.starts_with("\\??"), "{path:?}");
                prop_assert!(!has_a_device_or_a_stream(&path), "{path:?}");
                prop_assert!(OPENED.contains(&extension(&path).as_str()), "{path:?}");
            }
            LinkTarget::Anchor | LinkTarget::Refused => {}
        }
    }

    #[test]
    fn an_image_is_always_a_picture_inside_the_folder_of_the_document(url in target()) {
        if let Some(path) = image_path(&url, Some(folder())) {
            let inside = path.strip_prefix(folder());
            prop_assert!(
                inside.is_ok_and(|inside| {
                    inside.components().all(|part| matches!(part, Component::Normal(_)))
                }),
                "{path:?}"
            );
            prop_assert!(!has_a_device_or_a_stream(&path), "{path:?}");
            prop_assert_eq!(extension(&path), "png");
        }
    }

    #[test]
    fn what_is_shown_of_a_link_hides_nothing(targets in prop::collection::vec(target(), 1..8)) {
        let url = targets.concat();
        let visible: Vec<char> = url.chars().filter(|c| !DISGUISES.contains(c)).collect();
        let mut expected: String = visible.iter().take(MOST_SHOWN).collect();
        if visible.len() > MOST_SHOWN {
            expected.push('\u{2026}');
        }
        prop_assert_eq!(shown_target(&url), expected);
        let host = host_of(&url);
        prop_assert!(!host.contains('@') && !host.contains(DISGUISES), "{host:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 500, ..ProptestConfig::default() })]

    #[test]
    fn every_image_is_listed_up_to_the_most_there_can_be(
        targets in prop::collection::vec(target().prop_map(|target| target.replace(')', "")), 0..300),
    ) {
        let text: String = targets.iter().map(|target| format!("text ![alt]({target}) ")).collect();
        let expected: Vec<&str> = targets.iter().take(MOST_IMAGES).map(|target| target.trim()).collect();
        let listed = image_urls(&text);
        prop_assert!(listed.len() <= MOST_IMAGES);
        prop_assert_eq!(&listed[..expected.len()], expected.as_slice());
    }

    #[test]
    fn every_definition_of_a_target_is_listed(
        targets in prop::collection::vec(target().prop_map(one_word), 0..300),
    ) {
        let text: String = targets.iter().map(|target| format!("[x]: {target}\n")).collect();
        let expected: Vec<&str> = targets
            .iter()
            .take(MOST_IMAGES)
            .map(|target| target.trim_matches(['<', '>']))
            .collect();
        prop_assert_eq!(image_urls(&text), expected);
    }
}
