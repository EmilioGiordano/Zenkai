# Ideas

Functionality outside the current spec, proposed here instead of implemented.

## Built overnight beyond the v0.1 spec (2026-10-08)

- Live chart panel from the selection (column, line, pie) with SVG export and Mermaid copy.
  Charts are out of scope for v0.1; the panel never writes charts into the xlsx.

## Next candidates

- Chart series with several columns, chart titles and axis labels, PNG export.
- Preserve page margins, page setup (without printer-settings parts), header/footer, tab
  colour and zoom on save by copying those elements from the original sheet XML, as
  `empty_rows.rs` does for rows. Needs care with sheet reordering and renamed sheets.
- Pick a font or fill colour from the keyboard: an action that opens the toolbar picker
  with focus on its swatches (today the palette has only "No fill" and "Automatic font
  colour"; Excel itself has no default colour shortcut).
- Format Painter follow-ups: copy data validation and merged ranges, copy column widths and
  row heights for whole-line sources, and paint across workbooks with style mapping.
- Open the grid and tab menus from the keyboard (Shift+F10 or the menu key). The command
  palette covers every command but Clear contents, which has the Delete key.

## Agents inside Zenkai (beyond Phase 6)

Phase 6 in `docs/SPEC.md` now covers the settings file, the tool layer over the open
document and the MCP bridge, and later the ACP chat panel, context mentions and the
review layer. Still candidates on top of it:

- **`insert_rows` tool** for agents, once structural edits can be reviewed and undone as
  one named step.
- **Ctrl+K inline assist.** On a cell or range: natural language to formula ("sum
  North's 2024 sales"), explain a formula or an error (`#N/A`), clean a column (split,
  normalise dates, dedupe, unify spellings).
- **Workbook audit.** Inconsistent formulas in a column, hard-coded numbers where a
  formula is expected, ranges that stop short of the data, broken references.
- **Folder workspace.** Open a folder instead of a file (agent cwd = folder). Cross xlsx,
  csv, md and pdf sources; write results back: new summary sheets, HTML or image
  dashboards, md or pdf reports. Transformations saved as reproducible recipes (Power
  Query style) that refresh when the source files change.
- **Local models** through Ollama when detected.

Engine work these depend on: real charts written to the xlsx, and grouping/summarising
(pivot-like) for dashboards. Privacy is part of the design: the UI always shows which
data leaves the machine and to which provider.

## Beyond Excel (ideas, not scheduled)

Features no mainstream spreadsheet has, or that make Zenkai feel modern. Some were inspired
by Quadratic (quadratichq.com), a browser spreadsheet with a similar philosophy (Rust,
local computation); Zenkai's edge is being native: faster start, less memory, local files.

1. **Drop a file onto a cell.** Dropping a CSV or xlsx on the grid inserts its data at that
   cell (through the existing CSV preview); dropping it on the sidebar opens it as a file
   in the space.
2. **One-click AI actions.** Context menu and palette entries that wrap ready-made agent
   prompts: create a chart from the selection, analyse a column, clean data, fill a series.
   The user approves the result like any agent change.
3. **Column profile.** Hovering a column header shows its data type, blanks, distinct
   values, min/max and a small histogram, to understand a new file in seconds.
4. **Local-first as a product message.** Nothing leaves the machine except what an agent
   reads, always shown to the user; with a local model (Ollama) not even that.
5. **Code cells** (Python, SQL, JavaScript in the grid). Powerful but heavy: embedding an
   interpreter grows the app a lot. Possibly through the agent instead of embedded.
6. **Database connections** (Postgres, MySQL) that pull data into a sheet.
7. **Real-time collaboration.** Needs CRDT sync and a server; changes the architecture.
   Only after the app is solid.

8. **Presentation video.** A short product video of Zenkai in action: speed on large files,
   spaces, data generation and the agent. Real footage for every speed claim.

9. **Localized function names** (=SUMA, =SI, =BUSCARV). IronCalc can parse and print
   function names in other languages. It would be a separate option from the interface
   language, and files would always be saved with the English names.

10. **Shift sheet parts on row and column moves.** Inserting or deleting rows drops a
    sheet's filter, tables, drawings, comments and pivots on the next save. Excel shifts
    their ranges and anchors instead; doing it means rewriting table, drawing, VML and pivot
    parts. Also keep controls and OLE objects wrapped in mc:AlternateContent.

11. **Markdown outline and heading links.** A `#heading` link inside a Markdown file does
    nothing today. An outline of the headings, and jumping to one from a link or the outline,
    would need the preview to expose block positions.

12. **Sandbox the PDF host.** `zenkai-pdf-host.exe` already keeps a pdfium crash out of the
    app, but it runs with the user's rights. Putting it in a job object (no child processes,
    memory and CPU limits) and starting it at low integrity, or in an AppContainer, would
    also limit what a pdfium exploit could reach. A watchdog that restarts a host that stops
    answering belongs with it.

13. **Sign the Windows build with Authenticode.** The installer and the exes are unsigned, so
    SmartScreen warns on the first install and some antivirus products distrust them. A code
    signing certificate, used by the release job, would remove the warning once the signature
    earns reputation. It would sit next to the minisign signature the updater checks, never
    replace it.

14. **Formula Bar in Settings.** The View command Formula Bar is only in the command palette;
    a row in the Settings window, next to the other general options, would show it where
    people look for display settings.

15. **Reapply the filter (Ctrl+Alt+L).** Excel's Reapply runs the filter again after the data
    changed, because rows that were filtered in or out do not move when a cell is edited.
    Zenkai keeps the rows as they were until the filter is applied again from its list, so a
    Reapply command in the Data group, bound to Ctrl+Alt+L as in Excel, would close the gap.
