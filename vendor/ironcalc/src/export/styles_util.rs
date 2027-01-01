use ironcalc_base::types::{
    Alignment, Border, BorderItem, Color, DxfBorder, DxfBorderSide, Fill, HorizontalAlignment,
    VerticalAlignment,
};

pub(crate) fn get_color_xml(color: &Color, name: &str) -> String {
    match color {
        Color::Rgb(s) => {
            let hex = s.trim_start_matches('#');
            format!("<{name} rgb=\"FF{hex}\"/>")
        }
        Color::Theme(idx, tint) => {
            if *tint == 0.0 {
                format!("<{name} theme=\"{idx}\"/>")
            } else {
                format!("<{name} theme=\"{idx}\" tint=\"{:.16}\"/>", tint)
            }
        }
        Color::None => "".to_string(),
    }
}

pub(crate) fn get_alignment(alignment: &Alignment) -> String {
    let wrap_text = if alignment.wrap_text {
        " wrapText=\"1\""
    } else {
        ""
    };
    let shrink_to_fit = if alignment.shrink_to_fit {
        " shrinkToFit=\"1\""
    } else {
        ""
    };
    let horizontal = if alignment.horizontal != HorizontalAlignment::default() {
        format!(" horizontal=\"{}\"", alignment.horizontal)
    } else {
        "".to_string()
    };
    let vertical = if alignment.vertical != VerticalAlignment::default() {
        format!(" vertical=\"{}\"", alignment.vertical)
    } else {
        "".to_string()
    };
    // Flat (None) writes no attribute, so open + save with no edits leaves the record alone.
    let rotation = match alignment.text_rotation {
        None | Some(0) => "".to_string(),
        Some(raw) => format!(" textRotation=\"{raw}\""),
    };
    format!("<alignment{wrap_text}{shrink_to_fit}{horizontal}{vertical}{rotation}/>")
}

fn get_border_item_xml(item: &BorderItem, name: &str) -> String {
    let color = get_color_xml(&item.color, "color");
    format!("<{name} style=\"{}\">{color}</{name}>", item.style)
}

fn get_border_xml_inner(border: &Option<BorderItem>, name: &str) -> String {
    match border {
        Some(item) => get_border_item_xml(item, name),
        None => format!("<{name}/>"),
    }
}

pub(crate) fn get_border_xml(border: &Border) -> String {
    let left = get_border_xml_inner(&border.left, "left");
    let right = get_border_xml_inner(&border.right, "right");
    let top = get_border_xml_inner(&border.top, "top");
    let bottom = get_border_xml_inner(&border.bottom, "bottom");
    let diagonal = get_border_xml_inner(&border.diagonal, "diagonal");
    format!("<border>{left}{right}{top}{bottom}{diagonal}</border>")
}

pub(crate) fn get_dxf_border_xml(border: &DxfBorder) -> String {
    let sides: String = [
        (&border.left, "left"),
        (&border.right, "right"),
        (&border.top, "top"),
        (&border.bottom, "bottom"),
    ]
    .into_iter()
    .map(|(side, name)| match side {
        None => String::new(),
        Some(DxfBorderSide::Empty) => format!("<{name}/>"),
        Some(DxfBorderSide::Line(item)) => get_border_item_xml(item, name),
    })
    .collect();
    format!("<border>{sides}</border>")
}

pub(crate) fn get_fill_xml(fill: &Fill) -> String {
    if fill.color.is_some() {
        let fg_color = get_color_xml(&fill.color, "fgColor");
        let bg_color = "<bgColor indexed=\"64\"/>".to_string();
        format!(
            "<fill><patternFill patternType=\"solid\">{fg_color}{bg_color}</patternFill></fill>"
        )
    } else {
        "<fill><patternFill patternType=\"none\"/></fill>".to_string()
    }
}

pub(crate) fn get_dxf_fill_xml(fill: &Fill) -> String {
    let bg_color = get_color_xml(&fill.color, "bgColor");
    format!("<fill><patternFill>{bg_color}</patternFill></fill>")
}
