# Vertical alignment and Shrink to fit (issue #382, part 1 of 2)

Design for the toolbar buttons Align top, Align middle, Align bottom and Shrink to fit, how
the grid paints them and how they round-trip in xlsx. Text rotation is part 2 and is not
drawn here. Same tokens, themes and level of detail as `format-painter`, `autosum` and
`remove-duplicates`. Open the HTML files in a browser; there is no script in them.

## Files

- `Main.html`, `Light.html`, `HighContrast.html`: the main path in the three themes.
- `Shrink.html`: every Shrink to fit case in the grid (empty and filled neighbour, fits,
  numbers, very narrow column, merged cell, grid zoom 150%).
- `Wrapped.html`: wrapped text taller than its cell, by vertical alignment.
- `Exclusive.html`: Wrap text and Shrink to fit exclude each other, with undo.
- `Mixed.html`: a mixed selection and one-step undo.
- `States.html`: button states in each theme, tooltips, accessible names, palette entries,
  every new string (toolbar, palette, agent plan) in English and Spanish.
- `Keyboard.html`: Tab order, palette path, F4, undo, actions and shortcuts.
- `Notices.html`: refusals, empty states, file values the group cannot show, status bar.
- `Roundtrip.html`: xlsx attribute to screen to file, and the staging test row.
- `Spanish.html`: Spanish tooltips and palette.
- `Narrow.html`: the toolbar width this adds.

## Decisions where Excel had to be interpreted

1. **Four toolbar buttons, no new dialog.** Vertical alignment is three buttons right after
   the horizontal ones, behind a separator. Shrink to fit is a toggle after Wrap text.
   Excel has no Shrink to fit ribbon button (it is a checkbox in Format Cells, Alignment);
   Zenkai's Ctrl+1 dialog is number-only, so the button is the only place to reach it. The
   Alignment tab belongs with part 2 (rotation).
2. **Top, Middle and Bottom are a radio group** named Vertical alignment (accessible names
   "radio button 1 of 3, selected"). Exactly one is selected, except when the file holds
   Justify or Distributed (decision 7). Selecting the selected one changes nothing and adds
   no undo step. Each button stays a tab stop. Shrink to fit is a toggle button.
3. **Shrink to fit is a toggle read from the active cell**, applied to the whole selection,
   like Wrap text. It is a `StyleChange` value (on or off), so F4 repeats it as the last
   formatting, as Excel does.
4. **Wrap text and Shrink to fit exclude each other**: turning one on turns the other off
   for the selection, silently, in one undo step. The row height Wrap grew is kept when
   Wrap is turned off, as Excel does.
5. **Shrink rule.** Available width = cell (or merged) width minus the 6 px padding each
   side, at the current zoom. Scale = min(1, available / shaped width); never enlarges;
   never wraps; never overflows into a neighbour. **No minimum scale**, as in Excel.
   Numbers: the shorter General spellings are tried first (as today), and if the number
   still does not fit it is scaled instead of showing `####`. Alignment still applies. The
   stored font size is untouched.
6. **Wrapped text taller than the cell follows the vertical alignment** (Top keeps the
   start, Middle cuts both ends, Bottom keeps the end), as Excel. Today the grid pins the
   block to the top; this task fixes it (`Wrapped.html`).
7. **Justify and Distributed from a file**: none of the three buttons is selected, the
   value is kept on save and drawn as today. Selecting a button replaces it. The `VAlign`
   type has no such value, so the type needs variants (or an unrepresentable marker) in
   `crates/types` for the toolbar to tell.
8. **A cell with both `wrapText` and `shrinkToFit`** (Excel's dialog cannot produce it):
   drawn wrapped, both buttons pressed, both flags kept on save until the user presses a
   button. This is a data-preserving decision; it was not checked in Excel and is not
   claimed as parity.
9. **No default shortcuts**, as in Excel (ribbon sequences only, which Zenkai does not
   have). Reachable by Tab, the palette (Format group) and the user's own binding.
10. **Pressed look is the existing fill-only look** of the align buttons. No border is
    added and no existing button changes.
11. **No new notice.** Read-only and still-calculating reuse the existing strings.
12. **Toolbar width** grows from 1080 to 1238 px. Accepted here; an overflow menu is a
    separate task.

## For the implementer

- Actions `AlignTop`, `AlignMiddle`, `AlignBottom`, `ToggleShrinkToFit`: `actions.rs`,
  handlers in `view.rs`, palette Format group, the keymap command list, and the
  `swallow` list in `view/chat_dock.rs` next to `AlignLeft`.
- `StyleChange` gains `VAlign(VAlign)` and `ShrinkToFit(bool)`. Both go through `style()`
  so `last_style` makes F4 repeat them. `ShrinkToFit(true)` clears wrap and `Wrap(true)`
  clears shrink inside the engine `apply_style`, so each is one undo step.
- Strings, both locale files (tables in `States.html`): `toolbar.align_top|middle|bottom`,
  `toolbar.shrink_to_fit`, `toolbar.vertical_alignment`, `palette.align_top|middle|bottom`,
  `palette.shrink_to_fit` (not `palette.shrink_font`, which is Decrease font size).
- Agent tools: `crates/agent/src/tools/write.rs` describes each `StyleChange` with a
  `plan.*` string; add `plan.align_top`, `plan.align_middle`, `plan.align_bottom`,
  `plan.shrink_on`, `plan.shrink_off` in en and es, and the match arms.
- Icons (bundled Lucide set; confirm the `IconName` variant names at compile time):
  `align-vertical-justify-start|center|end`, `shrink`.
- Engine: the vendored `Alignment` has no `shrink_to_fit` and the vendor import and export
  do not read or write `shrinkToFit`, so a file with it loses it today. That, a
  `CellStyle` field and the `VAlign` writes are engine work.
- Paint: shape once to measure, reshape at the scaled size only for cells that overflow;
  a shrink cell must not set the right-overflow flag; wrapped blocks use the same vertical
  origin as single lines without the `.max(top)` clamp. Per-frame work stays proportional
  to the visible cells.
- Radio semantics depend on what `gpui_kit` `Button` can expose to the platform
  accessibility layer. If it has no radio role, the group name and "1 of 3, selected" go in
  the accessible label; report it if neither is possible.

## Out of scope

- Text rotation and Text Orientation, the Alignment tab of Format Cells, indent, Fill,
  Justify and Distributed buttons, reading order: part 2 or later.
- A toolbar overflow menu.
- Restyling the pressed state of existing buttons.

## Open points

1. Verify in Excel what happens to a cell with both `wrapText` and `shrinkToFit` in the
   file; decision 8 is only the data-preserving reading.
2. The types change for Justify and Distributed (decision 7) touches `crates/types`, which
   other crates read; the engine implementer owns the exact shape.
