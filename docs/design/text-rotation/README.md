# Text rotation (issue #418, part 2 of 2)

Design for text orientation: the toolbar Orientation menu, the Format Cells
Alignment tab (Orientation dial, Degrees, Vertical text), how the grid paints
rotated and stacked text and how it round-trips in xlsx (`textRotation`,
255 for stacked). Builds on part 1 (`vertical-align-shrink`), which owns the
four toolbar buttons it sits next to. Open the HTML files in a browser; there
is no script in them. Same tokens, themes and level of detail as
`remove-duplicates`, `paste-special` and `vertical-align-shrink`.

## Files

- `Main.html`, `Light.html`, `HighContrast.html`: the main path in the three
  themes. Toolbar Orientation menu open on B3 (45°), rotated headers in the grid.
- `Alignment.html`: the Format Cells Alignment tab (Text alignment, Text
  control, Orientation dial + Degrees + Vertical text), with its string table.
- `States.html`: every grid state. 90° vs stacked, Wrap/Shrink with rotation,
  merged cells, narrow-column clipping, rotated numbers, filtered selections,
  whole column B on empty cells and after typing, a protected sheet, mixed
  selections, empty cells and 0°.
- `Keyboard.html`: every step with its focus drawn: grid, toolbar button, the
  full five-preset menu, palette rows, the 10 dialog Tab stops one frame each,
  Left/Right on the tab strip, Vertical text skipping the dial, where focus
  lands after closing; actions, shortcuts and screen reader names.
- `Notices.html`: refusals as Warning cards, results as status bar text
  (remove-duplicates rule), all in Dark, Light and High Contrast. Read-only,
  still-calculating, invalid degrees in the real dialog (in place, OK enabled),
  the buttonless pill with its wording per selection (column, columns, rows,
  whole sheet), the cancel status line, the palette Cancel row with search box
  and group header, and every new string in English and Spanish.
- `Spanish.html`: the full menu, the dialog (normal and with invalid degrees
  inline), the pill and palette in Spanish, to check string lengths and the
  informal register of `es.properties`.
- `Roundtrip.html`: xlsx `textRotation` to screen to file, the kept cases, the
  dialog state of a kept 181 to 254 value in three themes, and the staging
  test row.

## Decisions (choices the issue leaves open, chosen as close to Excel as possible)

1. **Entry points: toolbar menu + Alignment tab + palette, nothing else.**
   An Orientation menu button after Shrink to fit (same group, no new
   separator) with Excel's five presets in Excel's order, then
   Format Cell Alignment… which opens Format Cells on the new tab. Five
   palette entries in the Format group plus Format cells: Alignment….
   No context-menu row, no ribbon (Zenkai has none), no default shortcuts.
2. **Presets are Excel's exact five.** Angle Counterclockwise 45°,
   Angle Clockwise −45°, Vertical Text stacked (255), Rotate Text Up 90°,
   Rotate Text Down −90°. The check follows the active cell; mixed selections
   check nothing.
3. **Alignment is the second tab, in Excel's order** (Number,
   Alignment, Font). `Ctrl+Tab` / `Ctrl+PageDown` cycle forward,
   `Ctrl+Shift+Tab` / `Ctrl+PageUp` cycle back. Title
   `Format Cells: Alignment`; the dialog is 560 px wide (`DIALOG_WIDTH`), as the boards draw it.
4. **Degrees is −90 to 90, whole degrees.** Spinner and arrow keys step ±1;
   PgUp/PgDn step ±15; both `.` and `,` parse; the value rounds to the
   nearest whole degree. Dial and field move together; Vertical text dims and
   skips both until unchecked, which restores the previous degrees.
5. **Rotation never resizes anything.** No row-height or column-width change,
   no spill into neighbours: clipped to the cell (or the merged bounds),
   as in Excel. Shrink scales to the unrotated fit, then rotates; Wrap
   rotates the wrapped block as one piece; row height still comes only from
   Wrap. Part 1's Wrap/Shrink exclusion is unchanged; rotation is independent
   of both.
6. **Rotated numbers never show `####`.** Drawn clipped like any rotated text
   (flagged in To confirm; the alternative keeps today's `####` rule).
7. **Only touched settings apply** (Font tab rule). Mixed selections and
   file-only values (Justify, Distributed, out-of-range `textRotation`)
   open blank/dashed/hidden-needle, change nothing unless touched, and are
   kept byte-identical on save. No notice: an undrawable value is data.
8. **One undo step per apply; F4 repeats it.** Presets, dialog OK (including
   any Wrap/Shrink side effect), and Cancel-rolled-back background runs
   follow part 1. Success is silent (`Ready`); Cancel reports
   `notice.rotation_cancelled` as status bar text, never a card.
9. **Large ranges run in the background** with the existing pill (spinner
   and text only: no button, no focus, no counts; editing blocked). Cancel
   is the palette command plus `Esc` in the grid, and rolls everything back
   with no undo step. Threshold: more than 200,000 cells in the selection
   (To confirm).
10. **Pressed look is the existing fill-only look**, same as part 1; no new
    notice strings beyond degrees, cancel and progress (all else reused).
11. **Dropdown values use Excel's dialog words in each language**: Bottom,
    Center, Top in English; Inferior, Centrar, Superior in Spanish. New
    catalog keys `format.align.h_*` / `format.align.v_*` cover them where
    the existing strings differ (e.g. `Alinear en la parte inferior`).
12. **The dial follows Excel**: it pivots on the left, 0 points right,
    +90 straight up, −90 straight down, with tick marks. The needle and
    the sample text turn together. Invalid degrees refuse in place once:
    OK stays enabled, validation runs on blur or OK, a single inline
    `role=alert` announces it, focus returns to Degrees.
13. **The tab strip is the first Tab stop** (focus opens there); the single
    dialog order is tab strip, Horizontal, Vertical, Wrap, Shrink, dial,
    Degrees, Vertical text, Cancel, OK. Presets are radio menu items; the
    check stays on the cell's value until `Enter`.

## For the implementer

- Actions `RotateCCW`, `RotateCW`, `RotateVerticalText`, `RotateUp`,
  `RotateDown`, `FormatCellsAlignment` in `actions.rs`; handlers in `view.rs`
  next to `AlignTop`; palette Format group; keymap command list; the
  `swallow` list in `view/chat_dock.rs` next to `AlignLeft`.
- `CellStyle` gains a rotation (`Rotation`: off / degrees −90..90 / stacked);
  `StyleChange::Rotation(..)` goes through `style()` so `last_style` makes
  F4 repeat it. Dialog OK writes only touched controls, like the Font tab.
- `FormatTab::ALL` gains `Alignment` between `Number` and `Font`;
  `FormatCellsAlignment` opens `Ctrl+1`'s dialog on it (existing
  `FormatCells` keeps last-used tab).
- Strings, both locale files (tables in `Alignment.html`, `Notices.html`,
  `Spanish.html`): `toolbar.orientation`, `orientation.*` (5 presets +
  format row), `palette.rotate_*`, `palette.format_cells_alignment`,
  `format.tab.alignment`, `format.title.alignment`, `format.align.*`
  (incl. new `h_general|left|center|right|across`,
  `v_top|center|bottom`), `notice.invalid_degrees`,
  `notice.rotation_cancelled`, `busy.rotating`, `busy.rotating_column`,
  `plan.rotation_degrees|stacked|none`, `palette.cancel_rotation`. The dial
  and needle use theme tokens (`--needle`: Dark `#e6b450`, Light `#8a6d1b`,
  HC `#ffff00`). No `#[allow]`; `cargo fmt` + clippy clean.
- Engine: read/write `textRotation` per `Roundtrip.html` (0/absent = off,
  1..90 as-is, 91..180 = 90 − value, 255 = stacked; 181..254 kept, drawn
  flat); new alignment path in `apply_style` next to `alignment.vertical`.
- Paint: rotate the shaped line around the cell origin (stacked = upright
  vertical line, not 90°); never set the right-overflow flag on rotated
  cells; per-frame work stays proportional to the visible cells. Radio/dial
  semantics depend on what `gpui_kit` exposes; if a control has no slider or
  spinbutton role, the name and value go in the accessible label (part 1
  precedent).
- Icons: bundled Lucide set for the Orientation button (confirm the
  `IconName` variant at compile time); the mock's tilted-A glyph is
  illustrative.

## Out of scope

- Merge cells, text direction, Justify/Distributed/Fill buttons, indent,
  reading order.
- A toolbar overflow menu (the bar grows by one button; part 1 accepted this).
- Context-menu rows for orientation; superscript/subscript style choices.
- AutoFit row height aware of rotation (stays as today).

## To confirm

1. Rotated numbers: clipped (board) or today's `####` rule when they do not fit?
2. Background threshold of 200,000 cells: keep, or the engine implementer
   sets it from measurement?
3. Degrees rounding and the ±15 PgUp/PgDn step: keep, or fractional degrees?
4. AutoFit row height with rotated text: stays as today (board) or grows?
5. Excel's Orientation group uses a stacked Text box, not a Vertical text
   checkbox: keep the checkbox (board) or match Excel?
6. Replacing an out-of-range `textRotation` of 181 to 254 on change is
   silent (drawn in `Roundtrip.html`): keep it silent or warn first with counts?
7. Left and Right on the dialog tab strip select the previous or next tab and
   stop at the ends (no wrap), Home and End jump: Excel's behaviour as best
   known.
8. A protected or locked sheet: Zenkai does not enforce protection today, so
   rotation applies like Bold (`States.html`); Excel refuses to format locked
   cells.
9. Selecting a whole row (16,384 cells) or up to 12 rows runs at once, no pill;
   13 rows or one whole column goes to the background (`Notices.html`).

## Round 2 map (strict review of round 1, every finding drawn)

| # | Finding | Answered on |
|---|---------|-------------|
| 1 | Two contradictory Tab orders (10 vs 9 stops) | `Alignment.html` badges fixed to the single 9-stop order; `Keyboard.html` step 5 repeats it |
| 2 | Mixed selection, Vertical-checked dimming, Wrap/Shrink exclusion prose-only | `Alignment.html` drawn states: mixed, Vertical-checked, exclusion |
| 3 | Dialog Dark-only, needle hard-coded | `Alignment.html` Light + High Contrast dialogs, `--needle` token |
| 4 | Lists drawn closed only; Fill/Justify/Distributed/Indent unstated | `Alignment.html` open lists + omission note |
| 5 | Boards draw Center/Bottom vs decision 11 catalog reuse | Decision 11 now Excel's own words; `Alignment.html` + `Spanish.html` draw Bottom/Center and Inferior/Centrar/Superior with new keys |
| 6 | Invalid degrees inline slot vs Warning card | `Notices.html` Warning card over the dialog, focus back on Degrees |
| 7 | Pill lacks focused Cancel, Esc, counts, whole-column run | `Notices.html` focused Cancel, cell counts, Esc path, whole-column pill |
| 8 | Spanish three dots vs ellipsis | `Spanish.html` + `Notices.html` use … everywhere |

## Round 3 map (strict review of round 2, every finding drawn)

| # | Finding | Answered on |
|---|---------|-------------|
| 1 | Pill Cancel button, focus ring, percent and counts | Pill redrawn with spinner + text only, no button/focus/counts; palette `Cancel background rotation` row drawn (`Notices.html`, new key `palette.cancel_rotation`) |
| 2 | Rotation cancelled as Info card | Status bar text only, in English and Spanish (`Notices.html`, `Spanish.html` pill) |
| 3 | Dial contradicts itself, no 0/±90 marks, Keyboard step 6 disagrees | Excel dial: left pivot, 0 right, +90 up, −90 down, ticks; needle and Text turn together at 45° (`Alignment.html`, `Spanish.html`); step 6 rewritten (`Keyboard.html`) |
| 4 | Badges offset, clipped footer, OK ring missing | Window 640 px, default ring on OK (`Alignment.html`); badge placement was still wrong and is redone in round 4 |
| 5 | Order skips the tab strip, dial after Degrees | Tab strip is stop 1 with opening focus; dial (6) before Degrees (7): 10-stop order (`Alignment.html`, `Keyboard.html`) |
| 6 | Keyless `(cleared by Wrap)` string, dimmed-but-enabled box, mixed Wrap/Shrink undrawn | String removed, cleared box undimmed, mixed mini shows dash Wrap/Shrink (`Alignment.html`) |
| 7 | Dim/dash and notices Dark-only | Dim + dash minis in Light and High Contrast; Warning icon `#facc15` on Light (`Alignment.html`, `Notices.html`) |
| 8 | Double announce (slot + card), keyless slot string | Single inline `role=alert`, OK enabled, validate on blur or OK (`Notices.html`) |
| 9 | Menu not anchored; Light same; HC drops two presets | Menu under the Orientation button; full 6-row menu in all themes (`Main.html`, `Light.html`, `HighContrast.html`) |
| 10 | Spanish hyphen-minus, card without icon/Copy/close, counts in Spanish separators | Minus sign, full card header, `palette.cancel_rotation` key, Spanish pill without counts (`Spanish.html`, `Notices.html`) |
| 11 | Step 3 vs caption on the check; Vertical `1 of 5`; presets not radio | Check stays until `Enter`; Vertical `1 of 3`; `menu item radio` roles plus tab row (`Keyboard.html`) |
| 12 | Filtered row drawn visible-dimmed; merged/narrow overlap; 200 px narrow | Hidden row collapses with split outline; 80 px columns (`States.html`) |
| 13 | Stacked Text box vs checkbox; silent 181–254 replacement | `To confirm` 5 and 6 above |

## Round 4 map (strict review of round 3, every finding drawn)

| Severity | Finding | Answered on |
|----------|---------|-------------|
| High | Spanish invalid degrees was a Warning card, against decision 3 | `Spanish.html` draws the Spanish dialog with the in-place `role=alert` line, OK enabled, no card |
| Medium | Tab-order badges on labels and group titles, not on controls | `Alignment.html` badges are children of their controls (tab, both lists, both checkboxes, dial, Degrees, Vertical text, Cancel, OK); checked in a headless Edge render |
| Medium | Invalid degrees a stripped mini box, Dark only | `Notices.html` draws it in the real full dialog in Dark, Light and High Contrast, plus the Tab-away (blur) variant |
| Medium | Pill, column pill, cancel line, palette row Dark only; broken nesting | `Notices.html` rebuilt with closed figures; pill, cancel line, palette row, read-only and still-calculating cards in all three themes |
| Medium | Tab order and per-step focus prose only; menu showed 3 presets | `Keyboard.html` draws F1 to F4 and D1 to D10 frames, the full five-preset menu, Left/Right and focus after closing |
| Low | Pill names a column only; palette row lacks search box and group | `Notices.html` wording for rows, columns and Select All with a threshold table; palette with search box and Format header; new keys `busy.rotating_rows|columns|sheet` |
| Low | 45 degrees Text sample on +90 tick, needle clipped, 9 px tick contrast | `Alignment.html` and `Spanish.html`: dial 100 px tall, sample rides beside the needle, 10 px `--tick` token (Light 6.6:1) |
| Low | Menu 12 px left of its button; tooltip over an open menu | `Main.html`, `Light.html`, `HighContrast.html`: menu flush under the button (measured in a render), tooltip only on the closed button |
| Low | README 408 px and stale rows 9 to 12 | Decision 3 says 560 px; stale rows removed from the Round 3 map |
| Low | Kept 181 to 254 replacement only in prose | `Roundtrip.html` draws the dialog state in three themes; still in To confirm 6 |
| Low | Whole column on empty cells and protected sheet undrawn | `States.html` whole column empty and typed, protected sheet with the existing Warning card; To confirm 8 and 9 |
