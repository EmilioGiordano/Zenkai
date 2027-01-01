use std::path::PathBuf;

use gpui_kit::TestAppContext;
use gpui_kit::component::command::CommandState;
use zenkai_engine::Workbook;

use super::harness::Harness;
use crate::actions;

fn open_with_recent<'a>(cx: &'a mut TestAppContext, recent: &[&str]) -> Harness<'a> {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update(|workspace, _| workspace.recent = recent.iter().map(PathBuf::from).collect());
    app
}

fn in_palette<R>(app: &mut Harness<'_>, read: impl FnOnce(&CommandState) -> R) -> R {
    app.update(|workspace, cx| {
        let list = workspace.palette.as_ref().expect("the palette is open");
        read(list.read(cx))
    })
}

fn in_search<R>(app: &mut Harness<'_>, read: impl FnOnce(&CommandState) -> R) -> R {
    app.update(|workspace, cx| {
        let search = workspace.search.as_ref().expect("the search is open");
        read(search.state.read(cx))
    })
}

// `type_text` draws the window before the list knows what was typed, and the app after it. The row
// that is highlighted depends on that order.
fn search_as_the_app_does(app: &mut Harness<'_>, typed: &str) {
    app.update_in(|workspace, window, cx| {
        let search = workspace.search.as_ref().expect("the search is open");
        let list = search.state.clone();
        list.update(cx, |list, cx| list.set_query(typed.to_string(), window, cx));
    });
    app.settle();
}

#[gpui_kit::test]
fn the_palette_finds_a_name_with_and_without_its_accents(cx: &mut TestAppContext) {
    let mut app = open_with_recent(cx, &["Cálculo de fórmulas.xlsx"]);
    app.dispatch(actions::TogglePalette);
    for typed in [
        "calculo de formulas",
        "Cálculo de fórmulas",
        "calculo de fórmulas",
        "cálculo dé formulas",
    ] {
        app.type_text(typed);
        assert_eq!(
            in_palette(&mut app, CommandState::matched_count),
            1,
            "{typed}"
        );
        // Leaves the palette open, without the text.
        app.press("escape");
    }
    app.type_text("calculo de formulae");
    assert_eq!(in_palette(&mut app, CommandState::matched_count), 0);
}

#[gpui_kit::test]
fn the_palette_finds_a_command_by_a_keyword_typed_with_accents(cx: &mut TestAppContext) {
    let mut app = open_with_recent(cx, &[]);
    app.dispatch(actions::TogglePalette);
    app.type_text("dark mode");
    let plain = in_palette(&mut app, CommandState::matched_count);
    assert_ne!(plain, 0);
    app.press("escape");
    app.type_text("dárk mode");
    assert_eq!(in_palette(&mut app, CommandState::matched_count), plain);
}

#[gpui_kit::test]
fn the_file_search_finds_names_and_folders_with_and_without_accents(cx: &mut TestAppContext) {
    let recent = [
        "Año/informe.xlsx",
        "ano/resumen.xlsx",
        "Otros/An\u{303}o pasado.xlsx",
        "Otros/ventas.xlsx",
    ];
    let mut app = open_with_recent(cx, &recent);
    app.dispatch(actions::SearchFiles);
    for typed in ["ano", "año", "AÑO", "an\u{303}o"] {
        app.type_text(typed);
        assert_eq!(
            in_search(&mut app, CommandState::matched_count),
            3,
            "{typed}"
        );
        app.press("escape");
    }
}

#[gpui_kit::test]
fn a_plain_search_after_one_with_accents_highlights_its_first_row(cx: &mut TestAppContext) {
    let mut app = open_with_recent(cx, &["ultimo.xlsx", "último.xlsx"]);
    app.dispatch(actions::SearchFiles);
    for typed in ["ú", "", "ultimo"] {
        search_as_the_app_does(&mut app, typed);
    }
    let highlighted = in_search(&mut app, CommandState::selected_index).unwrap();
    assert_eq!((highlighted.section, highlighted.row), (1, 0));
}

#[gpui_kit::test]
fn the_row_with_the_accents_typed_is_highlighted_and_in_view(cx: &mut TestAppContext) {
    let others: Vec<String> = (0..40).map(|n| format!("cuenta-{n}.xlsx")).collect();
    let recent: Vec<&str> = others
        .iter()
        .map(String::as_str)
        .chain(["último.xlsx"])
        .collect();
    let mut app = open_with_recent(cx, &recent);
    app.dispatch(actions::SearchFiles);
    search_as_the_app_does(&mut app, "ú");
    assert_eq!(in_search(&mut app, CommandState::matched_count), 41);
    let highlighted = in_search(&mut app, CommandState::selected_index).unwrap();
    assert_eq!((highlighted.section, highlighted.row), (1, 40));
    app.next_frame();
    app.next_frame();
    assert!(app.drawn_bounds("file-hit-último.xlsx").is_some());
}
