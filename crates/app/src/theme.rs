// Light, dark and high-contrast themes. High contrast is the dark theme with pure black
// and white surfaces, white borders and a yellow accent (as in Windows' contrast themes).

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use zenkai_grid::HighContrast;

use zenkai_agent::preferences::{AppearanceSettings, ColorMode, DarkTheme, ThemeChoice};

use crate::agent_settings;
use crate::calm::{TEXT_CONTRAST, readable_on_all};
use crate::contrast::composite;

// What is on screen now, and the appearance settings the theme in force was last derived from.
#[derive(Default)]
struct OnScreen {
    shown: Option<ThemeChoice>,
    from_settings: Option<AppearanceSettings>,
}

impl Global for OnScreen {}

// The theme in force. It is set each time that theme is drawn, even the same one again, so
// whoever observes it hears of every trial that ended.
#[derive(Default)]
pub struct Kept(Option<ThemeChoice>);

impl Global for Kept {}

fn on_screen(cx: &App) -> &OnScreen {
    cx.global::<OnScreen>()
}

pub fn init(cx: &mut App) {
    cx.set_global(OnScreen::default());
    cx.set_global(Kept::default());
    crate::calm::refresh(cx);
}

pub fn shown(cx: &App) -> ThemeChoice {
    on_screen(cx)
        .shown
        .unwrap_or_else(|| AppearanceSettings::default().effective(system_is_dark(cx)))
}

pub fn system_is_dark(cx: &App) -> bool {
    matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

pub fn kept_theme(cx: &App) -> ThemeChoice {
    cx.global::<Kept>().0.unwrap_or_else(|| shown(cx))
}

pub fn show(choice: ThemeChoice, cx: &mut App) {
    draw(choice, cx);
    cx.set_global(Kept(Some(choice)));
}

fn draw(choice: ThemeChoice, cx: &mut App) {
    if on_screen(cx).shown == Some(choice) {
        return;
    }
    let high_contrast = choice == ThemeChoice::Dark(DarkTheme::HighContrast);
    cx.set_global(HighContrast(high_contrast));
    let mode = if choice.is_dark() {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);
    if high_contrast {
        apply_high_contrast(cx);
    } else {
        crate::theme_palettes::apply(choice, cx);
        keep_muted_text_readable(cx);
    }
    crate::calm::refresh(cx);
    cx.update_global::<OnScreen, _>(|screen, _| screen.shown = Some(choice));
}

// Muted text is also drawn on rows under the mouse or the arrow keys, where the grey of
// several themes is too faint.
fn keep_muted_text_readable(cx: &mut App) {
    Theme::update(cx, |theme| {
        let colors = &mut theme.colors;
        let surfaces = [
            colors.background,
            colors.popover,
            colors.table_head,
            colors.status_bar,
            colors.sidebar,
            colors.accent,
            colors.sidebar_accent,
            composite(colors.list_hover, colors.background),
        ];
        let ink = colors.foreground;
        colors.muted_foreground =
            readable_on_all(colors.muted_foreground, &surfaces, ink, |_| TEXT_CONTRAST);
    });
}

pub fn sync_with_settings(cx: &mut App) {
    let appearance = agent_settings::settings(cx).appearance;
    if on_screen(cx).from_settings == Some(appearance) {
        return;
    }
    cx.update_global::<OnScreen, _>(|screen, _| screen.from_settings = Some(appearance));
    show(appearance.effective(system_is_dark(cx)), cx);
}

// In System mode the theme follows the window setting; a fixed mode ignores it.
pub fn follow_system(window: &mut Window, cx: &mut App) {
    let system_is_dark = matches!(
        window.appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    show_for_system(system_is_dark, cx);
    window.refresh();
}

pub fn show_for_system(system_is_dark: bool, cx: &mut App) {
    let appearance = agent_settings::settings(cx).appearance;
    show(appearance.effective(system_is_dark), cx);
}

// A settings write that failed leaves the file as it was, so what is on screen goes back to it.
pub fn revert_to_settings(cx: &mut App) {
    let appearance = agent_settings::settings(cx).appearance;
    show(appearance.effective(system_is_dark(cx)), cx);
}

pub fn choose(choice: ThemeChoice, cx: &mut App) {
    show(choice, cx);
    agent_settings::change(cx, move |settings| {
        settings.appearance = settings.appearance.with_theme(choice);
    });
}

pub fn cycle(cx: &mut App) {
    let all = ThemeChoice::ALL;
    let current = kept_theme(cx);
    let position = all.iter().position(|choice| *choice == current);
    choose(all[position.map_or(0, |at| (at + 1) % all.len())], cx);
}

// What a row of the theme picker keeps: a theme of its own, or whichever the system asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeRow {
    System,
    Fixed(ThemeChoice),
}

impl ThemeRow {
    pub fn theme(self, appearance: AppearanceSettings, system_is_dark: bool) -> ThemeChoice {
        self.applied_to(appearance).effective(system_is_dark)
    }

    pub fn applied_to(self, appearance: AppearanceSettings) -> AppearanceSettings {
        match self {
            ThemeRow::System => AppearanceSettings {
                mode: ColorMode::System,
                ..appearance
            },
            ThemeRow::Fixed(choice) => appearance.with_theme(choice),
        }
    }
}

// The theme to go back to after a trial, and the row of the picker that stands for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeptTheme {
    pub appearance: AppearanceSettings,
    pub row: ThemeRow,
    pub theme: ThemeChoice,
}

// Read each time and never copied: the settings and the system can change during a trial.
pub fn kept(cx: &App) -> KeptTheme {
    let appearance = agent_settings::settings(cx).appearance;
    let theme = kept_theme(cx);
    KeptTheme {
        appearance,
        row: kept_row(appearance, theme, system_is_dark(cx)),
        theme,
    }
}

// A theme picked a moment ago is in force before its settings are written, so the theme
// decides which row is the kept one when the two differ.
fn kept_row(appearance: AppearanceSettings, theme: ThemeChoice, system_is_dark: bool) -> ThemeRow {
    if appearance.mode == ColorMode::System && appearance.effective(system_is_dark) == theme {
        ThemeRow::System
    } else {
        ThemeRow::Fixed(theme)
    }
}

pub fn try_on(row: ThemeRow, cx: &mut App) {
    let appearance = agent_settings::settings(cx).appearance;
    draw(row.theme(appearance, system_is_dark(cx)), cx);
}

pub fn end_trial(cx: &mut App) {
    draw(kept_theme(cx), cx);
}

pub fn keep(row: ThemeRow, cx: &mut App) {
    let KeptTheme {
        appearance,
        theme: before,
        ..
    } = kept(cx);
    let theme = row.theme(appearance, system_is_dark(cx));
    show(theme, cx);
    // The settings can still hold an earlier theme while the last pick is being written.
    if row.applied_to(appearance) != appearance || theme != before {
        agent_settings::change(cx, move |settings| {
            settings.appearance = row.applied_to(settings.appearance);
        });
    }
}

fn apply_high_contrast(cx: &mut App) {
    let black: Hsla = rgb(0x00_00_00).into();
    let white: Hsla = rgb(0xFF_FF_FF).into();
    let yellow: Hsla = rgb(0xFF_FF_00).into();
    let gray: Hsla = rgb(0x33_33_33).into();
    // Theme::update keeps the colors, the tokens and the base layer in step.
    Theme::update(cx, |theme| {
        let colors = &mut theme.colors;
        for surface in [
            &mut colors.background,
            &mut colors.muted,
            &mut colors.popover,
            &mut colors.table_head,
            &mut colors.tab_bar,
            &mut colors.tab,
            &mut colors.tab_active,
            &mut colors.title_bar,
            &mut colors.status_bar,
            &mut colors.list,
            &mut colors.sidebar,
            &mut colors.secondary,
            &mut colors.button,
            &mut colors.primary_foreground,
            &mut colors.button_primary_foreground,
        ] {
            *surface = black;
        }
        for ink in [
            &mut colors.foreground,
            &mut colors.muted_foreground,
            &mut colors.popover_foreground,
            &mut colors.border,
            &mut colors.sidebar_border,
            &mut colors.sidebar_foreground,
            &mut colors.sidebar_accent_foreground,
            &mut colors.input,
            &mut colors.tab_foreground,
            &mut colors.secondary_foreground,
            &mut colors.button_foreground,
            &mut colors.accent_foreground,
            &mut colors.table_head_foreground,
        ] {
            *ink = white;
        }
        for mark in [
            &mut colors.primary,
            &mut colors.primary_hover,
            &mut colors.primary_active,
            &mut colors.button_primary,
            &mut colors.button_primary_hover,
            &mut colors.button_primary_active,
            &mut colors.ring,
            &mut colors.caret,
            &mut colors.link,
            &mut colors.tab_active_foreground,
        ] {
            *mark = yellow;
        }
        colors.accent = gray;
        colors.secondary_hover = gray;
        colors.button_hover = gray;
        colors.list_hover = gray;
        colors.sidebar_accent = gray;
        colors.table_even = rgb(0x14_14_14).into();
        colors.selection = yellow.opacity(0.4);
        colors.list_active = yellow.opacity(0.3);
        colors.danger = rgb(0xFF_6B_6B).into();
    });
}

#[cfg(test)]
mod tests {
    use zenkai_agent::preferences::{
        AppearanceSettings, ColorMode, DarkTheme, InterfaceScale, LightTheme, ThemeChoice,
    };

    use super::{ThemeRow, kept_row};

    const DARK: ThemeChoice = ThemeChoice::Dark(DarkTheme::ZenkaiDark);
    const CONTRAST: ThemeChoice = ThemeChoice::Dark(DarkTheme::HighContrast);
    const LIGHT: ThemeChoice = ThemeChoice::Light(LightTheme::ZenkaiLight);

    const SYSTEM: AppearanceSettings = AppearanceSettings {
        mode: ColorMode::System,
        dark_theme: DarkTheme::ZenkaiDark,
        light_theme: LightTheme::ZenkaiLight,
        interface_scale: InterfaceScale::DEFAULT,
    };

    #[test]
    fn the_system_row_is_the_kept_one_only_while_the_theme_follows_the_system() {
        let fixed = ThemeRow::Fixed(DARK).applied_to(SYSTEM);
        assert_eq!(kept_row(SYSTEM, DARK, true), ThemeRow::System);
        assert_eq!(kept_row(SYSTEM, LIGHT, false), ThemeRow::System);
        assert_eq!(kept_row(fixed, DARK, true), ThemeRow::Fixed(DARK));
        assert_eq!(kept_row(SYSTEM, LIGHT, true), ThemeRow::Fixed(LIGHT));
    }

    #[test]
    fn the_system_row_stands_for_the_theme_the_system_asks_for() {
        assert_eq!(ThemeRow::System.theme(SYSTEM, true), DARK);
        assert_eq!(ThemeRow::System.theme(SYSTEM, false), LIGHT);
        assert_eq!(ThemeRow::Fixed(CONTRAST).theme(SYSTEM, false), CONTRAST);
    }

    #[test]
    fn a_kept_theme_fixes_the_appearance_and_the_system_row_undoes_it() {
        let light = ThemeRow::Fixed(LIGHT).applied_to(SYSTEM);
        assert_eq!(light.mode, ColorMode::Light);
        assert_eq!(light.effective(true), LIGHT);
        assert_eq!(ThemeRow::System.applied_to(light), SYSTEM);
    }
}
