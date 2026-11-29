# Goal Seek design (issue #381)

Mockups for palette Data group > Goal Seek, copying Excel's UI so an Excel user learns nothing new. CSS tokens, 420 px dialog, 51 px error slot, Cancel-then-OK order, and focus ring match `docs/design/remove-duplicates/`.

Files: `Entry.html` (palette entry), `Main.html` (dialog, dark: empty default plus filled example), `Keyboard.html` (focus order, shortcuts), `Validation.html` (errors), `Result.html` (solving plus solution found), `NoSolution.html` (no solution), `Light.html` (light theme), `HighContrast.html` (high contrast), `Spanish.html` (Spanish strings). Each file carries its exact English strings with Spanish next to each; `Validation.html` and `Spanish.html` cover every message.

## Decisions (Excel behaviour interpreted)

- No ribbon, no What-If group, no key chains in Zenkai (verified in `crates/app/src/palette.rs` and `crates/app/src/keymap`): entry is the palette Data group only, `Goal Seek…` after `Remove duplicates…`, with no default shortcut and binding in Settings. Excel's What-If order would put Goal Seek second after Scenario Manager; only the palette order is drawn since Scenario Manager and Data Table are out of scope.
- Two dialogs like Excel: a `Goal Seek` input dialog, then a `Goal Seek Status` dialog with Target value / Current value.
- No Pause or Step buttons: out of scope until a real long-solve need is shown.
- Prefill: Set cell = active cell when it is a single cell; focus starts on To value in that case, else on Set cell.
- The user types the references. There is no reference picker in the app and the dialog is modal (its scrim stops every click), so a click in the grid never fills a field; arrow keys edit the field.
- Validation on OK with OK kept enabled: Set cell shape, Set cell on this sheet, Set cell is a formula, To value is a number, By changing cell shape, By changing cell on this sheet, By changing cell is a constant number, cells differ, cells outside array/spill/merged ranges. First failure wins with icon, text, and `role="alert"`; focus stays on the bad field; nothing is written. `To value` takes the decimal mark of the interface language and refuses the other one.
- There is no check that Set cell depends on the changing cell: Excel has none. A Set cell that does not move ends in the no-solution status like any other unreachable target.
- A Set cell whose formula evaluates to text or an error cannot reach a number. It ends in the no-solution status (`Goal Seeking with Cell B4 may not have found a solution.`) with the text or the error code as the Current value and no miss line.
- Convergence (for implementers): stop when the miss is within an absolute 0.001 like Excel's Maximum change, not relative; secant first, bisection once the target lies between two trial values, 100 trial values at most; then `may not have found a solution`, with the miss amount when the result is a number. The miss is written as a plain number (at least three significant digits, the decimal mark of the interface language), not in the cell's own format.
- The solve runs off the UI thread as a background job. The stock job pill (`busy.goal_seeking`) shows after `SHOW_AFTER` (300 ms), so a quick solve never flashes it; the status dialog appears only when the solve ends. Esc while solving cancels it. There is no Cancel button and no iteration count while solving.
- Trial values are never written to the document. They go into a scratch copy of the workbook that is dropped when the search ends, so autosave, recovery copies, saves and the undo history cannot capture one, and a crash while the status dialog is open leaves the file as it was. The grid behind the status dialog therefore keeps its committed values; the dialog shows the Target value and the Current value, which is the Set cell as the search ended. OK writes the final value into the changing cell as one ordinary edit, one undo step; Cancel closes the dialog and the document is untouched.
- OK is the default button on both status dialogs, including no-solution. Status bar stays `Ready`; no toast and no invented status text.
- Exact Excel status strings: `Goal Seeking with Cell B4 found a solution.` and `Goal Seeking with Cell B4 may not have found a solution.`
- No intro line and no hint under the fields: Excel's dialog has neither, and the 51 px slot stays empty until an error uses it. The footer note `Nothing was changed` and the `OK keeps the values` line are not part of the dialog either.
- Spanish uses one term per concept (`celda definida`, `celda a cambiar`); the label column is 132 px in English and 160 px in Spanish so `Para cambiar la celda:` fits on one line within the 420 px dialog.
- Light darkens danger text to `#dc2626` and warning text to `#854d0e` for 4.5:1 on white; high contrast follows the house `t-hc` tokens with no shadow.
- Blocked while recalculating or in a read-only book: the dialog does not open; existing notices are reused. Switching sheet or workbook closes the dialog, and a solve that finds the sheet edited meanwhile ends with a notice and writes nothing.
- Memory: the scratch copy holds the workbook a second time while the search runs. A workbook over the open memory budget is refused with that budget's own notice.

## Superseded in the HTML figures

The figures predate the decisions above. Where they disagree, the decisions win:

- Click-to-fill in `Main.html` and `Keyboard.html`; the `Set cell does not depend` message in `Validation.html`, `NoSolution.html` and `Spanish.html`.
- The intro line and the hint, the `Nothing was changed` footer and status bar column, and `OK keeps the values (one undo step)`.
- The Solving dialog of `Result.html` (`Light.html`, `HighContrast.html`): the stock pill replaces it, and the grid does not show trial values behind the status dialog.
- The 148 px Spanish label column of `Spanish.html`.

## Out of scope

- Scenario Manager, Data Table, multi-cell or live-updating solving.
- Pause and Step buttons.
