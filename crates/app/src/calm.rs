// The calm dialog style (docs/design/calm-style): every colour a dialog primitive draws,
// derived from the theme so each palette gets it, and the focus shadows built from them.

use gpui_kit::component::Theme;
use gpui_kit::{App, BoxShadow, Hsla, Rgba, StatefulInteractiveElement, Styled, px, rgb};
use zenkai_grid::HighContrast;

use crate::contrast::{mix, readable};
use crate::focus_ring::flush_ring;
use crate::interface_scale::rem_px;

const TEXT_CONTRAST: f32 = 4.5;
const MUTED_ON_WASH_CONTRAST: f32 = 4.85;
const LINE_CONTRAST: f32 = 3.0;
const FOCUS_DESATURATION: f32 = 0.40;
const FLUSH_HALO_REACH: f32 = 4.0;
const FLUSH_LINE_REACH: f32 = 1.0;
const GAP_HALO_REACH: f32 = 5.0;
const GAP_LINE_REACH: f32 = 3.0;
const GAP_REACH: f32 = 1.0;
const HIGH_CONTRAST_RING_REACH: f32 = 3.0;
const DISABLED_OPACITY: f32 = 0.45;
const SHELL_PADDING: f32 = 20.0;
const SHELL_RADIUS: f32 = 10.0;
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
    dark: bool,
    light_shadow: bool,
}

pub(crate) fn high_contrast(cx: &App) -> bool {
    cx.try_global::<HighContrast>().is_some_and(|high| high.0)
}

impl Calm {
    pub(crate) fn of(theme: &Theme, cx: &App) -> Calm {
        Calm::new(theme, high_contrast(cx))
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
        let focus_border = if high_contrast {
            theme.ring
        } else {
            soft_focus(theme, wash)
        };
        let field_bg = if dark && !high_contrast {
            mix(popover, ink, 0.04)
        } else {
            popover
        };
        let control_border = if high_contrast {
            ink
        } else {
            let on_field = readable(from_popover(0.38, 0.47), field_bg, ink, LINE_CONTRAST);
            let on_dialog = readable(on_field, popover, ink, LINE_CONTRAST);
            readable(on_dialog, wash, ink, LINE_CONTRAST)
        };
        let danger_text = readable(theme.danger, popover, ink, TEXT_CONTRAST);
        let muted_text = if high_contrast {
            ink
        } else {
            let on_wash = readable(theme.muted_foreground, wash, ink, MUTED_ON_WASH_CONTRAST);
            readable(on_wash, popover, ink, TEXT_CONTRAST)
        };
        let (primary_bg, primary_hover, primary_active, primary_fg) = if high_contrast {
            (
                theme.button_primary,
                hex(0x33_33_33),
                hex(0xFF_FF_FF),
                theme.button_primary_foreground,
            )
        } else {
            (
                from_ink(0.03, 0.06),
                from_ink(0.12, 0.16),
                from_ink(0.20, 0.24),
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
            border_hover: if high_contrast {
                ink
            } else {
                from_popover(0.52, 0.60)
            },
            row_wash: wash,
            focus_border,
            focus_halo: focus_border.opacity(if dark { 0.22 } else { 0.16 }),
            secondary_active: if high_contrast {
                wash
            } else {
                from_popover(0.10, 0.08)
            },
            primary_bg,
            primary_hover,
            primary_active,
            primary_fg,
            danger_text,
            danger_halo: danger_text.opacity(if dark { 0.20 } else { 0.14 }),
            dark,
            light_shadow: !dark && !high_contrast,
        }
    }

    // A dimmed control; high contrast keeps full strength and greys the lines and text instead.
    pub(crate) fn disabled<E: Styled>(&self, control: E) -> E {
        if self.high_contrast {
            control
                .border_color(hex(0xA0_A0_A0))
                .text_color(hex(0xA0_A0_A0))
        } else {
            control.opacity(DISABLED_OPACITY)
        }
    }

    // The panel of a dialog: opaque, lined with a hairline and lifted by a long soft shadow
    // (none in high contrast, where the white line does the work).
    pub(crate) fn shell<E: Styled>(&self, panel: E) -> E {
        let panel = panel
            .px(rem_px(SHELL_PADDING))
            .py(rem_px(SHELL_PADDING))
            .bg(self.dialog_bg)
            .text_color(self.ink)
            .border_1()
            .border_color(self.hairline_strong)
            .rounded(rem_px(SHELL_RADIUS));
        if self.high_contrast {
            return panel;
        }
        let lift = |color: Hsla, offset: f32, blur: f32, spread: f32| {
            BoxShadow::new(px(0.0), px(offset), color)
                .blur_radius(px(blur))
                .spread_radius(px(spread))
        };
        panel.shadow(if self.dark {
            vec![lift(shade(0.0, 0.72), 18.0, 40.0, -12.0)]
        } else {
            vec![
                lift(shade(NEAR_BLACK, 0.14), 18.0, 40.0, -12.0),
                lift(shade(NEAR_BLACK, 0.06), 2.0, 6.0, 0.0),
            ]
        })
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

    // A control with a 1px border of its own: the ring grows that border to two pixels
    // outward, so nothing around it moves. The fill must be opaque, or the shadow shows
    // through the control.
    pub(crate) fn flush_focus(&self) -> Vec<BoxShadow> {
        self.rings(self.focus_border, self.focus_halo, Ring::Flush)
    }

    pub(crate) fn flush_invalid(&self) -> Vec<BoxShadow> {
        self.rings(self.danger_text, self.danger_halo, Ring::Flush)
    }

    // A control that has no border to grow: a 1px gap in the surface it sits on, then the ring.
    pub(crate) fn gap_focus(&self, gap: Hsla) -> Vec<BoxShadow> {
        self.rings(self.focus_border, self.focus_halo, Ring::Gap(gap))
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldMode {
    Rest,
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
        FieldMode::Focused => field
            .border_color(calm.focus_border)
            .shadow(calm.flush_focus()),
        FieldMode::KeyboardFocused => field
            .border_color(if calm.high_contrast {
                calm.control_border
            } else {
                calm.focus_border
            })
            .shadow(flush_ring(calm)),
        FieldMode::Invalid => field.border_color(calm.danger_text),
        FieldMode::InvalidFocused => field
            .border_color(calm.danger_text)
            .shadow(calm.flush_invalid()),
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

// The theme's ring colour, softened toward the muted ink and then pulled back wherever it
// stops reading at 3:1 on the surfaces a focused control can sit on.
fn soft_focus(theme: &Theme, wash: Hsla) -> Hsla {
    let softened = mix(theme.ring, theme.muted_foreground, FOCUS_DESATURATION);
    let on_dialog = readable(softened, theme.popover, theme.foreground, LINE_CONTRAST);
    let on_sheet = readable(on_dialog, theme.background, theme.foreground, LINE_CONTRAST);
    readable(on_sheet, wash, theme.foreground, LINE_CONTRAST)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::component::{ActiveTheme, Theme, ThemeColor, ThemeMode};
    use gpui_kit::{Hsla, InteractiveElement, Styled, TestAppContext, div, px, rgb};
    use zenkai_agent::preferences::ThemeChoice;

    use super::{Calm, FieldMode, field_surface};
    use crate::contrast::{quantised, ratio};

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

    // The default ring is neutral grey, so the focus colour is a grey that reads at 3:1 and the
    // halo around it carries the rest of the signal.
    #[test]
    fn the_dark_tokens_are_the_ones_derived_from_the_default_theme() {
        let calm = Calm::new(&zenkai(ThemeMode::Dark), false);
        let tokens = [
            (calm.dialog_bg, 0x0A0A0A),
            (calm.field_bg, 0x141414),
            (calm.muted_text, 0xA3A3A3),
            (calm.control_border, 0x656565),
            (calm.border_hover, 0x878787),
            (calm.row_wash, 0x181818),
            (calm.focus_border, 0x868686),
            (calm.primary_bg, 0xF3F3F3),
            (calm.primary_hover, 0xDDDDDD),
            (calm.primary_active, 0xCACACA),
            (calm.primary_fg, 0x0A0A0A),
            (calm.secondary_active, 0x222222),
            (calm.danger_text, 0xF87171),
        ];
        let wrong: Vec<String> = tokens
            .iter()
            .enumerate()
            .filter(|(_, (color, expected))| hex_of(*color) != *expected)
            .map(|(at, (color, _))| format!("#{at}={:06x}", hex_of(*color)))
            .collect();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn the_light_tokens_are_the_ones_derived_from_the_default_theme() {
        let calm = Calm::new(&zenkai(ThemeMode::Light), false);
        let tokens = [
            (calm.dialog_bg, 0xFFFFFF),
            (calm.field_bg, 0xFFFFFF),
            (calm.muted_text, 0x6B6B6B),
            (calm.control_border, 0x8C8C8C),
            (calm.border_hover, 0x6C6C6C),
            (calm.row_wash, 0xF5F5F5),
            (calm.focus_border, 0x8D8D8D),
            (calm.primary_bg, 0x191919),
            (calm.primary_hover, 0x313131),
            (calm.primary_active, 0x454545),
            (calm.primary_fg, 0xFFFFFF),
            (calm.secondary_active, 0xEBEBEB),
            (calm.danger_text, 0xD63E3E),
        ];
        let wrong: Vec<String> = tokens
            .iter()
            .enumerate()
            .filter(|(_, (color, expected))| hex_of(*color) != *expected)
            .map(|(at, (color, _))| format!("#{at}={:06x}", hex_of(*color)))
            .collect();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn high_contrast_keeps_white_lines_a_grey_wash_and_a_yellow_primary() {
        let calm = Calm::new(&high_contrast(), true);
        let tokens = [
            (calm.dialog_bg, 0x000000),
            (calm.field_bg, 0x000000),
            (calm.muted_text, 0xFFFFFF),
            (calm.hairline, 0xFFFFFF),
            (calm.control_border, 0xFFFFFF),
            (calm.border_hover, 0xFFFFFF),
            (calm.row_wash, 0x333333),
            (calm.focus_border, 0xFFFF00),
            (calm.primary_bg, 0xFFFF00),
            (calm.primary_hover, 0x333333),
            (calm.primary_active, 0xFFFFFF),
            (calm.primary_fg, 0x000000),
        ];
        let wrong: Vec<String> = tokens
            .iter()
            .enumerate()
            .filter(|(_, (color, expected))| hex_of(*color) != *expected)
            .map(|(at, (color, _))| format!("#{at}={:06x}", hex_of(*color)))
            .collect();
        assert!(wrong.is_empty(), "{wrong:?}");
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
        let invalid = calm.flush_invalid();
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
                let calm = Calm::of(cx.theme(), cx);
                let surfaces = [calm.dialog_bg, calm.field_bg, calm.row_wash];
                for surface in surfaces {
                    let text = ratio(quantised(calm.muted_text), surface);
                    assert!(text >= 4.5 - 0.05, "{choice:?} muted text {text:.2}");
                    let ring = ratio(quantised(calm.focus_border), surface);
                    assert!(ring >= 3.0 - 0.05, "{choice:?} focus {ring:.2}");
                }
                for surface in surfaces {
                    let line = ratio(quantised(calm.control_border), surface);
                    assert!(line >= 3.0 - 0.05, "{choice:?} control border {line:.2}");
                }
                let error = ratio(quantised(calm.danger_text), calm.dialog_bg);
                assert!(error >= 4.5 - 0.05, "{choice:?} error {error:.2}");
                let label = ratio(quantised(calm.primary_fg), calm.primary_bg);
                assert!(label >= 4.5 - 0.05, "{choice:?} primary label {label:.2}");
            }
        });
    }
}
