# Paste Special — design (part 2, issue #419)

Files: `Main.html` (dialog with Operation + Skip blanks, dark), `Result.html`
(math results: All/Values/Formulas + ops, divide-by-zero, #VALUE!),
`Blanks.html` (Skip blanks off/on, blank-as-zero, text ignored, single-cell tiling),
`Warning.html` (warn-with-counts modal, Cancel focused), `Error.html` (refusals:
empty, cut, edge, filtered, merged, read-only, whole row/column),
`Progress.html` (background write with progress pill + Cancel rollback),
`Keyboard.html` (full Tab order, accelerators, default ring, screen reader
names/roles), `Light.html`, `HighContrast.html`, `Spanish.html`.
No external scripts; fonts only, like the approved mockups. Tokens copy
`remove-duplicates` (`t-dark`, `t-light`, `t-hc`); dialog measures extend the
part-1 dialog (`docs/design/paste-special/`), 440 px wide for the two groups.

## Decisions (Excel read where the record is silent)

- Entry points unchanged from part 1: `Ctrl+Alt+V`, command palette Edit group,
  cell context menu `Paste special…`. No ribbon, no Paste dropdown.
- Excel's words and order everywhere: Paste / Operation / Skip blanks /
  Transpose; None, Add, Subtract, Multiply, Divide; OK, Cancel. No Alt
  mnemonics drawn; Tab covers them, like part 1.
- Operation combines with All, Formulas and Values. Results are always
  materialized values: dest = dest OP src-number, formulas replaced by the
  computed result (Result.html). All additionally pastes source formats.
  Formats + Operation pastes formats only; the op is ignored (Excel parity:
  formats carry no values to operate on).
- Blank source cells count as zero in math when Skip blanks is off (the Excel
  gotcha: Multiply over a blank zeroes the target), and leave the target
  untouched when it is on. Without an operation, blanks clear the target
  unless Skip blanks is on.
- Text source cells are ignored by math: the destination keeps its value, no
  error, and a notice card reports the skipped count. Text destinations under
  math become #VALUE!; Divide by zero gives #DIV/0!.
- Divide-by-zero, blank-as-zero and #VALUE! previews open the Warning.html
  modal with counts before anything is written; Cancel is focused, Esc returns
  to the dialog with choices kept. One undo step undoes the whole paste.
- After a Cut only All + None is offered; the Operation group, Skip blanks and
  Transpose dim exactly like the part-1 cut state and are skipped by Tab.
- Refusals and results use the non-modal notice cards of
  remove-duplicates/Notices.html. Edge, filtered and empty reuse the existing
  notices; merged adds `notice.paste_special_merged` with the range.
- Zenkai has no per-sheet protection model, so a protected sheet refuses like
  read-only (`notice.read_only_refused`); the dialog never opens.
- Large ranges write in the background (`busy.*` pill, same delay as other
  long jobs). Cancel is focused in the pill, Esc cancels, and cancelling rolls
  back through the single undo step; a notice card confirms nothing changed.
- Spanish uses Excel's es names (Pegado especial, Operación, Ninguna, Sumar,
  Restar, Multiplicar, Dividir, Omitir blancos, Transponer) in the informal
  register of `crates/i18n/locales/es.properties`.
- Tab order: 1 Paste group → 2 Operation group → 3 Skip blanks → 4 Transpose
  → 5 Cancel → 6 OK (3 stops after a cut). Arrows move and select inside each
  group; Space toggles each checkbox; Enter in a group is OK (default button).
- Transpose + Operation transposes first, then operates element-wise; the same
  part-1 refusals (overlap, merged, edge) apply before any write.

## To confirm

- Formats + Operation ignored: is that really Excel, or does Excel disable
  the Operation group when Paste is Formats?
- Spanish checkbox: Omitir blancos vs Saltar blancos — which matches Excel es?
- Whole-row/column tiling with math: does Excel repeat a multi-cell source
  down whole columns the way drawn, or only a single cell?
- Operation over a destination that holds an error (#N/A): kept as-is, or
  does the op propagate the error? Drawn as kept; Excel check needed.
