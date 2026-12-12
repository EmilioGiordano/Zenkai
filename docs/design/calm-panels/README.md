# Calm style for panels, cards and popovers (issue #476, part 3 of #473)

Applies `docs/design/calm-style/README.md` to the surfaces #474 and #475 left with the old
look. No new control, command or shortcut: layouts, button names, shortcuts and key contexts
stay. Focus behaviour does change in the places the "Behaviour rules" section lists. Every
colour is a `Calm` token (`crates/app/src/calm.rs`), so all 15 palettes work; the token values
for Dark, Light and High Contrast are the ones in the calm-style README and are not repeated.

## Files

| File | Contents |
| --- | --- |
| `Dark.html`, `Light.html`, `HighContrast.html` | Before and After of every surface in that theme (Spanish strings) plus a strip with the keyboard and rest states |

Before is what the code draws today (stock gpui-component tokens: `secondary`, `border`,
`accent`, `primary`, `ring`, `warning`, `success`), an approximation of the real pixels. After
uses only calm tokens.

## Surfaces and decisions

| # | Surface | Today (file, function) | Decision |
| --- | --- | --- | --- |
| 1 | Agent review bar | `view/agent_review.rs` `render_agent_review` | Same card shape and margins, fill `row_wash`, 1 px `hairline` outline, buttons Compact (26 px) through `dialog_button`, `Conservar todo` stays primary. Amber bar kept (exception A). |
| 1 | Agent review popover | `view/agent_review.rs` `render_review_popover` | Floating shell: `dialog_bg`, 1 px `hairline_strong`, radius 8, padding 12, calm elevation. `Antes:` in `muted_text` struck through, `Ahora:` in `ink` semibold (the red and green go: the labels and the strike carry the meaning). Compact buttons, `Conservar` primary; not Tab stops (rule 2). |
| 2 | Agent calls, write approval | `view/agent_calls.rs` `render_agent_approval` | Strip as today (px 12, py 8): fill `row_wash`, bottom `hairline`, Compact buttons, `Rechazar` primary. Detail and sample lines `muted_text`. |
| 3 | Settings gate | `view/settings_gate.rs` `render_held_settings`; `settings_window/info.rs` `held_text`, `held_banner` | Same strip as 2 (padding as today, px 8, py 4). Settings banner: fill `row_wash`, 1 px `hairline`, radius 10, `No permitir (Alt+K)` primary. `⚠` in `ink`; the failure line in `danger_text` with its `⚠`. |
| 4 | Notice and update cards | `view/notice_card.rs` `render_notice_card`, `severity_icon`; `view/update_cards.rs` `download_heading`, `later_button`, `button_row`, `download_parts`, `restart_status` | Card = calm shell, padding 16, gap 10, radius 10. Buttons Compact: `Copiar` secondary with its label, `Cerrar` Square with the `✕` glyph and name `notice.close`, `Ver todo`, `Más tarde`, `Novedades`, `Cancelar` secondary; the one action (`Actualizar ahora`, `Reiniciar ahora`, `Abrir Releases`, `Abrir getzenkai.com`, `Reintentar`) primary. Progress bar stays stock. Boards draw: available, downloading, ready, blocked, not installed, updated, Aviso, Error. |
| 4b | Severity icon everywhere | `severity_icon` also used by `view/messages.rs:113` (list), `view/paste_special_warning.rs:103`, `view.rs:4260` (status bar notice) | One change for all four: info `muted_text`, warning and check `ink`, error `danger_text`. `severity_icon` takes `&Calm`. A warning keeps its triangle plus its title (`Aviso`). Messages rows use `list_option` (already). Status bar: only the icon is coloured, the text is `ink`; `danger_text` must be guarded to 4.5:1 on the status bar fill and on `secondary_active` too (6.5:1 Dark, 6.1:1 Light, 7.6:1 HC with default fills). `restart_status`: `ink` plus underline (not `primary`; HC keeps `ink`). |
| 5 | What's new | `view/whats_new.rs`; `whats_new/render.rs` `render_banner`, `render_line`, `render_message`, `render_section`, `render_links`, `render_older`, `Render for NotesView` | Pane stays on `theme.background`. Banner like a strip with Compact buttons: `Ver en GitHub` is a secondary button (it opens a page after the vetted-link prompt), `Actualizar ahora` primary. The 2 px `ring` border goes; keyboard focus is `Calm::inset_focus` on the scroll region. In-body links (`Versión x`, `Issue #n`, `Pull request #n`, `Todas las versiones en GitHub`): `ink`, underlined, fill and ring gap = pane background, keyboard ring `flush_focus`. `hairline` between versions. `⚠` line `muted_text`, `⚠` in `ink`. Up-to-date state: `Buscar actualizaciones` Standard secondary. Note body drawing (`whats_new/draw.rs`) untouched. |
| 6 | Settings window, chosen option | `settings_window/controls.rs` `mode_cards`; call site `settings_window/page.rs` (~line 319) | Ghost `Button.selected` and the 2 px `primary` border go. Each card is a pressable `div` with `Role::Button`, name `mode.label()` and `aria_toggled(chosen)`. Cards sit on `title_bar` (the page card). Thumbnail border 1 px `control_border`; hover only steps the border to `border_hover` (`row_wash` is invisible on `title_bar`); chosen = wrapper fill `secondary_active`, thumbnail border `ink`, label `✓ name` semibold. HC: border 2 px always, chosen `#ffff00`. Keyboard: `gap_focus(title_bar)`; add `title_bar` to the surfaces `focus_color` checks. `mode_cards` needs `Window` for `keyboard_focus` and `stop_of`. The style cards under the mode cards go to a follow-up, not this PR. |
| 7 | Sheet rename | `view.rs` `render_rename` | A bar above the sheet tabs, not a popover; place, height (36 px) and keys unchanged (`CloseRename`). Fill `row_wash`, top `hairline`, `text_field` 28 px (focus shown always), label `ink`, hint `muted_text` 12 px. |
| 8 | Find/Replace | `view.rs` `render_find`; `find.rs` `FindBar` | Bar stays 36 px, bottom `hairline`. Both inputs through `text_field` (28 px, compact inline); `Reemplazar todo` Compact secondary; status `muted_text` 12 px. The close becomes a Square button with the `✕` glyph, name `find.close` (new string, `Close`/`Cerrar`), tooltip `keymap::labeled(find.close, CloseFind)` so it reads "Cerrar (Esc)", last in Tab order (Buscar, Reemplazar, Reemplazar todo, Cerrar). `FindBar` gains its focus handle. |
| 9 | Error-convert popup | `view/error_convert_render.rs` `render_error_menu`, `error_menu_row` | Popup list frame: `dialog_bg`, `hairline_strong`, radius 8, padding 4, calm elevation, 236 px. Header `muted_text` 12 px, divider `hairline`. Rows 26 px through `list_option`: keyboard row `secondary_active` plus 2 px `ink` left bar (HC: `focus_border` ring), pointer row `row_wash` only. `theme.accent` and `inset_focus_ring` leave this file; the toolbar keeps `inset_focus_ring`. Row tooltips with the shortcut stay. Tag keeps its colours (exception B). |

New helpers expected in `calm.rs`, from existing tokens only: `band` (strip fill and rule:
`row_wash` with a `hairline` rule in Dark and Light, `dialog_bg` with a white rule in High
Contrast) and `float` (the calm shell without its 20 px padding, for cards and popovers).

## Behaviour rules

These replace the earlier "nothing changes" claim; each one is a change or a guard the
implementation must have.

1. No click moves the focus. Buttons on the strips (approval, held settings), the review bar,
   the cards and the What's new banner stay Tab stops, but `pressable` today calls
   `track_focus` with no `prevent_default`, so a click would focus the button and take the focus
   from the grid or from a field being edited. These buttons use a variant of `pressable` that
   calls `window.prevent_default()` on left mouse down, as the stock `Button` does. Enter and
   Space on a focused button still activate it.
2. Review popover buttons are not Tab stops and never take the focus: they are built with
   `button_face` and an `on_click`, with no `track_focus`. The grid keeps the focus (Tab moves
   cells); the keys are Alt+J and Alt+K, written in the labels and tooltips.
3. `release_focus_from_bar` restores the previous focus when `bar.contains_focused(window, cx)`,
   not only when the bar itself is focused, so a focused button inside the strip does not strand
   the focus when the strip closes.
4. A strip that takes the focus by itself (`take_focus_for_bar`: `AgentApproval`,
   `HeldSettings`) draws its `inset_focus` line whenever it holds the focus itself, even after a
   mouse input. Reason: the focus moved without the user and Enter and Esc now act on it. This is
   the one exception to the keyboard-only ring; buttons inside it keep the keyboard-only ring.
5. Every shortcut tooltip stays: the card buttons, the What's new buttons, the error menu rows,
   the status bar restart item, the new Find close.
6. The Find close is the only new Tab stop, and it is last.
7. `severity_icon` change reaches the Messages list, Paste Special warning and status bar
   notice (row 4b).

## Exceptions, stated

- A. Agent review bar, amber bar (4 px, `PENDING_COLOR`, `#d9a03f`): it is the legend of the amber
  outline and stripe the grid draws on pending cells. The bar text says what changed, so colour
  is not alone. Contrast of the amber against `row_wash` is about 2.1:1 in Light (2.3:1 on
  white), under 3:1; accepted because it only reinforces the text and must match the grid mark.
  Dark about 7.7:1, High Contrast about 8.3:1.
- B. Error tag `!`: stays `#ffc000` with `#111111` and a `#8a6d00` line (High Contrast black with
  `#ffff00`). It is a grid mark and copies Excel's smart tag; the `!` and its accessible label
  carry the meaning. Not focusable, as today (Alt+Shift+F10 opens the menu).
- C. Progress bar and note body (code blocks, quotes) stay stock, as the calm-style README does
  for `Slider` and `ColorSelect`.
- D. Settings window segmented controls (`controls::segmented`) and the AI page buttons keep the
  stock look; the issue lists only the chosen-option border.

## Keyboard focus

A thin ring only on keyboard focus (`InputMode`), none after a click; text fields keep their
focus line always; the one exception is rule 4.

- Buttons: primary `gap_focus` (1 px gap in the surface under it: `row_wash` on a strip,
  `dialog_bg` on a card), secondary and Square `flush_focus`.
- Cards: `flush_focus` with `keyboard_border` (High Contrast: white 1 px border plus the yellow
  ring, the same as every button there, so one yellow everywhere). Strips: `inset_focus`.
- Links: `flush_focus` on the pane fill. Mode cards: `gap_focus(title_bar)`. What's new pane:
  `inset_focus` on the scroll region.
- Error menu: opens with the focus on the menu, Up/Down/Home/End/Enter/Esc as today; the
  highlighted row is the focus signal.
- High Contrast: `#ffff00` ring, 1 px black gap, no halo, white 1 px rules, no shadows.

## Excel parity

Names, order and shortcuts stay as Zenkai has them. Excel's Find and Replace is a dialog and
its sheet rename is in place on the tab; Zenkai's bars already differ and #476 does not move
them. The Find close gives the bar the Close button the Excel dialog has.

## Decisions for the PR

- Cards and strips lose the green, amber and red icon colours; only the error icon is coloured.
- `Antes:`/`Ahora:` lose red and green (strike and label stay).
- The Find close is a real button: one new string, `find.close`; everything else reuses strings.
- Style cards under the mode cards: follow-up.

## Not verified without compiling

The boards are HTML approximations. Card elevation plus ring, `inset_focus` on a strip with
opaque child buttons, the `prevent_default` on mouse down, and the left bar of `list_option`
need a look in the staging exe.
