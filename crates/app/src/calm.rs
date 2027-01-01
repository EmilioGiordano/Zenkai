// The calm dialog style (docs/design/calm-style): every colour a dialog primitive draws,
// derived from the theme so each palette gets it, and the focus shadows built from them.

use gpui_kit::component::{ActiveTheme, Theme};
use gpui_kit::{App, BoxShadow, Global, Hsla, Rgba, StatefulInteractiveElement, Styled, px, rgb};
use zenkai_grid::HighContrast;

use crate::contrast::{composite, mix, ratio, readable};
use crate::interface_scale::rem_px;

pub(crate) const TEXT_CONTRAST: f32 = 4.5;
const MUTED_ON_WASH_CONTRAST: f32 = 4.85;
const LINE_CONTRAST: f32 = 3.0;
const FOCUS_CONTRAST: f32 = 7.0;
const FOCUS_MIX: f32 = 0.6;
const HOVER_BORDER_STEP: f32 = 0.5;
const HALO_STEPS: u8 = 100;
const FLUSH_HALO_REACH: f32 = 4.0;
const FLUSH_LINE_REACH: f32 = 1.0;
const GAP_HALO_REACH: f32 = 5.0;
const GAP_LINE_REACH: f32 = 3.0;
const GAP_REACH: f32 = 1.0;
const HIGH_CONTRAST_RING_REACH: f32 = 3.0;
const INSET_RING_REACH: f32 = 2.0;
const FIELD_DISABLED_OPACITY: f32 = 0.45;
const BUTTON_DISABLED_OPACITY: f32 = 0.40;
const HIGH_CONTRAST_DISABLED: u32 = 0xA0_A0_A0;
const SHELL_PADDING: f32 = 20.0;
pub(crate) const SHELL_RADIUS: f32 = 10.0;
const SCRIM: f32 = 0.40;
const HIGH_CONTRAST_SCRIM: f32 = 0.60;
const NEAR_BLACK: f32 = 10.0 / 255.0;

#[derive(Clone, Copy)]
pub(crate) struct Calm {
    pub high_contrast: bool,
    pub dialog_bg: Hsla,
    pub field_bg: Hsla,
    pub table_head_bg: Hsla,
    pub ink: Hsla,
    pub muted_text: Hsla,
    pub hairline: Hsla,
    pub hairline_strong: Hsla,
    pub control_border: Hsla,
    pub border_hover: Hsla,
    pub row_wash: Hsla,
    pub focus_border: Hsla,
    pub focus_halo: Hsla,
    pub secondary_active: Hsla,
    pub primary_bg: Hsla,
    pub primary_hover: Hsla,
    pub primary_active: Hsla,
    pub primary_fg: Hsla,
    pub danger_text: Hsla,
    pub danger_halo: Hsla,
    pub title_field_text: Hsla,
    dark: bool,
    light_shadow: bool,
}

impl Global for Calm {}

fn high_contrast(cx: &App) -> bool {
    cx.try_global::<HighContrast>().is_some_and(|high| high.0)
}

// Derives the tokens again from the theme on screen. Whatever changes the theme or High
// Contrast calls this, so a frame only reads them.
pub(crate) fn refresh(cx: &mut App) {
    let calm = Calm::new(cx.theme(), high_contrast(cx));
    let outline = if calm.high_contrast {
        calm.ink
    } else {
        calm.focus_border
    };
    cx.set_global(zenkai_grid::NoteColors {
        mark: calm.danger_text,
        outline,
    });
    cx.set_global(calm);
}

fn halo_alpha(dark: bool) -> f32 {
    if dark { 0.22 } else { 0.16 }
}

// `color` pulled toward `toward`, surface by surface, until it reads at `minimum(surface)`.
// Every surface pulls the same way, so a later one never undoes an earlier one.
pub(crate) fn readable_on_all(
    color: Hsla,
    surfaces: &[Hsla],
    toward: Hsla,
    minimum: impl Fn(Hsla) -> f32,
) -> Hsla {
    surfaces.iter().fold(color, |color, surface| {
        readable(color, *surface, toward, minimum(*surface))
    })
}

// The focus line: a neutral one derived from the ink and well above the resting border,
// whatever ring the theme has, so a dialog never draws a coloured border. Then pulled toward
// the ink until it also reads against its own halo.
fn focus_color(theme: &Theme, surfaces: &[Hsla], dark: bool) -> Hsla {
    let ink = theme.foreground;
    let start = mix(theme.popover, ink, FOCUS_MIX);
    let line = readable_on_all(start, surfaces, ink, |_| FOCUS_CONTRAST);
    let alpha = halo_alpha(dark);
    (0..=HALO_STEPS)
        .map(|step| mix(line, ink, f32::from(step) / f32::from(HALO_STEPS)))
        .find(|candidate| {
            surfaces.iter().all(|surface| {
                let halo = composite(candidate.opacity(alpha), *surface);
                ratio(*candidate, halo) >= LINE_CONTRAST
            })
        })
        .unwrap_or(ink)
}

impl Calm {
    pub(crate) fn of(cx: &App) -> Calm {
        *cx.global::<Calm>()
    }

    pub(crate) fn new(theme: &Theme, high_contrast: bool) -> Calm {
        let dark = theme.is_dark();
        let popover = theme.popover;
        let ink = theme.foreground;
        let from_popover = |dark_amount: f32, light_amount: f32| {
            mix(popover, ink, if dark { dark_amount } else { light_amount })
        };
        let from_ink = |dark_amount: f32, light_amount: f32| {
            mix(ink, popover, if dark { dark_amount } else { light_amount })
        };
        let wash = if high_contrast {
            hex(0x33_33_33)
        } else {
            from_popover(0.06, 0.04)
        };
        let field_bg = if dark && !high_contrast {
            mix(popover, ink, 0.04)
        } else {
            popover
        };
        // What a bordered control can sit on: its own fill, the dialog and a washed row.
        let surfaces = [field_bg, popover, wash];
        let focus_border = if high_contrast {
            theme.ring
        } else {
            let with_sheet = [field_bg, popover, theme.background, wash, theme.title_bar];
            focus_color(theme, &with_sheet, dark)
        };
        let control_border = if high_contrast {
            ink
        } else {
            readable_on_all(from_popover(0.38, 0.47), &surfaces, ink, |_| LINE_CONTRAST)
        };
        let border_hover = if high_contrast {
            ink
        } else {
            readable_on_all(from_popover(0.52, 0.60), &surfaces, ink, |surface| {
                LINE_CONTRAST.max(ratio(control_border, surface) + HOVER_BORDER_STEP)
            })
        };
        let title_field_text =
            readable(theme.muted_foreground, theme.background, ink, TEXT_CONTRAST);
        let secondary_active = if high_contrast {
            wash
        } else {
            from_popover(0.10, 0.08)
        };
        let error_surfaces = [field_bg, popover, wash, theme.status_bar, secondary_active];
        let danger_text = readable_on_all(theme.danger, &error_surfaces, ink, |_| TEXT_CONTRAST);
        let muted_text = if high_contrast {
            ink
        } else {
            let on_wash = readable(theme.muted_foreground, wash, ink, MUTED_ON_WASH_CONTRAST);
            let on_popover = readable(on_wash, popover, ink, TEXT_CONTRAST);
            // What's new writes on the fill of the window itself.
            readable(on_popover, theme.background, ink, TEXT_CONTRAST)
        };
        let (primary_bg, primary_hover, primary_active, primary_fg) = if high_contrast {
            (
                theme.button_primary,
                hex(0x33_33_33),
                hex(0xFF_FF_FF),
                theme.button_primary_foreground,
            )
        } else {
            let label_reads = |fill: Hsla| readable(fill, popover, ink, TEXT_CONTRAST);
            (
                label_reads(from_ink(0.03, 0.06)),
                label_reads(from_ink(0.12, 0.16)),
                label_reads(from_ink(0.20, 0.24)),
                popover,
            )
        };
        Calm {
            high_contrast,
            dialog_bg: popover,
            field_bg,
            table_head_bg: theme.table_head,
            ink,
            muted_text,
            hairline: if high_contrast {
                ink
            } else {
                ink.opacity(0.10)
            },
            hairline_strong: if high_contrast {
                ink
            } else {
                ink.opacity(if dark { 0.18 } else { 0.22 })
            },
            control_border,
            border_hover,
            row_wash: wash,
            focus_border,
            focus_halo: focus_border.opacity(halo_alpha(dark)),
            secondary_active,
            primary_bg,
            primary_hover,
            primary_active,
            primary_fg,
            danger_text,
            danger_halo: danger_text.opacity(if dark { 0.20 } else { 0.14 }),
            title_field_text,
            dark,
            light_shadow: !dark && !high_contrast,
        }
    }

    // The label of a primary button under the pointer: high contrast fills it grey, so the
    // black label becomes white.
    pub(crate) fn primary_hover_label(&self) -> Hsla {
        if self.high_contrast {
            self.ink
        } else {
            self.primary_fg
        }
    }

    pub(crate) fn muted_on_fill(&self) -> Hsla {
        readable(
            self.muted_text,
            self.secondary_active,
            self.ink,
            TEXT_CONTRAST,
        )
    }

    // A dimmed field; high contrast keeps full strength and greys the lines and text instead.
    pub(crate) fn disabled<E: Styled>(&self, control: E) -> E {
        self.dimmed(control, FIELD_DISABLED_OPACITY)
    }

    pub(crate) fn disabled_button<E: Styled>(&self, button: E) -> E {
        self.dimmed(button, BUTTON_DISABLED_OPACITY)
    }

    // A group or an option that cannot be used. Dimmed to 45%, or in high contrast left at full
    // strength with its text grey; whatever it draws itself comes from `unavailable_tone`, so
    // the lines and glyphs go grey with the text. Dimming would drop white on black under 4.5:1.
    pub(crate) fn unavailable<E: Styled>(&self, element: E) -> E {
        if self.high_contrast {
            element.text_color(hex(HIGH_CONTRAST_DISABLED))
        } else {
            element.opacity(FIELD_DISABLED_OPACITY)
        }
    }

    // The palette to draw the inside of something unavailable with: unchanged, because the
    // dimming does it all, except in high contrast where every line, glyph and label is grey.
    pub(crate) fn unavailable_tone(&self) -> Calm {
        if !self.high_contrast {
            return *self;
        }
        let grey = hex(HIGH_CONTRAST_DISABLED);
        Calm {
            ink: grey,
            muted_text: grey,
            hairline: grey,
            hairline_strong: grey,
            control_border: grey,
            border_hover: grey,
            primary_bg: grey,
            focus_border: grey,
            ..*self
        }
    }

    fn dimmed<E: Styled>(&self, control: E, opacity: f32) -> E {
        if self.high_contrast {
            control
                .border_color(hex(HIGH_CONTRAST_DISABLED))
                .text_color(hex(HIGH_CONTRAST_DISABLED))
        } else {
            control.opacity(opacity)
        }
    }

    // The panel of a dialog: opaque, lined with a hairline and lifted by a long soft shadow
    // (none in high contrast, where the white line does the work).
    pub(crate) fn shell<E: Styled>(&self, panel: E) -> E {
        self.float(panel, SHELL_RADIUS)
            .px(rem_px(SHELL_PADDING))
            .py(rem_px(SHELL_PADDING))
    }

    // The same panel for a card or a popover: the padding is the caller's.
    pub(crate) fn float<E: Styled>(&self, panel: E, radius: f32) -> E {
        let panel = panel
            .bg(self.dialog_bg)
            .text_color(self.ink)
            .border_1()
            .border_color(self.hairline_strong)
            .rounded(rem_px(radius));
        if self.high_contrast {
            return panel;
        }
        panel.shadow(self.lift())
    }

    // The long soft shadow under a panel; a card that draws a focus ring keeps it and paints
    // the ring over it.
    pub(crate) fn lift(&self) -> Vec<BoxShadow> {
        if self.high_contrast {
            return Vec::new();
        }
        let lift = |color: Hsla, offset: f32, blur: f32, spread: f32| {
            BoxShadow::new(px(0.0), px(offset), color)
                .blur_radius(px(blur))
                .spread_radius(px(spread))
        };
        if self.dark {
            vec![lift(shade(0.0, 0.72), 18.0, 40.0, -12.0)]
        } else {
            vec![
                lift(shade(NEAR_BLACK, 0.14), 18.0, 40.0, -12.0),
                lift(shade(NEAR_BLACK, 0.06), 2.0, 6.0, 0.0),
            ]
        }
    }

    // A strip across the width of a view: a washed fill and one hairline on the edge that
    // faces the content. High contrast has the black of the dialog and a white line.
    pub(crate) fn band<E: Styled>(&self, strip: E, rule: Rule) -> E {
        let strip = strip.text_color(self.ink);
        let strip = if self.high_contrast {
            strip.bg(self.dialog_bg)
        } else {
            strip.bg(self.row_wash)
        };
        let ruled = match rule {
            Rule::Top => strip.border_t_1(),
            Rule::Bottom => strip.border_b_1(),
        };
        ruled.border_color(self.hairline)
    }

    // The size tip beside a dragged border: a small label on the dialog's surface and lift.
    pub(crate) fn tip<E: Styled>(&self, tip: E) -> E {
        tip.px(rem_px(8.0))
            .py(rem_px(3.0))
            .bg(self.dialog_bg)
            .text_color(self.ink)
            .text_xs()
            .whitespace_nowrap()
            .border_1()
            .border_color(self.control_border)
            .rounded(rem_px(4.0))
            .shadow(self.lift())
    }

    // A lift under a light field in place of the darker fill a dark theme gives it.
    pub(crate) fn rest_shadow(&self) -> Vec<BoxShadow> {
        if self.light_shadow {
            let soft = shade(NEAR_BLACK, 0.06);
            vec![BoxShadow::new(px(0.0), px(1.0), soft).blur_radius(px(2.0))]
        } else {
            Vec::new()
        }
    }

    // A text field keeps its focus whatever moved it there, so this is not a keyboard ring and
    // is not counted as one.
    pub(crate) fn field_focus(&self) -> Vec<BoxShadow> {
        self.rings(self.focus_border, self.focus_halo, Ring::Flush)
    }

    pub(crate) fn field_invalid_focus(&self) -> Vec<BoxShadow> {
        self.rings(self.danger_text, self.danger_halo, Ring::Flush)
    }

    // The border a control with a ring of its own keeps: high contrast has a white one and the
    // yellow ring around it.
    pub(crate) fn keyboard_border(&self) -> Hsla {
        if self.high_contrast {
            self.control_border
        } else {
            self.focus_border
        }
    }

    // A control with a 1px border of its own: the ring grows that border to two pixels
    // outward, so nothing around it moves. The fill must be opaque, or the shadow shows
    // through the control.
    pub(crate) fn flush_focus(&self) -> Vec<BoxShadow> {
        counted(self.field_focus())
    }

    // A control that has no border to grow: a 1px gap in the surface it sits on, then the ring.
    pub(crate) fn gap_focus(&self, gap: Hsla) -> Vec<BoxShadow> {
        counted(self.rings(self.focus_border, self.focus_halo, Ring::Gap(gap)))
    }

    // A cell with no room around it, such as a header of a table: the line is drawn inside its
    // edge, so the fill and the bar of a selection stay inside it.
    pub(crate) fn inset_focus(&self) -> Vec<BoxShadow> {
        counted(self.inset_line())
    }

    // The same line, not counted as a ring: for a style gpui applies only while the control has
    // the focus, and for the mark of a row.
    pub(crate) fn inset_line(&self) -> Vec<BoxShadow> {
        #[cfg(test)]
        crate::focus_ring::note_line_given();
        vec![layer(self.focus_border, INSET_RING_REACH).inset()]
    }

    // What dims the window behind the command palette. The theme's own overlay colour is made
    // for a lighter veil: 5% in light themes and 20% in dark ones.
    pub(crate) fn scrim(&self) -> Hsla {
        shade(
            0.0,
            if self.high_contrast {
                HIGH_CONTRAST_SCRIM
            } else {
                SCRIM
            },
        )
    }

    // Shadows paint in list order: the widest first, each next one covering the inside of it.
    fn rings(&self, line: Hsla, halo: Hsla, ring: Ring) -> Vec<BoxShadow> {
        if self.high_contrast {
            return vec![
                layer(line, HIGH_CONTRAST_RING_REACH),
                layer(self.field_bg, GAP_REACH),
            ];
        }
        match ring {
            Ring::Flush => vec![layer(halo, FLUSH_HALO_REACH), layer(line, FLUSH_LINE_REACH)],
            Ring::Gap(gap) => vec![
                layer(halo, GAP_HALO_REACH),
                layer(line, GAP_LINE_REACH),
                layer(gap, GAP_REACH),
            ],
        }
    }
}

enum Ring {
    Flush,
    Gap(Hsla),
}

// Counts the rings a frame asked for, so a test reads what render drew and not what a
// predicate says it should draw.
fn counted(rings: Vec<BoxShadow>) -> Vec<BoxShadow> {
    #[cfg(test)]
    crate::focus_ring::note_ring_drawn();
    rings
}

#[derive(Clone, Copy)]
pub(crate) enum Rule {
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldMode {
    Rest,
    Disabled,
    Focused,
    KeyboardFocused,
    Invalid,
    InvalidFocused,
}

impl FieldMode {
    pub(crate) fn of(focused: bool, invalid: bool) -> FieldMode {
        match (focused, invalid) {
            (false, false) => FieldMode::Rest,
            (true, false) => FieldMode::Focused,
            (false, true) => FieldMode::Invalid,
            (true, true) => FieldMode::InvalidFocused,
        }
    }
}

// What a single-line field or a combobox looks like in each state. Both need an element with
// an id for the hover style, and the fill is opaque so no halo shows through it.
pub(crate) fn field_surface<E: Styled + StatefulInteractiveElement>(
    field: E,
    calm: &Calm,
    mode: FieldMode,
) -> E {
    let field = field.rounded_md().border_1().bg(calm.field_bg);
    match mode {
        FieldMode::Rest => {
            let (border, wash, high_contrast) =
                (calm.border_hover, calm.row_wash, calm.high_contrast);
            field
                .border_color(calm.control_border)
                .shadow(calm.rest_shadow())
                .hover(move |style| {
                    let style = style.border_color(border);
                    if high_contrast { style.bg(wash) } else { style }
                })
        }
        FieldMode::Disabled => calm.disabled(
            field
                .border_color(calm.control_border)
                .shadow(calm.rest_shadow()),
        ),
        FieldMode::Focused => field
            .border_color(calm.focus_border)
            .shadow(calm.field_focus()),
        FieldMode::KeyboardFocused => field
            .border_color(calm.keyboard_border())
            .shadow(calm.flush_focus()),
        FieldMode::Invalid => field.border_color(calm.danger_text),
        FieldMode::InvalidFocused => field
            .border_color(calm.danger_text)
            .shadow(calm.field_invalid_focus()),
    }
}

// A grey of the given level (0 to 1) with an alpha, for the shadows.
fn shade(level: f32, alpha: f32) -> Hsla {
    Rgba {
        r: level,
        g: level,
        b: level,
        a: alpha,
    }
    .into()
}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

fn layer(color: Hsla, reach: f32) -> BoxShadow {
    BoxShadow::new(px(0.0), px(0.0), color).spread_radius(px(reach))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::component::{ActiveTheme, Theme, ThemeColor, ThemeMode};
    use gpui_kit::{Hsla, InteractiveElement, Styled, TestAppContext, div, px, rgb};
    use zenkai_agent::preferences::ThemeChoice;

    use super::{Calm, FieldMode, Rule, field_surface};
    use crate::contrast::{composite, quantised, ratio};

    const EPSILON: f32 = 0.05;

    fn hex_of(color: Hsla) -> u32 {
        let rgb = color.to_rgb();
        let level = |channel: f32| (channel * 255.0).round() as u32;
        (level(rgb.r) << 16) | (level(rgb.g) << 8) | level(rgb.b)
    }

    fn zenkai(mode: ThemeMode) -> Theme {
        let colors: Arc<ThemeColor> = match mode {
            ThemeMode::Dark => ThemeColor::dark(),
            ThemeMode::Light => ThemeColor::light(),
        };
        let mut theme = Theme::from(&*colors);
        theme.mode = mode;
        theme
    }

    fn high_contrast() -> Theme {
        let mut theme = zenkai(ThemeMode::Dark);
        let colors = &mut theme.colors;
        for surface in [
            &mut colors.background,
            &mut colors.popover,
            &mut colors.table_head,
            &mut colors.button_primary_foreground,
        ] {
            *surface = rgb(0x000000).into();
        }
        for ink in [&mut colors.foreground, &mut colors.muted_foreground] {
            *ink = rgb(0xFFFFFF).into();
        }
        colors.ring = rgb(0xFFFF00).into();
        colors.button_primary = rgb(0xFFFF00).into();
        colors.danger = rgb(0xFF6B6B).into();
        theme
    }

    fn tokens_that_differ(tokens: &[(&str, Hsla, u32)]) -> Vec<String> {
        tokens
            .iter()
            .filter(|(_, color, expected)| hex_of(*color) != *expected)
            .map(|(name, color, _)| format!("{name}={:06x}", hex_of(*color)))
            .collect()
    }

    // Only what the README fixes: the focus and danger colours depend on the theme's own ring
    // and red and are held by the contrast tests instead.
    #[test]
    fn the_dark_tokens_are_the_ones_the_readme_lists() {
        let calm = Calm::new(&zenkai(ThemeMode::Dark), false);
        let wrong = tokens_that_differ(&[
            ("dialog_bg", calm.dialog_bg, 0x0A0A0A),
            ("field_bg", calm.field_bg, 0x141414),
            ("muted_text", calm.muted_text, 0xA3A3A3),
            ("control_border", calm.control_border, 0x656565),
            ("border_hover", calm.border_hover, 0x878787),
            ("row_wash", calm.row_wash, 0x181818),
            ("primary_bg", calm.primary_bg, 0xF3F3F3),
            ("primary_hover", calm.primary_hover, 0xDDDDDD),
            ("primary_active", calm.primary_active, 0xCACACA),
            ("primary_fg", calm.primary_fg, 0x0A0A0A),
            ("secondary_active", calm.secondary_active, 0x222222),
        ]);
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn the_light_tokens_are_the_ones_the_readme_lists() {
        let calm = Calm::new(&zenkai(ThemeMode::Light), false);
        let wrong = tokens_that_differ(&[
            ("dialog_bg", calm.dialog_bg, 0xFFFFFF),
            ("field_bg", calm.field_bg, 0xFFFFFF),
            ("muted_text", calm.muted_text, 0x6B6B6B),
            ("control_border", calm.control_border, 0x8C8C8C),
            ("border_hover", calm.border_hover, 0x6C6C6C),
            ("row_wash", calm.row_wash, 0xF5F5F5),
            ("primary_bg", calm.primary_bg, 0x191919),
            ("primary_hover", calm.primary_hover, 0x313131),
            ("primary_active", calm.primary_active, 0x454545),
            ("primary_fg", calm.primary_fg, 0xFFFFFF),
            ("secondary_active", calm.secondary_active, 0xEBEBEB),
        ]);
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn high_contrast_keeps_white_lines_a_grey_wash_and_a_yellow_primary() {
        let calm = Calm::new(&high_contrast(), true);
        let wrong = tokens_that_differ(&[
            ("dialog_bg", calm.dialog_bg, 0x000000),
            ("field_bg", calm.field_bg, 0x000000),
            ("muted_text", calm.muted_text, 0xFFFFFF),
            ("hairline", calm.hairline, 0xFFFFFF),
            ("control_border", calm.control_border, 0xFFFFFF),
            ("border_hover", calm.border_hover, 0xFFFFFF),
            ("row_wash", calm.row_wash, 0x333333),
            ("focus_border", calm.focus_border, 0xFFFF00),
            ("primary_bg", calm.primary_bg, 0xFFFF00),
            ("primary_hover", calm.primary_hover, 0x333333),
            ("primary_active", calm.primary_active, 0xFFFFFF),
            ("primary_fg", calm.primary_fg, 0x000000),
        ]);
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    // The focus line is a neutral one well above the resting border, read at 7:1 on every
    // surface it sits on.
    #[test]
    fn the_focus_of_the_default_themes_is_well_above_the_resting_and_the_hover_border() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let calm = Calm::new(&zenkai(mode), false);
            for surface in [calm.dialog_bg, calm.field_bg, calm.row_wash] {
                let focus = ratio(calm.focus_border, surface);
                assert!(focus >= 7.0 - EPSILON, "{mode:?} focus {focus:.2}");
                let hover = ratio(calm.border_hover, surface);
                assert!(
                    focus >= hover + 1.0,
                    "{mode:?} focus {focus:.2} hover {hover:.2}"
                );
            }
        }
    }

    fn chroma(color: Hsla) -> f32 {
        let rgb = color.to_rgb();
        rgb.r.max(rgb.g).max(rgb.b) - rgb.r.min(rgb.g).min(rgb.b)
    }

    // A dialog draws no coloured border: the ring of a palette theme (Ayu's gold) never reaches
    // the focus line, which stays the neutral one and reads as well as on the default themes.
    #[test]
    fn a_saturated_ring_does_not_tint_the_focus_line_and_it_still_reads() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let mut theme = zenkai(mode);
            let neutral = Calm::new(&theme, false).focus_border;
            theme.colors.ring = rgb(0xFFB454).into();
            let calm = Calm::new(&theme, false);
            assert_eq!(calm.focus_border, neutral, "{mode:?}");
            assert!(chroma(calm.focus_border) < 0.05, "{mode:?}");
            for surface in [calm.dialog_bg, calm.field_bg] {
                let focus = ratio(quantised(calm.focus_border), surface);
                assert!(focus >= 7.0 - EPSILON, "{mode:?} focus {focus:.2}");
            }
        }
    }

    #[test]
    fn the_light_field_has_a_soft_lift_and_the_others_none() {
        assert_eq!(
            Calm::new(&zenkai(ThemeMode::Light), false)
                .rest_shadow()
                .len(),
            1
        );
        assert!(
            Calm::new(&zenkai(ThemeMode::Dark), false)
                .rest_shadow()
                .is_empty()
        );
        assert!(Calm::new(&high_contrast(), true).rest_shadow().is_empty());
    }

    fn spreads(shadows: &[gpui_kit::BoxShadow]) -> Vec<gpui_kit::Pixels> {
        shadows.iter().map(|layer| layer.spread_radius).collect()
    }

    #[test]
    fn a_flush_focus_is_a_one_pixel_line_under_a_three_pixel_halo() {
        let calm = Calm::new(&zenkai(ThemeMode::Dark), false);
        let layers = calm.flush_focus();
        assert_eq!(spreads(&layers), [px(4.0), px(1.0)]);
        assert_eq!(layers[0].color, calm.focus_halo);
        assert_eq!(layers[1].color, calm.focus_border);
        assert!(layers.iter().all(|layer| !layer.inset));
        let invalid = calm.field_invalid_focus();
        assert_eq!(invalid[0].color, calm.danger_halo);
        assert_eq!(invalid[1].color, calm.danger_text);
    }

    #[test]
    fn a_gap_focus_is_a_gap_a_two_pixel_ring_and_a_two_pixel_halo() {
        let calm = Calm::new(&zenkai(ThemeMode::Light), false);
        let layers = calm.gap_focus(calm.row_wash);
        assert_eq!(spreads(&layers), [px(5.0), px(3.0), px(1.0)]);
        assert_eq!(layers[0].color, calm.focus_halo);
        assert_eq!(layers[1].color, calm.focus_border);
        assert_eq!(layers[2].color, calm.row_wash);
        assert!(layers.iter().all(|layer| !layer.inset));
    }

    #[test]
    fn high_contrast_focus_is_a_black_gap_and_a_two_pixel_yellow_ring_for_both_kinds() {
        let theme = high_contrast();
        let calm = Calm::new(&theme, true);
        for layers in [calm.flush_focus(), calm.gap_focus(calm.row_wash)] {
            assert_eq!(spreads(&layers), [px(3.0), px(1.0)]);
            assert_eq!(hex_of(layers[0].color), 0xFFFF00);
            assert_eq!(hex_of(layers[1].color), 0x000000);
            assert!(layers.iter().all(|layer| !layer.inset));
        }
    }

    fn surface(calm: &Calm, mode: FieldMode) -> (Option<Hsla>, Vec<gpui_kit::BoxShadow>) {
        let mut field = field_surface(div().id("field"), calm, mode);
        let style = field.style();
        (
            style.border_color,
            style.box_shadow.clone().unwrap_or_default(),
        )
    }

    #[test]
    fn a_field_has_a_neutral_border_at_rest_and_a_halo_around_a_coloured_one_in_focus() {
        let calm = Calm::new(&zenkai(ThemeMode::Dark), false);
        let (border, shadows) = surface(&calm, FieldMode::Rest);
        assert_eq!(border, Some(calm.control_border));
        assert!(shadows.is_empty());
        let (border, shadows) = surface(&calm, FieldMode::Focused);
        assert_eq!(border, Some(calm.focus_border));
        assert_eq!(spreads(&shadows), [px(4.0), px(1.0)]);
        let (border, shadows) = surface(&calm, FieldMode::Invalid);
        assert_eq!(border, Some(calm.danger_text));
        assert!(shadows.is_empty());
        let (border, shadows) = surface(&calm, FieldMode::InvalidFocused);
        assert_eq!(border, Some(calm.danger_text));
        assert_eq!(shadows[1].color, calm.danger_text);
    }

    #[test]
    fn a_disabled_field_is_dimmed_with_no_ring_and_high_contrast_greys_it() {
        let calm = Calm::new(&zenkai(ThemeMode::Dark), false);
        let mut field = field_surface(div().id("field"), &calm, FieldMode::Disabled);
        assert_eq!(field.style().opacity, Some(0.45));
        assert!(
            field
                .style()
                .box_shadow
                .clone()
                .unwrap_or_default()
                .is_empty()
        );
        let calm = Calm::new(&high_contrast(), true);
        let mut field = field_surface(div().id("field"), &calm, FieldMode::Disabled);
        assert_eq!(field.style().border_color.map(hex_of), Some(0xA0A0A0));
        assert_eq!(field.style().opacity, None);
    }

    #[test]
    fn an_unavailable_group_is_dimmed_and_keeps_its_palette_outside_high_contrast() {
        let calm = Calm::new(&zenkai(ThemeMode::Dark), false);
        let mut group = calm.unavailable(div());
        assert_eq!(group.style().opacity, Some(0.45));
        let tone = calm.unavailable_tone();
        assert_eq!(tone.ink, calm.ink);
        assert_eq!(tone.control_border, calm.control_border);
        assert_eq!(tone.primary_bg, calm.primary_bg);
    }

    #[test]
    fn in_high_contrast_an_unavailable_group_stays_at_full_strength_and_every_line_and_text_is_grey()
     {
        let calm = Calm::new(&high_contrast(), true);
        let mut group = calm.unavailable(div());
        assert_eq!(group.style().opacity, None);
        assert_eq!(group.style().text.color.map(hex_of), Some(0xA0A0A0));
        let tone = calm.unavailable_tone();
        let wrong = tokens_that_differ(&[
            ("ink", tone.ink, 0xA0A0A0),
            ("muted_text", tone.muted_text, 0xA0A0A0),
            ("hairline", tone.hairline, 0xA0A0A0),
            ("hairline_strong", tone.hairline_strong, 0xA0A0A0),
            ("control_border", tone.control_border, 0xA0A0A0),
            ("border_hover", tone.border_hover, 0xA0A0A0),
            ("primary_bg", tone.primary_bg, 0xA0A0A0),
            ("focus_border", tone.focus_border, 0xA0A0A0),
            ("dialog_bg", tone.dialog_bg, 0x000000),
            ("field_bg", tone.field_bg, 0x000000),
        ]);
        assert!(wrong.is_empty(), "{wrong:?}");
        for text in [tone.ink, tone.muted_text, tone.control_border] {
            let reading = ratio(quantised(text), tone.dialog_bg);
            assert!(reading >= 4.5, "{reading:.2}");
        }
    }

    #[test]
    fn a_keyboard_focused_combo_is_ringed_and_counted_but_a_mouse_focused_field_is_not() {
        let calm = Calm::new(&zenkai(ThemeMode::Light), false);
        crate::focus_ring::take_rings_drawn();
        surface(&calm, FieldMode::Focused);
        assert_eq!(crate::focus_ring::take_rings_drawn(), 0);
        let (_, shadows) = surface(&calm, FieldMode::KeyboardFocused);
        assert_eq!(spreads(&shadows), [px(4.0), px(1.0)]);
        assert_eq!(crate::focus_ring::take_rings_drawn(), 1);
    }

    #[test]
    fn the_flush_and_the_gap_rings_both_count_as_drawn_so_the_keyboard_only_tests_see_them() {
        let calm = Calm::new(&zenkai(ThemeMode::Dark), false);
        crate::focus_ring::take_rings_drawn();
        calm.flush_focus();
        calm.gap_focus(calm.row_wash);
        assert_eq!(crate::focus_ring::take_rings_drawn(), 2);
    }

    #[test]
    fn high_contrast_keeps_a_yellow_border_on_a_focused_text_field_and_white_on_a_combo() {
        let calm = Calm::new(&high_contrast(), true);
        assert_eq!(
            surface(&calm, FieldMode::Focused).0.map(hex_of),
            Some(0xFFFF00)
        );
        assert_eq!(
            surface(&calm, FieldMode::KeyboardFocused).0.map(hex_of),
            Some(0xFFFFFF)
        );
        assert_eq!(
            surface(&calm, FieldMode::Rest).0.map(hex_of),
            Some(0xFFFFFF)
        );
    }

    #[gpui_kit::test]
    fn every_theme_keeps_its_lines_and_text_readable_on_the_surfaces_they_sit_on(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            for choice in ThemeChoice::ALL {
                crate::theme::show(choice, cx);
                let calm = Calm::of(cx);
                let page = ratio(quantised(calm.muted_text), cx.theme().background);
                assert!(
                    page >= 4.5 - EPSILON,
                    "{choice:?} muted text on the page {page:.2}"
                );
                let surfaces = [calm.dialog_bg, calm.field_bg, calm.row_wash];
                for surface in surfaces {
                    let text = ratio(quantised(calm.muted_text), surface);
                    assert!(text >= 4.5 - EPSILON, "{choice:?} muted text {text:.2}");
                    let error = ratio(quantised(calm.danger_text), surface);
                    assert!(error >= 4.5 - EPSILON, "{choice:?} error {error:.2}");
                    let line = ratio(quantised(calm.control_border), surface);
                    assert!(line >= 3.0 - EPSILON, "{choice:?} control border {line:.2}");
                    let hover = ratio(quantised(calm.border_hover), surface);
                    assert!(hover >= 3.0 - EPSILON, "{choice:?} hover border {hover:.2}");
                    assert!(
                        hover >= line - EPSILON,
                        "{choice:?} hover {hover:.2} line {line:.2}"
                    );
                    if !calm.high_contrast {
                        assert!(hover > line, "{choice:?} hover {hover:.2} line {line:.2}");
                    }
                    let ring = ratio(quantised(calm.focus_border), surface);
                    let floor = if calm.high_contrast {
                        3.0
                    } else {
                        7.0_f32.min(ratio(quantised(calm.ink), surface))
                    };
                    assert!(ring >= floor - EPSILON, "{choice:?} focus {ring:.2}");
                    if !calm.high_contrast {
                        assert!(
                            ring >= hover - EPSILON,
                            "{choice:?} focus {ring:.2} hover {hover:.2}"
                        );
                        assert!(
                            chroma(calm.focus_border) < 0.25,
                            "{choice:?} focus is tinted"
                        );
                    }
                    let halo = composite(calm.focus_halo, surface);
                    let edge = ratio(quantised(calm.focus_border), halo);
                    assert!(
                        edge >= 3.0 - EPSILON,
                        "{choice:?} focus on its halo {edge:.2}"
                    );
                }
                for (fill, label, name) in [
                    (calm.primary_bg, calm.primary_fg, "primary"),
                    (
                        calm.primary_hover,
                        calm.primary_hover_label(),
                        "primary hover",
                    ),
                    (calm.primary_active, calm.primary_fg, "primary active"),
                ] {
                    let reading = ratio(quantised(label), quantised(fill));
                    assert!(reading >= 4.5 - EPSILON, "{choice:?} {name} {reading:.2}");
                }
            }
        });
    }

    #[gpui_kit::test]
    fn the_label_and_the_ring_of_the_command_field_read_in_every_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            for choice in ThemeChoice::ALL {
                crate::theme::show(choice, cx);
                let calm = Calm::of(cx);
                let (sheet, bar) = (cx.theme().background, cx.theme().title_bar);
                let text = ratio(quantised(calm.title_field_text), sheet);
                assert!(text >= 4.5 - EPSILON, "{choice:?} label {text:.2}");
                for surface in [sheet, bar] {
                    let ring = ratio(quantised(calm.focus_border), surface);
                    assert!(ring >= 3.0 - EPSILON, "{choice:?} ring {ring:.2}");
                }
            }
        });
    }

    #[test]
    fn the_window_dims_to_40_percent_behind_the_palette_and_60_in_high_contrast() {
        let dark = Calm::new(&zenkai(ThemeMode::Dark), false).scrim();
        let light = Calm::new(&zenkai(ThemeMode::Light), false).scrim();
        let high = Calm::new(&high_contrast(), true).scrim();
        assert_eq!([dark.l, light.l, high.l], [0.0; 3]);
        assert_eq!([dark.a, light.a, high.a], [0.4, 0.4, 0.6]);
    }

    #[gpui_kit::test]
    fn error_and_muted_text_read_on_the_selected_fill_in_every_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            for choice in ThemeChoice::ALL {
                crate::theme::show(choice, cx);
                let calm = Calm::of(cx);
                for (surface, name) in [
                    (cx.theme().status_bar, "status bar"),
                    (calm.secondary_active, "selected fill"),
                ] {
                    let error = ratio(quantised(calm.danger_text), surface);
                    assert!(
                        error >= 4.5 - EPSILON,
                        "{choice:?} error on the {name} {error:.2}"
                    );
                }
                let muted = ratio(quantised(calm.muted_on_fill()), calm.secondary_active);
                assert!(
                    muted >= 4.5 - EPSILON,
                    "{choice:?} muted on fill {muted:.2}"
                );
            }
        });
    }

    #[gpui_kit::test]
    fn the_focus_line_reads_on_the_settings_page_card_and_on_its_halo_in_every_theme(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            for choice in ThemeChoice::ALL {
                crate::theme::show(choice, cx);
                let calm = Calm::of(cx);
                let page = cx.theme().title_bar;
                let ring = ratio(quantised(calm.focus_border), page);
                let floor = if calm.high_contrast {
                    3.0
                } else {
                    7.0_f32.min(ratio(quantised(calm.ink), page))
                };
                assert!(
                    ring >= floor - EPSILON,
                    "{choice:?} focus on the card {ring:.2}"
                );
                let edge = ratio(
                    quantised(calm.focus_border),
                    composite(calm.focus_halo, page),
                );
                assert!(
                    edge >= 3.0 - EPSILON,
                    "{choice:?} focus on its halo {edge:.2}"
                );
            }
        });
    }

    #[test]
    fn a_band_is_a_washed_strip_with_one_hairline_on_the_edge_it_is_given() {
        let calm = Calm::new(&zenkai(ThemeMode::Dark), false);
        let mut below = calm.band(div(), Rule::Bottom);
        assert_eq!(below.style().background, Some(calm.row_wash.into()));
        assert_eq!(below.style().border_widths.bottom, Some(px(1.0).into()));
        assert_eq!(below.style().border_widths.top, None);
        assert_eq!(below.style().border_color, Some(calm.hairline));
        let mut above = calm.band(div(), Rule::Top);
        assert_eq!(above.style().border_widths.top, Some(px(1.0).into()));
        assert_eq!(above.style().border_widths.bottom, None);
    }

    #[test]
    fn in_high_contrast_a_band_is_the_black_of_the_dialog_with_a_white_line() {
        let calm = Calm::new(&high_contrast(), true);
        let mut strip = calm.band(div(), Rule::Bottom);
        assert_eq!(strip.style().background, Some(calm.dialog_bg.into()));
        assert_eq!(strip.style().border_color.map(hex_of), Some(0xFFFFFF));
    }

    #[test]
    fn a_float_is_the_dialog_panel_without_padding_and_with_the_radius_it_is_given() {
        let calm = Calm::new(&zenkai(ThemeMode::Light), false);
        let mut card = calm.float(div(), 8.0);
        assert_eq!(card.style().background, Some(calm.dialog_bg.into()));
        assert_eq!(card.style().border_color, Some(calm.hairline_strong));
        assert_eq!(card.style().padding.left, None);
        assert_eq!(card.style().box_shadow.as_ref().map(Vec::len), Some(2));
        let calm = Calm::new(&high_contrast(), true);
        let mut card = calm.float(div(), 8.0);
        assert!(card.style().box_shadow.is_none());
    }
}
