use gpui_kit::assets::IconName;
use gpui_kit::base::h_flex;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::{Icon, IndexPath};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use zenkai_agent::preferences::{AppearanceSettings, ThemeChoice};
use zenkai_i18n::t;

use super::title_bar::{self, PickerPlace};
use super::{OverlayAlign, OverlayPlace, Workspace, command_overlay};
use crate::actions::CancelThemePicker;
use crate::calm::Calm;
use crate::interface_scale::rem_px;
use crate::theme::{self, KeptTheme, ThemeRow};
use crate::theme_palettes::Swatch;

const SYSTEM_SECTION: usize = 0;
const DARK_SECTION: usize = 1;
const LIGHT_SECTION: usize = 2;
// The room gpui-component leaves around the content of a row, which the bar and the ring of
// the highlighted one are drawn over.
const ROW_PADDING_X: f32 = 8.0;
const ROW_PADDING_Y: f32 = 6.0;
const ROW_RADIUS: f32 = 5.0;
const NAME_HEIGHT: f32 = 18.0;
const DETAIL_HEIGHT: f32 = 16.0;
// The two lines of the system row are 2 px taller than its content and share the overflow.
const TWO_LINE_HEIGHT: f32 = 32.0;
const SWATCH_WIDTH: f32 = 34.0;
const SWATCH_HEIGHT: f32 = 20.0;
const SWATCH_ACCENT_WIDTH: f32 = 10.0;
const FOOTER_HEIGHT: f32 = 34.0;
// How far a pointer may shake between the press and the release of a click.
const CLICK_SLOP: Pixels = px(4.0);

pub(super) struct ThemePicker {
    pub(super) state: Entity<CommandState>,
    pub(super) highlighted: Option<ThemeRow>,
    // Where the pointer was when the list last moved under it, until the pointer moves.
    pointer_rests_at: Option<Point<Pixels>>,
    press: Option<RowPress>,
}

#[derive(Clone, Copy)]
struct RowPress {
    row: ThemeRow,
    at: Point<Pixels>,
}

impl RowPress {
    fn is_clicked_by_release(self, at: Point<Pixels>) -> bool {
        (at.x - self.at.x).abs() <= CLICK_SLOP && (at.y - self.at.y).abs() <= CLICK_SLOP
    }
}

fn themes(dark: bool) -> impl Iterator<Item = ThemeChoice> {
    ThemeChoice::ALL
        .into_iter()
        .filter(move |choice| choice.is_dark() == dark)
}

fn row_at(path: IndexPath) -> Option<ThemeRow> {
    match path.section {
        SYSTEM_SECTION => Some(ThemeRow::System),
        DARK_SECTION => themes(true).nth(path.row).map(ThemeRow::Fixed),
        LIGHT_SECTION => themes(false).nth(path.row).map(ThemeRow::Fixed),
        _ => None,
    }
}

fn path_of(row: ThemeRow) -> Option<IndexPath> {
    let ThemeRow::Fixed(choice) = row else {
        return Some(IndexPath::new(0).section(SYSTEM_SECTION));
    };
    let section = if choice.is_dark() {
        DARK_SECTION
    } else {
        LIGHT_SECTION
    };
    themes(choice.is_dark())
        .position(|theme| theme == choice)
        .map(|at| IndexPath::new(at).section(section))
}

impl Workspace {
    pub(super) fn toggle_theme_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.theme_picker.is_some() {
            self.cancel_theme_picker(window, cx);
            return;
        }
        self.remember_focus_under_overlay(window, cx);
        self.palette = None;
        self.search = None;
        let kept = theme::kept(cx);
        let state = cx.new(|cx| CommandState::new(window, cx));
        // The list only knows its rows once it is given them, so it gets them here to open on
        // the kept one instead of the first.
        drop(RenderOnce::render(
            theme_command(
                &state,
                Some(kept.row),
                kept,
                true,
                &cx.entity().downgrade(),
                cx,
            ),
            window,
            cx,
        ));
        state.update(cx, |state, cx| {
            state.set_selected_index(path_of(kept.row), window, cx);
            state.focus(window, cx);
        });
        self.theme_picker = Some(ThemePicker {
            state,
            highlighted: Some(kept.row),
            pointer_rests_at: Some(window.mouse_position()),
            press: None,
        });
        cx.notify();
    }

    fn select_theme(&mut self, row: Option<ThemeRow>, window: &Window, cx: &mut Context<Self>) {
        if window.last_input_was_keyboard() {
            self.rest_pointer(window, cx);
        }
        self.highlight_theme(row, cx);
    }

    fn rest_pointer(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.theme_picker.as_mut() {
            picker.pointer_rests_at = Some(window.mouse_position());
            cx.notify();
        }
    }

    fn move_pointer(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(picker) = self.theme_picker.as_mut() else {
            return;
        };
        if picker.pointer_rests_at != Some(position) {
            picker.pointer_rests_at = None;
            cx.notify();
        }
    }

    fn press_row(&mut self, press: RowPress) {
        if let Some(picker) = self.theme_picker.as_mut() {
            picker.press = Some(press);
        }
    }

    // The wheel can put another row, or none, under the pointer between a press and its
    // release, so the click belongs to the row that was pressed.
    fn release_row(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let press = self
            .theme_picker
            .as_mut()
            .and_then(|picker| picker.press.take());
        if let Some(press) = press.filter(|press| press.is_clicked_by_release(at)) {
            self.keep_theme(press.row, window, cx);
        }
    }

    // The settings, the system or a command drew the theme in force over the one being tried.
    pub(super) fn point_at_kept_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kept = path_of(theme::kept(cx).row);
        let Some(picker) = self.theme_picker.as_mut() else {
            return;
        };
        picker.highlighted = picker.state.update(cx, |state, cx| {
            state.set_selected_index(kept, window, cx);
            state.selected_index().and_then(row_at)
        });
        self.rest_pointer(window, cx);
    }

    fn highlight_theme(&mut self, row: Option<ThemeRow>, cx: &mut Context<Self>) {
        let Some(picker) = self.theme_picker.as_mut() else {
            return;
        };
        if picker.highlighted == row {
            return;
        }
        picker.highlighted = row;
        match row {
            Some(row) => theme::try_on(row, cx),
            None => theme::end_trial(cx),
        }
        cx.notify();
    }

    fn keep_theme(&mut self, row: ThemeRow, window: &mut Window, cx: &mut Context<Self>) {
        if self.theme_picker.take().is_none() {
            return;
        }
        theme::keep(row, cx);
        self.leave_theme_picker(window, cx);
    }

    pub(super) fn cancel_theme_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.revert_theme_preview(cx) {
            self.leave_theme_picker(window, cx);
        }
    }

    // Any other overlay opening over the picker ends the trial, so a theme that was only being
    // tried never stays on screen.
    pub(super) fn revert_theme_preview(&mut self, cx: &mut Context<Self>) -> bool {
        if self.theme_picker.take().is_none() {
            return false;
        }
        theme::end_trial(cx);
        true
    }

    fn leave_theme_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_overlay(window, cx);
        cx.notify();
    }

    pub(super) fn render_theme_picker(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let picker = self.theme_picker.as_ref()?;
        let place = PickerPlace::in_window(title_bar::interface_size(window));
        let right = if place.under_its_button {
            self.panes.title_bar.theme_edge.get()
        } else {
            rem_px(title_bar::WINDOW_MARGIN).to_pixels(window.rem_size())
        };
        let selected = cx.entity().downgrade();
        let searched = selected.clone();
        let confirmed = selected.clone();
        let list = picker.state.downgrade();
        let released = selected.clone();
        let rests = picker.pointer_rests_at.is_some();
        let kept = theme::kept(cx);
        let command = theme_command(
            &picker.state,
            picker.highlighted,
            kept,
            rests,
            &selected.clone(),
            cx,
        )
        .on_select(move |path, window, cx| {
            in_workspace(&selected, cx, |this, cx| {
                this.select_theme(row_at(path), window, cx)
            });
        })
        // A search that empties the list selects nothing and is not told as a selection, and
        // neither is one the list filtered while it was being drawn.
        .on_query(move |_, window, cx| {
            let Some(list) = list.upgrade() else {
                return;
            };
            let row = list.read(cx).selected_index().and_then(row_at);
            in_workspace(&searched, cx, |this, cx| this.select_theme(row, window, cx));
        })
        .on_confirm(move |path, window, cx| {
            in_workspace(&confirmed, cx, |this, cx| {
                if let Some(row) = row_at(path) {
                    this.keep_theme(row, window, cx);
                }
            });
        })
        .on_cancel(|window, cx| window.dispatch_action(Box::new(CancelThemePicker), cx));
        let place = OverlayPlace {
            label: t!("theme_picker.label"),
            top: place.top,
            width: place.width,
            list_height: place.list_height,
            align: OverlayAlign::Right(right),
            scrim: None,
        };
        Some(
            command_overlay(
                command,
                "ThemePicker",
                place,
                &self.overlay_focus,
                cx,
                || Box::new(CancelThemePicker),
            )
            .on_scroll_wheel(cx.listener(|this, _, window, cx| this.rest_pointer(window, cx)))
            .child(release_listener(released))
            .into_any_element(),
        )
    }
}

fn in_workspace(
    workspace: &WeakEntity<Workspace>,
    cx: &mut App,
    change: impl FnOnce(&mut Workspace, &mut Context<Workspace>),
) {
    if let Err(error) = workspace.update(cx, change) {
        tracing::debug!(%error, "workspace dropped");
    }
}

fn theme_command(
    state: &Entity<CommandState>,
    highlighted: Option<ThemeRow>,
    kept: KeptTheme,
    rests: bool,
    workspace: &WeakEntity<Workspace>,
    cx: &App,
) -> Command {
    let calm = Calm::of(cx);
    let item = |row: ThemeRow| {
        let content = RowContent::new(row, highlighted, kept, calm);
        item(content, rests, workspace.clone())
    };
    let group = |dark: bool| {
        let heading = if dark {
            t!("settings.color_mode.dark")
        } else {
            t!("settings.color_mode.light")
        };
        CommandGroup::new()
            .label(heading)
            .items(themes(dark).map(|choice| item(ThemeRow::Fixed(choice))))
    };
    Command::new(state)
        .item(item(ThemeRow::System))
        .group(group(true))
        .group(group(false))
        .placeholder(t!("theme_picker.search"))
        .rounded(rem_px(crate::calm::SHELL_RADIUS))
        .border_color(calm.hairline_strong)
        .empty(move |_, _, _| {
            div()
                .w_full()
                .py(rem_px(22.0))
                .text_center()
                .text_sm()
                .text_color(calm.muted_text)
                .child(t!("theme_picker.none"))
        })
        .footer(move |state, _, _| footer(state, kept.row, kept.theme.name(), &calm))
}

fn item(content: RowContent, rests: bool, workspace: WeakEntity<Workspace>) -> CommandItem {
    let command = CommandItem::new().label(content.name);
    let command = match content.row {
        ThemeRow::System => command,
        ThemeRow::Fixed(choice) => command.keywords([choice.tag()]),
    };
    command.child(move |_, _| {
        content
            .render()
            .child(cover(content.row, rests, &workspace))
    })
}

// The list highlights any row that scrolls under the pointer, so while it rests this blocks it.
// It is always there: a press and its release can fall on either side of that change.
fn cover(row: ThemeRow, rests: bool, workspace: &WeakEntity<Workspace>) -> Stateful<Div> {
    let moved = workspace.clone();
    let pressed = workspace.clone();
    let clicked = workspace.clone();
    div()
        .id("theme-row-cover")
        .absolute()
        .left(rem_px(-ROW_PADDING_X))
        .right(rem_px(-ROW_PADDING_X))
        .top(rem_px(-ROW_PADDING_Y))
        .bottom(rem_px(-ROW_PADDING_Y))
        .when(rests, |cover| cover.block_mouse_except_scroll())
        .on_mouse_move(move |event, _, cx| {
            in_workspace(&moved, cx, |this, cx| this.move_pointer(event.position, cx));
        })
        .on_mouse_down(MouseButton::Left, move |event, _, cx| {
            let press = RowPress {
                row,
                at: event.position,
            };
            in_workspace(&pressed, cx, |this, _| this.press_row(press));
        })
        .on_click(move |_, window, cx| {
            in_workspace(&clicked, cx, |this, cx| this.keep_theme(row, window, cx));
        })
}

// Registered on the window: a cover hides the panel from the pointer, and the release can come
// where there is no row.
fn release_listener(workspace: WeakEntity<Workspace>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    in_workspace(&workspace, cx, |this, cx| {
                        this.release_row(event.position, window, cx)
                    });
                }
            });
        },
    )
    .absolute()
    .size_0()
}

#[derive(Clone)]
struct RowContent {
    row: ThemeRow,
    name: &'static str,
    detail: Option<String>,
    appearance: AppearanceSettings,
    kept: bool,
    highlighted: bool,
    calm: Calm,
}

impl RowContent {
    fn new(
        row: ThemeRow,
        highlighted: Option<ThemeRow>,
        kept: KeptTheme,
        calm: Calm,
    ) -> RowContent {
        let appearance = kept.appearance;
        let (name, detail) = match row {
            ThemeRow::System => (
                t!("theme_picker.system"),
                Some(
                    t!(
                        "theme_picker.system_detail",
                        light = ThemeChoice::Light(appearance.light_theme).name(),
                        dark = ThemeChoice::Dark(appearance.dark_theme).name()
                    )
                    .to_string(),
                ),
            ),
            ThemeRow::Fixed(choice) => (choice.name(), None),
        };
        RowContent {
            row,
            name,
            detail,
            appearance,
            kept: row == kept.row,
            highlighted: highlighted == Some(row),
            calm,
        }
    }

    // What a screen reader is told: the headings, the check and the swatch are only seen.
    fn spoken(&self) -> String {
        let mut parts = vec![self.name.to_string()];
        match self.row {
            ThemeRow::System => parts.extend(self.detail.clone()),
            ThemeRow::Fixed(choice) => parts.push(choice.tag().to_lowercase()),
        }
        if self.kept {
            parts.push(t!("theme_picker.current").to_string());
        }
        parts.join(", ")
    }

    fn render(&self) -> Stateful<Div> {
        let calm = self.calm;
        let height = match self.detail {
            Some(_) => TWO_LINE_HEIGHT,
            None => NAME_HEIGHT,
        };
        let detail_color = if self.highlighted {
            calm.ink
        } else {
            calm.muted_text
        };
        let check_color = if calm.high_contrast {
            calm.focus_border
        } else {
            calm.ink
        };
        let name = self.name;
        h_flex()
            .id("theme-row")
            .debug_selector(move || format!("theme-row-{name}"))
            .role(Role::Label)
            // A label is named by its value.
            .aria_value(self.spoken())
            .relative()
            .flex_1()
            .min_w_0()
            .h(rem_px(height))
            .gap(rem_px(10.0))
            .items_center()
            .children(self.highlighted.then(|| highlight_mark(&calm)))
            .child(match self.row {
                ThemeRow::System => system_swatch(self.appearance, &calm),
                ThemeRow::Fixed(choice) => theme_swatch(Swatch::of(choice), &calm),
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(line(self.name, NAME_HEIGHT))
                    .children(self.detail.clone().map(|detail| {
                        line(detail, DETAIL_HEIGHT)
                            .text_xs()
                            .text_color(detail_color)
                    })),
            )
            .children(self.kept.then(|| {
                Icon::new(IconName::Check)
                    .size(rem_px(14.0))
                    .text_color(check_color)
            }))
    }
}

fn line(text: impl IntoElement, height: f32) -> Div {
    div()
        .h(rem_px(height))
        .line_height(rem_px(height))
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .child(text)
}

// Grey on black is 1.7:1, so high contrast rings the highlighted row in yellow; the other
// themes put a bar on its left edge.
fn highlight_mark(calm: &Calm) -> Div {
    let mark = div()
        .absolute()
        .left(rem_px(-ROW_PADDING_X))
        .top(rem_px(-ROW_PADDING_Y));
    if calm.high_contrast {
        return mark
            .right(rem_px(-ROW_PADDING_X))
            .bottom(rem_px(-ROW_PADDING_Y))
            .rounded(rem_px(ROW_RADIUS))
            .shadow(calm.inset_line());
    }
    mark.top_0()
        .bottom_0()
        .w(rem_px(2.0))
        .rounded(rem_px(1.0))
        .bg(calm.ink)
}

fn swatch_frame(calm: &Calm) -> Div {
    let outline = BoxShadow::new(px(0.0), px(0.0), calm.hairline_strong).spread_radius(px(1.0));
    h_flex()
        .flex_none()
        .w(rem_px(SWATCH_WIDTH))
        .h(rem_px(SWATCH_HEIGHT))
        .rounded(rem_px(4.0))
        .shadow(vec![outline])
}

fn swatch_letters(letters: &'static str, colors: Swatch) -> Div {
    div()
        .flex_1()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .text_size(rem_px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .bg(colors.background)
        .text_color(colors.ink)
        .child(letters)
}

fn theme_swatch(colors: Swatch, calm: &Calm) -> Div {
    swatch_frame(calm)
        .child(swatch_letters("Aa", colors).rounded_l(rem_px(4.0)))
        .child(
            div()
                .w(rem_px(SWATCH_ACCENT_WIDTH))
                .h_full()
                .rounded_r(rem_px(4.0))
                .bg(colors.accent),
        )
}

fn system_swatch(appearance: AppearanceSettings, calm: &Calm) -> Div {
    let light = Swatch::of(ThemeChoice::Light(appearance.light_theme));
    let dark = Swatch::of(ThemeChoice::Dark(appearance.dark_theme));
    swatch_frame(calm)
        .child(swatch_letters("A", light).rounded_l(rem_px(4.0)))
        .child(swatch_letters("A", dark).rounded_r(rem_px(4.0)))
}

// What Enter and Esc do from here. It reads the list itself, so it is never a step behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FooterKeys {
    NothingFound,
    OnKept,
    Trying,
}

impl FooterKeys {
    fn of(highlighted: Option<ThemeRow>, kept: ThemeRow) -> FooterKeys {
        match highlighted {
            None => FooterKeys::NothingFound,
            Some(row) if row == kept => FooterKeys::OnKept,
            Some(_) => FooterKeys::Trying,
        }
    }
}

fn footer(
    state: &CommandState,
    kept: ThemeRow,
    kept_name: &'static str,
    calm: &Calm,
) -> impl IntoElement + use<> {
    let keys = FooterKeys::of(state.selected_index().and_then(row_at), kept);
    let calm = *calm;
    let key = move |name: &'static str| {
        div()
            .flex_none()
            .px(rem_px(5.0))
            .py(rem_px(1.0))
            .rounded(rem_px(4.0))
            .bg(if calm.high_contrast {
                calm.dialog_bg
            } else {
                calm.row_wash
            })
            .when(calm.high_contrast, |key| {
                key.border_1().px(rem_px(4.0)).py_0().border_color(calm.ink)
            })
            .child(name)
    };
    let row = h_flex()
        .debug_selector(move || format!("theme-footer-{keys:?}"))
        .flex_none()
        .h(rem_px(FOOTER_HEIGHT))
        .px(rem_px(10.0))
        .gap(rem_px(6.0))
        .items_center()
        .border_t_1()
        .border_color(calm.hairline)
        .text_size(rem_px(12.0))
        .line_height(rem_px(16.0))
        .text_color(calm.muted_text)
        .whitespace_nowrap();
    let row = match keys {
        FooterKeys::NothingFound => row,
        FooterKeys::OnKept => row
            .child(key("↑"))
            .child(key("↓"))
            .child(t!("theme_picker.preview")),
        FooterKeys::Trying => row.child(key("Enter")).child(t!("theme_picker.keep")),
    };
    let leave = match keys {
        FooterKeys::Trying => t!("theme_picker.back", name = kept_name).to_string(),
        FooterKeys::NothingFound | FooterKeys::OnKept => t!("theme_picker.close").to_string(),
    };
    row.child(div().flex_1()).child(key("Esc")).child(leave)
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::IndexPath;
    use gpui_kit::{point, px};
    use zenkai_agent::preferences::{AppearanceSettings, DarkTheme, LightTheme, ThemeChoice};

    use super::{Calm, FooterKeys, RowContent, RowPress, path_of, row_at};
    use crate::theme::{KeptTheme, ThemeRow};

    #[test]
    fn every_row_is_found_again_at_its_own_place_in_the_list() {
        let rows = std::iter::once(ThemeRow::System)
            .chain(ThemeChoice::ALL.into_iter().map(ThemeRow::Fixed));
        for row in rows {
            assert_eq!(path_of(row).and_then(row_at), Some(row));
        }
        assert_eq!(row_at(IndexPath::new(99).section(1)), None);
        assert_eq!(row_at(IndexPath::new(0).section(3)), None);
    }

    #[test]
    fn a_release_clicks_the_pressed_row_unless_the_pointer_was_dragged_away() {
        let press = RowPress {
            row: ThemeRow::System,
            at: point(px(100.0), px(200.0)),
        };
        assert!(press.is_clicked_by_release(press.at));
        assert!(press.is_clicked_by_release(point(px(97.0), px(204.0))));
        assert!(!press.is_clicked_by_release(point(px(100.0), px(205.0))));
        assert!(!press.is_clicked_by_release(point(px(90.0), px(200.0))));
    }

    #[test]
    fn the_footer_offers_to_keep_only_a_theme_that_is_not_the_kept_one() {
        let kept = ThemeRow::Fixed(ThemeChoice::Dark(DarkTheme::Nord));
        let other = ThemeRow::Fixed(ThemeChoice::Light(LightTheme::OneLight));
        assert_eq!(FooterKeys::of(Some(kept), kept), FooterKeys::OnKept);
        assert_eq!(FooterKeys::of(Some(other), kept), FooterKeys::Trying);
        assert_eq!(FooterKeys::of(None, kept), FooterKeys::NothingFound);
    }

    #[gpui_kit::test]
    fn a_row_is_spoken_with_its_kind_and_whether_it_is_the_current_one(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let calm = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            Calm::of(cx)
        });
        let nord = ThemeRow::Fixed(ThemeChoice::Dark(DarkTheme::Nord));
        let kept = KeptTheme {
            appearance: AppearanceSettings::default(),
            row: nord,
            theme: ThemeChoice::Dark(DarkTheme::Nord),
        };
        let spoken = |row| RowContent::new(row, None, kept, calm).spoken();
        assert_eq!(spoken(nord), "Nord, dark, current");
        let light = ThemeRow::Fixed(ThemeChoice::Light(LightTheme::OneLight));
        assert_eq!(spoken(light), "One Light, light");
        assert_eq!(
            spoken(ThemeRow::System),
            "Follow the system, Zenkai Light or Zenkai Dark"
        );
    }
}
