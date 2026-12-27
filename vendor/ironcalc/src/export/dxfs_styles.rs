use crate::export::styles_util::{get_alignment, get_dxf_border_xml, get_dxf_fill_xml};
use ironcalc_base::types::{Color, Dxf, DxfFont, NumFmt, Styles};

use super::escape::escape_xml;

fn get_dxf_font_xml(font: &DxfFont) -> String {
    let mut parts: Vec<String> = Vec::new();
    // One that is off takes away what the cell has, so it is written too.
    for (switch, on, off) in [
        (font.b, "<b/>", r#"<b val="0"/>"#),
        (font.i, "<i/>", r#"<i val="0"/>"#),
        (font.u, "<u/>", r#"<u val="none"/>"#),
        (font.strike, "<strike/>", r#"<strike val="0"/>"#),
    ] {
        if let Some(is_on) = switch {
            parts.push(if is_on { on } else { off }.to_string());
        }
    }
    if let Some(sz) = font.sz {
        parts.push(format!("<sz val=\"{sz}\"/>"));
    }
    match &font.color {
        Color::Rgb(s) => {
            parts.push(format!("<color rgb=\"FF{}\"/>", s.trim_start_matches('#')));
        }
        Color::Theme(idx, tint) => {
            if *tint == 0.0 {
                parts.push(format!("<color theme=\"{idx}\"/>"));
            } else {
                parts.push(format!("<color theme=\"{idx}\" tint=\"{:.16}\"/>", tint));
            }
        }
        Color::None => {}
    }
    parts.join("")
}

fn get_dxf_num_fmt_xml(num_fmt: &NumFmt) -> String {
    let code = escape_xml(&num_fmt.format_code);
    format!(
        "<numFmt numFmtId=\"{}\" formatCode=\"{code}\"/>",
        num_fmt.num_fmt_id
    )
}

// Excel refuses a file whose dxf has these in another order (CT_Dxf is a sequence).
pub(crate) fn get_dxf_xml(dxf: &Dxf) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(font) = &dxf.font {
        let inner = get_dxf_font_xml(font);
        if !inner.is_empty() {
            parts.push(format!("<font>{inner}</font>"));
        }
    }
    if let Some(num_fmt) = &dxf.num_fmt {
        parts.push(get_dxf_num_fmt_xml(num_fmt));
    }
    if let Some(fill) = &dxf.fill {
        parts.push(get_dxf_fill_xml(fill));
    }
    if let Some(alignment) = &dxf.alignment {
        parts.push(get_alignment(alignment));
    }
    if let Some(border) = &dxf.border {
        parts.push(get_dxf_border_xml(border));
    }
    format!("<dxf>{}</dxf>", parts.join(""))
}

pub(crate) fn get_dxfs_xml(styles: &Styles) -> String {
    let dxfs = &styles.dxfs;
    let count = dxfs.len();
    if count == 0 {
        return "<dxfs count=\"0\"/>".to_string();
    }
    let inner: String = dxfs.iter().map(get_dxf_xml).collect();
    format!("<dxfs count=\"{count}\">{inner}</dxfs>")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use ironcalc_base::types::{Alignment, DxfBorder, Fill};

    use super::*;

    #[test]
    fn a_rule_format_is_written_in_the_order_excel_asks_for() {
        let dxf = Dxf {
            font: Some(DxfFont {
                b: Some(true),
                ..Default::default()
            }),
            fill: Some(Fill {
                color: Color::Rgb("#FF0000".to_string()),
            }),
            border: Some(DxfBorder::default()),
            num_fmt: Some(NumFmt {
                num_fmt_id: 164,
                format_code: "0.0".to_string(),
            }),
            alignment: Some(Alignment {
                wrap_text: true,
                ..Default::default()
            }),
        };
        let xml = get_dxf_xml(&dxf);
        let places = ["<font>", "<numFmt ", "<fill>", "<alignment ", "<border"]
            .map(|part| xml.find(part).unwrap());
        assert!(places.is_sorted(), "{xml}");
    }
}
