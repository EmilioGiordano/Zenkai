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
  merged cells, narrow-column clipping, rotated numbers, filtered and
  whole-column selections, mixed selections, empty cells and 0°.
- `Keyboard.html`: full Tab order in the menu and the dialog, palette path,
  F4, undo, accelerators (none, as in every Zenkai dialog), the default button
  ring, focus after every step, and the screen reader names and roles.
- `Notices.html`: refusals and results as non-modal cards (remove-duplicates
  rule). Read-only, still-calculating, invalid degrees, background progress
  with Cancel and rollback, empty and silent success, and every new string in
  English and Spanish.
- `Spanish.html`: the menu, the dialog and a notice in Spanish, to check
  string lengths and the informal register of `es.properties`.
- `Roundtrip.html`: xlsx `textRotation` to screen to file, the kept cases, and
  the staging test row.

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
3. **Alignment is the third tab, appended after Font** (Number, Font,
   Alignment), not in Excel's tab order (Number, Alignment, …), so the two
   just-shipped tabs keep their order and Ctrl+Tab paths. Title
   `Format Cells: Alignment`; body shares the 408 px dialog body.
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
   `notice.rotation_cancelled`.
9. **Large ranges run in the background** with the existing progress pill and
   Cancel, which rolls everything back with no undo step. Threshold: more
   than 200,000 cells in the selection (To confirm).
10. **Pressed look is the existing fill-only look**, same as part 1; no new
    notice strings beyond degrees, cancel and progress (all else reused).
11. **Dropdown values reuse the catalog strings** (`Centrar`, `Alinear en la
    parte inferior`), not Excel's dialog nouns (`Bottom`); flagged below.

## For the implementer

- Actions `RotateCCW`, `RotateCW`, `RotateVerticalText`, `RotateUp`,
  `RotateDown`, `FormatCellsAlignment` in `actions.rs`; handlers in `view.rs`
  next to `AlignTop`; palette Format group; keymap command list; the
  `swallow` list in `view/chat_dock.rs` next to `AlignLeft`.
- `CellStyle` gains a rotation (`Rotation`: off / degrees −90..90 / stacked);
  `StyleChange::Rotation(..)` goes through `style()` so `last_style` makes
  F4 repeat it. Dialog OK writes only touched controls, like the Font tab.
- `FormatTab::ALL` gains `Alignment` after `Font`; `FormatCellsAlignment`
  opens `Ctrl+1`'s dialog on it (existing `FormatCells` keeps last-used tab).
- Strings, both locale files (tables in `Alignment.html`, `Notices.html`,
  `Spanish.html`): `toolbar.orientation`, `orientation.*` (5 presets +
  format row), `palette.rotate_*`, `palette.format_cells_alignment`,
  `format.tab.alignment`, `format.title.alignment`, `format.align.*`,
  `notice.invalid_degrees`, `notice.rotation_cancelled`, `busy.rotating`,
  `plan.rotation_degrees|stacked|none`. No `#[allow]`; `cargo fmt` + clippy
  clean.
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
4. Dialog dropdown values: catalog strings (`Centrar`, `Alinear en la parte
   inferior`) or Excel's dialog nouns (`Center`, `Bottom`)?
5. AutoFit row height with rotated text: stays as today (board) or grows?
