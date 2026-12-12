# Calm style for panels, cards and popovers (issue #476, part 3 of #473)

Applies `docs/design/calm-style/README.md` to the surfaces #474 and #475 left with the old
look. Nothing here is a new control, command or shortcut: layouts, button names, shortcuts
and tab order stay as they are. Every colour below is a `Calm` token (`crates/app/src/calm.rs`),
so all 15 palettes work; the tokens and their Dark, Light and High Contrast values are the
ones listed in the calm-style README and are not repeated here.

## Files

| File | Contents |
| --- | --- |
| `Dark.html`, `Light.html`, `HighContrast.html` | Before and After of every surface in that theme, Spanish strings, plus a strip with the keyboard and rest states |

Before is what the code draws today (stock gpui-component tokens: `secondary` fills,
`border`, `accent`, `primary`, `ring`, `warning`, `success`), an approximation of the real
pixels. After uses only the calm tokens.

## Surfaces and decisions

| # | Surface | Today (file, function) | Decision |
| --- | --- | --- | --- |
| 1 | Agent review bar | `view/agent_review.rs` `render_agent_review` | Same card shape, fill `row_wash`, 1 px `hairline` outline, buttons `dialog_button` Compact, `Conservar todo` stays the primary. Amber bar kept (exception A). |
| 1 | Agent review popover | `view/agent_review.rs` `render_review_popover` | Floating shell: `dialog_bg`, 1 px `hairline_strong`, radius 8, padding 12, calm elevation. `Antes:` in `muted_text` struck through, `Ahora:` in `ink` semibold (the red and green go: the labels and the strike already carry the meaning). Compact buttons, `Conservar` primary. |
| 2 | Agent calls, write approval | `view/agent_calls.rs` `render_agent_approval` | Full-width strip: fill `row_wash`, bottom `hairline`, Compact buttons, `Rechazar` stays primary. Detail and sample lines in `muted_text`. |
| 3 | Settings gate | `view/settings_gate.rs` `render_held_settings`, `settings_window/info.rs` `held_text`, `held_banner` | Same strip as 2 (banner in Settings: same fill, radius 10). `⚠` in `ink`; the failure line in `danger_text` with its `⚠`. `No permitir` primary. |
| 4 | Notice and update cards | `view/notice_card.rs` `render_notice_card`, `severity_icon`; `view/update_cards.rs` `download_heading`, `later_button`, `button_row`, `download_parts`, `restart_status` | Card = calm shell with padding 16 and gap 10, radius 10. Buttons Compact: `Copiar` secondary with its label, `Cerrar` Square, `Ver todo`, `Más tarde`, `Novedades`, `Cancelar` secondary, the one action (`Actualizar ahora`, `Reiniciar ahora`, `Abrir Releases`, `Abrir getzenkai.com`, `Reintentar`) primary. Icons: only error is coloured (`danger_text`); info `muted_text`; warning, check and download `ink`. Progress bar stays the stock `Progress`. Status-bar `restart_status` text: `primary_bg` instead of `theme.primary`. |
| 5 | What's new | `view/whats_new.rs`, `whats_new/render.rs` `render_banner`, `render_line`, `render_message`, `render_section`, `render_links`, `render_older`, `Render for NotesView` | Banner like a strip (fill `row_wash`, bottom `hairline`) with Compact buttons. The 2 px `ring` border of the pane goes; keyboard focus is `Calm::inset_focus` on the scroll region only. Links: `ink`, underlined (not colour alone), opaque `dialog_bg`, keyboard ring `flush_focus`. `hairline` between versions. `⚠` line in `muted_text` with `⚠` in `ink`. `Buscar actualizaciones` is a Standard secondary. Note body drawing (`whats_new/draw.rs`) is untouched. |
| 6 | Settings window, chosen option | `settings_window/controls.rs` `mode_cards`, call site `settings_window/page.rs` (about line 319) | Ghost `Button.selected` and the 2 px `primary` border go. Each card is a pressable `div`: thumbnail border 1 px `control_border`; hover wash `row_wash` and border `border_hover`; chosen = wrapper fill `secondary_active`, thumbnail border `ink`, label `✓ name` semibold. High Contrast: border 2 px always, chosen `#ffff00`. The width never changes on choosing. Keyboard: `gap_focus(dialog_bg)`. `mode_cards` needs the `Window` for `keyboard_focus` and `stop_of`. |
| 7 | Sheet rename | `view.rs` `render_rename` | In the code it is a bar above the sheet tabs, not a popover; place and keys unchanged (Enter applies, Esc cancels, `CloseRename`). Strip with top `hairline`, `text_field` 30 px (focus shown always), label `ink`, hint `muted_text` 12 px. |
| 8 | Find/Replace | `view.rs` `render_find` | Strip with bottom `hairline`. Both inputs through `text_field` (30 px); `Reemplazar todo` Compact secondary; status `muted_text` 12 px; the close `✕` becomes a Square button with an accessible name and a Tab stop (Excel's Find dialog has Close). Needs a focus handle for it in `find.rs` `FindBar`. |
| 9 | Error-convert popup | `view/error_convert_render.rs` `render_error_menu`, `error_menu_row` | Popup list frame: `dialog_bg`, `hairline_strong`, radius 8, padding 4, calm elevation, 236 px wide. Header `muted_text` 12 px, divider `hairline`. Rows 26 px through `list_option`: keyboard row `secondary_active` plus 2 px `ink` left bar (HC: `focus_border` ring), pointer row `row_wash` only. `theme.accent` and `inset_focus_ring` leave this file; the toolbar keeps `inset_focus_ring`. Tag keeps its colours (exception B). |

New helpers expected in `calm.rs`, built from existing tokens only: `band` (strip fill and
rule: `row_wash` with a `hairline` rule in Dark and Light, `dialog_bg` with a white rule in
High Contrast) and `float` (the calm shell without its 20 px padding, for cards and
popovers).

## Exceptions, stated

- A. Agent review bar, amber bar (4 px, `PENDING_COLOR`, `#d9a03f`): it is the legend of the
  amber outline and stripe the grid draws on pending cells (`zenkai_grid::paint`). The text of
  the bar states what changed, so colour is not alone; changing its hue would cut the link
  with the grid.
- B. Error tag `!`: stays `#ffc000` with `#111111` and a `#8a6d00` line (High Contrast black
  with `#ffff00`). It is a grid mark and copies Excel's smart tag; the `!` and its accessible
  label carry the meaning. Not focusable, as today (Alt+Shift+F10 opens the menu).
- C. Progress bar and note body (code blocks, quotes) stay stock, as the calm-style README
  does for `Slider` and `ColorSelect`.

## Keyboard focus

One rule, from calm-style: a thin ring only on keyboard focus (`InputMode`), none after a
click; text fields keep their focus line always.

- Buttons: primary `gap_focus` (1 px gap in the surface under it: `row_wash` on a strip,
  `dialog_bg` on a card), secondary and Square `flush_focus`.
- Cards and strips that own the focus (`NoticeCard`, `AgentApproval`, `HeldSettings`): card
  `flush_focus` with `keyboard_border`; strips `inset_focus` (they had no visible focus at all
  while Enter and Esc acted on them).
- Links and mode cards: as above. The pane of What's new: `inset_focus` on the scroll region.
- Review popover: its buttons are pointer targets that do not take the focus (the grid keeps
  it, Tab moves cells); the keys are Alt+J and Alt+K, written in the labels.
- Error menu: opens with the focus on the menu (`error_focus`), Up/Down/Home/End/Enter/Esc as
  today; the highlighted row is the focus signal.
- High Contrast: `#ffff00` ring, 1 px black gap, no halo, white 1 px rules, no shadows.
- Every surface keeps its current tab order, shortcuts and `key_context`; the only new Tab
  stop is the Find bar Close button.

## Excel parity

No behaviour changes. Names, order and shortcuts stay as Zenkai has them. Excel's Find and
Replace is a dialog and its sheet rename is in place on the tab; Zenkai's bars already differ
and #476 does not move them.

## Decisions for the PR

- Cards and bars lose the green, amber and red icon colours; only the error icon is coloured.
  A warning is still a triangle with the word `Aviso`. Easy to bring back for warnings.
- `Antes:`/`Ahora:` lose red and green (strike and label stay).
- The close of the Find bar becomes a real button with a name. This needs one new string,
  `find.close` (`Close`, `Cerrar`); everything else reuses current strings.
- Settings window segmented controls (`controls::segmented`) and the AI page buttons keep the
  stock look: the issue lists only the chosen-option border.

## Not verified without compiling

The boards are HTML approximations. Elevation plus ring on the card, `inset_focus` on a strip
with opaque child buttons, and the left bar of `list_option` need a look in the staging exe.
