# Goal Seek design (issue #381)

Mockups for palette Data group > Goal Seek, copying Excel's UI so an Excel user learns nothing new. CSS tokens, 420 px dialog, 51 px hint/error slot, Cancel-then-OK order, and focus ring match `docs/design/remove-duplicates/`.

Files: `Entry.html` (palette entry), `Main.html` (dialog, dark: empty default plus filled example), `Keyboard.html` (focus order, shortcuts), `Validation.html` (errors), `Result.html` (solving plus solution found), `NoSolution.html` (no solution), `Light.html` (light theme), `HighContrast.html` (high contrast), `Spanish.html` (Spanish strings). Each file carries its exact English strings with Spanish next to each; `Validation.html` and `Spanish.html` cover every message.

## Decisions (Excel behaviour interpreted)

- No ribbon, no What-If group, no key chains in Zenkai (verified in `crates/app/src/palette.rs` and `crates/app/src/keymap`): entry is the palette Data group only, `Goal Seek…` after `Remove duplicates…`, with no default shortcut and binding in Settings. Excel's What-If order would put Goal Seek second after Scenario Manager; only the palette order is drawn since Scenario Manager and Data Table are out of scope.
- Two dialogs like Excel: a `Goal Seek` input dialog, then a `Goal Seek Status` dialog with Target value / Current value.
- No Pause or Step buttons: out of scope until a real long-solve need is shown.
- Prefill: Set cell = active cell when it is a single cell; focus starts on To value in that case, else on Set cell.
- Validation on OK with OK kept enabled: Set cell shape, Set cell on this sheet, Set cell is a formula, To value is a number, By changing cell shape, By changing cell on this sheet, By changing cell is a constant number, cells differ, cells outside array/spill/merged ranges, dependence of Set cell on the changing cell, recalc failure mid-solve. First failure wins with icon, text, and `role="alert"`; focus stays on the bad field; nothing is written.
- Convergence (for implementers): stop when the miss is within an absolute 0.001 like Excel's Maximum change, not relative; secant first, bisection fallback, 100 iterations max; then `may not have found a solution` with the miss amount. A Set cell that does not depend on the changing cell reports no dependence instead of a miss.
- Solve runs off the UI thread up to 100 recalcs with progress text, iteration count, and Cancel; Esc while solving cancels the same way and the changing cell is restored. The grid keeps its values until the status dialog.
- OK is the default button on both status dialogs, including no-solution. OK keeps the values as one undo step; Cancel restores the changing cell. Trial values show live in the grid behind the status dialog, as in Excel. Status bar stays `Ready`; no toast and no invented status text.
- Exact Excel status strings: `Goal Seeking with Cell B4 found a solution.` and `Goal Seeking with Cell B4 may not have found a solution.`
- Spanish uses one term per concept (`celda definida`, `celda a cambiar`); the label column widens to 148 px so `Para cambiar la celda:` fits on one line within the 420 px dialog.
- Light darkens danger text to `#dc2626` and warning text to `#854d0e` for 4.5:1 on white; high contrast follows the house `t-hc` tokens with no shadow.
- Intro line kept as house style (Remove Duplicates has the same kind of intro), not Excel copy; engine internals stay out of the dialog footer.
- Blocked while recalculating or in a read-only book: the dialog does not open; existing notices are reused.

## Out of scope (later parts of the task)

- Engine solver code (secant + bisection over recalc), `Engine` API, and undo wiring.
- `crates/i18n` keys, palette command registration, Data tab placement in real UI code.
- Loan-payment acceptance test matching Excel, property tests, and any fuzz or mutation testing.
- Scenario Manager, Data Table, multi-cell or live-updating solving.
