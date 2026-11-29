# Center Across Selection (issue #385, part 1 of 2)

Paint OOXML `centerContinuous` as Excel does and add it to the horizontal alignment
choices. Part 2 (Merge, Unmerge, the Merge & Center menu) is out of scope here.

## Files

| File | State |
| --- | --- |
| `Main.html`, `Light.html`, `HighContrast.html` | The feature at work: toolbar button pressed, banner centred over B2:G2 |
| `Runs.html` | The eleven rules of how a run forms (also the acceptance cases for the paint code) |
| `Selection.html` | Selecting inside the run, the whole run, editing the first cell |
| `Scrolled.html` | The run starts off screen; frozen panes and zoom |
| `Keyboard.html` | Palette path, Tab path, undo; keys table and focus |
| `States.html` | Button states in the three themes, tooltip, palette entry, Spanish, strings |
| `Notices.html` | Refusals, the empty state, what is not said |

The mockups are generated from the approved Format Painter toolbar and tokens, so the
chrome is the one that exists today. They load the same web fonts the other mockups do.

## Decisions taken where Excel had to be interpreted

- **Where it lives.** One new toolbar button after Align right (Lucide `unfold-horizontal`)
  and one palette entry in Format, because those are the horizontal alignment choices
  Zenkai has. Excel's own home for it is Format Cells, Alignment, Horizontal, and in 365 the
  Merge & Center menu; Zenkai's Ctrl+1 dialog has only the Number tab and the Merge &
  Center menu belongs to part 2, so neither is touched. Part 2 may list the same action in
  its menu.
- **Value, not toggle.** Like Align left, Center and Right, pressing it sets the value
  (idempotent). The way back is another alignment. The button is pressed only when the
  active cell has exactly this value; Align center is not pressed then.
- **A run** starts at a cell with the alignment that shows content and is not wrapped,
  and grows right over following visible cells that have the alignment and are empty
  (no value and no formula). See `Runs.html`. Left-hand empty cells never join.
- **Wrapped text** does not span: it wraps inside its own cell.
- **Text wider than the run** is clipped to the run, as centred text in one cell is today.
- **Hidden columns** add no width. **Frozen panes:** a run does not cross the freeze line.
- **Cells stay separate.** Selection, Name box, formula bar, copy, sort, fill and filter
  behave as for any cell. The editor is the normal one and replaces the run text while it
  is open.
- **No confirmation, no notice on success, no status text.** Excel warns only for merges.
  Refusals reuse the existing read-only and large-empty-selection notices.
- **No default chord.** Excel has none; Align left, Center and Right have none either. It
  is an action (`zenkai::AlignCenterAcrossSelection`) bindable in the key map editor and
  reachable from the toolbar and the palette.
- **Pressed state.** Fill plus 1 px foreground border, the Format Painter treatment,
  because the fill alone is under 3:1 against the toolbar. The three existing alignment
  buttons take it too through the shared toolbar helper, so the four look alike.
- **Strings.** English keeps Excel's capitalised name; Spanish is Excel's Spanish name,
  "Centrar en la selección". Three keys, listed in `States.html`.
- **Gridlines** inside a run of unfilled cells are hidden under the text the way spilled
  text hides them today; fills and borders always stay with their cells.

## What the implementation has to provide (for review, not a UI element)

- The type and engine: a fifth horizontal alignment value. Today `style_view` folds
  `centerContinuous` into Center for the view only (the stored style, and so the saved
  file, keeps it); the view must now keep it apart, and `StyleChange::Align` must be able
  to set it (the vendored model already accepts `"centerContinuous"`). This touches
  `crates/types` and `crates/engine`, which the frontend task does not own.
- The visible-range cache: per visible row, the run reaching into view (start column and
  span), so the grid never reads the engine while painting.
- The agent side: the alignment enum the agent tools expose and the plan line
  (`plan.align_*`) must name the new value, or the write-plan `match` will not compile.

## Out of scope

- Merge, Unmerge, Merge Across, the Merge & Center menu: part 2.
- An Alignment tab in Format Cells (Ctrl+1) with the full Horizontal list (Fill, Justify,
  Distributed, indent).
- Text that overflows past the run on both sides when the neighbours are empty.
- Any status-bar hint that a text-less cell is part of a run (candidate for `docs/IDEAS.md`).

## Open points to settle in review

1. Is the toolbar button plus palette entry enough as "the horizontal alignment choices",
   or does the maintainer want the Alignment tab in Format Cells in this same task?
2. Excel behaviour taken from memory and worth checking once in Excel: a formula returning
   an empty string ends a run; wrapped text does not span; text wider than the run spills
   on both sides there (clipped here).
3. The border on the pressed state changes the three existing alignment buttons. If the
   maintainer prefers not to touch them, the new button follows the old fill-only look.
4. No default chord. A chord is possible if the maintainer wants one, but Excel for Windows
   has none to copy.
