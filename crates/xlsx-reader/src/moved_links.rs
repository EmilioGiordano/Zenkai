use std::io;
use std::path::{Component, Path, Prefix, absolute};

use crate::base::spliced;
use crate::sheet_list::{attribute_edit, parsed};
use crate::splice::escaped;

// What a link has to escape in the name of a folder, the last two because XML refuses them.
const ESCAPED: [char; 7] = ['%', '#', '?', ' ', ':', '\u{fffe}', '\u{ffff}'];

// Longer than any path a file system takes; one of a file made to be split in millions of
// folders would fill the memory.
const MAX_TARGET_BYTES: usize = 32 * 1024;

#[derive(Clone)]
struct Segment {
    name: String,
    written: String,
}

impl Segment {
    fn of_folder(name: &str) -> Segment {
        let mut written = String::with_capacity(name.len());
        for c in name.chars() {
            if ESCAPED.contains(&c) || c.is_control() {
                for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                    written.push_str(&format!("%{byte:02X}"));
                }
            } else {
                written.push(c);
            }
        }
        Segment {
            name: name.to_string(),
            written,
        }
    }

    fn of_link(written: &str) -> Segment {
        Segment {
            name: unescaped(written),
            written: written.to_string(),
        }
    }

    fn is(&self, other: &Segment) -> bool {
        match cfg!(windows) {
            true => self.name.to_lowercase() == other.name.to_lowercase(),
            false => self.name == other.name,
        }
    }
}

fn unescaped(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut plain = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let code = text
            .get(at + 1..at + 3)
            .filter(|digits| byte == b'%' && digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        plain.push(code.unwrap_or(byte));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(plain).unwrap_or_else(|_| text.to_string())
}

struct Folder {
    // What goes before the first folder: `C:`, `//server/share` or nothing.
    root: String,
    segments: Vec<Segment>,
}

impl Folder {
    // The one that holds `file`. None when its name is not text.
    fn of(file: &Path) -> Option<Folder> {
        let file = absolute(file).ok()?;
        let mut folder = Folder {
            root: String::new(),
            segments: Vec::new(),
        };
        for component in file.parent()?.components() {
            match component {
                Component::Prefix(prefix) => {
                    folder.root = match prefix.kind() {
                        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                            format!("{}:", char::from(letter.to_ascii_uppercase()))
                        }
                        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                            let share = Segment::of_folder(share.to_str()?).written;
                            format!("//{}/{share}", server.to_str()?)
                        }
                        _ => return None,
                    }
                }
                Component::RootDir | Component::CurDir => {}
                Component::ParentDir => {
                    folder.segments.pop();
                }
                Component::Normal(name) => {
                    folder.segments.push(Segment::of_folder(name.to_str()?));
                }
            }
        }
        Some(folder)
    }

    fn is(&self, other: &Folder) -> bool {
        self.root.eq_ignore_ascii_case(&other.root)
            && self.segments.len() == other.segments.len()
            && self.shared_with(&other.segments) == self.segments.len()
    }

    fn shared_with(&self, path: &[Segment]) -> usize {
        let pairs = self.segments.iter().zip(path);
        pairs.take_while(|(held, other)| held.is(other)).count()
    }
}

// Whether the file system reads it from the folder of the workbook: not an address, a path from
// a root or a place in the workbook itself.
fn is_relative(path: &str) -> bool {
    let first = path.split(['/', '\\']).next().unwrap_or_default();
    !first.is_empty() && !first.contains(':')
}

// The links of a workbook that goes from one folder to another, which open the same files as
// before.
pub struct MovedLinks {
    from: Folder,
    to: Folder,
}

impl MovedLinks {
    // None when the workbook stays in its folder, or one of them cannot be written in a link.
    pub fn between(from: &Path, to: &Path) -> Option<MovedLinks> {
        let (from, to) = (Folder::of(from)?, Folder::of(to)?);
        (!from.is(&to)).then_some(MovedLinks { from, to })
    }

    // None for a link that stays as it is.
    fn target(&self, target: &str) -> Option<String> {
        let (path, place) = target.split_at(target.find(['#', '?']).unwrap_or(target.len()));
        if target.len() > MAX_TARGET_BYTES || !is_relative(path) {
            return None;
        }
        let mut folders = self.from.segments.clone();
        for written in path.split(['/', '\\']) {
            match written {
                "" | "." => {}
                ".." => {
                    folders.pop()?;
                }
                _ => folders.push(Segment::of_link(written)),
            }
        }
        let written = |segments: &[Segment]| {
            let written: Vec<&str> = segments.iter().map(|held| held.written.as_str()).collect();
            written.join("/")
        };
        if !self.from.root.eq_ignore_ascii_case(&self.to.root) {
            // With the separators Excel writes in a full path.
            let path = format!("{}/{}", self.from.root, written(&folders)).replace('/', "\\");
            return Some(format!("file:///{path}{place}"));
        }
        let shared = self.to.shared_with(&folders);
        let up = "../".repeat(self.to.segments.len() - shared);
        let moved = format!("{up}{}", written(&folders[shared..]));
        let moved = if moved.is_empty() { "." } else { &moved };
        Some(format!("{moved}{place}"))
    }

    // The relationships part of a link to an external workbook.
    pub fn of_external_link(&self, relationships: &[u8]) -> io::Result<Vec<u8>> {
        let text = std::str::from_utf8(relationships).map_err(io::Error::other)?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let moved = self.relationships(text)?;
        Ok(moved.unwrap_or_else(|| relationships.to_vec()))
    }

    // The relationships part `text` with its links to files where the workbook goes. None when
    // it holds none that changes.
    pub(crate) fn relationships(&self, text: &str) -> io::Result<Option<Vec<u8>>> {
        let document = parsed(text)?;
        let mut edits = Vec::new();
        for node in document
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "Relationship")
        {
            let is_link = node.attribute("Type").is_some_and(|kind| {
                kind.ends_with("/hyperlink") || kind.ends_with("/externalLinkPath")
            });
            let is_external = node
                .attribute("TargetMode")
                .is_some_and(|mode| mode.eq_ignore_ascii_case("External"));
            if !is_link || !is_external {
                continue;
            }
            if let Some(moved) = node.attribute("Target").and_then(|held| self.target(held)) {
                let start = node.range().start;
                edits.push(attribute_edit(text, start, "Target", &escaped(&moved))?);
            }
        }
        Ok((!edits.is_empty()).then(|| spliced(text, edits)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(from: &str, to: &str, target: &str) -> Option<String> {
        MovedLinks::between(Path::new(from), Path::new(to))?.target(target)
    }

    #[test]
    fn a_link_climbs_and_goes_down_to_the_same_file() {
        for (to, target, expected) in [
            ("/x/sub/to.xlsx", "Book.xlsx", "../Book.xlsx"),
            ("/x/sub/to.xlsx", "sub/Book.xlsx", "Book.xlsx"),
            ("/x/sub/to.xlsx", "sub\\deep\\Book.xlsx", "deep/Book.xlsx"),
            ("/x/sub/to.xlsx", "./a/../Book.xlsx", "../Book.xlsx"),
            ("/x/sub/to.xlsx", "Book.xlsx#S!A1", "../Book.xlsx#S!A1"),
            ("/x/sub/to.xlsx", "my%20book.xlsx", "../my%20book.xlsx"),
            ("/x/sub/to.xlsx", "sub", "."),
            ("/y/to.xlsx", "../Book.xlsx", "../Book.xlsx"),
            ("/to.xlsx", "Book.xlsx", "x/Book.xlsx"),
        ] {
            let written = moved("/x/from.xlsx", to, target);
            assert_eq!(written.as_deref(), Some(expected), "{to} {target}");
        }
    }

    #[test]
    fn what_no_folder_tells_stays() {
        for target in [
            "",
            "#Sheet1!A1",
            "/abs/Book.xlsx",
            "\\\\server\\share\\Book.xlsx",
            "C:\\x\\Book.xlsx",
            "https://example.com/a",
            "mailto:a@example.com",
            "../../../../../../Book.xlsx",
        ] {
            assert_eq!(
                moved("/x/from.xlsx", "/y/to.xlsx", target),
                None,
                "{target}"
            );
        }
    }

    #[test]
    fn a_link_too_long_for_a_path_stays() {
        let long = "a/".repeat(MAX_TARGET_BYTES);
        assert_eq!(moved("/x/from.xlsx", "/y/to.xlsx", &long), None);
    }

    #[test]
    fn a_control_character_of_a_folder_is_escaped() {
        assert_eq!(
            Segment::of_folder("a\u{1}b\u{ffff}").written,
            "a%01b%EF%BF%BF"
        );
    }

    #[test]
    fn the_same_folder_moves_nothing() {
        for to in ["/x/to.xlsx", "/y/../x/to.xlsx"] {
            assert!(MovedLinks::between(Path::new("/x/from.xlsx"), Path::new(to)).is_none());
        }
    }

    #[test]
    fn an_escape_cut_short_is_read_as_it_is_written() {
        for (written, name) in [
            ("a%20b", "a b"),
            ("a%2", "a%2"),
            ("a%+5", "a%+5"),
            ("%zz%é", "%zz%é"),
        ] {
            assert_eq!(unescaped(written), name);
        }
    }

    #[cfg(windows)]
    #[test]
    fn another_drive_or_server_is_named_in_full() {
        for (from, expected) in [
            ("C:\\x y\\from.xlsx", r"file:///C:\x%20y\Book.xlsx"),
            (
                "\\\\server\\my share\\x\\from.xlsx",
                r"file:///\\server\my%20share\x\Book.xlsx",
            ),
        ] {
            let written = moved(from, "D:\\to.xlsx", "Book.xlsx");
            assert_eq!(written.as_deref(), Some(expected), "{from}");
        }
        assert!(moved("C:\\X\\from.xlsx", "c:\\x\\to.xlsx", "Book.xlsx").is_none());
        let same = moved(
            "\\\\?\\C:\\x\\from.xlsx",
            "C:\\x\\sub\\to.xlsx",
            "Book.xlsx",
        );
        assert_eq!(same.as_deref(), Some("../Book.xlsx"));
    }
}
