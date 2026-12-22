use std::io::{self, Read, Write};
use std::ops::Range;

use super::{Markup, Scanner, attribute_span, cannot_splice, head, scanner, tag_name};

// A sheet has one view per window of its workbook, each with a few selections; past this the
// zoom is not written in place.
const MAX_VIEWS_BYTES: usize = 4 * 1024 * 1024;
const NEW_VIEW: &[u8] = br#"<sheetView workbookViewId="0"/>"#;

// The zoom a sheet's main view gets, in the attributes of `<sheetView>` that hold it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewZoom {
    pub percent: u16,
    pub attributes: &'static [&'static str],
}

impl ViewZoom {
    fn on_tag(&self, tag: &[u8]) -> Vec<u8> {
        self.attributes.iter().fold(tag.to_vec(), |tag, name| {
            let (start, end, text) = match attribute_span(&tag, name.as_bytes()) {
                Some((start, end)) => (start, end, self.percent.to_string()),
                None => {
                    let after_name = 1 + tag_name(&tag).len();
                    let attribute = format!(r#" {name}="{}""#, self.percent);
                    (after_name, after_name, attribute)
                }
            };
            [&tag[..start], text.as_bytes(), &tag[end..]].concat()
        })
    }

    pub(super) fn new_views(&self) -> Vec<u8> {
        let view = self.on_tag(NEW_VIEW);
        [&b"<sheetViews>"[..], &view, b"</sheetViews>"].concat()
    }

    // `scan` has just read the start tag of `<sheetViews>`. The view changed is the one of the
    // first workbook window, else the first, the one the sheet is opened with.
    pub(super) fn on_views<R: Read>(
        &self,
        scan: &mut Scanner<R>,
        list: Markup,
    ) -> io::Result<Vec<u8>> {
        if list == Markup::Empty {
            return Ok(self.new_views());
        }
        let mut held = scan.tag.clone();
        let mut main: Option<(Range<usize>, bool)> = None;
        let mut holds_children = false;
        let mut depth = 1usize;
        while depth > 0 {
            let mut gap = Vec::new();
            scan.text_into(&mut gap)?;
            held.extend_from_slice(&gap);
            let kind = scan.markup()?;
            if held.len() + scan.tag.len() > MAX_VIEWS_BYTES {
                return Err(cannot_splice("the sheet's views are larger than Excel's"));
            }
            let is_child = depth == 1 && matches!(kind, Markup::Start | Markup::Empty);
            holds_children |= is_child;
            if is_child && tag_name(&scan.tag) == b"sheetView" {
                let first_window = attribute_span(&scan.tag, b"workbookViewId")
                    .is_some_and(|(start, end)| scan.tag[start..end].trim_ascii() == b"0");
                let better = main
                    .as_ref()
                    .is_none_or(|(_, held_first)| first_window && !held_first);
                if better {
                    main = Some((held.len()..held.len() + scan.tag.len(), first_window));
                }
            }
            held.extend_from_slice(&scan.tag);
            match kind {
                Markup::Start => depth += 1,
                Markup::End => depth -= 1,
                Markup::Empty | Markup::Other => {}
            }
        }
        let Some((view, _)) = main else {
            // Its frozen panes and selection are in there, in a form not known here.
            if holds_children {
                return Err(cannot_splice("the sheet's views are not plain ones"));
            }
            return Ok(self.new_views());
        };
        let tag = self.on_tag(&held[view.clone()]);
        Ok([&held[..view.start], tag.as_slice(), &held[view.end..]].concat())
    }
}

// The whole part with only the zoom of its main view changed.
pub(crate) fn copy_with_zoom<R: Read, W: Write>(
    part: R,
    zoom: &ViewZoom,
    out: &mut W,
) -> io::Result<()> {
    let mut scan = scanner(part);
    head(&mut scan, &mut *out, None, Some(zoom))?;
    out.write_all(&scan.tag)?;
    scan.rest(&mut *out)
}

// Whether `copy_with_zoom` can write the part, found by reading up to its cell data.
pub(crate) fn check_zoom<R: Read>(part: R, zoom: &ViewZoom) -> io::Result<()> {
    head(&mut scanner(part), &mut io::sink(), None, Some(zoom)).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::splice::is_cannot_splice;

    const ROOT: &str =
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#;
    const NORMAL: ViewZoom = ViewZoom {
        percent: 150,
        attributes: &["zoomScale", "zoomScaleNormal"],
    };
    const PAGE: ViewZoom = ViewZoom {
        percent: 150,
        attributes: &["zoomScaleNormal"],
    };

    fn zoomed(zoom: &ViewZoom, xml: &str) -> io::Result<String> {
        check_zoom(xml.as_bytes(), zoom)?;
        let mut out = Vec::new();
        copy_with_zoom(xml.as_bytes(), zoom, &mut out)?;
        Ok(String::from_utf8(out).unwrap())
    }

    // `before` and `after` stand where the views go; everything else must stay as it was.
    fn assert_zoomed(zoom: &ViewZoom, before: &str, after: &str) {
        let sheet = |views: &str| {
            format!(
                r#"{ROOT}<sheetPr/><dimension ref="A1:B9"/>{views}<sheetFormatPr defaultRowHeight="15"/><sheetData><!-- odd --><row r="1"><c r="A1"/></row></sheetData><pageMargins/></worksheet>"#
            )
        };
        assert_eq!(zoomed(zoom, &sheet(before)).unwrap(), sheet(after));
    }

    #[test]
    fn a_zoom_in_the_file_is_replaced_in_place() {
        assert_zoomed(
            &NORMAL,
            r#"<sheetViews><sheetView tabSelected="1" zoomScale="85" zoomScaleNormal='85' workbookViewId="0"><selection activeCell="B2" sqref="B2"/></sheetView></sheetViews>"#,
            r#"<sheetViews><sheetView tabSelected="1" zoomScale="150" zoomScaleNormal='150' workbookViewId="0"><selection activeCell="B2" sqref="B2"/></sheetView></sheetViews>"#,
        );
    }

    #[test]
    fn a_view_without_zoom_gets_it() {
        assert_zoomed(
            &NORMAL,
            r#"<sheetViews><sheetView workbookViewId="0"/></sheetViews>"#,
            r#"<sheetViews><sheetView zoomScaleNormal="150" zoomScale="150" workbookViewId="0"/></sheetViews>"#,
        );
    }

    #[test]
    fn a_page_view_keeps_its_own_zooms() {
        assert_zoomed(
            &PAGE,
            r#"<sheetViews><sheetView view="pageLayout" zoomScale="70" zoomScaleNormal="100" zoomScalePageLayoutView="70" workbookViewId="0"/></sheetViews>"#,
            r#"<sheetViews><sheetView view="pageLayout" zoomScale="70" zoomScaleNormal="150" zoomScalePageLayoutView="70" workbookViewId="0"/></sheetViews>"#,
        );
    }

    #[test]
    fn only_the_view_of_the_first_window_changes() {
        assert_zoomed(
            &NORMAL,
            r#"<sheetViews><sheetView zoomScale="60" workbookViewId="1"/><sheetView zoomScale="70" zoomScaleNormal="70" workbookViewId="0"/></sheetViews>"#,
            r#"<sheetViews><sheetView zoomScale="60" workbookViewId="1"/><sheetView zoomScale="150" zoomScaleNormal="150" workbookViewId="0"/></sheetViews>"#,
        );
    }

    #[test]
    fn a_sheet_without_views_gets_them_in_schema_order() {
        let views = r#"<sheetViews><sheetView zoomScaleNormal="150" zoomScale="150" workbookViewId="0"/></sheetViews>"#;
        assert_zoomed(&NORMAL, "", views);
        assert_zoomed(&NORMAL, "<sheetViews/>", views);
        assert_zoomed(&NORMAL, "<sheetViews><!-- none --></sheetViews>", views);
        assert_eq!(
            zoomed(&NORMAL, &format!("{ROOT}<sheetData/></worksheet>")).unwrap(),
            format!("{ROOT}{views}<sheetData/></worksheet>")
        );
    }

    #[test]
    fn a_part_the_zoom_cannot_go_into_is_refused_before_it_is_written() {
        let refused = [
            r#"<x:worksheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><x:sheetData/></x:worksheet>"#.to_string(),
            format!("{ROOT}<cols/><sheetViews/><sheetData/></worksheet>"),
            format!("{ROOT}<x:sheetViews/><sheetData/></worksheet>"),
            format!("{ROOT}<sheetViews><sheetView></worksheet>"),
            format!(
                r#"{ROOT}<sheetViews><x:sheetView workbookViewId="0"><x:pane ySplit="1"/></x:sheetView></sheetViews><sheetData/></worksheet>"#
            ),
            format!(
                r#"{ROOT}<sheetViews><mc:AlternateContent><mc:Choice><sheetView workbookViewId="0"/></mc:Choice></mc:AlternateContent></sheetViews><sheetData/></worksheet>"#
            ),
        ];
        for xml in refused {
            let error = check_zoom(xml.as_bytes(), &NORMAL).unwrap_err();
            assert!(is_cannot_splice(&error), "{xml}: {error}");
        }
    }
}
