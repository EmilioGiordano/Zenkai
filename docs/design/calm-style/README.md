# Calm dialog style (issue #473)

Visual restyle of Zenkai's dialog primitives toward a calmer, Notion-style aesthetic. Excel's layouts, control names, shortcuts, tab order and keyboard-only focus-ring behavior (`InputMode`) stay unchanged. No new controls or behaviors are introduced.

## Files

| File | Contents |
| --- | --- |
| `README.md` | Rules per primitive, exact theme tokens and hex values for Dark, Light and High Contrast, sizes in px, GPUI `BoxShadow` layer order and WCAG contrast audit |
| `Compare.html` | Dark theme, Spanish strings, side-by-side Before vs After: Text to Columns Step 2 (delimited, `Otro:` text field focused by keyboard, `Coma` checked, `Calificador de texto` combobox), Series (`Lineal` radio checked and focused by keyboard, `Columnas` checked, `Disponible con el tipo Cronológica.` at full opacity outside the dimmed group), and primitive state strip |
| `AfterLight.html` | Same After boards and primitive state strip in Light theme |
| `AfterHighContrast.html` | Same After boards and primitive state strip in High Contrast theme |

## Design intent

Today's dialogs read as busy because five elements compete at once: heavy `muted_foreground` borders on every resting field, saturated electric-blue borders on focused fields and focus rings, saturated blue checkboxes/radios and primary buttons, full-brightness secondary examples in Series, and nested bordered group boxes.

The calm style reduces visual noise while keeping control boundaries and keyboard navigation unmistakable:

1. **Calm WCAG-compliant control borders at rest** (`control_border`, ~3.16–3.40:1 neutral gray) on interactive inputs, comboboxes, secondary buttons, and unchecked radios/checkboxes, paired with a subtle surface lift in Dark (`#141414`) or soft elevation shadow in Light (`0 1px 2px rgba(10, 10, 10, 0.06)`). Faint hairlines (`hairline`) are reserved strictly for non-interactive section dividers and table rules.
2. **Softened 2 px focus geometry + low-alpha outer halo** instead of a harsh saturated wireframe box. Every focused control adds a non-color thickness or concentric-ring change in `focus_border` (>= `7.04:1` Dark, >= `7.06:1` Light with the default grey ring, >= `7:1` on a palette theme too, or the theme ink where the ink itself is under `7:1`, since its ring colour never reaches the line, `19.56:1` High Contrast) using outer-only GPUI shadows over solid control fills.
3. **Neutral ink for primary buttons and checked controls** (`#f3f3f3` Dark, `#191919` Light; `#ffff00` in High Contrast), so color appears only on the single focused control or an error.
4. **Borderless sections with generous spacing** and subtle `1 px` hairline dividers in Dark and Light (High Contrast keeps crisp `1 px` white group boxes). Explanatory hints next to disabled groups sit outside the dimmed container at full opacity.
5. **Muted secondary text** for lead instructions, section titles, option descriptions, explanatory hints and Series examples, guarded at >= 4.5:1 on both `dialog_bg` and `row_wash`.
6. **Mouse clicks still show no focus ring** (`InputMode::Pointer` in `focus_ring.rs` stays unchanged).

## Palette and derived tokens

All colors are derived from existing `Theme` tokens (`crates/app/src/theme.rs`, `theme_palettes.rs`) so all 15 built-in palettes work without hardcoding hex values. High Contrast (`cx.global::<HighContrast>().0`) bypasses translucent tints, uses `#333333` fills for hover (never yellow borders), and keeps `#ffff00` focus rings solid.

`mix(a, b, t)` denotes linear sRGB channel interpolation `a * (1 - t) + b * t` quantized to 8-bit levels (`contrast::quantised`). Composite hexes in parentheses show the resulting opaque color over `theme.popover`.

| Token | Derivation from `Theme` | Dark (`#0a0a0a`) | Light (`#ffffff`) | High Contrast (`#000000`) |
| --- | --- | --- | --- | --- |
| `dialog_bg` | `theme.popover` | `#0a0a0a` | `#ffffff` | `#000000` |
| `field_bg` | Dark: `mix(popover, foreground, 0.04)`; Light/HC: `popover` | `#141414` | `#ffffff` | `#000000` |
| `table_head_bg` | `theme.table_head` | `#171717` | `#f4f4f5` | `#000000` |
| `ink` | `theme.foreground` | `#fafafa` | `#0a0a0a` | `#ffffff` |
| `muted_text` | `readable(muted_foreground, row_wash_comp, foreground, 4.85)` (also >= 4.5 on `popover`); HC: `foreground` | `#a3a3a3` | `#6b6b6b` | `#ffffff` |
| `hairline` | `foreground.opacity(0.10)` (HC: `foreground`) — section dividers, footer top rule, preview/table grid | `#fafafa1a` (`#222222`) | `#0a0a0a1a` (`#e6e6e6`) | `#ffffff` |
| `hairline_strong` | Dark: `fg.opacity(0.18)`; Light: `fg.opacity(0.22)`; HC: `fg` — dialog shell & popup list frame only | `#fafafa2e` (`#353535`) | `#0a0a0a38` (`#c9c9c9`) | `#ffffff` |
| `control_border` | Dark: `mix(popover, fg, 0.38)`; Light: `mix(popover, fg, 0.47)`; HC: `fg` — resting inputs, combos, secondary buttons, unchecked radios/checks | `#656565` | `#8c8c8c` | `#ffffff` |
| `border_hover` | Dark: `mix(popover, fg, 0.52)`; Light: `mix(popover, fg, 0.60)`, each pulled toward `fg` until it reads >= 3:1 on `field_bg`, `dialog_bg` and `row_wash_comp` and sits 0.5 above `control_border` on each; HC: `fg` (border stays white; hover uses `#333333` fill) | `#878787` | `#6c6c6c` | `#ffffff` |
| `row_wash_comp` | Dark: `mix(popover, fg, 0.06)`; Light: `mix(popover, fg, 0.04)`; HC: `#333333` (opaque fill for hover & focus-row pill/gap) | `#181818` | `#f5f5f5` | `#333333` |
| `focus_border` | `calm_focus(theme)` (see below); HC: `theme.ring` | `#a3a3a3` (every palette theme gets its own neutral) | `#535353` (every palette theme gets its own neutral) | `#ffff00` |
| `focus_halo` | Dark: `focus_border.opacity(0.22)`; Light: `focus_border.opacity(0.16)`; HC: none | `rgba(163,163,163,0.22)` (`#2c2c2c` on `dialog_bg`) | `rgba(83,83,83,0.16)` (`#e3e3e3` on `dialog_bg`) | none |
| `primary_bg` | Dark: `mix(fg, pop, 0.03)`; Light: `mix(fg, pop, 0.06)`; HC: `button_primary` | `#f3f3f3` | `#191919` | `#ffff00` |
| `primary_hover` | Dark: `mix(fg, pop, 0.12)`; Light: `mix(fg, pop, 0.16)`, pulled toward `fg` until `primary_fg` reads >= 4.5:1 on it; HC: `#333333` (yellow border kept, `#ffffff` text) | `#dddddd` | `#313131` | `#333333` |
| `primary_active` | Dark: `mix(fg, pop, 0.20)`; Light: `mix(fg, pop, 0.24)`; same guard against `primary_fg`; HC: `#ffffff` (with `#000000` text) | `#cacaca` | `#454545` | `#ffffff` |
| `primary_fg` | Dark/Light: `theme.popover`; HC: `button_primary_foreground` (`#ffffff` on `primary_hover`) | `#0a0a0a` | `#ffffff` | `#000000` |
| `danger_text` | `readable(theme.danger, popover, foreground, 4.5)`, then again on `field_bg` and `row_wash_comp` | `#f87171` | `#b91c1c` | `#ff6b6b` |
| `danger_halo` | Dark: `danger_text.opacity(0.20)`; Light: `danger_text.opacity(0.14)`; HC: none | `rgba(248,113,113,0.20)` (`#3a1f1f`) | `rgba(185,28,28,0.14)` (`#f5dfdf`) | none |
| `disabled_fg` | Dark/Light: `opacity: 0.45` on disabled controls only; HC: `#a0a0a0` at `1.0` | 45% opacity | 45% opacity | `#a0a0a0` |
| `field_shadow` | Dark/HC: none; Light: `0 1px 2px rgba(10, 10, 10, 0.06)` (outer only) | none | `0 1px 2px #0a0a0a0f` | none |

### `calm_focus(theme)` formula

```text
if high_contrast:
    return theme.ring                                       // #ffff00
raw = mix(theme.popover, theme.foreground, 0.60)            // neutral, derived from the ink
c1  = readable(raw, field_bg,         theme.foreground, 7.0)
c2  = readable(c1,  theme.popover,    theme.foreground, 7.0)
c3  = readable(c2,  theme.background, theme.foreground, 7.0)
c4  = readable(c3,  row_wash_comp,    theme.foreground, 7.0)
return c4
```

`calm_focus` ignores `theme.ring` outside High Contrast, so a dialog never draws a coloured border, not even on a palette theme such as Ayu Dark whose ring is gold. It starts from `mix(popover, foreground, 0.60)` and is pulled toward `foreground` to >= 7:1 on `dialog_bg`, `field_bg`, `background` and `row_wash_comp` (about `#a3a3a3` Dark and `#545454` Light), well above `border_hover`; a theme whose own ink reads lower than 7:1 on a surface gets the ink itself. The result is finally pulled toward `foreground` until it reads at >= 3.0:1 against its own `focus_halo` composited over each surface.

Checking against `row_wash_comp` guarantees >= 3.0:1 even on light custom palettes (`AyuLight`, `LuminLight`) when a checkbox or radio sits over its subtle keyboard-focus row pill.

## Contrast audit (WCAG 2.1 AA: 1.4.3, 1.4.11, 2.4.7)

All ratios use WCAG 2.1 relative luminance (`crates/app/src/contrast.rs`). Required minimums: **3.0:1** for interactive control boundaries and focus indicators (WCAG 1.4.11), **4.5:1** for normal text (WCAG 1.4.3).

| Indicator / pair | Dark | Light | High Contrast | Requirement |
| --- | --- | --- | --- | --- |
| `control_border` vs `field_bg` (resting text field & combobox) | `3.16:1` (`#656565` / `#141414`) | `3.36:1` (`#8c8c8c` / `#ffffff`) | `21.00:1` (`#ffffff` / `#000000`) | >= 3.0:1 |
| `control_border` vs `dialog_bg` (resting secondary button & radio/check) | `3.40:1` (`#656565` / `#0a0a0a`) | `3.36:1` (`#8c8c8c` / `#ffffff`) | `21.00:1` (`#ffffff` / `#000000`) | >= 3.0:1 |
| `control_border` vs `row_wash_comp` (unchecked radio/check on washed row) | `3.02:1` (`#656565` / `#191919`) | `3.08:1` (`#8c8c8c` / `#f5f5f5`) | `12.63:1` (`#ffffff` / `#333333`) | >= 3.0:1 |
| `border_hover` vs `field_bg` (hovered text field & combobox) | `5.13:1` (`#878787` / `#141414`) | `5.25:1` (`#6c6c6c` / `#ffffff`) | `12.63:1` (`#ffffff` / `#333333`) | >= 3.0:1 |
| `focus_border` vs `dialog_bg` (outer focus ring / 2nd border px) | `7.85:1` (`#a3a3a3` / `#0a0a0a`) | `7.69:1` (`#535353` / `#ffffff`) | `19.56:1` (`#ffff00` / `#000000`) | >= 3.0:1 |
| `focus_border` vs `field_bg` (focused text field & combobox) | `7.30:1` (`#a3a3a3` / `#141414`) | `7.69:1` (`#535353` / `#ffffff`) | `19.56:1` (`#ffff00` / `#000000`) | >= 3.0:1 |
| `focus_border` vs `row_wash_comp` (unchecked & checked radio/check ring) | `7.04:1` (`#a3a3a3` / `#181818`) | `7.06:1` (`#535353` / `#f5f5f5`) | `19.56:1` (`#ffff00` / `#000000`) | >= 3.0:1 |
| `focus_border` vs `focus_halo` on `dialog_bg` | `5.57:1` (`#a3a3a3` / `#2c2c2c`) | `6.02:1` (`#535353` / `#e3e3e3`) | `19.56:1` (`#ffff00` / `#000000`) | >= 3.0:1 |
| `focus_border` vs `focus_halo` on `row_wash_comp` | `4.75:1` (`#a3a3a3` / `#373737`) | `5.56:1` (`#535353` / `#dbdbdb`) | `19.56:1` (`#ffff00` / `#000000`) | >= 3.0:1 |
| `danger_text` vs `dialog_bg` (error text & invalid focus ring) | `7.16:1` (`#f87171` / `#0a0a0a`) | `6.47:1` (`#b91c1c` / `#ffffff`) | `7.57:1` (`#ff6b6b` / `#000000`) | >= 4.5:1 |
| `danger_text` vs `field_bg` (invalid text field border) | `6.66:1` (`#f87171` / `#141414`) | `6.47:1` (`#b91c1c` / `#ffffff`) | `7.57:1` (`#ff6b6b` / `#000000`) | >= 3.0:1 |
| `primary_fg` on `primary_bg` (primary button & checked mark) | `17.84:1` (`#0a0a0a` / `#f3f3f3`) | `17.58:1` (`#ffffff` / `#191919`) | `19.56:1` (`#000000` / `#ffff00`) | >= 4.5:1 |
| `primary_fg` on `primary_hover` | `14.58:1` (`#0a0a0a` / `#dddddd`) | `13.01:1` (`#ffffff` / `#313131`) | `12.63:1` (`#ffffff` / `#333333`) | >= 4.5:1 |
| `ink` on `dialog_bg` | `18.97:1` (`#fafafa` / `#0a0a0a`) | `19.80:1` (`#0a0a0a` / `#ffffff`) | `21.00:1` (`#ffffff` / `#000000`) | >= 4.5:1 |
| `ink` on `row_wash_comp` (hovered / focused option row & HC hover fill) | `16.84:1` (`#fafafa` / `#191919`) | `18.16:1` (`#0a0a0a` / `#f5f5f5`) | `12.63:1` (`#ffffff` / `#333333`) | >= 4.5:1 |
| `muted_text` on `dialog_bg` (leads, titles, un-dimmed hints) | `7.85:1` (`#a3a3a3` / `#0a0a0a`) | `5.33:1` (`#6b6b6b` / `#ffffff`) | `21.00:1` (`#ffffff` / `#000000`) | >= 4.5:1 |
| `muted_text` on `row_wash_comp` (Series examples on focused/hovered row) | `6.97:1` (`#a3a3a3` / `#191919`) | `4.89:1` (`#6b6b6b` / `#f5f5f5`) | `12.63:1` (`#ffffff` / `#333333`) | >= 4.5:1 |
| `disabled_fg` on `dialog_bg` (High Contrast) | — (45% opacity on disabled control) | — (45% opacity on disabled control) | `8.03:1` (`#a0a0a0` / `#000000`) | >= 4.5:1 (HC) |

## GPUI `BoxShadow` constraints and layer order

Two GPUI rendering rules govern every focus ring and halo in this spec:

1. **Outer shadows only on fields and buttons — no `.inset()` there.** GPUI renders a `BoxShadow` as an outer filled rounded rectangle painted underneath the element, so a field, combobox or button needs an opaque fill and an outer ring. GPUI also draws `BoxShadow::inset()` inside the bounds; list rows and table header cells, which have no room around them, use it for their keyboard line (`Calm::inset_focus`, 2 px `focus_border`).
2. **Solid opaque background required on every shadowed element.** Because GPUI paints each shadow as a filled shape behind the element, any element carrying a focus ring, halo or `field_shadow` MUST paint an explicit opaque background (`field_bg`, `dialog_bg`, `row_wash_comp` or `primary_bg`) — **never `transparent`**. Otherwise the filled shadow paints through the control interior.

GPUI paints `Vec<BoxShadow>` in list order (index `0` bottommost, last index topmost), which is the reverse of CSS `box-shadow`.

- **Flush-bordered focusable controls** (text field, combobox, secondary button, scrollable preview frame):
  - Element must have opaque `bg(field_bg)` (text field, combobox, preview) or opaque `bg(dialog_bg)` (secondary button; opaque `bg(row_wash_comp)` if simultaneously hovered).
  - **Dark & Light (valid)**:
    - Set `border_color(focus_border)` (`1 px`).
    - Shadow vec:
      1. `BoxShadow::new(px(0.0), px(0.0), focus_halo).spread_radius(px(4.0))` (outer `3 px` soft halo, `1..4 px`)
      2. `BoxShadow::new(px(0.0), px(0.0), focus_border).spread_radius(px(1.0))` (`1 px` opaque outer line, `0..1 px`, doubling the border to a flush `2 px` with zero layout shift)
  - **Dark & Light (invalid text field)**:
    - Set `border_color(danger_text)` (`1 px`).
    - Shadow vec:
      1. `BoxShadow::new(px(0.0), px(0.0), danger_halo).spread_radius(px(4.0))` (outer `3 px` soft danger halo, `1..4 px`)
      2. `BoxShadow::new(px(0.0), px(0.0), danger_text).spread_radius(px(1.0))` (`1 px` opaque outer line, `0..1 px`, doubling the border to `2 px`)
  - **High Contrast (valid)**:
    - Keep `border_color(#ffff00)` (text field) or `#ffffff` (combobox, secondary button, preview) and opaque `#000000` fill (`#333333` if hovered).
    - Shadow vec (zero inset):
      1. `BoxShadow::new(px(0.0), px(0.0), #ffff00).spread_radius(px(3.0))` (`2 px` yellow outer ring, `1..3 px`, `19.56:1`)
      2. `BoxShadow::new(px(0.0), px(0.0), #000000).spread_radius(px(1.0))` (`1 px` opaque black gap, `0..1 px`)
  - **High Contrast (invalid text field)**:
    - Set `border_color(#ff6b6b)` (`1 px`) and opaque `#000000` fill.
    - Shadow vec (zero inset):
      1. `BoxShadow::new(px(0.0), px(0.0), #ff6b6b).spread_radius(px(3.0))` (`2 px` danger outer ring, `1..3 px`, `7.57:1`)
      2. `BoxShadow::new(px(0.0), px(0.0), #000000).spread_radius(px(1.0))` (`1 px` opaque black gap, `0..1 px`)

- **Gap-separated focusable controls** (unchecked AND checked checkbox/radio, primary button, invalid combobox, destructive button):
  - Element must have an opaque background (`field_bg` unchecked radio/check, `primary_bg` checked checkbox & primary button, `dialog_bg` checked radio).
  - **Dark & Light**:
    - Let `gap_bg = row_wash_comp` (`#191919` Dark / `#f5f5f5` Light) when the glyph sits inside a focused option row, or `dialog_bg` (`#0a0a0a` / `#ffffff`) for primary buttons and standalone controls.
    - Shadow vec:
      1. `BoxShadow::new(px(0.0), px(0.0), focus_halo).spread_radius(px(5.0))` (outer `2 px` soft halo, `3..5 px`)
      2. `BoxShadow::new(px(0.0), px(0.0), focus_border).spread_radius(px(3.0))` (`2 px` crisp ring, `1..3 px`, `7.04:1` Dark / `7.06:1` Light on `row_wash_comp`; `7.85:1` / `7.69:1` on `dialog_bg`)
      3. `BoxShadow::new(px(0.0), px(0.0), gap_bg).spread_radius(px(1.0))` (`1 px` opaque gap, `0..1 px`)
  - **High Contrast** (primary button and full option row `.opt.kf-row`):
    - Element must have opaque fill (`#ffff00` primary button, `#000000` focused option row).
    - Shadow vec:
      1. `BoxShadow::new(px(0.0), px(0.0), #ffff00).spread_radius(px(3.0))` (`2 px` yellow ring, `1..3 px`, `19.56:1`)
      2. `BoxShadow::new(px(0.0), px(0.0), #000000).spread_radius(px(1.0))` (`1 px` opaque black gap, `0..1 px`)

---

## Rules per primitive

### 1. Text field

Applies to `text_columns_widgets::text_field`, `fill_series_fields::fill_series_text_row`, `size_dialog`, `goal_seek_dialog`, and other single-line dialog inputs.

- **Geometry**: height `30 px` (compact inline like `Otro:` `28 px`), horizontal padding `10 px` (`8 px` when width <= 64 px), border radius `6 px`, border width `1 px`, font `13 px` UI (or `12.5 px` monospace for cell refs, numeric values and delimiters).
- **Rest**:
  - Background: opaque `field_bg` (Dark `#141414`, Light `#ffffff`, HC `#000000`).
  - Border: `1 px solid control_border` (Dark `#656565` = `3.16:1` on `field_bg` / `3.40:1` on `dialog_bg`; Light `#8c8c8c` = `3.36:1`; HC `#ffffff` = `21.00:1`).
  - Shadow: `field_shadow` (Light `0 1px 2px rgba(10,10,10,0.06)`, Dark/HC none).
  - Text: `ink`; placeholder: `muted_text`.
- **Hover** (not focused, not invalid):
  - Dark & Light: border steps to `1 px solid border_hover` (Dark `#878787`, Light `#6c6c6c`).
  - High Contrast: background fills `#333333` (`ink` `#ffffff` = `12.63:1`), border stays `1 px solid #ffffff` (no yellow border).
- **Focus (mouse or keyboard)**:
  - Text fields always show focus while active (alongside the caret), matching Windows and Excel.
  - Dark & Light: `1 px solid focus_border` (`#a3a3a3` / `#535353`) + outer `[spread 4.0 focus_halo, spread 1.0 focus_border]` (`2 px` crisp flush focus line + `3 px` outer halo, replacing `field_shadow` while focused).
  - High Contrast: `1 px solid #ffff00` + outer `[spread 3.0 #ffff00, spread 1.0 #000000]` (`1 px` black gap + `2 px` yellow outer ring, `19.56:1`, zero inset) + `2 px` `#ffff00` caret.
- **Invalid**:
  - **Rest (unfocused)**: `1 px solid danger_text` (`#f87171` Dark, `#b91c1c` Light, `#ff6b6b` HC), no halo, no caret.
  - **Focused (mouse or keyboard)**: `danger_text` stays on the border so the validation error is never masked by `focus_border`. **The visible text caret inside the field plus the outer focus thickening/halo is the focus signal**:
    - Dark & Light: `1 px solid danger_text` + outer `[spread 4.0 danger_halo, spread 1.0 danger_text]` (`2 px` crisp danger border + `3 px` outer `danger_halo`) + active caret.
    - High Contrast: `1 px solid #ff6b6b` + outer `[spread 3.0 #ff6b6b, spread 1.0 #000000]` (`1 px` black gap + `2 px` `#ff6b6b` outer ring, `7.57:1`, zero inset) + `2 px` `#ffff00` caret.
- **Disabled**:
  - Dark & Light: `opacity: 0.45`, no hover/focus change.
  - High Contrast: `1 px solid #a0a0a0`, text `#a0a0a0`, `opacity: 1.0`.
  - A disabled group or option (the Series date unit group, the Paste Special options and checks after a cut) follows the same rule through one helper, `Calm::unavailable` with `Calm::unavailable_tone`: Dark & Light `opacity: 0.45`; High Contrast `opacity: 1.0` with its box border, legend, radio and check glyphs (border, fill, mark) and labels all `#a0a0a0` (`8.03:1` on `#000000`), because 45% of white on black is `4.43:1`. A disabled control also tells assistive technology it is disabled.

### 2. Combobox

Applies to `text_columns_combo::text_combo` (`Calificador de texto`, `Orden de fecha`) and `condfmt_combo`.

- **Geometry**: height `30 px` (`28 px` inline beside `Fecha:`), horizontal padding `10 px`, gap `8 px`, border radius `6 px`, border width `1 px`. Widths unchanged (`120 px` qualifier, `96 px` date order). Chevron icon `14 px` in `muted_text` (`#a3a3a3` Dark, `#6b6b6b` Light, `#ffffff` HC).
- **Rest**: opaque `field_bg`, `1 px solid control_border` (Dark `#656565` = `3.16:1` / `3.40:1`, Light `#8c8c8c` = `3.36:1`, HC `#ffffff` = `21.00:1`), `field_shadow` in Light.
- **Hover**:
  - Dark & Light: `1 px solid border_hover` (Dark `#878787`, Light `#6c6c6c`).
  - High Contrast: background fills `#333333`, border stays `1 px solid #ffffff` (no yellow border).
- **Mouse click (focused via pointer)**: NO focus ring or halo; opens or toggles the popup list.
- **Keyboard focus** (`keyboard_focus == true`):
  - Dark & Light: `1 px solid focus_border` + outer `[spread 4.0 focus_halo, spread 1.0 focus_border]` (`2 px` crisp flush focus line + `3 px` outer halo, identical to a focused text field).
  - High Contrast: opaque `#000000` fill (`#333333` if hovered) + outer `[spread 3.0 #ffff00, spread 1.0 #000000]` (`1 px` black gap + `2 px` `#ffff00` outer ring).
- **Error state (if any future combobox supports validation errors)**:
  - Current dialog comboboxes are closed-option pickers and cannot hold invalid values. If a future combobox displays an error state, it has no text caret, so it must not rely on a halo alone:
    - Rest (invalid): `1 px solid danger_text`.
    - Keyboard focus (invalid): keep `1 px solid danger_text` on the control border and draw the gap-separated outer focus ring (`1 px` `dialog_bg` gap + `2 px` `focus_border` + `2 px` `focus_halo` in Dark/Light; `1 px` `#000000` gap + `2 px` `#ffff00` outer ring in High Contrast) so both error and focus stay >= 3.0:1 and unmistakable.
- **Open popup list**:
  - Background opaque `dialog_bg`, border `1 px solid hairline_strong` (HC `#ffffff`), radius `8 px`, padding `4 px`, dialog shadow.
  - Option row height `26 px`, horizontal padding `8 px`, radius `5 px`.
  - Pointer hover: Dark & Light `row_wash_comp` fill (`#191919` / `#f5f5f5`); High Contrast `#333333` fill (no yellow border). Keyboard highlight, which stays put while the pointer hovers another row: Dark & Light `secondary_active` fill plus a `2 px` bar of `ink` at the left edge, so it does not depend on colour; High Contrast `#333333` fill plus a `2 px` `#ffff00` ring inside the row.
  - Selected option: `font-weight: 600` + `14 px` checkmark icon in `ink` (HC `#ffff00`).
- **Disabled**: Dark & Light `opacity: 0.45`; HC `#a0a0a0` text and border at `opacity: 1.0`.

### 3. Radio button and Checkbox

Applies to `text_columns_widgets::{check_row, radio_row, plain_radio}`, `fill_series_fields::fill_series_option`, `remove_duplicates_warning::radio_circle`, and `gpui_kit::Checkbox` in dialogs.

- **Geometry**:
  - Control glyph: `16 px x 16 px` (`border-radius: 50%` for radio, `4 px` for checkbox), `flex: none`.
  - Option row: `min-height: 28 px` (single-line) or `padding: 5px 8px` (two-line with description/example), `gap: 10 px`, horizontal padding `8 px` with `-8 px` horizontal margin so labels stay flush with section titles. Row radius `6 px`.
- **Unchecked (rest)**:
  - Fill: opaque `field_bg` (Dark `#141414`, Light `#ffffff`, HC `#000000`).
  - Border: `1 px solid control_border` (Dark `#656565` = `3.40:1` vs `dialog_bg` / `3.02:1` vs `row_wash_comp`; Light `#8c8c8c` = `3.36:1` / `3.08:1`; HC `1.5 px solid #ffffff` = `21.00:1`).
- **Unchecked (hover)**:
  - Row gets opaque `row_wash_comp` (`#191919` Dark, `#f5f5f5` Light, `#333333` HC).
  - Dark & Light: glyph border steps to `border_hover` (`#878787` Dark, `#6c6c6c` Light).
  - High Contrast: glyph border stays `1.5 px solid #ffffff` (no yellow border; `#333333` row fill is the hover signal).
- **Checked (rest and mouse-clicked)**:
  - **Checkbox**: opaque fill `primary_bg` (Dark `#f3f3f3`, Light `#191919`, HC `#ffff00`), `1 px solid primary_bg`, crisp `10 px` checkmark stroke (`1.75 px` width) in `primary_fg` (`#0a0a0a` Dark, `#ffffff` Light, `#000000` HC).
  - **Radio**: outer circle `16 px`, `1.5 px solid primary_bg` (Dark `#f3f3f3`, Light `#191919`, HC `#ffff00`), opaque fill `dialog_bg`, centered `7 px` solid dot in `primary_bg`.
  - Mouse click draws **no focus ring or halo**.
- **Keyboard focus** (`keyboard_focus == true`):
  - **Dark & Light**: NO colored border around the text label or the full row. Instead:
    1. Row receives borderless opaque `row_wash_comp` pill (`#191919` Dark, `#f5f5f5` Light, radius `6 px`).
    2. Control glyph — **both unchecked and checked** — keeps its own border/fill (`control_border` + `field_bg` when unchecked, `primary_bg` when checked) and adds the unified concentric outer focus ring:
       - `1 px` opaque gap (`row_wash_comp` `#191919` / `#f5f5f5`, or `dialog_bg` if standalone)
       - `2 px` crisp `focus_border` ring (`#a3a3a3` = `7.04:1` on `row_wash_comp`, `7.85:1` on `dialog_bg`; Light `#535353` = `7.06:1` on `row_wash_comp`, `7.69:1` on `dialog_bg`)
       - `2 px` soft outer `focus_halo` (spreads `5 px / 3 px / 1 px`).
       - Because an unchecked control gains a brand-new `2 px` outer ring separated by a `1 px` gap (expanding from `16 px` to `22 px`), focus is unmistakable, >= 7.04:1 against its surface, and not color-only.
  - **High Contrast**: NO translucent wash; the focused option row uses opaque `background: #000000` (`#333333` if hovered) + outer `1 px` `#000000` gap + `2 px` `#ffff00` outer ring (`19.56:1`).

### 4. Primary and Secondary buttons

Applies to `size_dialog::dialog_button` (shared across 13 dialogs) and `text_columns_dialog::step_button`. One primary button per dialog or wizard step; all other buttons are secondary.

- **Geometry**: height `30 px` (compact `26 px`), `min-width: 80 px`, horizontal padding `14 px`, border radius `6 px`, font `13 px` (`font-weight: 600` primary, `500` secondary).
- **Primary button**:
  - Rest: opaque background `primary_bg` (Dark `#f3f3f3`, Light `#191919`, HC `#ffff00`), border `1 px solid primary_bg`, text `primary_fg` (Dark `#0a0a0a`, Light `#ffffff`, HC `#000000`).
  - Hover: Dark `#dddddd` (`14.58:1`), Light `#313131` (`13.01:1`), High Contrast `#333333` fill with the yellow border kept and `#ffffff` text (`12.63:1`, no inset shadow).
  - Active: Dark `#cacaca`, Light `#454545`, High Contrast `#ffffff` fill with `1 px solid #ffffff` border and `#000000` text (`21.00:1`); the text colour is set again on press, since the hover state made it white.
  - Mouse click: no focus ring.
  - Keyboard focus: `1 px` opaque `dialog_bg` gap + `2 px` `focus_border` ring + `2 px` `focus_halo` (spreads `5 / 3 / 1 px`; HC: `1 px` `#000000` gap + `2 px` `#ffff00` outer ring).
- **Secondary button**:
  - Rest: **opaque** background `dialog_bg` (Dark `#0a0a0a`, Light `#ffffff`, HC `#000000` — never `transparent`, so GPUI outer shadows never bleed through), border `1 px solid control_border` (Dark `#656565` = `3.40:1`, Light `#8c8c8c` = `3.36:1`, HC `#ffffff` = `21.00:1`), text `ink`, shadow `field_shadow` (Light only).
  - Hover: opaque background `row_wash_comp` (Dark `#191919`, Light `#f5f5f5`, HC `#333333`), border `1 px solid border_hover` (Dark `#878787`, Light `#6c6c6c`, HC `#ffffff` — no yellow border).
  - Active: Dark `mix(popover, fg, 0.10)` (`#222222`), Light `mix(popover, fg, 0.08)` (`#ebebeb`), HC `#333333`.
  - Mouse click: no focus ring.
  - Keyboard focus: Dark & Light `1 px solid focus_border` + outer `[spread 4.0 focus_halo, spread 1.0 focus_border]` (`2 px` crisp flush focus line + `3 px` outer halo, over opaque `dialog_bg` or `row_wash_comp` fill); HC `1 px` `#000000` gap + `2 px` `#ffff00` outer ring.
- **Error / destructive button (if any future dialog uses one)**:
  - Standard dialog buttons do not have validation error states. If a future dialog renders a destructive/danger button, keyboard focus uses the gap-separated outer ring (`1 px` `dialog_bg` gap + `2 px` `focus_border` + `2 px` `focus_halo` in Dark/Light; `1 px` `#000000` gap + `2 px` `#ffff00` outer ring in High Contrast) so `focus_border` stays cleanly separated from the danger fill.
- **Choice button** (one of a few options in a row: CSV delimiters and number formats, Generate Data language and placement, space mode, style card, colour swatch): the outline of a secondary button, compact (`26 px`), without the `80 px` minimum width. The chosen one fills with `secondary_active` (neutral, never an accent) and leads its label with a check mark, so the state does not rest on the fill; its hover keeps that fill. Keyboard focus is the secondary ring (`1 px` `focus_border` plus halo); a mouse click draws none. A swatch and the style preview keep their own colour.
- **Disabled button** (e.g. `< Atrás` on Step 1, `Siguiente >` on Step 3):
  - Always secondary styling; Dark & Light `opacity: 0.40`; HC border and text `#a0a0a0` at `opacity: 1.0`.

### 5. Group box / Section and Preview frame

Applies to `text_columns_widgets::group_box`, `fill_series_dialog::group_box`, `text_columns_preview`, and `text_columns_step_three`.

- **Option sections (`Delimitadores`, `Series en`, `Tipo`, `Unidad de tiempo`, `Tipo de los datos originales`, `Formato de los datos en columnas`)**:
  - **Dark & Light**: remove the box border and fill. Place the section directly on `dialog_bg` with `8 px` below the section title and `16 px` vertical spacing between sections. Separate stacked sections with a `1 px solid hairline` horizontal divider (`#222222` Dark, `#e6e6e6` Light). In two-column dialogs (Series), use a `24 px` column gap with a centered `1 px solid hairline` vertical rule.
  - **High Contrast**: keep the `1 px solid #ffffff` bordered group box, `6 px` radius, `10 px 12 px` padding.
  - **Hints explaining a disabled group** (e.g. `"Disponible con el tipo Cronológica."` beneath `Unidad de tiempo` in Series): render the hint **outside** the dimmed (`opacity: 0.45` / HC `.off`) radio group as a sibling directly below it, at **full opacity (`1.0`)** in `muted_text` (`#a3a3a3` Dark = `7.85:1`, `#6b6b6b` Light = `5.33:1`, `#ffffff` HC = `21.00:1`). Never dim explanatory text along with disabled controls.
- **Data preview / table frame** (`Vista previa`, `Columnas del resultado`):
  - Keeps a quiet recessed frame so tabular rows read as a spreadsheet slice: `1 px solid hairline` (Dark `#222222`, Light `#e6e6e6`, HC `#ffffff`), radius `6 px`, opaque background `field_bg`, cell borders `1 px solid hairline`, cell padding `5 px 12 px`, header background `table_head_bg`.
  - Selected column of `Columnas del resultado`: header and cells fill with `secondary_active` (the same fill as the highlighted row of a list) and the header has a `2 px` `ink` bar at its bottom edge, so the selection does not rest on a colour; no `theme.primary` tint. Keyboard focus on that list is an inset `2 px` `focus_border` line inside the header cell (HC: the yellow ring), drawn with `Calm::inset_focus`. The inset line is only for header cells and for the list rows that draw it with `Calm::inset_focus` (the Format Cells categories and the filter list); the rule above that bans `.inset()` is for fields and buttons only. A `list_option` row (the Generate Data menu, the message list and the combo lists) draws no inset line: the row the keyboard is on gets the `secondary_active` fill and a `2 px` `ink` bar at its left edge (HC: a `2 px` `focus_border` ring instead of the bar), and a row under the pointer only gets the `row_wash` fill. Skipped columns keep `muted_text` pulled to >= 4.5:1 on the fill.
  - The ruler of Step 2 paints an explicit opaque `dialog_bg` under its focus ring.
  - Keyboard focus on the scrollable preview region: Dark & Light `1 px solid focus_border` + outer `[spread 4.0 focus_halo, spread 1.0 focus_border]`; HC `1 px` `#000000` gap + `2 px` `#ffff00` outer ring.

### 6. Dialog shell, title and secondary text

Applies to `goal_seek_dialog::dialog_panel`, `fill_series_dialog::dialog_panel`, `size_dialog`, `text_columns_dialog`.

- **Shell**:
  - Background opaque `dialog_bg` (`theme.popover`), border `1 px solid hairline_strong` (Dark `#353535`, Light `#c9c9c9`, HC `#ffffff`), radius `10 px`, padding `20 px`, vertical block gap `16 px`.
  - Elevation shadow (outer only): Dark `0 18px 40px -12px rgba(0, 0, 0, 0.72)`; Light `0 18px 40px -12px rgba(10, 10, 10, 0.14), 0 2px 6px rgba(10, 10, 10, 0.06)`; HC none.
  - Widths unchanged (`520 px` wizard, `480 px` Series, `380-420 px` compact dialogs).
- **Header**:
  - One baseline row (`gap: 12 px`, `justify-content: space-between`).
  - Title: `16 px`, `font-weight: 600`, `line-height: 22px`, `letter-spacing: -0.01em`, color `ink`.
  - Step counter (`Paso 2 de 3`): `12 px`, `font-weight: 400`, color `muted_text`, `white-space: nowrap`.
- **Secondary text**:
  - Lead instruction (`Esta pantalla te permite...`): `13 px`, `line-height: 19 px`, color `muted_text`.
  - Section title (`Delimitadores`, `Series en`, `Tipo`, `Unidad de tiempo`): `12 px`, `font-weight: 500`, `line-height: 16 px`, color `muted_text`.
  - Option descriptions, explanatory hints & Series examples (`Suma: 1, 2, 3...`, `Disponible con el tipo Cronológica.`): `12 px`, `font-weight: 400`, `line-height: 16 px`, color `muted_text` at full `opacity: 1.0` (`#a3a3a3` Dark = `7.85:1` / `6.97:1` on `row_wash_comp`; `#6b6b6b` Light = `5.33:1` / `4.89:1` on `row_wash_comp`; `#ffffff` HC = `21.00:1`).
  - Footer: `padding-top: 14 px`, `border-top: 1 px solid hairline`, `gap: 8 px`, `justify-content: flex-end`.

## Stock widgets kept

These controls are not restyled by this style; they stay the gpui-component widgets and follow its theme tokens:

- `Slider` (intensity of the space panel) and `ColorSelect` (custom colour of the space panel): restyling their track, thumb and popover by hand would fight the library, so they keep its look.
- The per-row copy button of the Messages panel is a stock ghost icon `Button`: `press_button` with `ButtonLook::Square` takes a text label, not an icon, and a glyph in its place would not render the copy symbol on every platform font.

## Implementation touchpoints (for reference)

- `crates/app/src/focus_ring.rs`: add `calm_focus`, `focus_halo` and outer-only shadow helpers (remove `.inset()` from `focus_field`), provide flush-bordered (`[halo 4, border 1]`) vs gap-separated (`[halo 5, border 3, gap 1]`) variants and High Contrast `[#ffff00 3, #000000 1]`, keep `InputMode` and `keyboard_focus` unchanged.
- `crates/app/src/view/size_dialog.rs`: restyle `dialog_button` (neutral primary fill, opaque `dialog_bg` secondary button with `control_border`, `#333333` HC hover without yellow border, calm keyboard focus).
- `crates/app/src/view/remove_duplicates_warning.rs`: restyle `radio_circle` (neutral ink checked, `control_border` unchecked, unified `1 px` gap + `2 px` ring + `2 px` halo keyboard focus for both checked and unchecked).
- `crates/app/src/view/text_columns_widgets.rs`, `text_columns_combo.rs`, `text_columns_dialog.rs`, `text_columns_preview.rs`: `control_border` fields/combos, borderless sections with `hairline` dividers in Dark/Light (boxed in HC), `20 px` panel padding, `16 px` section rhythm, `muted_text` lead text.
- `crates/app/src/view/fill_series_dialog.rs`, `fill_series_fields.rs`: borderless sections with `hairline` dividers in Dark/Light (boxed in HC), render `"Disponible con el tipo Cronológica."` outside the dimmed `Unidad de tiempo` container in `muted_text` at full opacity, `muted_text` for `kind_example` (>= 4.5:1 on `row_wash_comp`), control-level concentric focus ring + `row_wash_comp` instead of row accent ring.
