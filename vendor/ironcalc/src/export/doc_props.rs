use chrono::{DateTime, NaiveDate, NaiveDateTime};
use ironcalc_base::{
    new_empty::{APPLICATION, APP_VERSION, IRONCALC_USER},
    types::Workbook,
};

use super::escape::escape_xml;
use crate::error::XlsxError;

// Application-Defined File Properties part
pub(crate) fn get_app_xml(_: &Workbook) -> String {
    // contains application name and version

    // The next few are not needed:
    // security. It is password protected (not implemented)
    // Scale
    // Titles of parts

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>
<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\" \
            xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\">\
  <Application>{APPLICATION}</Application>\
  <AppVersion>{APP_VERSION}</AppVersion>\
</Properties>"
    )
}

// A date as W3CDTF has it: a year, a month, a day or a time, whose seconds may be missing.
fn is_w3c_date(text: &str) -> bool {
    let without_seconds = || {
        let (minutes, zone) = text.split_at_checked("2026-12-24T02:08".len())?;
        DateTime::parse_from_rfc3339(&format!("{minutes}:00{zone}")).ok()
    };
    DateTime::parse_from_rfc3339(text).is_ok()
        || without_seconds().is_some()
        || NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f").is_ok()
        || ["", "-01", "-01-01"]
            .iter()
            .any(|rest| NaiveDate::parse_from_str(&format!("{text}{rest}"), "%Y-%m-%d").is_ok())
}

// Core File Properties part
pub(crate) fn get_core_xml(workbook: &Workbook, milliseconds: i64) -> Result<String, XlsxError> {
    // contains the name of the creator, last modified and date
    let metadata = &workbook.metadata;
    let creator = escape_xml(&metadata.creator);
    let last_modified_by = IRONCALC_USER.to_string();
    // Excel refuses the file for a date it cannot read, an empty one included.
    let created = if is_w3c_date(&metadata.created) {
        format!(
            "<dcterms:created xsi:type=\"dcterms:W3CDTF\">{}</dcterms:created>",
            metadata.created
        )
    } else {
        String::new()
    };
    // FIXME add now

    let seconds = milliseconds / 1000;
    let dt = match DateTime::from_timestamp(seconds, 0) {
        Some(s) => s,
        None => return Err(XlsxError::Xml(format!("Invalid timestamp: {milliseconds}"))),
    };
    let last_modified = dt.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>
<cp:coreProperties \
 xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
 xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" \
 xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" \
 xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"> \
<dc:title></dc:title><dc:subject></dc:subject>\
<dc:creator>{creator}</dc:creator>\
<cp:keywords></cp:keywords>\
<dc:description></dc:description>\
<cp:lastModifiedBy>{last_modified_by}</cp:lastModifiedBy>\
<cp:revision></cp:revision>\
{created}\
<dcterms:modified xsi:type=\"dcterms:W3CDTF\">{last_modified}</dcterms:modified>\
<cp:category></cp:category>\
<cp:contentStatus></cp:contentStatus>\
</cp:coreProperties>"
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use ironcalc_base::Model;

    use super::get_core_xml;

    #[test]
    fn core_xml_holds_no_date_excel_cannot_read_and_escapes_the_creator() {
        let mut model = Model::new_empty("Book", "en", "UTC", "en").unwrap();
        model.workbook.metadata.creator = "A & <B>".to_string();
        for (created, written) in [
            ("2026-12-24T02:08:30Z", true),
            ("2026-12-24T02:08:30.5+02:00", true),
            ("2026-12-24T02:08:30", true),
            ("2026-12-24T02:08Z", true),
            ("2026-12-24T02:08-03:00", true),
            ("2026-12-24T02:68Z", false),
            ("2026-12-24T02Z", false),
            ("2026-12-24", true),
            ("2026-12", true),
            ("2026", true),
            ("", false),
            (" ", false),
            ("yesterday", false),
            ("2026-13-01", false),
        ] {
            model.workbook.metadata.created = created.to_string();
            let core = get_core_xml(&model.workbook, 0).unwrap();
            assert_eq!(core.contains("dcterms:created"), written, "{created}");
            assert!(core.contains("<dc:creator>A &amp; &lt;B&gt;</dc:creator>"));
            roxmltree::Document::parse(&core).unwrap();
        }
    }
}
