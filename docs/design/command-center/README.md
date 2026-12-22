# Command field and theme picker

A search field in the title bar opens the command palette. A theme button beside it opens a
theme picker. The mockups are static HTML, with windows drawn at real size.

| Board | Shows |
| --- | --- |
| `Main.html` | Start here. Today, at rest, palette open, picker open, trying a theme. The Dark and Light switch at the top right changes every window |
| `Light.html` | The same states in light |
| `HighContrast.html` | Focus, palette and picker in High Contrast |
| `Narrow.html` | 1000, 800, 640, 560 and 420 px windows, with a long workbook name |
| `Keyboard.html` | F6 path, focus rings, keys, accessible names |
| `Spanish.html` | Spanish boards and every string in both languages |
| `Themes.html` | Filtering, parts of a row, the title bar in all 15 themes |

## Two causes found in the code

- **At the default 1280 px window the theme button is not on the toolbar.** It has overflowed
  into `»` (`toolbar/overflow.rs`), so each step through the 15 themes reopens a menu.
- **Picking or cycling a theme turns off "follow the system"** (`with_theme` in
  `preferences.rs`), which is the default. The picker does not say so or offer a way back.

## Decisions

1. **Title bar, not toolbar.** The toolbar overflows, and only workbooks have one. The title
   bar is always there.
2. **A labelled field, not an icon.** The user did not know the palette existed. "Type a
   command", the palette's current text, says what it does, and the shortcut inside it teaches
   the key. The wording can be revisited when this is built.
3. **The workbook name moves left and the word "Zenkai" goes.** Excel has the name on the left
   and search in the centre. With no document open the name is still "Zenkai".
4. **The palette opens from the field.** Same component, same 560 px and same place,
   72 px from the top, where the file search (Ctrl+E) opens too. The boards draw it at 3 px, over
   the field; the maintainer moved it down after trying the build.
5. **The theme button gets the `palette` icon.** Sun and moon promise a two-state switch.
6. **The picker hangs under its button, 336 px wide.** A centred 560 px panel hides the sheet
   whose colours you are judging. `Ctrl+Alt+T` and "Select theme…" open it in the same place.
7. **Changes inside the picker.** A swatch per theme (background, ink, accent), Dark and Light
   headings instead of 15 tags, and a footer that names what Enter and Esc will do. It opens
   on the theme in use; today it opens on the first row.
8. **"Follow the system" is the first row.** The current rule stays: picking a theme fixes it.
   Now the check visibly moves, and this row undoes it.
9. **The window takes the theme of the highlighted row at once**, with the pointer and with the
   arrow keys, as Zed's theme selector does. The first build waited 100 ms on a row so that
   crossing the list would not flash through many themes; the maintainer tried it, found it slow
   and chose Zed's behaviour.
10. **The cycle command stays in the palette, renamed "Next theme".** No button runs it. Custom
    shortcuts keep working. "Select theme…" gains keywords such as "dark mode".
11. **The window dims behind the palette, not behind the theme picker.** Black at 40% over
    everything, title bar included (60% in High Contrast), so the list has the focus. The
    picker leaves the window at full colour because the window is the preview.
12. **The title bar joins the F6 cycle, last.** Otherwise the theme button would lose the
    keyboard access it has in the toolbar. The first F6 still goes to the toolbar.

## Measures

- Field: 25 px high in the 34 px bar, radius 6. 360 px wide from 1000 px, 220 px without the
  shortcut from 720, icon button below that. Widths scale with the interface size.
- Palette: 560 px, at most the window less 16 px; top at 72 px at every width.
- Dimming: one layer under the palette, on the full-window click catcher that
  `command_overlay` already has. The theme's `overlay` colour is 5% in light and 20% in dark,
  too faint for this, so it needs its own value.
- Picker: top at 38 px, right edge on the theme button (8 px from the window edge below 720).
  Rows are 30 px, the system row 44. All 16 rows fit in a window about 680 px high; a shorter
  one scrolls the list.
- Colours: calm-style tokens, plus the sheet background as the field fill. The field has a faint
  line, `hairline`, and `hairline_strong` on hover (fainter than the boards, chosen by the
  maintainer): its icon and label name it, so the line does not need 3:1.
- Contrast computed from the theme values, lowest of the 15: field label
  4.73:1, focus ring 5.37:1 (Ayu Light, limited by its own ink), picker text 4.5:1 or more.
  The system row's detail uses the ink colour when highlighted, because muted text falls to
  4.41:1 there in Catppuccin Latte.

## To check when building

- `Command` rows expose only their role and "selected". The spoken name with "dark" and
  "current" needs a label on the row, or a change in gpui-component.
- The yellow ring on a highlighted row in High Contrast is not in the stock `Command` row. The
  picker can draw it in its own row content. For the palette it is a separate, optional fix.
- macOS was not drawn. The left group starts after the traffic lights and the shortcut text
  comes from the keymap.

## Decided by the maintainer

- The workbook name moves to the left.
- The field reads "Type a command" and the window dims behind the palette.
