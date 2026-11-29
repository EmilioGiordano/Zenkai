# Center Across Selection (issue #385, part 1 of 2)

Paint OOXML `centerContinuous` as Excel does and add it to the horizontal alignment
choices. Part 2 (Merge, Unmerge, the Merge & Center menu) is out of scope here.

## Files

| File | State |
| --- | --- |
| `Main.html`, `Light.html`, `HighContrast.html` | The feature at work: toolbar button pressed, banner centred over B2:G2 |
| `Runs.html` | The twelve rules of how a run forms (also the acceptance cases for the paint code) |
| `Selection.html` | Selecting inside the run, the whole run, editing the first cell |
| `Scrolled.html` | The run starts off screen; frozen panes and zoom |
| `Keyboard.html` | Palette path, undo, keys table and focus (no toolbar route, see below) |
| `States.html` | Button states in the three themes, tooltip, palette entry, Spanish, strings |
| `Notices.html` | Refusals, the empty state, what is not said |

The mockups are generated from the approved Format Painter toolbar and tokens, so the
chrome is the one that exists today. They load the same web fonts the other mockups do.

## Decisions taken where Excel had to be interpreted

- **Where it lives.** One new toolbar button after Align right (Lucide `unfold-horizontal`)
  and one palette entry in Format, because the toolbar buttons are the horizontal
  alignment choices Zenkai has today. Part 2 may list the same action in the Merge &
  Center menu.
- **Keyboard path.** The command palette (Ctrl+Shift+P, Format group) and a chord the user
  binds in the key map editor. The toolbar has no keyboard route today (Tab in the grid is
  Confirm right and no chord moves focus to the toolbar), for any of its buttons, so the
  toolbar button is the mouse path only and no Tab route is claimed.
- **Value, not toggle.** Like Align left, Center and Right, pressing it sets the value
  (idempotent). The way back is another alignment. The button is pressed only when the
  active cell has exactly this value; Align center is not pressed then.
- **A run** starts at a cell with the alignment that shows content and is not wrapped,
  and grows right over following visible cells that have the alignment and are empty
  (no value and no formula). See `Runs.html`. Left-hand empty cells never join.
- **A formula that shows nothing** (for example `=""`) is not an empty cell, so it ends a
  run. Decision, as for overflowing text.
- **Wrapped text** does not span: it wraps inside its own cell. Decision.
- **Text wider than the run** stays centred on the run and spills equally to both sides
  over empty neighbour cells, as centred text does in Excel. A neighbour with content
  stops the spill on that side and the text is cut there (`Runs.html`, cases 7 and 8).
  Plain Center keeps today's behaviour; only the new alignment gets the spill.
- **Hidden columns** add no width. **Frozen panes:** a run does not cross the freeze line.
- **Cells stay separate.** Selection, Name box, formula bar, copy, sort, fill and filter
  behave as for any cell. The editor is the normal one and replaces the run text while it
  is open.
- **No confirmation, no notice on success, no status text.** Excel warns only for merges.
  Refusals reuse the existing read-only and large-empty-selection notices.
- **No default chord.** Excel has none; Align left, Center and Right have none either. It
  is an action (`zenkai::AlignCenterAcrossSelection`) bindable in the key map editor and
  reachable from the toolbar and the palette.
- **Pressed state.** The existing look of Align left, Center and Right (the
  `secondary_active` fill); those buttons are not touched. Like Format Painter, the new
  button is exposed as selected and toggled, so the pressed state reaches assistive
  technology and is not colour alone. The low contrast of that fill is a known follow-up
  for all alignment buttons, not part of this task.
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
  Distributed, indent): Excel's own home for the choice, but the horizontal choices in the
  app today are the toolbar buttons, so the tab is a separate task.
- A keyboard route to the toolbar, and a better pressed-state contrast on the alignment
  buttons.
- Any status-bar hint that a text-less cell is part of a run (candidate for `docs/IDEAS.md`).

## Open points

1. No default chord. Excel for Windows has none to copy; the maintainer can still pick one.
2. The Alignment tab in Format Cells and the toolbar keyboard route are follow-ups to file
   as issues when this task is merged.
