//! Resolves relationship targets to the ZIP entry names of package parts.

/// Relationship targets longer than this are not followed. Part names in real
/// packages are well under a hundred bytes, and Windows paths stop at 260; the
/// cap bounds the work a hostile target can cause.
pub const MAX_TARGET_BYTES: usize = 2048;

/// The ZIP entry name of the part that a relationship of the part `source`
/// points at, resolved as Excel does: an absolute target (`/xl/comments1.xml`)
/// from the package root, a relative one (`../comments1.xml`) from the folder
/// of `source`, with `.` and `..` segments applied.
///
/// Returns `None` for an external target, an empty or overlong one, and one
/// whose `..` segments climb above the package root, which is never clamped
/// to the root.
pub fn relationship_part_name(
    source: &str,
    target: &str,
    target_mode: Option<&str>,
) -> Option<String> {
    if target_mode.is_some_and(|mode| mode.eq_ignore_ascii_case("External"))
        || target.is_empty()
        || target.len() > MAX_TARGET_BYTES
    {
        return None;
    }
    let mut segments: Vec<&str> = Vec::new();
    let path = match target.strip_prefix('/') {
        Some(absolute) => absolute,
        None => {
            if let Some((folder, _)) = source.rsplit_once('/') {
                segments.extend(folder.split('/'));
            }
            target
        }
    };
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            name => segments.push(name),
        }
    }
    if segments.is_empty() {
        return None;
    }
    Some(segments.join("/"))
}

#[cfg(test)]
mod tests {
    use super::{relationship_part_name, MAX_TARGET_BYTES};

    const SHEET: &str = "xl/worksheets/sheet1.xml";

    fn resolved(source: &str, target: &str) -> Option<String> {
        relationship_part_name(source, target, None)
    }

    #[test]
    fn relative_targets_resolve_from_the_source_folder() {
        assert_eq!(
            resolved(SHEET, "../comments1.xml").as_deref(),
            Some("xl/comments1.xml")
        );
        assert_eq!(
            resolved(SHEET, "./../drawings/./drawing1.xml").as_deref(),
            Some("xl/drawings/drawing1.xml")
        );
        assert_eq!(
            resolved("xl/workbook.xml", "worksheets/sheet1.xml").as_deref(),
            Some(SHEET)
        );
        assert_eq!(
            resolved("", "xl/workbook.xml").as_deref(),
            Some("xl/workbook.xml")
        );
    }

    #[test]
    fn absolute_targets_resolve_from_the_package_root() {
        assert_eq!(
            resolved(SHEET, "/xl/comments/comment1.xml").as_deref(),
            Some("xl/comments/comment1.xml")
        );
        assert_eq!(
            resolved(SHEET, "/xl/./tables/../tables/table1.xml").as_deref(),
            Some("xl/tables/table1.xml")
        );
    }

    #[test]
    fn targets_above_the_package_root_name_nothing() {
        assert_eq!(resolved(SHEET, "../../../x"), None);
        assert_eq!(resolved("xl/workbook.xml", "../../x"), None);
        assert_eq!(resolved(SHEET, "/../x"), None);
        assert_eq!(resolved(SHEET, "../.."), None);
        assert_eq!(resolved(SHEET, "/"), None);
        assert_eq!(resolved(SHEET, ""), None);
    }

    #[test]
    fn external_and_overlong_targets_name_nothing() {
        for mode in ["External", "external"] {
            assert_eq!(
                relationship_part_name(SHEET, "../comments1.xml", Some(mode)),
                None
            );
        }
        assert_eq!(
            relationship_part_name(SHEET, "../comments1.xml", Some("Internal")).as_deref(),
            Some("xl/comments1.xml")
        );
        let longest = format!("/{}", "a".repeat(MAX_TARGET_BYTES - 1));
        assert_eq!(
            resolved(SHEET, &longest).map(|name| name.len()),
            Some(MAX_TARGET_BYTES - 1)
        );
        assert_eq!(resolved(SHEET, &format!("{longest}a")), None);
    }
}
