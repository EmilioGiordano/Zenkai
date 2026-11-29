# Goal Seek design (issue #381)

Mockups for Data > What-If > Goal Seek, copying Excel's UI so an Excel user learns nothing new. CSS tokens, 420 px dialog, 51 px hint/error slot, Cancel-then-OK order, and focus ring match `docs/design/remove-duplicates/`.

Files: `Entry.html` (Data tab + palette entry), `Main.html` (dialog, dark), `Keyboard.html` (focus order, shortcuts), `Validation.html` (errors), `Result.html` (solution found), `NoSolution.html` (no solution), `Light.html` (light theme), `Spanish.html` (Spanish strings). Each file carries its exact English strings with Spanish next to each.

## Decisions (Excel behaviour interpreted)

- Two dialogs like Excel: a `Goal Seek` input dialog, then a `Goal Seek Status` dialog with Target value / Current value.
- No Pause or Step buttons: out of scope until a real long-solve need is shown.
- Prefill: Set cell = active cell when it is a single cell; focus starts on To value in that case, else on Set cell.
- Validation order on OK: Set cell shape, Set cell is a formula, To value is a number, By changing cell shape, By changing cell is a constant, cells differ. First failure wins; nothing is written.
- Convergence (for implementers): stop when the miss is within 0.001 relative; secant first, bisection fallback, 100 iterations max; then `may not have found a solution`.
- OK keeps the values as one undo step; Cancel restores the changing cell. Trial values show live in the grid behind the status dialog, as in Excel. Status bar stays `Ready`; no toast, `Ctrl+Z` note only.
- Blocked while recalculating or in a read-only book: the dialog does not open; existing notices are reused.

## Out of scope (later parts of the task)

- Engine solver code (secant + bisection over recalc), `Engine` API, and undo wiring.
- `crates/i18n` keys, palette command registration, Data tab placement in real UI code.
- Loan-payment acceptance test matching Excel, property tests, and any fuzz or mutation testing.
- Scenario Manager, Data Table, multi-cell or live-updating solving.
