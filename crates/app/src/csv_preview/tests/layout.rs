use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, Styled as _, TestAppContext, Window, WindowBounds,
    WindowOptions, div, px, size,
};
use zenkai_i18n::t;
use zenkai_types::Language;

use super::{bounds_of, init_app, is_drawn, open_preview, preview_of, settled};
use crate::calm::Calm;
use crate::csv_preview::columns::Format;
use crate::csv_preview::details::{panel_options, panel_shell, panel_text};
use crate::csv_preview::resize::{Choice, Dimensions};
use crate::csv_preview::words::{self, Note};

const SIBLINGS: [&[&str]; 8] = [
    &[
        "csv-separator-group",
        "csv-decimal-group",
        "csv-dates-group",
        "csv-settings-summary",
    ],
    &["csv-keep-all-check", "csv-keep-all-hint"],
    &["csv-note-intro", "csv-note-entries"],
    &["csv-panel-options", "csv-panel-text"],
    &["csv-panel-label", "csv-panel-radios"],
    &["csv-panel-title", "csv-panel-reason"],
    &["csv-footer-hint", "csv-footer-cancel", "csv-footer-open"],
    &[
        "csv-block-0",
        "csv-block-1",
        "csv-block-2",
        "csv-block-3",
        "csv-block-4",
    ],
];

const INSIDE_ITS_BLOCK: [(&str, &str); 6] = [
    ("csv-panel-label", "csv-block-4"),
    ("csv-panel-title", "csv-block-4"),
    ("csv-panel-reason", "csv-block-4"),
    ("csv-keep-all-hint", "csv-block-1"),
    ("csv-note-intro", "csv-block-2"),
    ("csv-note-entries", "csv-block-2"),
];

const LONGEST_WARNING: &str = "Customer identification number,Order reference number,Tracking number of the parcel,Internal archive code\n0012,0034,12345678901234567890,0056\n";
const MINIMUM_WINDOW: (f32, f32) = (808.0, 688.0);

struct Case {
    window: (f32, f32),
    rem: f32,
    chosen: Option<(f32, f32)>,
    dialog_width: f32,
}

const CASES: [Case; 6] = [
    Case {
        window: MINIMUM_WINDOW,
        rem: 16.0,
        chosen: None,
        dialog_width: 760.0,
    },
    Case {
        window: (1000.0, 800.0),
        rem: 16.0,
        chosen: Some((760.0, 640.0)),
        dialog_width: 760.0,
    },
    Case {
        window: (1280.0, 800.0),
        rem: 16.0,
        chosen: None,
        dialog_width: 920.0,
    },
    Case {
        window: (1280.0, 800.0),
        rem: 16.0,
        chosen: Some((1200.0, 734.0)),
        dialog_width: 1200.0,
    },
    Case {
        window: (1700.0, 1000.0),
        rem: 16.0,
        chosen: Some((1600.0, 900.0)),
        dialog_width: 1600.0,
    },
    Case {
        window: (1600.0, 1000.0),
        rem: 24.0,
        chosen: None,
        dialog_width: 1380.0,
    },
];
const TEXT_SIZE: f32 = 14.0;
const TEXT_LINE: f32 = 18.0;

fn overlap(first: Bounds<Pixels>, second: Bounds<Pixels>) -> bool {
    let across =
        f32::from(first.right().min(second.right())) - f32::from(first.left().max(second.left()));
    let down =
        f32::from(first.bottom().min(second.bottom())) - f32::from(first.top().max(second.top()));
    across > 0.5 && down > 0.5
}

fn assert_no_overlap(cx: &mut TestAppContext, window: AnyWindowHandle, case: &str) {
    for group in SIBLINGS {
        assert!(
            is_drawn(cx, window, group[0]),
            "{case}: {} was not drawn",
            group[0]
        );
        let mut found: Vec<(&str, Bounds<Pixels>)> = Vec::new();
        for name in group {
            if is_drawn(cx, window, name) {
                found.push((*name, bounds_of(cx, window, name)));
            }
        }
        for (index, (first_name, first)) in found.iter().enumerate() {
            for (second_name, second) in &found[index + 1..] {
                assert!(
                    !overlap(*first, *second),
                    "{case}: {first_name} {first:?} overlaps {second_name} {second:?}"
                );
            }
        }
    }
}

fn assert_inside_its_block(cx: &mut TestAppContext, window: AnyWindowHandle, case: &str) {
    for (inner, block) in INSIDE_ITS_BLOCK {
        if !is_drawn(cx, window, inner) {
            continue;
        }
        let (inner_bounds, block_bounds) =
            (bounds_of(cx, window, inner), bounds_of(cx, window, block));
        assert!(
            inner_bounds.top() >= block_bounds.top() - px(0.5)
                && inner_bounds.bottom() <= block_bounds.bottom() + px(0.5),
            "{case}: {inner} {inner_bounds:?} sticks out of {block} {block_bounds:?}"
        );
    }
}

struct WrappingText {
    selector: &'static str,
    text: String,
    size: f32,
    line: f32,
    padding_top: f32,
}

fn shaped_height(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    text: &WrappingText,
    width: f32,
    scale: f32,
) -> f32 {
    cx.update_window(window, |_, window, _| {
        let run = window.text_style().to_run(text.text.len());
        let lines = window
            .text_system()
            .shape_text(
                text.text.clone().into(),
                px(text.size * scale),
                &[run],
                Some(px(width)),
                None,
            )
            .expect("the text shapes");
        lines
            .iter()
            .map(|line| f32::from(line.size(px(text.line * scale)).height))
            .sum()
    })
    .expect("the test window is open")
}

fn wrapping_texts(
    cx: &mut TestAppContext,
    host: &gpui_kit::Entity<super::Host>,
) -> Vec<WrappingText> {
    let preview = preview_of(cx, host);
    preview.read_with(cx, |preview, _| {
        let panel = words::panel(
            preview.columns.get(preview.selected),
            preview.format_of(preview.selected),
            preview.keep_all,
        );
        let note = words::note(&preview.columns, &preview.formats, preview.keep_all);
        let text = |selector, text: &str, size, line, padding_top| WrappingText {
            selector,
            text: text.to_string(),
            size,
            line,
            padding_top,
        };
        let entry_selectors = ["csv-note-entry-0", "csv-note-entry-1", "csv-note-entry-2"];
        let entries: Vec<WrappingText> = match &note {
            Note::Sentence(_) => Vec::new(),
            Note::Flagged { entries, more } => entries
                .iter()
                .map(|entry| entry.text.clone())
                .chain((*more > 0).then(|| t!("csv.note.more", number = *more)))
                .zip(entry_selectors)
                .map(|(entry, selector)| text(selector, &entry, TEXT_SIZE, TEXT_LINE, 0.0))
                .collect(),
        };
        let mut texts = vec![
            text(
                "csv-panel-label",
                t!("csv.format.group"),
                TEXT_SIZE,
                TEXT_LINE,
                0.0,
            ),
            text("csv-panel-title", &panel.title, TEXT_SIZE, TEXT_LINE, 0.0),
            text(
                "csv-panel-reason-text",
                &panel.reason,
                TEXT_SIZE,
                TEXT_LINE,
                0.0,
            ),
            text(
                "csv-keep-all-hint",
                words::keep_all_hint(preview.keep_all),
                TEXT_SIZE,
                TEXT_LINE,
                6.0,
            ),
            text(
                "csv-note-intro",
                words::note_intro(&note),
                TEXT_SIZE,
                TEXT_LINE,
                0.0,
            ),
            text(
                "csv-footer-hint",
                words::footer_hint(preview.keep_all, preview.has_columns()),
                12.0,
                16.0,
                0.0,
            ),
        ];
        texts.extend(entries);
        texts
    })
}

fn assert_text_fits(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    host: &gpui_kit::Entity<super::Host>,
    scale: f32,
    case: &str,
) {
    for text in wrapping_texts(cx, host) {
        if !is_drawn(cx, window, text.selector) {
            continue;
        }
        let bounds = bounds_of(cx, window, text.selector);
        let needed = text.padding_top * scale
            + shaped_height(cx, window, &text, f32::from(bounds.size.width), scale);
        assert!(
            f32::from(bounds.size.height) >= needed - 0.5,
            "{case}: {} is {} px tall for text that needs {needed} px at {} px wide",
            text.selector,
            f32::from(bounds.size.height),
            f32::from(bounds.size.width)
        );
    }
}

fn lay_out_every_window(cx: &mut TestAppContext) {
    for Case {
        window: window_size,
        rem,
        chosen,
        dialog_width,
    } in CASES
    {
        let (window, host) = open_preview(cx, LONGEST_WARNING, window_size, rem);
        let preview = preview_of(cx, &host);
        preview.update(cx, |preview, _| {
            preview.choice = chosen.map(|(width, height)| Choice {
                size: Dimensions { width, height },
                scale: rem / 16.0,
            });
        });
        for keep_all in [false, true] {
            preview.update(cx, |preview, cx| {
                preview.set_format(Format::General, cx);
                if preview.keep_all != keep_all {
                    preview.toggle_keep_all(cx);
                }
            });
            settled(cx, window);
            let case =
                format!("window {window_size:?} rem {rem} chosen {chosen:?} keep_all {keep_all}");
            let dialog = bounds_of(cx, window, "csv-dialog");
            assert_eq!(f32::from(dialog.size.width), dialog_width, "{case}");
            if window_size == MINIMUM_WINDOW {
                assert_eq!(f32::from(dialog.size.height), 640.0, "{case}");
            }
            assert_no_overlap(cx, window, &case);
            assert_inside_its_block(cx, window, &case);
            assert_text_fits(cx, window, &host, rem / 16.0, &case);
        }
    }
}

#[gpui_kit::test]
fn no_text_of_the_dialog_overflows_its_block_or_a_sibling_at_any_size(cx: &mut TestAppContext) {
    lay_out_every_window(cx);
}

struct Probe {
    label: String,
    title: String,
    reason: String,
    panel_width: f32,
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let calm = Calm::of(cx);
        let radios = div()
            .debug_selector(|| "csv-panel-radios".into())
            .h(px(48.0));
        div().text_sm().w(px(self.panel_width)).child(
            panel_shell(&calm)
                .child(panel_options(self.label.clone(), radios, &calm))
                .child(panel_text(
                    self.title.clone(),
                    self.reason.clone(),
                    true,
                    cx.theme().warning,
                    &calm,
                )),
        )
    }
}

fn spanish(key: &str, fields: &[(&str, &str)]) -> String {
    let catalog = zenkai_i18n::embedded_catalog(Language::Spanish).expect("the catalogue parses");
    let mut text = catalog.get(key).expect(key).to_string();
    for (name, value) in fields {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

fn longest_spanish_warning() -> String {
    let zero = spanish(
        "csv.warning.zero",
        &[("example", "0012"), ("converted", "12")],
    );
    let long = spanish("csv.warning.long", &[("example", "12345678901234567890")]);
    spanish("csv.warning", &[("what", &format!("{zero} {long}"))])
}

#[gpui_kit::test]
fn the_spanish_panel_grows_its_boxes_to_its_text_at_every_width(cx: &mut TestAppContext) {
    for (panel_width, rem) in [(726.0, 16.0), (886.0, 16.0), (1066.0, 16.0), (1090.0, 24.0)] {
        init_app(cx, rem);
        let label = spanish("csv.format.group", &[]);
        let title = spanish(
            "csv.panel.title",
            &[("letter", "A"), ("name", "Identificador de cliente")],
        );
        let probe = Probe {
            label: label.clone(),
            title: title.clone(),
            reason: longest_spanish_warning(),
            panel_width,
        };
        let (window, _) = cx
            .update(|cx| {
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Default::default(),
                        size: size(px(1400.0), px(900.0)),
                    })),
                    ..Default::default()
                };
                gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| probe))
            })
            .expect("the test window opens");
        settled(cx, window);
        let case = format!("panel {panel_width} wide at rem {rem}");
        let scale = rem / 16.0;
        let texts = [
            ("csv-panel-label", label, 0.0),
            ("csv-panel-title", title, 0.0),
            ("csv-panel-reason-text", longest_spanish_warning(), 0.0),
        ];
        for (selector, text, padding_top) in texts {
            let bounds = bounds_of(cx, window, selector);
            let wrapping = WrappingText {
                selector,
                text,
                size: TEXT_SIZE,
                line: TEXT_LINE,
                padding_top,
            };
            let needed = shaped_height(cx, window, &wrapping, f32::from(bounds.size.width), scale);
            assert!(
                f32::from(bounds.size.height) >= needed - 0.5,
                "{case}: {selector} is {} px tall for text that needs {needed} px",
                f32::from(bounds.size.height)
            );
        }
        let label = bounds_of(cx, window, "csv-panel-label");
        let options = bounds_of(cx, window, "csv-panel-options");
        assert_eq!(
            f32::from(options.size.width),
            240.0 * scale,
            "{case}: the option column is not 240 px at 100%"
        );
        assert!(
            f32::from(label.size.height) <= 2.0 * TEXT_LINE * scale + 0.5,
            "{case}: the format label takes {} px, more than two lines",
            f32::from(label.size.height)
        );
        let radios = bounds_of(cx, window, "csv-panel-radios");
        assert!(
            label.bottom() <= radios.top() + px(0.5),
            "{case}: the label {label:?} overlaps the radios {radios:?}"
        );
        let title = bounds_of(cx, window, "csv-panel-title");
        let reason = bounds_of(cx, window, "csv-panel-reason");
        assert!(
            title.bottom() <= reason.top() + px(0.5),
            "{case}: the title {title:?} overlaps the reason {reason:?}"
        );
        let panel_text = bounds_of(cx, window, "csv-panel-text");
        assert!(
            reason.bottom() <= panel_text.bottom() + px(0.5),
            "{case}: the reason {reason:?} sticks out of the panel text {panel_text:?}"
        );
    }
}

fn many_rows() -> String {
    let rows: Vec<String> = (0..60).map(|row| format!("{row},{row}")).collect();
    format!("Code,Amount\n{}\n", rows.join("\n"))
}

fn rows_and_scroll_at_the_default_size(cx: &mut TestAppContext, csv: &str) -> (usize, bool) {
    let (window, host) = open_preview(cx, csv, (1600.0, 1000.0), 16.0);
    let preview = preview_of(cx, &host);
    preview.update(cx, |preview, cx| preview.set_format(Format::General, cx));
    settled(cx, window);
    let dialog = bounds_of(cx, window, "csv-dialog");
    assert_eq!(f32::from(dialog.size.width), 920.0);
    assert_eq!(f32::from(dialog.size.height), 734.0);
    preview.read_with(cx, |preview, _| {
        (preview.rows_shown, preview.section_scrolls)
    })
}

#[gpui_kit::test]
fn the_default_dialog_shows_at_least_the_twelve_rows_of_the_spec_without_scrolling(
    cx: &mut TestAppContext,
) {
    let (rows, scrolls) = rows_and_scroll_at_the_default_size(cx, &many_rows());
    assert!(rows >= 12, "{rows} rows");
    assert!(!scrolls);
}
