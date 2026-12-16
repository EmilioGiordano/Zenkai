# Keyboard shortcuts

Default keyboard shortcuts in Zenkai, taken from `crates/app/src/keymap/defaults.rs` and
grouped to match the command palette (`crates/app/src/palette.rs`). Press `ctrl-shift-p`
to open the command palette (which also lists commands that have no default shortcut), or
open **Settings > Keyboard** (`ctrl-,`) to view and customize bindings.

## macOS differences

- Common clipboard, undo/redo, file, find, select-all, and text-formatting shortcuts use
  `cmd` instead of `ctrl`: `cmd-c`, `cmd-x`, `cmd-v`, `cmd-z`, `cmd-y`, `cmd-n`, `cmd-o`,
  `cmd-s`, `cmd-shift-s`, `cmd-a`, `cmd-f`, `cmd-b`, `cmd-i`, and `cmd-u`.
- AutoFilter uses `cmd-shift-f` instead of `ctrl-shift-l`.
- CSV import preview mnemonics (`alt-g` for General, `alt-t` for Text, `alt-k` to keep all
  columns as text) are available on Windows and Linux only and are disabled on macOS.

## Command palette

| Command | Shortcut | Notes |
| --- | --- | --- |
| Open command palette | `ctrl-shift-p` | Workspace |

## File

| Command | Shortcut | Notes |
| --- | --- | --- |
| New workbook | `ctrl-n` | `cmd-n` on macOS |
| Open… | `ctrl-o` | `cmd-o` on macOS |
| Close workbook | `ctrl-w` |  |
| Reopen closed workbook | `ctrl-shift-t` |  |
| Search files, recent files and sheets (replaces Excel's Flash Fill, Ctrl+E) | `ctrl-e` |  |
| New space | `ctrl-alt-n` |  |
| Rename space | `ctrl-alt-r` |  |
| Delete space | `ctrl-alt-shift-d` |  |
| Move workbook to the previous space | `ctrl-alt-pageup` |  |
| Move workbook to the next space | `ctrl-alt-pagedown` |  |
| Next workbook | `ctrl-tab` |  |
| Previous workbook | `ctrl-shift-tab` |  |
| Save | `ctrl-s` | `cmd-s` on macOS |
| Save As… | `f12`, `ctrl-shift-s` | macOS also binds `cmd-shift-s` |
| Cancel CSV export | `ctrl-alt-.` |  |
| Close window | `alt-f4` |  |
| Quit Zenkai | `ctrl-shift-q` |  |
| Check for Updates | `ctrl-alt-u` |  |
| What's New | `ctrl-alt-shift-u` |  |

## Edit

| Command | Shortcut | Notes |
| --- | --- | --- |
| Undo | `ctrl-z` | `cmd-z` on macOS |
| Redo | `ctrl-y` | `cmd-y` on macOS |
| Copy | `ctrl-c` | `cmd-c` on macOS |
| Cut | `ctrl-x` | `cmd-x` on macOS |
| Paste | `ctrl-v` | `cmd-v` on macOS |
| Paste values | `ctrl-shift-v` |  |
| Paste special… | `ctrl-alt-v` |  |
| Cancel paste special | `escape` | While Paste Special is running |
| Find | `ctrl-f` | `cmd-f` on macOS |
| Replace… | `ctrl-h` |  |
| Fill down | `ctrl-d` |  |
| Fill right | `ctrl-r` |  |
| Cancel filling | `escape` | While Fill Series is running |
| AutoSum | `alt-=` |  |
| Open the error options of the active cell | `alt-shift-f10` | Grid only |
| Cancel converting to numbers | `escape` | While converting text to numbers |
| Insert today's date | `ctrl-;` |  |
| Insert the current time | `ctrl-shift-;`, `ctrl-:` | `ctrl-:` supports layouts where `;` is unshifted/shifted differently |
| Go to… | `ctrl-g`, `f5` |  |
| Select all | `ctrl-a` | Grid only; `cmd-a` on macOS |
| Select the column | `ctrl-space` | Grid only |
| Select the row | `shift-space` | Grid only |
| Edit the cell | `f2` | Grid only |
| Cycle the reference type (absolute or relative) | `f4` | Grid only |
| Insert a line break in the cell | `alt-enter` | Grid only |
| Select the current region (data block) | `ctrl-*` |  |
| Select Visible Cells Only | `alt-;` |  |
| Select direct precedents | `ctrl-[` |  |
| Select direct dependents | `ctrl-]` |  |
| PDF: select all text on the page | `ctrl-a` | PDF tab only |

## Format

| Command | Shortcut | Notes |
| --- | --- | --- |
| Format Painter | `ctrl-shift-c` | Grid only |
| Format Painter, keep on for several selections | `ctrl-alt-shift-c` | Grid only |
| Paint the copied format on the selection | `ctrl-shift-v`, `enter` | Grid while Format Painter is active |
| Bold | `ctrl-b` | `cmd-b` on macOS |
| Italic | `ctrl-i` | `cmd-i` on macOS |
| Underline | `ctrl-u` | `cmd-u` on macOS |
| Strikethrough | `ctrl-5` |  |
| Increase font size | `ctrl->` |  |
| Decrease font size | `ctrl-<` |  |
| Outside borders | `ctrl-&` |  |
| No border | `ctrl-_` |  |
| Cancel background rotation | `escape` | While background rotation is running |
| General number format | `ctrl-~` |  |
| Number format | `ctrl-!` |  |
| Currency format | `ctrl-$` |  |
| Percent format | `ctrl-%` |  |
| Date format | `ctrl-#`, `ctrl-·` | `ctrl-·` supports Spanish keyboard layouts |
| Format cells (number format)… | `ctrl-1` |  |
| Format cells: Font… | `ctrl-shift-f` |  |

## Insert

| Command | Shortcut | Notes |
| --- | --- | --- |
| Generate data… | `ctrl-alt-g` |  |
| Chart of the selection | `alt-f1` |  |
| Close the chart | `escape` | While a chart overlay is open |
| Insert the selected rows or columns | `ctrl-+`, `ctrl-shift-=` | Grid only |
| Delete the selected rows or columns | `ctrl--` | Grid only; `ctrl--` zooms out outside the grid |
| Hide rows | `ctrl-9` |  |
| Unhide rows in the selection | `ctrl-(` |  |
| Hide columns | `ctrl-0` | In Markdown, PDF, and What's New tabs, `ctrl-0` resets document zoom |
| Unhide columns in the selection | `ctrl-)` |  |
| New sheet | `shift-f11` |  |

## Data

| Command | Shortcut | Notes |
| --- | --- | --- |
| Filter (turn AutoFilter on or off) | `ctrl-shift-l` | Grid only; `cmd-shift-f` on macOS |
| Open the filter list of the active column | `alt-down` | Grid only |
| Cancel filtering | `escape` | While a filter is being applied |

## View

| Command | Shortcut | Notes |
| --- | --- | --- |
| Zoom in | `ctrl-=`, `ctrl-+` | Both `ctrl-=` and `ctrl-+` work across keyboard layouts |
| Zoom out | `ctrl--` | Workspace context; in the grid, `ctrl--` deletes the selected rows or columns |
| Reset zoom in a Markdown or PDF tab | `ctrl-0` | Markdown, PDF, and What's New tabs only; in Workspace, `ctrl-0` hides columns |
| Show formulas or values | `` ctrl-` `` | Backtick key |
| Cycle Markdown view: preview, split, source | `ctrl-shift-v` | Markdown tab only |
| Reload Markdown file from disk | `f5` | Markdown tab only |
| Keep my Markdown changes over the file on disk | `alt-k` | Markdown tab only |
| PDF: previous page | `pageup` | PDF tab only |
| PDF: next page | `pagedown` | PDF tab only |
| PDF: first page | `home` | PDF tab only |
| PDF: last page | `end` | PDF tab only |
| PDF: fit page | `alt-1` | PDF tab only |
| PDF: fit width | `alt-2` | PDF tab only |
| PDF: zoom to 100% | `alt-3` | PDF tab only |
| PDF: show the outline or the page thumbnails | `alt-o` | PDF tab only |
| PDF: widen the page list | `ctrl-alt-up` | PDF tab only |
| PDF: narrow the page list | `ctrl-alt-down` | PDF tab only |
| Larger interface (menus, bars, dialogs) | `ctrl-alt-=` |  |
| Smaller interface | `ctrl-alt--` |  |
| Reset interface size | `ctrl-alt-0` |  |
| Reduce motion on or off (spinners, dialog animations) | `ctrl-alt-m` |  |
| Next sheet | `ctrl-pagedown` |  |
| Previous sheet | `ctrl-pageup` |  |
| Select theme… | `ctrl-alt-t` |  |
| Diagnostics in the status bar | `ctrl-shift-d` |  |
| Show messages | `ctrl-shift-j` |  |
| Focus notification | `ctrl-alt-shift-j` |  |
| Dismiss notification | `escape` | When a notification is shown |
| Cancel opening the workbook | `escape` | While a workbook is opening |
| Show or hide the sidebar | `ctrl-alt-b` |  |
| Change the color of the selected space | `ctrl-alt-k` |  |
| Customize the appearance of the selected space | `ctrl-alt-shift-k` |  |
| Reset the selected space to the default appearance | `ctrl-alt-shift-r` |  |
| Move focus between the grid and the sidebar | `f6` |  |
| Widen sidebar | `ctrl-alt-right` |  |
| Narrow sidebar | `ctrl-alt-left` |  |

## Agents

| Command | Shortcut | Notes |
| --- | --- | --- |
| Settings… | `ctrl-,` |  |
| Show the change an agent asks to make | `alt-w` |  |
| Go to the next change an agent made | `alt-]` |  |
| Go to the previous change an agent made | `alt-[` |  |
| Keep the agent's change in the selected cell | `alt-k` |  |
| Reject the agent's change in the selected cell | `alt-j` |  |
| Keep all the changes an agent made | `alt-shift-k` |  |
| Reject all the changes an agent made | `alt-shift-j` |  |
| Agent chat: show or hide | `ctrl-j` |  |
| Agent chat: focus | `ctrl-alt-j`, `ctrl-shift-l` | `ctrl-shift-l` toggles AutoFilter in the grid and focuses chat elsewhere; `ctrl-alt-j` works everywhere |
| Agent chat: cycle the layout (docked, side by side, full window) | `ctrl-alt-w` |  |
| Agent chat: enter or leave full window | `ctrl-alt-f` |  |
| Widen chat | `ctrl-alt-shift-left` |  |
| Narrow chat | `ctrl-alt-shift-right` |  |
| Agent chat: add the selected cells to the message | `ctrl-l` |  |
| Agent chat: new conversation | `ctrl-shift-n` |  |
| Agent chat: allow the agent's question | `alt-shift-y` |  |
| Agent chat: deny the agent's question | `alt-shift-n` |  |
| Agent chat: sessions | `ctrl-shift-h` |  |
| Apply the settings.json change waiting for you | `alt-a` |  |
| Allow the change an agent asked for | `alt-y` |  |
| Deny the change an agent asked for | `alt-n` |  |
| Toggle agent editing (Protected View) | `ctrl-shift-e` |  |

## Grid navigation and editing

| Command | Shortcut | Notes |
| --- | --- | --- |
| Move active cell | `up`, `down`, `left`, `right` | Grid only |
| Extend selection by one cell | `shift-up`, `shift-down`, `shift-left`, `shift-right` | Grid only |
| Jump to edge of data region | `ctrl-up`, `ctrl-down`, `ctrl-left`, `ctrl-right` | Grid only |
| Extend selection to edge of data region | `ctrl-shift-up`, `ctrl-shift-down`, `ctrl-shift-left`, `ctrl-shift-right` | Grid only |
| Move to start of row | `home` | Grid only |
| Extend selection to start of row | `shift-home` | Grid only |
| Move to start / end of sheet | `ctrl-home`, `ctrl-end` | Grid only |
| Extend selection to start / end of sheet | `ctrl-shift-home`, `ctrl-shift-end` | Grid only |
| Scroll one page up / down | `pageup`, `pagedown` | Grid only |
| Extend selection one page up / down | `shift-pageup`, `shift-pagedown` | Grid only |
| Confirm edit and move down / up | `enter`, `shift-enter` | Grid only |
| Confirm edit and move right / left | `tab`, `shift-tab` | Grid only |
| Confirm edit across all selected cells | `ctrl-enter` | Grid only |
| Cancel edit or clear active grid mode | `escape` | Grid only |
| Clear selection / delete character | `delete`, `backspace` | Grid only |
