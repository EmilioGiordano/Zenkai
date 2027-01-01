use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use zenkai_i18n::t;

use crate::status_summary::StatusSummary;

pub const MIN_AUTOSAVE_SECONDS: u32 = 10;
pub const MAX_AUTOSAVE_SECONDS: u32 = 600;
pub const AUTOSAVE_STEP_SECONDS: u32 = 10;
pub const MAX_NOTE_AUTHOR_CHARS: usize = 64;
const DEFAULT_AUTOSAVE_SECONDS: u32 = 60;
pub const MIN_REST_MINUTES: u32 = 5;
pub const MAX_REST_MINUTES: u32 = 240;
pub const REST_STEP_MINUTES: u32 = 5;
const DEFAULT_REST_MINUTES: u32 = 15;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct GeneralSettings {
    #[serde(default = "on_by_default")]
    #[schemars(
        description = "Reopen the spaces and workbooks of the last session, including unsaved work, when Zenkai starts."
    )]
    pub restore_session: bool,
    #[serde(default)]
    #[schemars(
        description = "What closing Zenkai does with workbooks that have unsaved changes: \"ask\" lists them and asks which to save, \"keep\" saves recovery copies and brings them back next time."
    )]
    pub close_with_unsaved: CloseWithUnsaved,
    #[serde(default = "keep_when_closing_window")]
    #[schemars(
        description = "What closing the window does with workbooks that have unsaved changes: \"keep\" hides the window and keeps them open, \"ask\" asks which to save and closes the ones that are not saved."
    )]
    pub close_window_with_unsaved: CloseWithUnsaved,
    #[serde(default = "default_autosave", deserialize_with = "clamped_autosave")]
    #[schemars(
        range(min = 10, max = 600),
        description = "Seconds between recovery copies of work that is not saved."
    )]
    pub autosave_seconds: u32,
    #[serde(default = "default_rest", deserialize_with = "clamped_rest")]
    #[schemars(
        range(min = 5, max = 240),
        description = "Minutes a workbook can stay off screen before it rests to free memory, undo history kept; null never rests them. While the window is hidden in the tray the workbook on screen rests too."
    )]
    pub rest_after_minutes: Option<u32>,
    #[serde(default)]
    #[schemars(
        description = "How a Markdown file opens: \"preview\" shows it rendered, \"split\" shows the source beside the preview."
    )]
    pub markdown_opens_in: MarkdownOpensIn,
    #[serde(default = "on_by_default")]
    #[schemars(
        description = "Ask GitHub for a newer Zenkai release when Zenkai starts, at most once a day. GitHub sees the IP address, or the proxy's if one is set; nothing else is sent."
    )]
    pub check_for_updates: bool,
    #[serde(default)]
    pub status_summary: StatusSummary,
    #[serde(default = "on_by_default")]
    #[schemars(
        description = "Show the formula bar (name box and formula) above the grid. The View command Formula Bar turns it on or off. It applies to every window and workbook and is never saved in a workbook file."
    )]
    pub formula_bar: bool,
    #[serde(default, deserialize_with = "cleaned_note_author")]
    #[schemars(
        length(max = 64),
        description = "Name that signs the notes you create on cells when `sign_notes` is on. Empty means no name. It stays on this computer and only leaves it inside the notes you sign."
    )]
    pub note_author: String,
    #[serde(default)]
    #[schemars(
        description = "Sign the notes you create from now on with `note_author`. Notes you already have do not change. Nothing is signed while the name is empty."
    )]
    pub sign_notes: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MarkdownOpensIn {
    #[default]
    Preview,
    Split,
}

impl MarkdownOpensIn {
    pub const ALL: [MarkdownOpensIn; 2] = [MarkdownOpensIn::Preview, MarkdownOpensIn::Split];

    pub fn label(self) -> &'static str {
        match self {
            MarkdownOpensIn::Preview => t!("settings.markdown_opens_in.preview"),
            MarkdownOpensIn::Split => t!("settings.markdown_opens_in.split"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CloseWithUnsaved {
    #[default]
    Ask,
    Keep,
}

impl CloseWithUnsaved {
    pub const ALL: [CloseWithUnsaved; 2] = [CloseWithUnsaved::Ask, CloseWithUnsaved::Keep];

    pub fn label(self) -> &'static str {
        match self {
            CloseWithUnsaved::Ask => t!("settings.close_with_unsaved.ask"),
            CloseWithUnsaved::Keep => t!("settings.close_with_unsaved.keep"),
        }
    }

    pub fn window_label(self) -> &'static str {
        match self {
            CloseWithUnsaved::Ask => t!("settings.close_window.ask"),
            CloseWithUnsaved::Keep => t!("settings.close_window.keep"),
        }
    }
}

fn keep_when_closing_window() -> CloseWithUnsaved {
    CloseWithUnsaved::Keep
}

fn on_by_default() -> bool {
    true
}

pub fn clean_note_author(text: &str) -> String {
    let single_line: String = text.chars().filter(|c| !c.is_control()).collect();
    let shortened: String = single_line
        .trim()
        .chars()
        .take(MAX_NOTE_AUTHOR_CHARS)
        .collect();
    shortened.trim_end().to_string()
}

// A name the file holds that is too long or has control characters is cleaned, not rejected.
fn cleaned_note_author<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    Ok(clean_note_author(&String::deserialize(deserializer)?))
}

fn default_autosave() -> u32 {
    DEFAULT_AUTOSAVE_SECONDS
}

fn default_rest() -> Option<u32> {
    Some(DEFAULT_REST_MINUTES)
}

// `null` is "never"; a number lands on the nearest allowed step instead of failing the file.
fn clamped_rest<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u32>, D::Error> {
    let minutes = Option::<u64>::deserialize(deserializer)?;
    Ok(minutes.map(|minutes| {
        let step = u64::from(REST_STEP_MINUTES);
        let clamped = minutes.clamp(u64::from(MIN_REST_MINUTES), u64::from(MAX_REST_MINUTES));
        ((clamped + step / 2) / step * step) as u32
    }))
}

// A value out of range never fails the whole file; it lands on the nearest allowed one.
fn clamped_autosave<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let seconds = u64::deserialize(deserializer)?;
    Ok(seconds.clamp(
        u64::from(MIN_AUTOSAVE_SECONDS),
        u64::from(MAX_AUTOSAVE_SECONDS),
    ) as u32)
}

impl Default for GeneralSettings {
    fn default() -> GeneralSettings {
        GeneralSettings {
            restore_session: on_by_default(),
            close_with_unsaved: CloseWithUnsaved::default(),
            close_window_with_unsaved: keep_when_closing_window(),
            autosave_seconds: DEFAULT_AUTOSAVE_SECONDS,
            rest_after_minutes: default_rest(),
            markdown_opens_in: MarkdownOpensIn::default(),
            check_for_updates: on_by_default(),
            status_summary: StatusSummary::default(),
            formula_bar: on_by_default(),
            note_author: String::new(),
            sign_notes: false,
        }
    }
}

impl GeneralSettings {
    pub fn note_signature(&self) -> Option<&str> {
        (self.sign_notes && !self.note_author.is_empty()).then_some(self.note_author.as_str())
    }

    pub fn autosave_stepped(&self, up: bool) -> u32 {
        let seconds = if up {
            self.autosave_seconds.saturating_add(AUTOSAVE_STEP_SECONDS)
        } else {
            self.autosave_seconds.saturating_sub(AUTOSAVE_STEP_SECONDS)
        };
        seconds.clamp(MIN_AUTOSAVE_SECONDS, MAX_AUTOSAVE_SECONDS)
    }

    // Past the longest wait comes "never", and stepping down from it lands on the longest wait.
    pub fn rest_stepped(&self, up: bool) -> Option<u32> {
        match (self.rest_after_minutes, up) {
            (None, true) => None,
            (None, false) => Some(MAX_REST_MINUTES),
            (Some(minutes), true) if minutes >= MAX_REST_MINUTES => None,
            (Some(minutes), true) => Some(minutes + REST_STEP_MINUTES),
            (Some(minutes), false) => Some(
                minutes
                    .saturating_sub(REST_STEP_MINUTES)
                    .max(MIN_REST_MINUTES),
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum XlsxReaderChoice {
    Standard,
    #[default]
    Fast,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct AdvancedSettings {
    #[serde(default)]
    #[schemars(
        description = "How .xlsx files are read: \"standard\" is IronCalc's reader, \"fast\" the streaming one, which hands any file it does not fully support back to the standard reader."
    )]
    pub xlsx_reader: XlsxReaderChoice,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ColorMode {
    Light,
    Dark,
    #[default]
    System,
}

impl ColorMode {
    pub const ALL: [ColorMode; 3] = [ColorMode::Light, ColorMode::Dark, ColorMode::System];

    pub fn label(self) -> &'static str {
        match self {
            ColorMode::Light => t!("settings.color_mode.light"),
            ColorMode::Dark => t!("settings.color_mode.dark"),
            ColorMode::System => t!("settings.color_mode.system"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DarkTheme {
    #[default]
    ZenkaiDark,
    HighContrast,
    AyuDark,
    AyuMirage,
    OneDark,
    TokyoNight,
    Dracula,
    Nord,
    ModestDark,
    Lumin,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LightTheme {
    #[default]
    ZenkaiLight,
    AyuLight,
    OneLight,
    CatppuccinLatte,
    LuminLight,
}

// A theme name the app does not know lands on the default instead of failing the
// whole settings file, so a settings.json written by a newer version still opens.
fn dark_theme_or_default<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<DarkTheme, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Named {
        Known(DarkTheme),
        Unknown(String),
    }
    Ok(match Named::deserialize(deserializer)? {
        Named::Known(theme) => theme,
        Named::Unknown(name) => {
            tracing::debug!(%name, "unknown dark theme name; using the default");
            DarkTheme::default()
        }
    })
}

fn light_theme_or_default<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<LightTheme, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Named {
        Known(LightTheme),
        Unknown(String),
    }
    Ok(match Named::deserialize(deserializer)? {
        Named::Known(theme) => theme,
        Named::Unknown(name) => {
            tracing::debug!(%name, "unknown light theme name; using the default");
            LightTheme::default()
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    Dark(DarkTheme),
    Light(LightTheme),
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 15] = [
        ThemeChoice::Dark(DarkTheme::ZenkaiDark),
        ThemeChoice::Dark(DarkTheme::AyuDark),
        ThemeChoice::Dark(DarkTheme::AyuMirage),
        ThemeChoice::Dark(DarkTheme::OneDark),
        ThemeChoice::Dark(DarkTheme::TokyoNight),
        ThemeChoice::Dark(DarkTheme::Dracula),
        ThemeChoice::Dark(DarkTheme::Nord),
        ThemeChoice::Dark(DarkTheme::ModestDark),
        ThemeChoice::Dark(DarkTheme::Lumin),
        ThemeChoice::Dark(DarkTheme::HighContrast),
        ThemeChoice::Light(LightTheme::ZenkaiLight),
        ThemeChoice::Light(LightTheme::AyuLight),
        ThemeChoice::Light(LightTheme::OneLight),
        ThemeChoice::Light(LightTheme::CatppuccinLatte),
        ThemeChoice::Light(LightTheme::LuminLight),
    ];

    pub fn is_dark(self) -> bool {
        matches!(self, ThemeChoice::Dark(_))
    }

    pub fn name(self) -> &'static str {
        match self {
            ThemeChoice::Dark(DarkTheme::ZenkaiDark) => t!("theme.zenkai_dark"),
            ThemeChoice::Dark(DarkTheme::HighContrast) => t!("theme.high_contrast"),
            ThemeChoice::Dark(DarkTheme::AyuDark) => t!("theme.ayu_dark"),
            ThemeChoice::Dark(DarkTheme::AyuMirage) => t!("theme.ayu_mirage"),
            ThemeChoice::Dark(DarkTheme::OneDark) => t!("theme.one_dark"),
            ThemeChoice::Dark(DarkTheme::TokyoNight) => t!("theme.tokyo_night"),
            ThemeChoice::Dark(DarkTheme::Dracula) => t!("theme.dracula"),
            ThemeChoice::Dark(DarkTheme::Nord) => t!("theme.nord"),
            ThemeChoice::Dark(DarkTheme::ModestDark) => t!("theme.modest_dark"),
            ThemeChoice::Dark(DarkTheme::Lumin) => t!("theme.lumin"),
            ThemeChoice::Light(LightTheme::ZenkaiLight) => t!("theme.zenkai_light"),
            ThemeChoice::Light(LightTheme::AyuLight) => t!("theme.ayu_light"),
            ThemeChoice::Light(LightTheme::OneLight) => t!("theme.one_light"),
            ThemeChoice::Light(LightTheme::CatppuccinLatte) => t!("theme.catppuccin_latte"),
            ThemeChoice::Light(LightTheme::LuminLight) => t!("theme.lumin_light"),
        }
    }

    pub fn tag(self) -> &'static str {
        if self.is_dark() {
            t!("settings.color_mode.dark")
        } else {
            t!("settings.color_mode.light")
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct AppearanceSettings {
    #[serde(default)]
    #[schemars(description = "Light, dark, or follow the system setting.")]
    pub mode: ColorMode,
    #[serde(default, deserialize_with = "dark_theme_or_default")]
    #[schemars(description = "Theme used when the appearance is dark.")]
    pub dark_theme: DarkTheme,
    #[serde(default, deserialize_with = "light_theme_or_default")]
    #[schemars(description = "Theme used when the appearance is light.")]
    pub light_theme: LightTheme,
    #[serde(default, deserialize_with = "clamped_interface_scale")]
    #[schemars(
        range(min = 75, max = 200),
        description = "Size of the interface around the sheet (bars, tabs, dialogs, Settings, chat) in percent. The sheet has its own zoom."
    )]
    pub interface_scale: InterfaceScale,
}

pub const MIN_INTERFACE_PERCENT: u32 = 75;
pub const MAX_INTERFACE_PERCENT: u32 = 200;
const DEFAULT_INTERFACE_PERCENT: u32 = 100;
const INTERFACE_STEPS: [u32; 8] = [75, 90, 100, 110, 125, 150, 175, 200];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct InterfaceScale(u32);

impl Default for InterfaceScale {
    fn default() -> InterfaceScale {
        InterfaceScale::DEFAULT
    }
}

impl InterfaceScale {
    pub const DEFAULT: InterfaceScale = InterfaceScale(DEFAULT_INTERFACE_PERCENT);

    pub fn from_percent(percent: i64) -> InterfaceScale {
        let clamped = percent.clamp(
            i64::from(MIN_INTERFACE_PERCENT),
            i64::from(MAX_INTERFACE_PERCENT),
        );
        InterfaceScale(clamped as u32)
    }

    pub fn percent(self) -> u32 {
        self.0
    }

    pub fn factor(self) -> f32 {
        self.0 as f32 / 100.0
    }

    pub fn larger(self) -> InterfaceScale {
        INTERFACE_STEPS
            .iter()
            .find(|step| **step > self.0)
            .map_or(self, |step| InterfaceScale(*step))
    }

    pub fn smaller(self) -> InterfaceScale {
        INTERFACE_STEPS
            .iter()
            .rev()
            .find(|step| **step < self.0)
            .map_or(self, |step| InterfaceScale(*step))
    }
}

// Whatever the file holds lands inside the range; a value that is not a number lands on 100%.
fn clamped_interface_scale<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<InterfaceScale, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Written {
        Whole(i64),
        Fraction(f64),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Written::deserialize(deserializer)? {
        Written::Whole(percent) => InterfaceScale::from_percent(percent),
        Written::Fraction(percent) if percent.is_finite() => {
            InterfaceScale::from_percent(percent.round() as i64)
        }
        Written::Fraction(_) | Written::Other(_) => InterfaceScale::default(),
    })
}

impl AppearanceSettings {
    pub fn effective(&self, system_is_dark: bool) -> ThemeChoice {
        let dark = match self.mode {
            ColorMode::Light => false,
            ColorMode::Dark => true,
            ColorMode::System => system_is_dark,
        };
        if dark {
            ThemeChoice::Dark(self.dark_theme)
        } else {
            ThemeChoice::Light(self.light_theme)
        }
    }

    // Picking a theme also picks the appearance it belongs to; otherwise choosing a light
    // theme while the system is dark would change nothing on screen.
    pub fn with_theme(&self, choice: ThemeChoice) -> AppearanceSettings {
        match choice {
            ThemeChoice::Dark(theme) => AppearanceSettings {
                mode: ColorMode::Dark,
                dark_theme: theme,
                ..*self
            },
            ThemeChoice::Light(theme) => AppearanceSettings {
                mode: ColorMode::Light,
                light_theme: theme,
                ..*self
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: ThemeChoice = ThemeChoice::Dark(DarkTheme::ZenkaiDark);
    const CONTRAST: ThemeChoice = ThemeChoice::Dark(DarkTheme::HighContrast);
    const LIGHT: ThemeChoice = ThemeChoice::Light(LightTheme::ZenkaiLight);

    #[test]
    fn defaults_follow_the_system_and_restore_the_session() {
        let appearance = AppearanceSettings::default();
        assert_eq!(appearance.mode, ColorMode::System);
        assert_eq!(appearance.effective(true), DARK);
        assert_eq!(appearance.effective(false), LIGHT);
        let general = GeneralSettings::default();
        assert!(general.restore_session);
        assert_eq!(general.close_with_unsaved, CloseWithUnsaved::Ask);
        assert_eq!(general.close_window_with_unsaved, CloseWithUnsaved::Keep);
        assert_eq!(general.autosave_seconds, 60);
        assert_eq!(general.rest_after_minutes, Some(15));
    }

    #[test]
    fn a_fixed_mode_ignores_the_system() {
        let dark = AppearanceSettings {
            mode: ColorMode::Dark,
            dark_theme: DarkTheme::HighContrast,
            ..Default::default()
        };
        assert_eq!(dark.effective(false), CONTRAST);
        let light = AppearanceSettings {
            mode: ColorMode::Light,
            ..dark
        };
        assert_eq!(light.effective(true), LIGHT);
    }

    #[test]
    fn picking_a_theme_switches_to_its_appearance_and_keeps_the_other_slot() {
        let appearance = AppearanceSettings {
            mode: ColorMode::System,
            dark_theme: DarkTheme::HighContrast,
            ..Default::default()
        };
        let light = appearance.with_theme(LIGHT);
        assert_eq!(light.mode, ColorMode::Light);
        assert_eq!(light.dark_theme, DarkTheme::HighContrast);
        let dark = appearance.with_theme(DARK);
        assert_eq!(dark.mode, ColorMode::Dark);
        assert_eq!(dark.dark_theme, DarkTheme::ZenkaiDark);
    }

    #[test]
    fn the_theme_list_groups_the_dark_choices_before_the_light_ones() {
        let darks = ThemeChoice::ALL
            .iter()
            .filter(|choice| choice.is_dark())
            .count();
        assert!(
            ThemeChoice::ALL[..darks]
                .iter()
                .all(|choice| choice.is_dark())
        );
        assert!(
            ThemeChoice::ALL[darks..]
                .iter()
                .all(|choice| !choice.is_dark())
        );
    }

    #[test]
    fn every_theme_has_a_name_of_its_own() {
        let mut names: Vec<&'static str> = ThemeChoice::ALL.iter().map(|c| c.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ThemeChoice::ALL.len());
    }

    #[test]
    fn an_unknown_theme_name_falls_back_to_the_default() {
        let appearance: AppearanceSettings = serde_json::from_str(
            r#"{"mode":"dark","dark_theme":"solarized","light_theme":"paper"}"#,
        )
        .unwrap();
        assert_eq!(appearance.dark_theme, DarkTheme::default());
        assert_eq!(appearance.light_theme, LightTheme::default());
    }

    #[test]
    fn the_interface_scale_steps_between_75_and_200_percent() {
        let mut scale = InterfaceScale::from_percent(75);
        assert_eq!(scale.smaller(), scale);
        let mut seen = vec![scale.percent()];
        while scale.larger() != scale {
            scale = scale.larger();
            seen.push(scale.percent());
        }
        assert_eq!(seen, [75, 90, 100, 110, 125, 150, 175, 200]);
        assert_eq!(scale.smaller().percent(), 175);
        assert_eq!(InterfaceScale::default().percent(), 100);
    }

    #[test]
    fn stepping_from_a_value_between_steps_lands_on_the_next_step() {
        let scale = InterfaceScale::from_percent(120);
        assert_eq!(scale.larger().percent(), 125);
        assert_eq!(scale.smaller().percent(), 110);
    }

    #[test]
    fn an_interface_scale_out_of_range_is_clamped_and_junk_is_the_default() {
        let read = |text: &str| -> u32 {
            let appearance: AppearanceSettings = serde_json::from_str(text).unwrap();
            appearance.interface_scale.percent()
        };
        assert_eq!(read(r#"{ "interface_scale": 10 }"#), 75);
        assert_eq!(read(r#"{ "interface_scale": 9000 }"#), 200);
        assert_eq!(read(r#"{ "interface_scale": -40 }"#), 75);
        assert_eq!(read(r#"{ "interface_scale": 112.6 }"#), 113);
        assert_eq!(read(r#"{ "interface_scale": 1e300 }"#), 200);
        assert_eq!(read(r#"{ "interface_scale": "big" }"#), 100);
        assert_eq!(read(r#"{ "interface_scale": null }"#), 100);
        assert_eq!(read("{}"), 100);
    }

    #[test]
    fn the_interface_scale_survives_a_round_trip() {
        let appearance = AppearanceSettings {
            interface_scale: InterfaceScale::from_percent(150),
            ..Default::default()
        };
        let text = serde_json::to_string(&appearance).unwrap();
        let back: AppearanceSettings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.interface_scale.percent(), 150);
    }

    #[test]
    fn the_formula_bar_is_shown_unless_the_file_says_otherwise() {
        assert!(GeneralSettings::default().formula_bar);
        let older: GeneralSettings = serde_json::from_str("{}").unwrap();
        assert!(older.formula_bar);
        let hidden: GeneralSettings = serde_json::from_str(r#"{ "formula_bar": false }"#).unwrap();
        assert!(!hidden.formula_bar);
    }

    #[test]
    fn a_settings_file_written_before_the_formula_bar_flag_still_loads() {
        let mut file: serde_json::Value =
            serde_json::from_str(&crate::settings::Settings::default().to_json().unwrap()).unwrap();
        let general = file["general"].as_object_mut().unwrap();
        assert!(general.remove("formula_bar").is_some());
        let loaded = crate::settings::Settings::parse(&file.to_string()).unwrap();
        assert!(loaded.general.formula_bar);
    }

    #[test]
    fn the_formula_bar_flag_survives_a_round_trip() {
        let mut settings = crate::settings::Settings::default();
        settings.general.formula_bar = false;
        let back = crate::settings::Settings::parse(&settings.to_json().unwrap()).unwrap();
        assert!(!back.general.formula_bar);
        assert_eq!(back, settings);
    }

    #[test]
    fn the_autosave_interval_steps_inside_its_limits() {
        let mut general = GeneralSettings::default();
        assert_eq!(general.autosave_stepped(true), 70);
        general.autosave_seconds = MAX_AUTOSAVE_SECONDS;
        assert_eq!(general.autosave_stepped(true), MAX_AUTOSAVE_SECONDS);
        general.autosave_seconds = MIN_AUTOSAVE_SECONDS;
        assert_eq!(general.autosave_stepped(false), MIN_AUTOSAVE_SECONDS);
    }

    #[test]
    fn an_autosave_interval_out_of_range_is_clamped_not_rejected() {
        let low: GeneralSettings = serde_json::from_str(r#"{ "autosave_seconds": 1 }"#).unwrap();
        assert_eq!(low.autosave_seconds, MIN_AUTOSAVE_SECONDS);
        let high: GeneralSettings =
            serde_json::from_str(r#"{ "autosave_seconds": 99999 }"#).unwrap();
        assert_eq!(high.autosave_seconds, MAX_AUTOSAVE_SECONDS);
        assert!(serde_json::from_str::<GeneralSettings>(r#"{ "autosave_seconds": -5 }"#).is_err());
    }

    #[test]
    fn the_choices_serialize_as_snake_case_words() {
        let appearance = AppearanceSettings {
            mode: ColorMode::Dark,
            dark_theme: DarkTheme::HighContrast,
            light_theme: LightTheme::ZenkaiLight,
            interface_scale: InterfaceScale::default(),
        };
        let json = serde_json::to_string(&appearance).unwrap();
        assert_eq!(
            json,
            r#"{"mode":"dark","dark_theme":"high_contrast","light_theme":"zenkai_light","interface_scale":100}"#
        );
        assert_eq!(
            serde_json::from_str::<AppearanceSettings>(&json).unwrap(),
            appearance
        );
    }

    #[test]
    fn the_rest_delay_defaults_to_fifteen_minutes_and_null_means_never() {
        let missing: GeneralSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(missing.rest_after_minutes, Some(15));
        let never: GeneralSettings =
            serde_json::from_str(r#"{ "rest_after_minutes": null }"#).unwrap();
        assert_eq!(never.rest_after_minutes, None);
        let set: GeneralSettings = serde_json::from_str(r#"{ "rest_after_minutes": 45 }"#).unwrap();
        assert_eq!(set.rest_after_minutes, Some(45));
    }

    #[test]
    fn a_rest_delay_out_of_range_is_clamped_and_snapped_not_rejected() {
        let parse = |text: &str| {
            serde_json::from_str::<GeneralSettings>(text)
                .unwrap()
                .rest_after_minutes
        };
        assert_eq!(parse(r#"{ "rest_after_minutes": 0 }"#), Some(5));
        assert_eq!(parse(r#"{ "rest_after_minutes": 99999 }"#), Some(240));
        assert_eq!(parse(r#"{ "rest_after_minutes": 17 }"#), Some(15));
        assert_eq!(parse(r#"{ "rest_after_minutes": 18 }"#), Some(20));
        assert!(
            serde_json::from_str::<GeneralSettings>(r#"{ "rest_after_minutes": -5 }"#).is_err()
        );
        assert!(
            serde_json::from_str::<GeneralSettings>(r#"{ "rest_after_minutes": "soon" }"#).is_err()
        );
    }

    #[test]
    fn notes_are_not_signed_by_default() {
        let general = GeneralSettings::default();
        assert_eq!(general.note_author, "");
        assert!(!general.sign_notes);
        assert_eq!(general.note_signature(), None);
        let older: GeneralSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(older, general);
    }

    #[test]
    fn a_note_is_signed_only_with_the_switch_on_and_a_name() {
        let mut general = GeneralSettings {
            note_author: "Ana López".to_string(),
            ..GeneralSettings::default()
        };
        assert_eq!(general.note_signature(), None);
        general.sign_notes = true;
        assert_eq!(general.note_signature(), Some("Ana López"));
        general.note_author.clear();
        assert_eq!(general.note_signature(), None);
    }

    #[test]
    fn the_note_signature_survives_a_round_trip() {
        let mut settings = crate::settings::Settings::default();
        settings.general.note_author = "Ana López".to_string();
        settings.general.sign_notes = true;
        let back = crate::settings::Settings::parse(&settings.to_json().unwrap()).unwrap();
        assert_eq!(back.general.note_signature(), Some("Ana López"));
        assert_eq!(back, settings);
    }

    #[test]
    fn a_note_author_with_control_characters_or_too_long_is_cleaned_not_rejected() {
        let read = |text: &str| -> String {
            serde_json::from_str::<GeneralSettings>(text)
                .unwrap()
                .note_author
        };
        assert_eq!(
            read(r#"{ "note_author": "  Ana\u0007 \nLópez\t " }"#),
            "Ana López"
        );
        assert_eq!(read(r#"{ "note_author": "   " }"#), "");
        let long = "é".repeat(100);
        let cleaned = read(&format!(r#"{{ "note_author": "{long}" }}"#));
        assert_eq!(cleaned.chars().count(), MAX_NOTE_AUTHOR_CHARS);
        assert_eq!(
            clean_note_author(&"a ".repeat(40)),
            "a ".repeat(32).trim_end()
        );
        assert!(serde_json::from_str::<GeneralSettings>(r#"{ "note_author": 7 }"#).is_err());
    }

    #[test]
    fn the_rest_delay_steps_through_never() {
        let mut general = GeneralSettings::default();
        assert_eq!(general.rest_stepped(true), Some(20));
        assert_eq!(general.rest_stepped(false), Some(10));
        general.rest_after_minutes = Some(MIN_REST_MINUTES);
        assert_eq!(general.rest_stepped(false), Some(MIN_REST_MINUTES));
        general.rest_after_minutes = Some(MAX_REST_MINUTES);
        assert_eq!(general.rest_stepped(true), None);
        general.rest_after_minutes = None;
        assert_eq!(general.rest_stepped(true), None);
        assert_eq!(general.rest_stepped(false), Some(MAX_REST_MINUTES));
    }
}
