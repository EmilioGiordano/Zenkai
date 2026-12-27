// Writes the charts and drawings that stay in a file once a sheet they read is deleted.

use std::io::{self, Read};

use quick_xml::NsReader;
use quick_xml::events::Event;
use quick_xml::name::{Namespace, ResolveResult};

use crate::splice::{
    Renamed, RowFormulas, SheetRenames, cannot_splice, with_sheets_renamed_in_xml,
};

const CHART: &[u8] = b"http://schemas.openxmlformats.org/drawingml/2006/chart";
const DRAWING: &[u8] = b"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";

// What Excel writes in the place of a lost reference is known only for these two parts.
fn is_chart_or_drawing(part: &[u8]) -> io::Result<bool> {
    let mut reader = NsReader::from_reader(part);
    loop {
        let (namespace, event) = reader.read_resolved_event().map_err(cannot_splice)?;
        let root = match event {
            Event::Start(root) | Event::Empty(root) => root,
            Event::Eof => return Ok(false),
            _ => continue,
        };
        let ResolveResult::Bound(Namespace(namespace)) = namespace else {
            return Ok(false);
        };
        return Ok(matches!(
            (namespace, root.local_name().as_ref()),
            (CHART, b"chartSpace") | (DRAWING, b"wsDr")
        ));
    }
}

// `part` with `#REF!` for each reference to a sheet of `lost`, and then the names of `renames`.
// The values a chart keeps of those cells stay: Excel shows them.
pub(crate) fn without_lost_references(
    part: &[u8],
    lost: &SheetRenames,
    renames: &SheetRenames,
) -> io::Result<Vec<u8>> {
    if !is_chart_or_drawing(part)? {
        return Err(cannot_splice("a part reads a deleted sheet"));
    }
    let mut left = String::with_capacity(part.len());
    Renamed::new(part, lost, RowFormulas::OfThePart)
        .read_to_string(&mut left)
        .map_err(cannot_splice)?;
    let renamed = with_sheets_renamed_in_xml(&left, renames)?;
    Ok(renamed.unwrap_or(left).into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::splice::is_cannot_splice;

    fn left(part: &str) -> io::Result<String> {
        let lost = SheetRenames::lost(["Gone", "It's gone"]);
        let renames = SheetRenames::new([("Other", "Gone")]);
        let left = without_lost_references(part.as_bytes(), &lost, &renames)?;
        Ok(String::from_utf8(left).unwrap())
    }

    fn chart(body: &str) -> String {
        let chart = std::str::from_utf8(CHART).unwrap();
        format!(r#"<?xml version="1.0"?><c:chartSpace xmlns:c="{chart}">{body}</c:chartSpace>"#)
    }

    fn drawing(body: &str) -> String {
        let drawing = std::str::from_utf8(DRAWING).unwrap();
        format!(r#"<wsDr xmlns="{drawing}">{body}</wsDr>"#)
    }

    #[test]
    fn a_chart_and_a_drawing_lose_whole_references() {
        for (before, after) in [
            ("<c:f>Gone!$A$1:$A$3</c:f>", "<c:f>#REF!</c:f>"),
            ("<c:f>'It&apos;&apos;s gone'!$A$1</c:f>", "<c:f>#REF!</c:f>"),
            ("<c:f>gone!Total</c:f>", "<c:f>#REF!</c:f>"),
            ("<c:f>Other!$A$1</c:f>", "<c:f>Gone!$A$1</c:f>"),
            ("<c:f>[1]Gone!$A$1</c:f>", "<c:f>[1]Gone!$A$1</c:f>"),
            ("<c:v>Gone!A1</c:v>", "<c:v>Gone!A1</c:v>"),
            (
                r#"<e:sqref xmlns:e="urn:extension">Gone!$A$1</e:sqref>"#,
                r#"<e:sqref xmlns:e="urn:extension">#REF!</e:sqref>"#,
            ),
        ] {
            assert_eq!(left(&chart(before)).unwrap(), chart(after));
        }
        let labels = |cells: &str| {
            chart(&format!(
                r#"<e:datalabelsRange xmlns:e="urn:extension"><e:f>{cells}</e:f><e:dlblRangeCache><c:pt idx="0"><c:v>a</c:v></c:pt></e:dlblRangeCache></e:datalabelsRange>"#
            ))
        };
        assert_eq!(left(&labels("Gone!$A$1:$A$3")).unwrap(), labels("#REF!"));
        let linked = |to: &str| drawing(&format!(r#"<sp macro="" textlink="{to}"/>"#));
        assert_eq!(left(&linked("Gone!$A$2")).unwrap(), linked("#REF!"));
    }

    #[test]
    fn what_excel_leaves_elsewhere_is_not_guessed() {
        let extended = "http://schemas.microsoft.com/office/drawing/2014/chartex";
        for part in [
            chart("<c:f>(Gone!$A$1,Gone!$A$3)</c:f>"),
            chart("<c:f>Gone!$A$1:Gone!$A$3</c:f>"),
            chart("<c:pivotSource><c:name>[Book.xlsx]Gone!Pivot</c:name></c:pivotSource>"),
            chart("<c:other>Gone!$A$1</c:other>"),
            chart(r#"<e:f xmlns:e="urn:extension">Gone!$A$1</e:f>"#),
            chart(r#"<e:g xmlns:e="urn:extension"><e:datalabelsRange/><e:f>Gone!$A$1</e:f></e:g>"#),
            chart(
                r#"<e:g xmlns:e="urn:extension"><e:datalabelsRange><e:f>One!$A$1</e:f></e:datalabelsRange><e:f>Gone!$A$1</e:f></e:g>"#,
            ),
            drawing(r#"<e:tool xmlns:e="urn:extension" cellRange="Gone!$A$1"/>"#),
            "<xml><ClientData><FmlaLink>Gone!$A$1</FmlaLink></ClientData></xml>".to_string(),
            r#"<formControlPr fmlaLink="Gone!$A$1"/>"#.to_string(),
            format!(r#"<chartSpace xmlns="{extended}"><f>Gone!$A$1</f></chartSpace>"#),
            "<chartSpace><f>Gone!$A$1</f></chartSpace>".to_string(),
        ] {
            assert!(is_cannot_splice(&left(&part).unwrap_err()), "{part}");
        }
    }
}
