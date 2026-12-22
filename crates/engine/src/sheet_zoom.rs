use ironcalc::base::types::Workbook;
use zenkai_types::SheetZoom;
use zenkai_xlsx_reader::ViewZoom;

use crate::sheet_settings::{Carried, SheetSettings};

// Zenkai draws the normal grid whatever view the file opens in. In a page view `zoomScale` is
// that view's own zoom, so only the one kept for the normal grid is read and written.
fn holders(view: &str) -> &'static [&'static str] {
    match value(view, "view") {
        None | Some("normal") => &["zoomScale", "zoomScaleNormal"],
        Some(_) => &["zoomScaleNormal"],
    }
}

// `view` holds the attributes `sheet_settings` rebuilt, whose values have no spaces.
fn attributes(view: &str) -> impl Iterator<Item = (&str, &str)> {
    view.split_whitespace()
        .filter_map(|attribute| attribute.split_once('='))
        .map(|(name, value)| (name, value.trim_matches('"')))
}

fn value<'v>(view: &'v str, name: &str) -> Option<&'v str> {
    attributes(view)
        .find(|(found, _)| *found == name)
        .map(|(_, value)| value)
}

pub(crate) fn zoom_of(view: &str) -> SheetZoom {
    holders(view)
        .first()
        .and_then(|name| value(view, name)?.parse().ok())
        .and_then(SheetZoom::new)
        .unwrap_or_default()
}

fn with_zoom(view: &str, zoom: SheetZoom) -> String {
    let holders = holders(view);
    let percent = zoom.percent().to_string();
    attributes(view)
        .filter(|(name, _)| !holders.contains(name))
        .chain(holders.iter().map(|name| (*name, percent.as_str())))
        .map(|(name, value)| format!(" {name}=\"{value}\""))
        .collect()
}

// What a sheet written whole gets when the user chose another zoom than its file's.
pub(crate) fn zoomed(settings: Option<SheetSettings>, zoom: SheetZoom) -> Option<SheetSettings> {
    let view = settings
        .as_ref()
        .map_or("", |settings| settings.view.as_str());
    if zoom_of(view) == zoom {
        return settings;
    }
    let view = with_zoom(view, zoom);
    Some(SheetSettings {
        view,
        ..settings.unwrap_or_default()
    })
}

// By sheet position.
pub(crate) fn sheet_zooms(book: &Workbook, carried: &Carried) -> Vec<SheetZoom> {
    book.worksheets
        .iter()
        .map(|sheet| carried.zoom(sheet.sheet_id))
        .collect()
}

// The edit that brings the sheet at `index` of a file showing `saved` to its zoom now.
pub(crate) fn zoom_edit(
    book: &Workbook,
    carried: &Carried,
    saved: &[SheetZoom],
    index: usize,
) -> Option<ViewZoom> {
    let id = book.worksheets.get(index)?.sheet_id;
    let zoom = carried.zoom(id);
    (saved.get(index) != Some(&zoom)).then(|| ViewZoom {
        percent: zoom.percent(),
        attributes: holders(
            carried
                .get(id)
                .map_or("", |settings| settings.view.as_str()),
        ),
    })
}

#[cfg(test)]
mod tests {
    use zenkai_types::SheetZoom;

    use super::{with_zoom, zoom_of, zoomed};
    use crate::sheet_settings::SheetSettings;

    fn zoom(percent: u16) -> SheetZoom {
        SheetZoom::new(percent).unwrap()
    }

    #[test]
    fn the_zoom_read_is_the_one_of_the_normal_grid() {
        for (view, percent) in [
            ("", 100),
            (r#" zoomScale="150" zoomScaleNormal="80""#, 150),
            (r#" zoomScaleNormal="80""#, 100),
            (r#" view="normal" zoomScale="10""#, 10),
            (r#" view="pageBreakPreview" zoomScale="60""#, 100),
            (
                r#" view="pageLayout" zoomScale="60" zoomScaleNormal="400""#,
                400,
            ),
        ] {
            assert_eq!(zoom_of(view).percent(), percent, "{view}");
        }
    }

    #[test]
    fn writing_a_zoom_keeps_every_other_attribute() {
        assert_eq!(
            with_zoom(r#" showZeros="0" zoomScale="85""#, zoom(120)),
            r#" showZeros="0" zoomScale="120" zoomScaleNormal="120""#
        );
        assert_eq!(
            with_zoom(
                r#" view="pageLayout" zoomScale="60" zoomScalePageLayoutView="60""#,
                zoom(120)
            ),
            r#" view="pageLayout" zoomScale="60" zoomScalePageLayoutView="60" zoomScaleNormal="120""#
        );
    }

    #[test]
    fn a_sheet_at_the_zoom_of_its_file_is_written_as_it_was() {
        assert_eq!(zoomed(None, zoom(100)), None);
        let settings = SheetSettings {
            view: r#" zoomScale="85""#.to_string(),
            ..SheetSettings::default()
        };
        assert_eq!(zoomed(Some(settings.clone()), zoom(85)), Some(settings));
    }
}
