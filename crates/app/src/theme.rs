// Light, dark and high-contrast themes. High contrast is the dark theme with pure black
// and white surfaces, white borders and a yellow accent (as in Windows' contrast themes).

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use zenkai_grid::HighContrast;

use zenkai_agent::preferences::{AppearanceSettings, ColorMode, DarkTheme, ThemeChoice};

use crate::agent_settings;

// What is on screen now and the appearance settings it was last derived from. A preview
// changes the first and leaves the second, so a settings reload never ends a preview.
#[derive(Default)]
struct OnScreen {
    shown: Option<ThemeChoice>,
    from_settings: Option<AppearanceSettings>,
}

impl Global for OnScreen {}

fn on_screen(cx: &App) -> &OnScreen {
    cx.global::<OnScreen>()
}

pub fn init(cx: &mut App) {
    cx.set_global(OnScreen::default());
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

pub fn show(choice: ThemeChoice, cx: &mut App) {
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
    }
    crate::calm::refresh(cx);
    cx.update_global::<OnScreen, _>(|screen, _| screen.shown = Some(choice));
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
    let appearance = agent_settings::settings(cx).appearance;
    let system_is_dark = matches!(
        window.appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    show(appearance.effective(system_is_dark), cx);
    window.refresh();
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
    let current = shown(cx);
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

// What the theme picker tries on: the highlighted row is what the window shows, the kept row
// is what is saved, and leaving puts the kept theme back.
#[derive(Clone, Copy, Debug)]
pub struct ThemePreview {
    appearance: AppearanceSettings,
    system_is_dark: bool,
    kept: ThemeRow,
    kept_theme: ThemeChoice,
    shown: ThemeChoice,
    highlighted: Option<ThemeRow>,
}

impl ThemePreview {
    // A theme picked a moment ago is on screen before its settings are written, so the screen
    // decides which row is the kept one when the two differ.
    pub fn begin(
        appearance: AppearanceSettings,
        shown: ThemeChoice,
        system_is_dark: bool,
    ) -> ThemePreview {
        let follows_system =
            appearance.mode == ColorMode::System && appearance.effective(system_is_dark) == shown;
        let kept = if follows_system {
            ThemeRow::System
        } else {
            ThemeRow::Fixed(shown)
        };
        ThemePreview {
            appearance,
            system_is_dark,
            kept,
            kept_theme: shown,
            shown,
            highlighted: Some(kept),
        }
    }

    pub fn appearance(&self) -> AppearanceSettings {
        self.appearance
    }

    pub fn kept(&self) -> ThemeRow {
        self.kept
    }

    pub fn kept_theme(&self) -> ThemeChoice {
        self.kept_theme
    }

    pub fn highlighted(&self) -> Option<ThemeRow> {
        self.highlighted
    }

    pub fn highlight(&mut self, row: Option<ThemeRow>) {
        self.highlighted = row;
    }

    // The theme to put on screen for the highlighted row, or for the kept one when a search
    // left nothing to highlight. None when it is there already.
    pub fn show_highlighted(&mut self) -> Option<ThemeChoice> {
        let wanted = self.highlighted.map_or(self.kept_theme, |row| {
            row.theme(self.appearance, self.system_is_dark)
        });
        self.change_to(wanted)
    }

    pub fn cancel(&mut self) -> Option<ThemeChoice> {
        self.change_to(self.kept_theme)
    }

    fn change_to(&mut self, choice: ThemeChoice) -> Option<ThemeChoice> {
        (choice != self.shown).then(|| {
            self.shown = choice;
            choice
        })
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

    use super::{ThemePreview, ThemeRow};

    const DARK: ThemeChoice = ThemeChoice::Dark(DarkTheme::ZenkaiDark);
    const CONTRAST: ThemeChoice = ThemeChoice::Dark(DarkTheme::HighContrast);
    const LIGHT: ThemeChoice = ThemeChoice::Light(LightTheme::ZenkaiLight);

    const SYSTEM: AppearanceSettings = AppearanceSettings {
        mode: ColorMode::System,
        dark_theme: DarkTheme::ZenkaiDark,
        light_theme: LightTheme::ZenkaiLight,
        interface_scale: InterfaceScale::DEFAULT,
    };

    fn fixed_dark() -> AppearanceSettings {
        ThemeRow::Fixed(DARK).applied_to(SYSTEM)
    }

    fn try_on(preview: &mut ThemePreview, row: ThemeRow) -> Option<ThemeChoice> {
        preview.highlight(Some(row));
        preview.show_highlighted()
    }

    #[test]
    fn it_opens_on_the_kept_row_which_is_the_system_one_only_while_the_theme_follows_it() {
        let kept = |appearance, shown| ThemePreview::begin(appearance, shown, true).kept();
        assert_eq!(kept(SYSTEM, DARK), ThemeRow::System);
        assert_eq!(kept(fixed_dark(), DARK), ThemeRow::Fixed(DARK));
        assert_eq!(kept(SYSTEM, LIGHT), ThemeRow::Fixed(LIGHT));
        let preview = ThemePreview::begin(SYSTEM, DARK, true);
        assert_eq!(preview.highlighted(), Some(ThemeRow::System));
    }

    #[test]
    fn each_highlighted_theme_shows_once_and_a_repeat_is_ignored() {
        let mut preview = ThemePreview::begin(fixed_dark(), DARK, true);
        assert_eq!(preview.show_highlighted(), None);
        assert_eq!(try_on(&mut preview, ThemeRow::Fixed(LIGHT)), Some(LIGHT));
        assert_eq!(try_on(&mut preview, ThemeRow::Fixed(LIGHT)), None);
        assert_eq!(
            try_on(&mut preview, ThemeRow::Fixed(CONTRAST)),
            Some(CONTRAST)
        );
    }

    #[test]
    fn the_system_row_tries_on_the_theme_the_system_asks_for() {
        let mut in_light = ThemePreview::begin(fixed_dark(), DARK, false);
        assert_eq!(try_on(&mut in_light, ThemeRow::System), Some(LIGHT));
        let mut in_dark = ThemePreview::begin(fixed_dark(), DARK, true);
        assert_eq!(try_on(&mut in_dark, ThemeRow::System), None);
    }

    #[test]
    fn nothing_highlighted_goes_back_to_the_kept_theme() {
        let mut preview = ThemePreview::begin(fixed_dark(), DARK, true);
        try_on(&mut preview, ThemeRow::Fixed(LIGHT));
        preview.highlight(None);
        assert_eq!(preview.show_highlighted(), Some(DARK));
    }

    #[test]
    fn cancelling_restores_the_theme_that_was_showing_and_only_when_it_changed() {
        let mut preview = ThemePreview::begin(fixed_dark(), DARK, true);
        assert_eq!(preview.cancel(), None);
        try_on(&mut preview, ThemeRow::Fixed(LIGHT));
        assert_eq!(preview.cancel(), Some(DARK));
        assert_eq!(preview.cancel(), None);
    }

    #[test]
    fn a_kept_theme_fixes_the_appearance_and_the_system_row_undoes_it() {
        let light = ThemeRow::Fixed(LIGHT).applied_to(SYSTEM);
        assert_eq!(light.mode, ColorMode::Light);
        assert_eq!(light.effective(true), LIGHT);
        assert_eq!(ThemeRow::System.applied_to(light), SYSTEM);
    }
}
