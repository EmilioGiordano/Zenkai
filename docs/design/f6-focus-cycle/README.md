# F6 focus cycle (issue #218)

F6 and Shift+F6 cycle keyboard focus between window panes, Excel style, while a workbook
is the active document: grid, toolbar, formula bar, sheet tabs, sidebar, chat when shown.
Every pane stop shows a keyboard-only focus ring (`InputMode::Keyboard`; a mouse click
never draws one), and Esc returns to the grid.

In any other document (Markdown, PDF, notes, start view, CSV preview) F6 and Shift+F6
keep today's `FocusSidebar` behaviour; there is no new stop there.

Files: `Main.html` (dark, grid focused + the cycle diagram), `Chrome.html` (dark:
toolbar, formula bar, sheet tabs), `Panes.html` (dark: sidebar, chat, hidden-pane
skipping), `Overlays.html` (dark: two real overlays, the Find bar and the sidebar space
rename, with the caption "F6 does nothing here"), `Light.html`, `HighContrast.html`,
`Spanish.html` (palette without the retired command, in place, every visible string from
`es.properties`),
`EdgeCases.html` (the real close-tab dialog open, cell in edit mode, panes closed,
formula bar hidden, read-only workbook, full-window chat),
`Keyboard.html` (stop order, F6-while-editing table, and every shortcut).

Tokens and ring geometry follow `docs/design/calm-style/README.md` (dark `#a3a3a3` /
light `#535353` neutral `focus_border`, outer halo, 1 px black gap + 2 px `#ffff00`
in High Contrast). Tabs and sidebar rows use the 2 px inset line (`Calm::inset_focus`,
`calm.rs`); the toolbar keeps its existing ring unchanged; Name Box, formula input,
`+` and composer use the calm flush focus ring over an opaque fill added only while
focused (the composer card already paints an opaque `theme.background`, so it gains no
fill). Resting borders and fills stay exactly as the code draws them today: the Name Box
and formula input are a `theme.border` line with no fill or shadow of their own. High
Contrast uses the same widths, yellow with the 1 px black gap, except the toolbar, whose
existing ring is a 1 px inset line (`LINE = 1.0` in `focus_ring.rs`) in every theme.
Window chrome sizes are the app's real ones: title bar 34 px (sidebar toggle and
"Zenkai" at the left, the file name centred, the chat toggle at the right; the OS window
controls are not drawn), toolbar 36 px, formula row 32 px, Name Box 96 px, sheet tabs
32 px, status bar 26 px. Font stack is the system stack
(`system-ui, Segoe UI, sans-serif`; mono `ui-monospace, Consolas, monospace`).
Layout is the real one (`crates/app/src/view.rs`): the title bar spans the top, then
one middle row of three full-height columns, sidebar left (248 px by default, 180
minimum; New workbook, Search file, the space sections with their workbook rows, New
space, memory footer), workbook center, chat right (464 px by default, 320 minimum;
header, the `chat.empty.*` text, composer card). Full-window chat is `flex_1`: it fills
the whole row under the title bar and the sidebar and workbook are not drawn. Inside the
workbook column, top down: toolbar (New, Open, Save, Undo, Redo, Format Painter, Bold, ...;
what does not fit sits behind `»` More, cut as `toolbar/overflow.rs` cuts it), formula
bar, Find bar, grid area, rename bar, sheet tabs, status bar. The boards are drawn at a
1440 px window.

## Strings (exact)

| English (exact) | Espanol |
| --- | --- |
| Move focus to the next pane | Mover el foco al panel siguiente |
| Move focus to the previous pane | Mover el foco al panel anterior |
| Agent chat: focus | Chat del agente: enfocar |
| Show or hide the sidebar | Mostrar u ocultar la barra lateral |
| Name box, {name}, press to go to a cell | Cuadro de nombres, {name}, pulsa para ir a una celda |
| Formula bar | Barra de formulas |
| Add sheet | Agregar hoja |
| Ready | Listo |

Only the first two rows are new. The rest are existing strings shown where the cycle
touches them. Shortcuts print as `F6` and `Shift+F6` in every language (modifiers print
in English; `crates/app/src/keymap/chord.rs`). No new status strings: the status bar
keeps its current text. The old `Move focus between the grid and the sidebar` string
belongs to the retired `FocusSidebar` command (see Decisions) and is not shown.

## Keyboard behaviour

Forward order in a workbook: grid (active cell) -> toolbar (first visible tool) ->
formula bar (Name Box, then `Tab` to the input) -> sheet tabs (active tab, then `Tab`
to `+`) -> sidebar if open (cursor row) -> chat if open (composer) -> grid.
`Shift+F6` walks the same stops backwards. Every F6 stop lands on its default control;
there is no memory of the last-focused control (see Out of scope).

Within a pane `Tab` / `Shift+Tab` move between its controls and wrap at the pane edge;
only `F6` leaves a pane. Grid `Tab` still moves to the next cell (Excel, unchanged).
Sheet tabs: `Left`/`Right` switch the active sheet directly (no separate highlight,
no wrap: they stop at the first and last visible tab, and do nothing with one visible
sheet), the strip scrolls the active tab into view, hidden sheets are skipped, `Tab`
reaches the `+` button and `Enter` (or `Space`) on it adds a sheet. The sidebar keeps
its `Up`/`Down`/`Home`/`End`/`Left`/`Right`/`Enter`/`F2` keys, chat keeps its composer
and tool-call keys.

The formula input is a focusable stop: idle it shows the ring with no caret; `Enter`
or typing starts editing, exactly like clicking it today. On a read-only or blocked
workbook `Enter` does what clicking does today, nothing (`open_formula_bar` returns
early; `crates/app/src/view.rs`), and the board shows that.

While focus is inside any in-window overlay or popup that takes keyboard focus (Find
bar, rename bar, sidebar space rename, Go To, review bar, held-settings bar, approval bar, file search,
theme picker, messages panel, notice card, filter list, chart panel), `F6` and
`Shift+F6` do nothing; each overlay is reached with its own shortcut as today and
left with `Esc`. Modal dialogs, the palette and menus: `F6` and `Shift+F6` do
nothing there too. Running a cycle command from the palette starts from the grid,
because closing the palette returns focus to the grid (`close_palette`,
`dismiss_palette_after_command`; `crates/app/src/view.rs`).

Pressing `F6` while editing: a grid cell edit commits like `Enter`, then moves (a
failed commit shows today's error and focus stays); a formula bar edit commits
through today's blur (`InputEvent::Blur`); Go To, the rename bar and the sidebar space
rename are overlays (`F6` does nothing); the composer keeps its draft. Full table in `Keyboard.html`.

`Esc` returns to the grid at once from every pane (toolbar, tabs, sidebar, idle
formula bar, chat while not working, where today's `LeaveAgentChat` already focuses
the grid), changing nothing; in a grid cell edit it cancels the edit and stays in
the cell (existing); in a formula bar edit it cancels the edit and the grid is
already focused (closing the bar focuses the grid today). While the agent is working,
`Esc` in the chat keeps stopping the turn (`StopAgentTurn`,
`crates/app/src/keymap/defaults.rs`); `F6` still leaves the chat in that state.

A pane that is not drawn is skipped, never opened: formula bar hidden (the Name Box
row goes with it; `crates/app/src/view.rs`), sidebar closed, chat closed. Exception:
with the bar hidden the formula row still shows while Go To is open
(`crates/app/src/view.rs`), but Go To is an overlay, so the stop stays skipped.
In full-window chat `F6` and `Shift+F6` do nothing. In a non-workbook document the
cycle does not exist; both keys keep today's `FocusSidebar` behaviour.

## Decisions (Excel behaviour interpreted)

- From memory, Microsoft's help describes F6 as cycling the worksheet, the ribbon, the
  task pane, and the Zoom controls. Order maps onto Zenkai: grid first, then the top
  chrome top-down (toolbar above the formula bar, as Excel's ribbon sits above its
  formula bar), then the sheet tabs above the status bar, then the side panes last
  like Excel's task panes. The toolbar stop is an addition to the issue's list, kept
  as Zenkai's ribbon. The status bar stays excluded: Excel's status bar stop is the
  Zoom controls, which Zenkai lacks, so there is no stop to map it to.
- No sticky per-pane focus: every stop lands on its default control. Remembering the
  last control is Out of scope below (round 2 settlement; the chat's own
  `return_focus` on open/close is unchanged and unrelated).
- Overlays are not stops: while focus is inside one, `F6` and `Shift+F6` do nothing.
  They float above the workbook and keep their own shortcuts and `Esc`; giving them
  cycle stops would pull focus away from the task they interrupt. Closed overlays
  change nothing. (Round 2 drew them as stops; round 3 reverses that.)
- `FocusSidebar` is retired as a separate command: `F6` reaches the open sidebar and
  `Ctrl+Alt+B` opens a closed one, so the direct grid-to-sidebar jump adds nothing a
  key must keep. No new key is bound (`Ctrl+Shift+F6` is not free in Excel terms).
  A user keymap naming the old action must keep loading; the implementer maps the
  retired name instead of failing it. `F6` no longer reveals a closed sidebar (today
  `sidebar.rs` opens it); the cycle only ever lands on drawn panes.
- Edit mode commits on `F6`, like Zenkai's own grid keys. Whether Excel commits or
  cancels here is not verified (flag for the maintainer); commit was chosen for
  consistency with `Tab`/`Enter`/arrows, never losing a draft silently.
- The two new palette strings, `Move focus to the next pane` and `Move focus to the
  previous pane`, reuse the existing `Move focus` verb and say panes, so they do not
  collide with `palette.select_region`.
- The sidebar cursor row today draws a 1 px `theme.ring` border whenever the sidebar
  has focus, mouse or keyboard (`row_frame` in `view/sidebar/render.rs`). The 2 px
  keyboard-only inset line (`Calm::inset_focus`) replaces that border; a mouse click on
  a row draws no ring any more, like every other pane.
- The sidebar inline space rename (`F2`, `view/sidebar.rs`) is an overlay: `F6` and
  `Shift+F6` do nothing while it is open; `Enter` commits and `Esc` cancels, both
  returning focus to the sidebar.

## Out of scope

- Remembering the last-focused control per pane (round 1 sticky focus, rejected).
- Status bar stops of any kind, including the agent chip (no Excel zoom control to
  map; revisit if a status stop ever exists).
- Tabbing out of the grid (Excel keeps grid `Tab` on cells; unchanged).
- `Ctrl+F6` / workbook switching (no Excel parity need stated; not touched).
- Focus rings for mouse users (rejected by the `InputMode` rule, unchanged).
- New status bar text or toasts for pane changes (silent cycling, like Excel).
- Point mode while editing (arrow/reference behaviour in the formula input is
  unchanged; only the commit-on-`F6` rule is new).
