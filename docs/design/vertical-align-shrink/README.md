# Vertical alignment and Shrink to fit (issue #382, part 1 of 2)

Design for the toolbar buttons Align top, Align middle, Align bottom and Shrink to fit, how
the grid paints them and how they round-trip in xlsx. Text rotation is part 2 and is not
drawn here. Same tokens, themes and level of detail as `format-painter`, `autosum` and
`remove-duplicates`. Open the HTML files in a browser; there is no script in them.

## Files

- `Main.html`, `Light.html`, `HighContrast.html`: the main path in the three themes.
- `Shrink.html`: every Shrink to fit case in the grid (empty and filled neighbour, fits,
  numbers, floor, merged cell, grid zoom 150%).
- `Exclusive.html`: Wrap text and Shrink to fit exclude each other, with undo.
- `Mixed.html`: a mixed selection and one-step undo.
- `States.html`: button states in each theme, tooltips, accessible names, palette entries,
  every new string in English and Spanish.
- `Keyboard.html`: Tab order, palette path, F4, undo, actions and shortcuts.
- `Notices.html`: refusals, empty states, status bar.
- `Roundtrip.html`: xlsx attribute to screen to file, and the staging test row.
- `Spanish.html`: Spanish tooltips and palette.
- `Narrow.html`: the toolbar width this adds.

## Decisions where Excel had to be interpreted

1. **Four toolbar buttons, no new dialog.** Vertical alignment is three set-buttons right
   after the horizontal ones, behind a separator. Shrink to fit is a toggle after Wrap
   text. Excel has no Shrink to fit ribbon button (it is a checkbox in Format Cells,
   Alignment); Zenkai's Ctrl+1 dialog is number-only, so the button is the only place a
   user can reach it. The Alignment tab belongs with part 2 (rotation) and is not built.
2. **Set, not toggle, for the vertical buttons**, like the three horizontal buttons today.
   The active cell decides which one is pressed; a cell with no explicit setting is Bottom,
   so exactly one of the three is always pressed.
3. **Shrink to fit is a toggle read from the active cell**, applied to the whole selection,
   like Wrap text. It is not repeated by F4. The vertical buttons are repeated.
4. **Wrap text and Shrink to fit exclude each other**: turning one on turns the other off
   for the selection, silently, in one undo step. The row height Wrap grew is kept when
   Wrap is turned off, as Excel does.
5. **Shrink rule.** Available width = cell (or merged) width minus the 6 px padding each
   side, at the current zoom. Scale = min(1, available / shaped width); never enlarges;
   never wraps; never overflows into a neighbour. Numbers: the shorter General spellings
   are tried first (as today), and if the number still does not fit it is scaled instead
   of showing `####`. Alignment still applies. The stored font size is untouched.
6. **Floor of 25%** of the font size. Beyond it the line is clipped at the cell edge. Excel
   has no visible floor; an unreadable 1 pt line is worse than a clipped one. See open
   point 3.
7. **Justify and Distributed from a file** are preserved untouched and drawn as today; the
   toolbar shows Align bottom pressed for them (the `VAlign` type has no such value).
8. **Both `wrapText` and `shrinkToFit` in one file cell**: drawn wrapped, both buttons
   pressed, nothing rewritten until the user presses a button.
9. **No default shortcuts**, as in Excel (ribbon sequences only, which Zenkai does not
   have). Reachable by Tab, the palette (Format group) and the user's own binding.
10. **Pressed border.** The pressed fill is under 3:1 against the toolbar, so the pressed
    state carries a 1 px foreground border, as the Format Painter review required.
11. **No new notice.** Read-only and still-calculating reuse the existing strings.

## For the implementer

- Actions `AlignTop`, `AlignMiddle`, `AlignBottom`, `ToggleShrinkToFit`: `actions.rs`,
  handlers in `view.rs`, palette Format group, the keymap command list, and the
  `swallow` list in `view/chat_dock.rs` next to `AlignLeft`.
- Strings: `toolbar.align_top|middle|bottom`, `toolbar.shrink_to_fit`,
  `palette.align_top|middle|bottom`, `palette.shrink_to_fit` in both locale files
  (table in `States.html`). Do not reuse `palette.shrink_font`, which is Decrease font size.
- Icons (all in the bundled Lucide set, confirm the `IconName` variant names at compile
  time): `align-vertical-justify-start|center|end`, `shrink`.
- Engine: the vendored `Alignment` has no `shrink_to_fit` field and the vendor import and
  export do not read or write `shrinkToFit`, so a file with it loses it today. That, a
  `CellStyle` field, a `StyleChange` variant and the `VAlign` writes are engine work.
- Paint: shape once to measure, reshape at the scaled size only for cells that overflow;
  a shrink cell must not set the right-overflow flag. Per-frame work stays proportional
  to the visible cells.

## Out of scope

- Text rotation and Text Orientation, the Alignment tab of Format Cells, indent, Fill,
  Justify and Distributed buttons, reading order: part 2 or later.
- A toolbar overflow menu (see open point 2).
- Agent tools and plan text for the new styles (`plan.*` strings).

## Open points

1. Apply the pressed border to every pressed toggle in the row (Bold, Italic, Underline,
   Align left/center/right, Wrap, Filter) through the shared helper, or only to the new
   buttons? The mockups show the whole row with it for consistency; it changes the look of
   existing buttons.
2. The toolbar content grows from 1080 to 1238 px (`Narrow.html`) and has no overflow menu.
   Accept, or open a separate task for an overflow menu?
3. Is a 25% floor for Shrink to fit acceptable?
4. Wrapped text taller than its cell currently starts at the top edge whatever the vertical
   alignment; Excel keeps the bottom (or the middle) visible. Left as is; a separate fix.
5. Excel's behaviour for a file that has both `wrapText` and `shrinkToFit` was not
   verified (decision 8 is the safe reading).
