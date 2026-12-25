use std::io::{self, Read, Write};
use std::ops::Range;

use super::{Markup, Scanner, attribute_span, cannot_splice, head, scanner, tag_name};

// A sheet has one view per window of its workbook, each with a few selections; past this they
// are not written in place.
const MAX_VIEWS_BYTES: usize = 4 * 1024 * 1024;

// The zoom a sheet's main view gets, in the attributes of `<sheetView>` that hold it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewZoom {
    pub percent: u16,
    pub attributes: &'static [&'static str],
}

// Excel edits every sheet whose tab is selected at once, so a sheet that is no longer the active
// one must not stay selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabMark {
    Selected,
    Unselected,
}

// What changes in the views of a sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewEdit {
    pub zoom: Option<ViewZoom>,
    pub tab: Option<TabMark>,
}

fn with_attribute(tag: &[u8], name: &str, value: &str) -> Vec<u8> {
    let (start, end, text) = match attribute_span(tag, name.as_bytes()) {
        Some((start, end)) => (start, end, value.to_string()),
        None => {
            let after_name = 1 + tag_name(tag).len();
            (after_name, after_name, format!(r#" {name}="{value}""#))
        }
    };
    [&tag[..start], text.as_bytes(), &tag[end..]].concat()
}

impl ViewEdit {
    pub fn is_empty(&self) -> bool {
        self.zoom.is_none() && self.tab.is_none()
    }

    fn on_main(&self, tag: &[u8]) -> Vec<u8> {
        let mut tag = tag.to_vec();
        if let Some(zoom) = self.zoom {
            for name in zoom.attributes {
                tag = with_attribute(&tag, name, &zoom.percent.to_string());
            }
        }
        match self.tab {
            Some(TabMark::Selected) => with_attribute(&tag, "tabSelected", "1"),
            Some(TabMark::Unselected) => with_attribute(&tag, "tabSelected", "0"),
            None => tag,
        }
    }

    // The view of another window of the workbook.
    fn on_other(&self, tag: &[u8]) -> Vec<u8> {
        match self.tab {
            Some(TabMark::Unselected) => with_attribute(tag, "tabSelected", "0"),
            Some(TabMark::Selected) | None => tag.to_vec(),
        }
    }

    // `prefix` is the sheet's own, colon included, or nothing.
    pub(super) fn new_views(&self, prefix: &[u8]) -> Vec<u8> {
        let view = [&b"<"[..], prefix, br#"sheetView workbookViewId="0"/>"#].concat();
        let view = self.on_main(&view);
        let list = [prefix, b"sheetViews>"].concat();
        [&b"<"[..], &list, &view, b"</", &list].concat()
    }

    // `scan` has just read the start tag of `<sheetViews>`. The view changed is the one of the
    // first workbook window, else the first, the one the sheet is opened with.
    pub(super) fn on_views<R: Read>(
        &self,
        scan: &mut Scanner<R>,
        list: Markup,
        prefix: &[u8],
    ) -> io::Result<Vec<u8>> {
        if list == Markup::Empty {
            return Ok(self.new_views(prefix));
        }
        let mut held = scan.tag.clone();
        let mut views: Vec<Range<usize>> = Vec::new();
        let mut first_window = None;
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
            let is_own_view = tag_name(&scan.tag)
                .strip_prefix(prefix)
                .is_some_and(|name| name == b"sheetView");
            if is_child && is_own_view {
                let of_first_window = attribute_span(&scan.tag, b"workbookViewId")
                    .is_some_and(|(start, end)| scan.tag[start..end].trim_ascii() == b"0");
                if of_first_window && first_window.is_none() {
                    first_window = Some(views.len());
                }
                views.push(held.len()..held.len() + scan.tag.len());
            }
            held.extend_from_slice(&scan.tag);
            match kind {
                Markup::Start => depth += 1,
                Markup::End => depth -= 1,
                Markup::Empty | Markup::Other => {}
            }
        }
        if views.is_empty() {
            // Its frozen panes and selection are in there, in a form not known here.
            if holds_children {
                return Err(cannot_splice("the sheet's views are not plain ones"));
            }
            return Ok(self.new_views(prefix));
        }
        let main = first_window.unwrap_or(0);
        let mut written = Vec::with_capacity(held.len());
        let mut copied = 0;
        for (index, view) in views.into_iter().enumerate() {
            written.extend_from_slice(&held[copied..view.start]);
            let tag = &held[view.clone()];
            written.extend(match index == main {
                true => self.on_main(tag),
                false => self.on_other(tag),
            });
            copied = view.end;
        }
        written.extend_from_slice(&held[copied..]);
        Ok(written)
    }
}

// The whole part with only its views changed.
pub(crate) fn copy_with_views<R: Read, W: Write>(
    part: R,
    views: &ViewEdit,
    out: &mut W,
) -> io::Result<()> {
    let mut scan = scanner(part);
    head(&mut scan, &mut *out, None, Some(views))?;
    out.write_all(&scan.tag)?;
    scan.rest(&mut *out)
}

// Whether `copy_with_views` can write the part, found by reading up to its cell data.
pub(crate) fn check_views<R: Read>(part: R, views: &ViewEdit) -> io::Result<()> {
    head(&mut scanner(part), &mut io::sink(), None, Some(views)).map(|_| ())
}

// Whether a view of the sheet, in any window, has its tab selected.
pub(crate) fn tab_is_selected<R: Read>(part: R) -> io::Result<bool> {
    let mut scan = scanner(part);
    loop {
        if !scan.text(None)? {
            return Err(cannot_splice("the sheet has no sheet data"));
        }
        let kind = scan.markup()?;
        if !matches!(kind, Markup::Start | Markup::Empty) {
            continue;
        }
        let name = tag_name(&scan.tag);
        let local = name.rsplit(|byte| *byte == b':').next().unwrap_or(name);
        match local {
            b"sheetData" => return Ok(false),
            b"sheetView" => {
                let selected = attribute_span(&scan.tag, b"tabSelected")
                    .map(|(start, end)| scan.tag[start..end].trim_ascii());
                if matches!(selected, Some(b"1" | b"true")) {
                    return Ok(true);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::splice::is_cannot_splice;

    const ROOT: &str =
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#;
    const PREFIXED_ROOT: &str =
        r#"<x:worksheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#;
    const NORMAL: ViewEdit = ViewEdit {
        zoom: Some(ViewZoom {
            percent: 150,
            attributes: &["zoomScale", "zoomScaleNormal"],
        }),
        tab: None,
    };
    const PAGE: ViewEdit = ViewEdit {
        zoom: Some(ViewZoom {
            percent: 150,
            attributes: &["zoomScaleNormal"],
        }),
        tab: None,
    };
    const SELECTED: ViewEdit = ViewEdit {
        zoom: None,
        tab: Some(TabMark::Selected),
    };
    const UNSELECTED: ViewEdit = ViewEdit {
        zoom: None,
        tab: Some(TabMark::Unselected),
    };

    fn zoomed(views: &ViewEdit, xml: &str) -> io::Result<String> {
        check_views(xml.as_bytes(), views)?;
        let mut out = Vec::new();
        copy_with_views(xml.as_bytes(), views, &mut out)?;
        Ok(String::from_utf8(out).unwrap())
    }

    // `before` and `after` stand where the views go; everything else must stay as it was.
    fn assert_zoomed(zoom: &ViewEdit, before: &str, after: &str) {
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
    fn a_tab_is_selected_in_the_first_window_and_unselected_in_all() {
        let views = |first: &str, second: &str| {
            format!(
                r#"<sheetViews><sheetView{second} workbookViewId="1"/><sheetView{first} zoomScale="70" workbookViewId="0"><selection sqref="B2"/></sheetView></sheetViews>"#
            )
        };
        let (on, off) = (r#" tabSelected="1""#, r#" tabSelected="0""#);
        assert_zoomed(&UNSELECTED, &views(on, on), &views(off, off));
        assert_zoomed(&UNSELECTED, &views("", on), &views(off, off));
        assert_zoomed(&SELECTED, &views("", ""), &views(on, ""));
        assert_zoomed(&SELECTED, &views(off, off), &views(on, off));
    }

    #[test]
    fn a_tab_selected_in_any_window_is_found() {
        let selected = |views: &str| {
            let sheet = format!("{ROOT}<sheetViews>{views}</sheetViews><sheetData/></worksheet>");
            tab_is_selected(sheet.as_bytes()).unwrap()
        };
        assert!(selected(
            r#"<sheetView tabSelected="0"/><sheetView tabSelected="true"/>"#
        ));
        assert!(!selected(r#"<sheetView/><sheetView tabSelected="0"/>"#));
        let error = tab_is_selected(ROOT.as_bytes()).unwrap_err();
        assert!(is_cannot_splice(&error), "{error}");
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
    fn a_sheet_that_prefixes_its_elements_gets_the_zoom_too() {
        let sheet = |views: &str| {
            format!(
                r#"{PREFIXED_ROOT}<x:sheetPr/><x:dimension ref="A1"/>{views}<x:sheetData ><x:row r="1"/></x:sheetData></x:worksheet>"#
            )
        };
        let view = |zoom: &str| {
            sheet(&format!(
                r#"<x:sheetViews><x:sheetView{zoom} workbookViewId="0"><x:pane ySplit="1" state="frozen"/></x:sheetView></x:sheetViews>"#
            ))
        };
        assert_eq!(
            zoomed(&NORMAL, &view(r#" zoomScale="85" zoomScaleNormal="85""#)).unwrap(),
            view(r#" zoomScale="150" zoomScaleNormal="150""#)
        );
        let new = sheet(
            r#"<x:sheetViews><x:sheetView zoomScaleNormal="150" zoomScale="150" workbookViewId="0"/></x:sheetViews>"#,
        );
        assert_eq!(zoomed(&NORMAL, &sheet("")).unwrap(), new);
        assert_eq!(zoomed(&NORMAL, &sheet("<x:sheetViews/>")).unwrap(), new);
    }

    #[test]
    fn a_part_that_cannot_be_read_is_not_taken_for_one_the_zoom_cannot_go_into() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("the disk is gone"))
            }
        }
        let error = check_views(ROOT.as_bytes().chain(Broken), &NORMAL).unwrap_err();
        assert!(!is_cannot_splice(&error), "{error}");
    }

    #[test]
    fn a_part_the_zoom_cannot_go_into_is_refused_before_it_is_written() {
        let refused = [
            r#"<x:worksheet xmlns:x="urn:other"><x:sheetData/></x:worksheet>"#.to_string(),
            format!("{PREFIXED_ROOT}<sheetViews/><x:sheetData/></x:worksheet>"),
            format!("{PREFIXED_ROOT}<sheetData/></x:worksheet>"),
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
            let error = check_views(xml.as_bytes(), &NORMAL).unwrap_err();
            assert!(is_cannot_splice(&error), "{xml}: {error}");
        }
    }
}
