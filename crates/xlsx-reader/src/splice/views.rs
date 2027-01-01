use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::ops::Range;

use super::{
    Markup, Scanner, attribute_span, cannot_splice, check_encoding, head, other_sheet_prefix,
    scanner, tag_name,
};

// A sheet has one view per window of its workbook, each with a few selections; past this they
// are not written in place.
const MAX_VIEWS_BYTES: usize = 4 * 1024 * 1024;

// The zoom a sheet's main view gets, in the attributes of `<sheetView>` that hold it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewZoom {
    pub percent: u16,
    pub attributes: &'static [&'static str],
}

// Whether the tab of a sheet is selected in a window, told by its place in the workbook. Excel
// edits every sheet whose tab is selected at once, so a sheet that is no longer the active one must
// not stay selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabMark {
    pub window: usize,
    pub selected: bool,
}

// What changes in the views of a sheet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewEdit {
    pub zoom: Option<ViewZoom>,
    pub tabs: Vec<TabMark>,
}

const FIRST_WINDOW: usize = 0;

fn window_named(view: &[u8]) -> Option<usize> {
    let (start, end) = attribute_span(view, b"workbookViewId")?;
    let id = std::str::from_utf8(&view[start..end]).ok()?;
    id.trim().parse().ok()
}

// The view the sheet is opened with, the first of those that name the first window or else the
// first of all, which then counts as the one of that window.
fn main_view(windows: &mut [Option<usize>]) -> usize {
    let main = windows
        .iter()
        .position(|window| *window == Some(FIRST_WINDOW))
        .unwrap_or(0);
    if let Some(window) = windows.get_mut(main) {
        *window = Some(FIRST_WINDOW);
    }
    main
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
        self.zoom.is_none() && self.tabs.is_empty()
    }

    fn on_main(&self, tag: &[u8]) -> Vec<u8> {
        let mut tag = tag.to_vec();
        if let Some(zoom) = self.zoom {
            for name in zoom.attributes {
                tag = with_attribute(&tag, name, &zoom.percent.to_string());
            }
        }
        self.with_tab(&tag, Some(FIRST_WINDOW))
    }

    fn with_tab(&self, tag: &[u8], window: Option<usize>) -> Vec<u8> {
        match self.tabs.iter().find(|mark| Some(mark.window) == window) {
            Some(mark) if mark.selected => with_attribute(tag, "tabSelected", "1"),
            Some(_) => with_attribute(tag, "tabSelected", "0"),
            None => tag.to_vec(),
        }
    }

    // `prefix` is the sheet's own, colon included, or nothing.
    pub(super) fn new_views(&self, prefix: &[u8]) -> Vec<u8> {
        let view = [&b"<"[..], prefix, br#"sheetView workbookViewId="0"/>"#].concat();
        let view = self.on_main(&view);
        let list = [prefix, b"sheetViews>"].concat();
        [&b"<"[..], &list, &view, b"</", &list].concat()
    }

    // `scan` has just read the start tag of `<sheetViews>`. The zoom changes in the main view, and
    // the tab in the view of each window marked.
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
        let mut windows = Vec::new();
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
                windows.push(window_named(&scan.tag));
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
        let main = main_view(&mut windows);
        let mut written = Vec::with_capacity(held.len());
        let mut copied = 0;
        for (index, (view, window)) in views.into_iter().zip(windows).enumerate() {
            written.extend_from_slice(&held[copied..view.start]);
            let tag = &held[view.clone()];
            written.extend(match index == main {
                true => self.on_main(tag),
                false => self.with_tab(tag, window),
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

// A chart, macro or dialog sheet with only its views changed. One without views is refused, and so
// is any other part, as a damaged file can name one as such a sheet.
pub(crate) fn copy_other_sheet_with_views<R: Read, W: Write>(
    part: R,
    views: &ViewEdit,
    out: &mut W,
) -> io::Result<()> {
    let mut scan = scanner(part);
    let mut depth = 0usize;
    let mut prefix = Vec::new();
    loop {
        if !scan.text(Some(&mut *out))? {
            return Err(cannot_splice("the sheet has no views"));
        }
        let kind = scan.markup()?;
        let name = tag_name(&scan.tag);
        match kind {
            Markup::Other if name == b"?xml" => check_encoding(&scan.tag)?,
            Markup::Other => {}
            Markup::Start if depth == 0 => {
                prefix = other_sheet_prefix(&scan.tag)
                    .ok_or_else(|| cannot_splice("the part is not a sheet of a known kind"))?;
                depth = 1;
            }
            Markup::Start | Markup::Empty
                if depth == 1
                    && name.strip_prefix(prefix.as_slice()) == Some(&b"sheetViews"[..]) =>
            {
                out.write_all(&views.on_views(&mut scan, kind, &prefix)?)?;
                return scan.rest(out);
            }
            Markup::Start => depth += 1,
            Markup::End => depth = depth.saturating_sub(1),
            Markup::Empty => {}
        }
        out.write_all(&scan.tag)?;
    }
}

// The windows a sheet of any kind has a view for, and whether its tab is selected there. Only a
// dialog sheet can have neither views nor sheet data.
pub(crate) fn tab_by_window<R: Read>(part: R) -> io::Result<BTreeMap<usize, bool>> {
    let mut scan = scanner(part);
    let mut windows = Vec::new();
    let mut selected = Vec::new();
    let mut read = 0;
    loop {
        if !scan.text(None)? {
            return Err(cannot_splice("the sheet has no views and no sheet data"));
        }
        let kind = scan.markup()?;
        let name = tag_name(&scan.tag);
        let local = name.rsplit(|byte| *byte == b':').next().unwrap_or(name);
        match (kind, local) {
            (Markup::Start | Markup::Empty, b"sheetData")
            | (Markup::End, b"sheetViews")
            | (Markup::End | Markup::Empty, b"dialogsheet") => break,
            (Markup::Start | Markup::Empty, b"sheetView") => {
                read += scan.tag.len();
                if read > MAX_VIEWS_BYTES {
                    return Err(cannot_splice("the sheet's views are larger than Excel's"));
                }
                windows.push(window_named(&scan.tag));
                let mark = attribute_span(&scan.tag, b"tabSelected")
                    .map(|(start, end)| scan.tag[start..end].trim_ascii());
                selected.push(matches!(mark, Some(b"1" | b"true")));
            }
            _ => {}
        }
    }
    main_view(&mut windows);
    let mut tabs = BTreeMap::new();
    for (window, selected) in windows.into_iter().zip(selected) {
        if let Some(window) = window {
            *tabs.entry(window).or_default() |= selected;
        }
    }
    Ok(tabs)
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
        tabs: Vec::new(),
    };
    const PAGE: ViewEdit = ViewEdit {
        zoom: Some(ViewZoom {
            percent: 150,
            attributes: &["zoomScaleNormal"],
        }),
        tabs: Vec::new(),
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
    fn new_views_go_after_the_head_of_a_sheet_that_mixes_two_prefixes() {
        let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        let sheet = |views: &str| {
            format!(
                r#"<worksheet xmlns="{main}" xmlns:x="{main}"><x:sheetPr><x:tabColor rgb="FF00FF00"/></x:sheetPr><x:dimension ref="A1"/>{views}<x:sheetFormatPr defaultRowHeight="15"/><sheetData/></worksheet>"#
            )
        };
        let views = r#"<sheetViews><sheetView zoomScaleNormal="150" zoomScale="150" workbookViewId="0"/></sheetViews>"#;
        assert_eq!(zoomed(&NORMAL, &sheet("")).unwrap(), sheet(views));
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

    fn tabs(marks: &[(usize, bool)]) -> ViewEdit {
        let marks = marks.iter();
        ViewEdit {
            zoom: None,
            tabs: marks
                .map(|&(window, selected)| TabMark { window, selected })
                .collect(),
        }
    }

    #[test]
    fn a_tab_is_marked_in_the_view_of_its_window() {
        let views = |second: &str, first: &str| {
            format!(
                r#"<sheetViews><sheetView{second} workbookViewId="1"/><sheetView{first} zoomScale="70" workbookViewId="0"><selection sqref="B2"/></sheetView></sheetViews>"#
            )
        };
        let (on, off) = (r#" tabSelected="1""#, r#" tabSelected="0""#);
        assert_zoomed(&tabs(&[(0, false)]), &views(on, on), &views(on, off));
        assert_zoomed(&tabs(&[(1, true)]), &views("", on), &views(on, on));
        assert_zoomed(
            &tabs(&[(0, true), (1, false)]),
            &views(on, ""),
            &views(off, on),
        );
        assert_zoomed(&tabs(&[(2, true)]), &views("", on), &views("", on));
    }

    #[test]
    fn the_only_view_is_the_one_of_the_first_window_whatever_it_names() {
        for id in ["", r#" workbookViewId="7""#, r#" workbookViewId="x""#] {
            assert_zoomed(
                &tabs(&[(0, false)]),
                &format!(r#"<sheetViews><sheetView tabSelected="1"{id}/></sheetViews>"#),
                &format!(r#"<sheetViews><sheetView tabSelected="0"{id}/></sheetViews>"#),
            );
        }
    }

    #[test]
    fn the_tab_is_read_in_each_window() {
        let tabs = |views: &str| {
            let sheet = format!("{ROOT}<sheetViews>{views}</sheetViews><sheetData/></worksheet>");
            let tabs = tab_by_window(sheet.as_bytes()).unwrap();
            tabs.into_iter().collect::<Vec<_>>()
        };
        let second = r#"<sheetView tabSelected="true" workbookViewId="1"/>"#;
        let first = |mark: &str| format!(r#"<sheetView{mark} workbookViewId="0"/>"#);
        assert_eq!(
            tabs(&format!("{second}{}", first(""))),
            [(0, false), (1, true)]
        );
        let on = first(r#" tabSelected="1""#);
        assert_eq!(tabs(&format!("{second}{on}")), [(0, true), (1, true)]);
        assert_eq!(tabs(&format!("{on}{}", first(""))), [(0, true)]);
        assert_eq!(tabs(second), [(0, true)]);
        assert_eq!(tabs(""), []);
        assert_eq!(
            tabs(r#"<sheetView/><sheetView tabSelected="0"/>"#),
            [(0, false)]
        );
        let dialog = "<dialogsheet><sheetFormatPr/></dialogsheet>";
        assert_eq!(tab_by_window(dialog.as_bytes()).unwrap().len(), 0);
        let error = tab_by_window(ROOT.as_bytes()).unwrap_err();
        assert!(is_cannot_splice(&error), "{error}");
    }

    #[test]
    fn a_sheet_the_model_does_not_hold_changes_only_its_views() {
        let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        for prefix in ["", "x:"] {
            let sheet = |mark: &str| {
                format!(
                    r#"<?xml version="1.0"?><{prefix}chartsheet xmlns="{main}" xmlns:x="{main}"><{prefix}sheetPr/><{prefix}sheetViews><{prefix}sheetView tabSelected="{mark}" zoomScale="85" workbookViewId="0" zoomToFit="1"/></{prefix}sheetViews><{prefix}pageMargins left="0.7"/></{prefix}chartsheet>"#
                )
            };
            let mut out = Vec::new();
            let views = tabs(&[(0, false)]);
            copy_other_sheet_with_views(sheet("1").as_bytes(), &views, &mut out).unwrap();
            assert_eq!(String::from_utf8(out).unwrap(), sheet("0"));
        }
        let views = r#"<sheetViews><sheetView tabSelected="1"/></sheetViews>"#;
        let macros = "http://schemas.microsoft.com/office/excel/2006/main";
        for (start, end) in [
            (
                format!(
                    r#"<xm:macrosheet xmlns="{main}" xmlns:xm="{macros}"><dimension ref="A1"/>"#
                ),
                "<sheetData/></xm:macrosheet>",
            ),
            (
                format!(r#"<dialogsheet xmlns="{main}"><sheetPr/>"#),
                "</dialogsheet>",
            ),
        ] {
            let mut out = Vec::new();
            let sheet = format!("{start}{views}{end}");
            copy_other_sheet_with_views(sheet.as_bytes(), &tabs(&[(0, false)]), &mut out).unwrap();
            let off = views.replace('1', "0");
            assert_eq!(
                String::from_utf8(out).unwrap(),
                format!("{start}{off}{end}")
            );
        }
        for refused in [
            format!(r#"<xm:macrosheet xmlns:xm="{macros}">{views}</xm:macrosheet>"#),
            format!(r#"<macrosheet xmlns="{main}">{views}</macrosheet>"#),
            format!(r#"<chartsheet xmlns="{main}"><sheetPr/></chartsheet>"#),
            format!(r#"<chartsheet xmlns="{main}"><sheetPr>{views}</sheetPr></chartsheet>"#),
            format!(r#"<worksheet xmlns="{main}">{views}<sheetData/></worksheet>"#),
            format!(r#"<chartsheet xmlns="urn:other">{views}</chartsheet>"#),
            format!(r#"<Relationships xmlns="{main}">{views}</Relationships>"#),
        ] {
            let mark = tabs(&[(0, false)]);
            let error = copy_other_sheet_with_views(refused.as_bytes(), &mark, &mut Vec::new());
            assert!(is_cannot_splice(&error.unwrap_err()), "{refused}");
        }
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
