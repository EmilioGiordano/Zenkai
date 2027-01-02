# Vendored crates

## ironcalc 0.8.3

The crates.io release of [IronCalc](https://github.com/ironcalc/IronCalc)'s import,
export and comparison shell (same 0.8.3 release as the engine below), with
Zenkai's changes on top. The first commit that adds it is the published crate
unchanged, so `git log -p -- vendor/ironcalc` shows only our changes. Zenkai
builds it in place of the crates.io release through `[patch.crates-io]` in the
root `Cargo.toml`. Run its tests with:

```powershell
cargo test --manifest-path vendor\ironcalc\Cargo.toml --target-dir target\vendor-ironcalc
```

Meant for upstream, each with tests. Unless noted, each stands on its own:

- The xlsx import refuses a worksheet or shared string part past the open
  budget before inflating it: a worksheet DOM holds about sixteen times its
  bytes (`src/import/mod.rs`, constants in `ironcalc_base::open_budget`).
- The xlsx export writes each worksheet row by row to the zip through
  `write_worksheet_xml` instead of building the whole part as one string, and
  exposes the other parts through `get_package_parts`, so a caller can write
  the package itself. An unevaluated formula now returns an error instead of
  panicking (`src/export/mod.rs`, `src/export/worksheets.rs`). Tests:
  `src/export/test/test_export.rs`.
- The xlsx export writes a run of the same formula down a column as an Excel shared
  formula (`<f t="shared" ref=".." si="..">` once, then `<f t="shared" si=".."/>`), so the
  formula is stringified once per run and the part is smaller (`src/export/worksheets.rs`).
  Tests: `src/export/test/test_export.rs`.
- A formula that did not parse is never part of a shared formula run: its raw text does not
  shift with the row, so Excel would read the followers as other formulas
  (`src/export/worksheets.rs`). Needs the shared formula runs above and `has_parse_error`
  from the `ironcalc_base` patch. Test:
  `formulas_that_do_not_parse_are_never_saved_as_a_shared_formula` in
  `crates/engine/tests/unknown_functions.rs`.
- The cells that follow the first one of a shared formula that does not parse read its text with
  the relative references moved to them, instead of pointing at the text of the first cell. The
  copies of a workbook may take 256 MiB. A stored formula is found by its hash, no longer by
  comparing it with all of them, and one whose first cell is not the first in the sheet no longer
  moves the numbers of the formulas after it (`src/import/worksheets.rs`). Needs `SharedTexts`
  (`src/expressions/shifted_text.rs`) and `has_parse_error` from the `ironcalc_base` patches. Tests:
  in `shifted_text.rs`, and those with `shared_formula` in their name in
  `crates/engine/tests/unknown_functions.rs`.
- A formula that a shared formula of a file cannot hold is written in full in each cell: one
  with a reference that names a sheet, its own included, a range between two expressions, an
  array constant or a LAMBDA ([MS-XLSB] 2.5.98.98 and [MS-XLS] 2.5.198.118,
  SharedParsedFormula), and, to be safe, one with an unknown function, a bound name, the name
  of a table or `A1#`. It is decided once per stored formula. `names_a_sheet` tells the ones
  Excel is known to refuse the whole file for, so a caller can find them in a file
  (`src/export/shared_formulas.rs`, `src/export/worksheets.rs`). Needs the shared formula runs
  above and `any_node`, `may_keep_stored_value` and `Function` from the `ironcalc_base` patches.
  Tests: `crates/engine/tests/excel_refusals.rs`.
- The xlsx export writes `#VALUE!` for the errors Excel has no code for (`#N/IMPL!`, `#ERROR!`,
  `#SPILL!`, `#CALC!`, and a `#CIRC!` that is not the result of a formula), as Excel does for the last two, and no value for a formula
  whose stored value the import may keep, which any formula with a name counts as, so it is
  evaluated when the file is opened
  (`src/export/error_codes.rs`, `src/export/worksheets.rs`). Needs `may_keep_stored_value` from
  the `ironcalc_base` patch. A `#SPILL!` or `#CALC!` that is not a formula stays `#VALUE!`, as
  the rich value parts Excel tells them apart with are not written, so `ERROR.TYPE.xlsx`, which
  holds two, is in `tests/calc_test_no_export`. `excel_code` is public, so a caller can tell
  which values that changes. Tests: `crates/engine/tests/excel_refusals.rs`.
- The xlsx export writes numbers from 1E+21 and below 0.00001 with an exponent, as Excel does,
  instead of up to 330 digits, and an infinity as `#NUM!` (`src/export/number_text.rs`, used by
  the cells, sizes, fonts and conditional formats). Tests: in `src/export/number_text.rs` and
  `crates/engine/tests/excel_refusals.rs`.
- The core properties leave out a creation date that is empty or is not a date, which Excel
  refuses the file for, keep one without seconds, and escape the creator
  (`src/export/doc_props.rs`). Test:
  `core_xml_holds_no_date_excel_cannot_read_and_escapes_the_creator` in that file.
- The theme part escapes the theme's name (`src/export/theme.rs`): a name with `&` or `<` gave
  a file nothing opens. Test: `a_theme_name_with_marks_of_xml_gives_a_file_that_opens` in
  `crates/engine/tests/full_save_details.rs`.
- The xlsx export writes an `@` in an array or dynamic array formula as `_xlfn.SINGLE`
  instead of dropping it where a plain formula's import would add it again, which the import
  of an array formula never does, so `=B1:B3+@C1:E1` reopened as `=B1:B3+C1:E1`
  (`src/export/worksheets.rs`). Needs `to_excel_array_string` from the `ironcalc_base` patch.
  Test: `an_intersection_in_a_dynamic_array_survives_save_and_load` in
  `src/export/test/test_export.rs`.
- `write_rows_xml` writes only the `<row>` elements a caller lists, with the shared formula
  encoding (`SharedFormula`) the caller chooses for each formula cell, so rows can be
  placed among rows copied from an existing part without clashing with its `si` numbers
  (`src/export/worksheets.rs`). Builds on the shared formula runs above, whose row writer
  it shares. The caller builds the row styles once with `row_styles` and passes them to every
  call, so a caller writing many spans does not rebuild the map per span. Tests:
  `src/export/test/test_export.rs`.
- The xlsx import skips comments and whitespace between the `<row>` elements of a sheet
  instead of failing on them as rows without an index (`src/import/worksheets.rs`). Test:
  `test_comment_and_whitespace_between_rows` in `tests/test.rs`.
- `get_shared_string_item_xml` writes one `<si>` element of the shared
  strings part, so a caller can append strings to an existing part
  (`src/export/shared_strings.rs`). Tests: `src/export/test/test_export.rs`.
- The xlsx export writes the parts of a `<dxf>` in the order of the schema (number format,
  fill, alignment, border); Excel refuses a file with them in another
  (`src/export/dxfs_styles.rs`). Test: `a_rule_format_is_written_in_the_order_excel_asks_for`
  in that file.
- Each side of the border of a `<dxf>` is read, applied and written on its own: one it does not
  write leaves the side of the cell, an empty one takes it away; `style="none"` is no line, in
  cells too (`DxfBorder` in `src/types.rs` and `src/styles.rs` of `ironcalc_base`,
  `src/import/styles.rs`, `src/export/styles_util.rs`). Test:
  `test_each_side_of_a_rule_border_is_decided_on_its_own` in `tests/test.rs`.
- The 13 line styles of a border are read and written with the names of the format, which are in
  camel case (`BorderStyle` in `src/types.rs` of `ironcalc_base`, `src/import/styles.rs`). Test:
  `test_every_line_style_of_a_border_survives_a_round_trip` in `tests/test.rs`. No Border takes away the
  line of the next cell whatever its style (`src/user_model/border.rs`). Test:
  `crates/engine/tests/border_styles.rs`.
- `get_extended_cell_style` takes the sides of the cells around with their rules applied
  (`src/user_model/common.rs` of `ironcalc_base`). Test:
  `crates/engine/src/conditional_format/tests.rs`.
- A data bar keeps the lengths, border, direction, axis and colours of its extension, and is
  written with them (`src/import/conditional_formatting.rs`,
  `src/export/conditional_formatting.rs`). Needs `DataBarLook` in `ironcalc_base`
  (`src/cf_types.rs`). Tests: `crates/engine/tests/save_drops/details.rs`.
- An icon set read with `reverse` has its icons in that order, and is written with it (the same
  two files); a rating fills in the most icons for the lowest values (`src/cf_types.rs`,
  `src/conditional_formatting.rs` of `ironcalc_base`). Tests: the same file.
- `3Stars`, `3Triangles` and `5Boxes` are written in the extension list, as the main schema does
  not have them, and `5Boxes` keeps its name (`src/export/conditional_formatting.rs`,
  `src/import/conditional_formatting.rs`, `is_boxes` in `src/cf_types.rs` of `ironcalc_base`).
  Tests: `crates/engine/tests/save_drops/details.rs`.
- A conditional formatting rule with no format reads as one with an empty format, instead of
  the first of the file (`src/import/conditional_formatting.rs`). Tests:
  `rules_with_no_format_share_an_empty_one` and `a_color_scale_adds_no_format` in that file.
- `get_style_items_xml` writes the font, fill, border, number format, cell format and dxf
  elements a styles part lacks past the first N of each list, so a caller can append
  styles to an existing part and keep every existing style index and byte
  (`src/export/styles.rs`; the whole-list writers now share the per-item writers). Tests:
  `src/export/test/test_export.rs`.
- The xlsx import reads a `t="n"` cell with no value or an empty `<v/>` as an empty cell,
  not as the number 0, so a styled blank written by openpyxl stays blank
  (`src/import/worksheets.rs`). Test: `test_number_cell_without_value_is_empty` in
  `tests/test.rs`.
- The xlsx import cuts each `<col>` range to columns 1 to 16384 and drops one with no
  column left, such as `min="5" max="3"`, so a damaged file cannot leave a range that
  saves as one Excel repairs (`src/import/worksheets.rs`, `load_columns`). Needs the
  public `LAST_COLUMN` of ironcalc_base. Test: `test_column_ranges_outside_the_sheet` in
  `tests/test.rs`.
- The xlsx export writes only the part inside the sheet of a column range that inserting
  columns moved past column 16384, and skips one moved wholly past it; the model keeps
  them, so undoing the insert brings them back; a range starting before column 1 is written
  from column 1 (`src/export/worksheets.rs`). Needs the public `LAST_COLUMN` of
  ironcalc_base. Tests: `columns_moved_past_the_last_column_are_written_inside_the_sheet`
  and `column_ranges_starting_before_the_first_column_are_written_from_column_one` in
  `src/export/test/test_export.rs`.
- The xlsx import reads a styles part without `cellStyleXfs`, which the schema makes
  optional, with default records, one per xfId the formats and named styles reference (up to 64,000), instead of
  panicking on the missing element, so a save leaves no xfId dangling (`src/import/styles.rs`). Tests:
  `test_styles_without_cell_style_formats` and
  `test_saved_style_references_stay_inside_cell_style_formats` in `tests/test.rs`.
- The xlsx import reads a styles part whose `fonts`, `fills`, `borders`, `cellXfs` or
  `cellStyles` list is missing or empty with the records of a new workbook (Calibri 11, the
  two default fills, one border, one format, the "Normal" style), instead of panicking on the
  first element. Font, fill, border and xfId references past their list, and cell, row and
  column style indices past `cellXfs`, read as the first record. Only element nodes count as
  records, so indented XML shifts nothing (`src/import/styles.rs`, `src/import/worksheets.rs`).
  Stands on its own. Tests: `test_styles_with_empty_or_missing_lists_use_default_records`,
  `test_style_references_past_the_lists_fall_back_to_the_first_record`,
  `test_cell_row_and_column_styles_past_cell_xfs_are_read_as_default`,
  `test_indented_styles_part_keeps_record_indices` and
  `test_default_records_for_missing_lists_use_excels_names` in `tests/test.rs`.
- The xlsx import returns an error for a `<cols>` with more `<col>` elements than the sheet
  has columns, instead of keeping one entry per element: a hostile file could repeat the
  element millions of times (`src/import/worksheets.rs`). Stands on its own (uses the public
  `LAST_COLUMN`). Test: `test_column_elements_are_bounded_by_the_columns_of_a_sheet` in
  `tests/test.rs`.
- The xlsx import reads a formula cell with no `t` and no `<v>`, or a number formula with
  an empty `<v/>`, as openpyxl and other generators write them, as an unevaluated formula
  (`FormulaValue::Unevaluated`, what a new formula holds) instead of an `#ERROR!` result
  or the number 0, and no longer prints a line per cell of an unexpected or unsupported
  type (`src/import/worksheets.rs`). Stands on its own. Test:
  `test_formula_without_cached_value_is_unevaluated` in `tests/test.rs`.
- The xlsx import leaves the text of phonetic runs (`<rPh>`, the furigana reading) out of a
  shared or inline string, as Excel does, instead of appending it to the cell's text
  (`src/import/shared_strings.rs`, `src/import/worksheets.rs`). Stands on its own. Tests:
  `test_phonetic_runs_are_not_part_of_the_text` in `src/import/shared_strings.rs`,
  `test_phonetic_runs_are_not_part_of_inline_text` in `tests/test.rs`.
- The xlsx import gives an inline string with fonts of its own (`<rPr>`) a shared string that only
  those written alike share, not the one of an equal plain text, so that Zenkai can write those
  fonts back. A plain one follows them in the list, as a plain cell and a typed
  text both take the last string equal to them
  (`src/import/shared_strings.rs`, `src/import/worksheets.rs`). Test:
  `a_text_in_a_cell_takes_the_number_of_the_last_string_equal_to_it` in `src/import/mod.rs`.
- The xlsx import reads a sheet's `<autoFilter>` into `Worksheet::auto_filter`: its range,
  each `<filterColumn>` with its value list (`<filters>`, with `blank`) or, for any other
  rule (custom, dynamic, colour, top 10, icon), the rule's XML rebuilt as text and kept,
  extension lists and nested elements included, its `<sortState>`, dropped alone when it
  lies outside the sheet, and the `<extLst>` of the filter and of its sort. Only elements
  of the main namespace are read. Every other namespace of a rebuilt fragment gets one
  prefix, the file's when free, declared once on each root using it, and the rebuilt
  fragments of a filter never take more than its bytes in the file plus 4 KB for those
  declarations; a rule past that is dropped. Capped in columns (a duplicate `colId` is
  found with one flag per column), values and sort conditions. `is_auto_filter_damaged`
  says whether the reader drops part of a sheet's `<autoFilter>` (a range outside the
  sheet, a column, a rule, values, a sort or an unknown child), for the caller to report.
  The rows a filter with criteria hides are counted as hidden by it, and by its kept rules
  when it has some. The export writes the filter back right after `</sheetData>`, values
  escaped (`src/import/auto_filter.rs`, `src/import/mod.rs`, `src/import/worksheets.rs`,
  `src/export/auto_filter.rs`, `src/export/worksheets.rs`). Needs the AutoFilter model of
  the `ironcalc_base` patch. Tests: the module tests of `src/import/auto_filter.rs` and
  `an_auto_filter_round_trips_with_the_rows_it_hides` in `src/export/test/test_export.rs`.
- A comment inside a `<definedName>` does not cut its formula: the import joins all the text
  of the element (`src/import/workbook.rs`). Stands on its own. Test:
  `a_comment_inside_a_defined_name_does_not_cut_its_formula` in Zenkai's
  `crates/engine/tests/comments_in_names.rs`.
- The import selects the sheet the `activeTab` of the first window names, not the last one
  with its tab selected, which grouped sheets all have, and never a hidden one while another is
  visible (`src/import/workbook.rs`, `src/import/worksheets.rs`). Stands on its own. Tests:
  `a_file_with_grouped_sheets_opens_on_the_one_in_front` and
  `a_hidden_sheet_in_front_gives_its_place_to_a_visible_one` in Zenkai's
  `crates/engine/tests/selected_sheet.rs`.
- The export escapes tabs in attribute values (`&#x9;`), as it does line breaks, since a
  reader turns a raw tab in an attribute into a space (`src/export/escape.rs`). Stands on
  its own. Test: `test_white_space_an_attribute_would_lose_is_encoded` there.
- The export writes U+FFFE and U+FFFF, which XML forbids, as `_xFFFE_` and `_xFFFF_`, as it
  does control characters (`src/export/escape.rs`). Stands on its own. Test:
  `test_noncharacters_xml_forbids_are_encoded` there.
- An empty `<t/>` in a comment reads as no text instead of a panic
  (`src/import/worksheets.rs`). Stands on its own. Test:
  `a_workbook_with_an_empty_comment_opens_with_its_formulas` in Zenkai's
  `crates/engine/tests/odd_texts.rs`.
- `_xHHHH_` is decoded in the text of an inline string and of a comment, as in a shared string,
  and the white space between two comments is not taken for one (`src/import/worksheets.rs`).
  Stands on its own. Tests: `an_escaped_character_of_a_text_inside_its_cell_is_read_and_saved`
  and `a_workbook_with_line_breaks_between_its_comments_opens_with_its_formulas` in Zenkai's
  `crates/engine/tests/odd_texts.rs`.
- The export writes a hidden, sheet-scoped `_xlnm._FilterDatabase` defined name for each
  sheet with an AutoFilter, from the filter, so it follows the filter's range; the import
  drops the file's own one for a filtered sheet so it is never written twice
  (`src/export/auto_filter.rs`, `src/export/workbook.rs`, `src/import/mod.rs`). Needs the
  AutoFilter import and export above. Test:
  `a_filtered_sheet_gets_one_filter_database_name_that_follows_its_filter` in
  `src/export/test/test_export.rs`. `get_filter_database_xml`, which writes those names, is
  public so a caller that copies the workbook part from an existing file can put in the
  names a moved filter needs (`src/export/auto_filter.rs`, `src/export/mod.rs`).
- The xlsx export writes `FormulaValue::Cached` formula cells with their formula, cached
  `<v>` and `t` attribute unchanged, and model comparison compares cached formula values
  by their inner value (`src/export/worksheets.rs`, `src/compare.rs`). Needs the unknown
  function cached values patch in `ironcalc_base`. Test:
  `cached_unknown_function_values_export_with_their_formula_and_type` in
  `src/export/test/test_export.rs`.
- The xlsx export writes no value for a formula that reads another workbook and has none kept
  from a file, instead of what it evaluates to here, which the import would then keep as if it
  came from the other workbook. The same goes for a `#REF!` or `#NAME?` of a formula with a name
  that reads other names, as those may be links. Each formula is walked once per sheet, or per
  call of `write_rows_xml`, and a cell under a shared formula is judged as any other
  (`src/export/worksheets.rs`). Needs `reads_a_link` and `reads_a_name_over_names` from the
  `ironcalc_base` patches. Tests: `a_typed_link_is_saved_without_a_value` in
  `crates/engine/tests/external_link_values.rs` and
  `a_typed_link_under_a_shared_formula_is_written_without_a_value` in
  `src/export/test/test_export.rs`.
- The xlsx import keeps what a formula cell of type `e`, `s` or `d` wrote, with its `vm`,
  through `FormulaValue::read_as_error`, and the export writes a cached value kept that way
  with its original `t`, text and, when the package written holds the file's metadata part
  (`ValueMetadata::Kept`, a new argument of `write_worksheet_xml` and `write_rows_xml`), its
  `vm`; IronCalc's own save writes its own metadata part and drops it
  (`src/import/worksheets.rs`, `src/export/worksheets.rs`, `src/export/mod.rs`). Needs the
  kept file values patch in `ironcalc_base`. Test:
  `cached_values_the_model_reads_as_errors_export_as_the_file_wrote_them` in
  `src/export/test/test_export.rs`.
- The xlsx import reads `workbookPr date1904` (`1`, `true`, `0`, `false`) into
  `WorkbookSettings::date_system` and refuses any other value, which read as the 1900 system
  would shift every date by 1462 days; the export writes `<workbookPr date1904="1"/>` for a
  workbook in the 1904 system (`src/import/workbook.rs`, `src/import/mod.rs`,
  `src/export/workbook.rs`). Needs the date system patch in `ironcalc_base`. Tests:
  `workbook_pr_date1904_sets_the_date_system` in `src/import/workbook.rs` and
  `the_1904_date_system_round_trips_and_the_1900_one_writes_nothing` in
  `src/export/test/test_export.rs`.
- The xlsx import reads the compatibility version of Excel, an extension of the workbook part, into
  `WorkbookSettings::compatibility_version` (`load_compatibility_version` in
  `src/import/workbook.rs`, `src/import/worksheets.rs`, `src/import/mod.rs`). The export does not
  write it: Zenkai carries the extension from the file. Needs the patch of LEN and the others in
  `ironcalc_base`. Tests: `the_extension_of_excel_sets_the_compatibility_version` in
  `src/import/workbook.rs` and `crates/engine/tests/text_count_versions.rs`.
- The xlsx import reads the options of `calcPr` into `WorkbookSettings::calculation` and the
  export writes those that differ from the defaults of the schema, where it wrote a bare
  `<calcPr/>`: `calcMode`, `fullCalcOnLoad`, `refMode`, `iterate`, `iterateCount`,
  `iterateDelta`, `fullPrecision`, `calcOnSave`, `concurrentCalc`, `concurrentManualCount` and
  `forceFullCalc`. `calcId` and `calcCompleted` are left out: they say which Excel calculated the
  values and whether it finished, and the values written are IronCalc's. A value outside the schema, a count of iterations outside 1 to 32,767,
  one of threads outside 1 to 1,024 and a negative or infinite change read as the default
  (`load_calculation` in `src/import/workbook.rs`, `src/import/worksheets.rs`,
  `src/import/mod.rs`, `get_calculation_xml` in `src/export/workbook.rs`). Needs the calculation
  settings patch in `ironcalc_base`. Tests:
  `the_calculation_settings_round_trip_without_the_state_of_the_last_calculation` in
  `src/export/test/test_export.rs` and `crates/engine/tests/calc_settings.rs`.
- The xlsx export writes a 0 for a formula, or a cell an array fills, that shows `#CIRC!`, and
  `get_package_parts` takes whether the package then asks for `fullCalcOnLoad`
  (`LoadCalculation`, a new argument). Excel saves the 0 for a circle it does not iterate, and
  asked to calculate it iterates from it; from no value or an error it gives `#VALUE!` for good.
  A formula that leads to a function not known here has no value instead, as the import would
  keep the 0: `write_worksheet_xml` and `write_rows_xml` take which ones do.
  `save_xlsx_to_writer` finds the cells by looking at all (`src/export/mod.rs`,
  `src/export/workbook.rs`, `src/export/worksheets.rs`). Needs `Cell::shows_circular_error` and
  `Model::formulas_that_keep_file_values` from the `ironcalc_base` patches and the export of the
  calculation settings above. Tests: `a_circular_error_is_written_as_0_and_asks_for_a_calculation` in
  `src/export/test/test_export.rs` and `crates/engine/tests/circular_saves.rs`.
- The xlsx import reads an `rgb` colour only when it is 6 or 8 ASCII hex digits (dropping
  the alpha byte of ARGB), instead of slicing `raw[2..]` past a multibyte character at
  byte 2, which panicked on a tab colour or style colour like `rgb="aéaaaaa"`; any other
  value reads as no colour, like the other invalid colours (`src/import/util.rs`,
  `src/import/styles.rs`, and the theme `srgbClr`/`sysClr` values in
  `src/import/theme.rs`). Stands on its own. Tests:
  `parse_rgb_accepts_hex_and_rejects_the_rest` in `src/import/util.rs`,
  `get_color_indexed_precedence_and_guards` in `src/import/styles.rs`,
  `format_hex_rejects_multibyte_and_non_hex` in `src/import/theme.rs` and
  `test_multibyte_rgb_color_is_absent` in `tests/test.rs`.
- The xlsx import reads a fractional font size (`<sz val="10.5"/>`) instead of reading it
  as 11, and one that is not a positive finite number as 11; the export writes it as read
  (`src/import/styles.rs`). Needs the fractional font size patch in `ironcalc_base`. Test:
  `test_fractional_font_sizes_survive_a_round_trip` in `tests/test.rs`.
- The xlsx import reads the kind of an underline (`<u val="double"/>`, `singleAccounting`,
  `doubleAccounting`, `none`) instead of reading every `<u>`, `val="none"` included, as a
  single underline, and the export writes the kind back (`src/import/styles.rs`,
  `src/export/styles.rs`). Needs the underline kind patch in `ironcalc_base`. Test:
  `test_underline_kinds_survive_a_round_trip` in `tests/test.rs`.
- The xlsx import reads `<b val="0"/>`, and the same for `i`, `strike` and the `u` of a rule, as off
  instead of on, and the export writes the ones a conditional format turns off
  (`src/import/styles.rs`, `src/export/dxfs_styles.rs`). Tests: `test_a_font_says_what_it_is_not` and
  `test_the_font_of_a_rule_says_what_it_is_not` in `tests/test.rs`.
- The xlsx import reads a font without `<scheme>` as no theme font (`FontScheme::None`),
  as the schema says, instead of the minor theme font, which the export then wrote and Excel
  draws in the theme's typeface whatever the font's name (`src/import/styles.rs`). Stands on
  its own. Test: `test_a_font_without_scheme_is_not_a_theme_font` in `tests/test.rs`.
- The xlsx import reads a font size outside Excel's range, 1 to 409 points, as the nearest
  end of it, so a size such as `1e308` no longer overflows the automatic row height to
  infinity (`src/import/styles.rs`). Needs the fractional font size import patch. Test:
  `test_font_sizes_outside_excels_range_read_as_its_nearest_end` in `tests/test.rs`.
- The xlsx import reads a row height (`ht`) that is not finite or is negative as the
  default height, and one past Excel's tallest row as 409.5 points, so a file that makes
  one up no longer stores a height Excel repairs (`src/import/worksheets.rs`, sharing the
  `ironcalc_base` `MAX_ROW_HEIGHT`). Tests:
  `test_row_heights_outside_excels_range_are_bounded` and
  `a_zero_height_hidden_row_stays_hidden` in `tests/test.rs`.
- The xlsx import drops an empty `<row>` whose `r` is outside the sheet (1 to 1048576) and
  returns an error for one that holds cells, instead of opening its cells and row entry
  under that number (`src/import/worksheets.rs`). Uses the public `is_valid_row` of
  `ironcalc_base`. Cell references outside the sheet were already an error through
  `parse_reference_a1`. Tests: `test_row_indexes_outside_the_sheet_are_an_error` and
  `test_empty_rows_outside_the_sheet_are_dropped` in `tests/test.rs`.
- The xlsx export writes `xml:space="preserve"` on a shared string, and on the cached `<v>`
  of a text result (`t="str"`), that starts or ends with a space, tab or line break, which
  Excel trims otherwise; other texts are written as before (`src/export/escape.rs`,
  `src/export/shared_strings.rs`, `src/export/worksheets.rs`). Stands on its own. Tests:
  `a_shared_string_item_with_white_space_at_an_end_preserves_it` and
  `text_results_with_white_space_at_an_end_preserve_it` in `src/export/test/test_export.rs`.
- The xlsx import and export read and write `shrinkToFit` on a cell format's `<alignment>`,
  which both dropped, so a file with it lost it on open and save (`src/import/styles.rs`,
  `src/export/styles_util.rs`; the per-item style writer shares the alignment writer, as does
  the conditional formatting one). Needs the `shrink_to_fit` patch in `ironcalc_base`. Test:
  `shrink_to_fit_and_every_vertical_alignment_round_trip` in
  `src/export/test/test_export.rs`.
- The xlsx import and export read and write `textRotation` on a cell format's `<alignment>`,
  which both dropped: the raw value is kept as read, 255 (stacked) and the out-of-range
  181..254 included, and 0 or absent writes nothing (`src/import/styles.rs`,
  `src/export/styles_util.rs`). Needs the `text_rotation` patch in `ironcalc_base`. Test:
  `text_rotation_round_trip` in `src/export/test/test_export.rs`.
- The export leaves out a defined name local to a sheet the workbook does not hold, such as a
  chart sheet of the file, instead of panicking (`src/export/workbook.rs`). Stands on its own.
  Test: `a_name_scoped_to_a_sheet_the_workbook_lacks_is_left_out` in
  `src/export/test/test_export.rs`.
- A name that reads a sheet the exported workbook lacks, such as a macro sheet of the file, is
  written with `#REF!` in its place, as a deleted sheet leaves it, instead of naming a sheet the file
  does not list (`without_missing_sheets` in `src/export/workbook.rs`). `get_defined_name_formulas`
  still keeps it, for a caller that writes into a file with other sheets. Needs `with_sheet_lost` and
  `with_sheets_renamed` of `ironcalc_base`. Tests:
  `a_name_reads_no_sheet_the_exported_workbook_lacks` in `src/export/test/test_export.rs` and
  `a_missing_sheet_read_many_times_is_taken_out_once` in `src/export/workbook.rs`.
- The export doubles a quote in the text of every text rule's formula (contains, does not
  contain, begins with, ends with), as it already did for equals, so a text such as
  `say "hi"` writes a formula Excel parses instead of one it repairs
  (`src/export/conditional_formatting.rs`). Stands on its own. Test:
  `quotes_in_the_text_are_doubled_in_every_text_formula` there.
- The export writes the formulas of a cellIs rule without the leading `=` a rule added
  through the API may hold, as it already did for a formula rule, since a `<formula>` with
  one does not parse in Excel (`src/export/conditional_formatting.rs`). Stands on its own.
  Test: `a_cell_is_formula_is_written_without_its_equals_sign` there.
- The first evaluation of an opened workbook gives each Ctrl+Shift+Enter formula it
  evaluates the cells of its range that the file leaves out or holds blank, charged to the
  open budget. Without them the evaluation stopped at the first one missing, so only the
  first value was shown and summed
  (`src/array_cells.rs`, `Model::evaluate_opened` in `src/open_budget.rs`). Needs the open
  budget. Tests: `src/array_cells.rs` and `crates/engine/tests/array_missing_cells.rs`.
- The other cells of an array formula that is entered are cells of the array from the start, not
  an empty text, so a formula evaluated before the array that reads one evaluates the array first
  instead of keeping `#VALUE!` (`Model::set_user_array_formula` in `src/model.rs`). Stands on its
  own. Tests: `a_formula_above_an_array_reads_its_other_cells_at_once` in
  `src/test/user_model/test_array_formulas.rs` and
  `a_formula_above_an_array_that_comes_back_is_right_and_saved_so` in
  `crates/engine/src/cell_entry.rs`.
- The xlsx import refuses an array or dynamic array formula whose `ref` covers more than
  1,000,000 cells, and a sheet whose array formulas together claim more than 4,000,000
  cells beyond their own, instead of inserting one map entry per cell, which a whole-sheet
  `ref` turned into about 17 billion inserts (`src/import/worksheets.rs`). The first cap
  duplicates `crates/xlsx-reader/src/limits.rs`; the two must change together. The second is
  counted by `ArrayCells` in `ironcalc_base`'s `src/open_budget.rs` for both readers. Stands
  on its own. Tests: `test_array_formula_covering_the_whole_sheet_is_refused`,
  `test_array_formula_of_exactly_one_million_cells_is_accepted`,
  `test_array_formulas_claiming_more_than_four_million_cells_are_refused` and
  `test_backwards_array_formula_range_is_refused` in `tests/test.rs`.
- The export writes the range a structured reference reads, as before, wherever no table
  part goes with it: cell formulas of `save_xlsx_to_writer` and defined names. A formula that
  still names a table is never written as a shared formula, as Excel writes it
  (`src/export/mod.rs`, `src/export/workbook.rs`, `src/export/worksheets.rs`). Needs the
  structured reference patches in `ironcalc_base`. Tests:
  `structured_references_are_kept_and_exported_as_their_ranges` and
  `a_formula_that_names_a_table_is_written_whole` in `src/export/test/test_export.rs`.
- The xlsx import resolves every relationship target it follows (worksheets, theme,
  comments, tables) through one public function, `relationship_part_name`: an absolute
  target such as `/xl/comments/comment1.xml`, which openpyxl writes, from the package root,
  a relative one from the source part's folder with `.` and `..` applied. It replaces
  overwriting the first two characters of a comments or table target with the sheet's
  base folder, which turned an absolute target into `xll/comments/...` and failed the
  file. An external, empty or overlong (`MAX_TARGET_BYTES`) target, or one climbing above
  the package root, names no part and fails the import, except the external comments or
  table of a sheet, which is left out (`src/import/part_names.rs`,
  `src/import/mod.rs`, `src/import/worksheets.rs`). Stands on its own. Tests: in
  `src/import/part_names.rs`, and `comments_load_from_a_relative_or_an_absolute_target`,
  `comments_above_the_package_root_are_an_error` and
  `an_external_comments_or_table_relationship_names_nothing_to_load` in
  `src/import/worksheets.rs`.
- Every resolved part is opened through `PartEntries`, which finds the entry the archive
  holds: its exact name first, else the only entry spelling it with other ASCII case or
  with empty, `.` or `..` segments (`xl//comments1.xml` for `..//comments1.xml`), which
  the importer opened as written before targets were resolved. The spellings are indexed
  once per archive, on the first miss; an entry name above the root or past
  `MAX_TARGET_BYTES`, or a spelling two entries share, is never a fallback. The source
  part's folder is normalised like the target. A sheet's relationships part, from the
  public `relationships_part`, and its targets follow from the resolved sheet name, not
  from the entry spelling it, and are then found the same way (`src/import/part_names.rs`,
  `src/import/mod.rs`, `src/import/worksheets.rs`). Depends on the patch above. Tests: in
  `src/import/part_names.rs`, and `comments_load_from_an_entry_spelled_another_way` and
  `relationships_spelled_another_way_than_their_sheet_still_load` in
  `src/import/worksheets.rs`.
- The parts the importer reads by a fixed name, `xl/workbook.xml` with its relationships,
  `xl/sharedStrings.xml`, `xl/styles.xml` and `docProps/core.xml` and `docProps/app.xml`,
  are found through `PartEntries` too, so an entry such as `xl/SharedStrings.xml` or
  `xl//workbook.xml` loads instead of reading as no shared strings, which emptied every text
  cell without an error, or failing the file. A part the archive lacks under every spelling
  is missing as before: the workbook, its relationships and the styles still fail the import
  (`src/import/mod.rs`, `src/import/metadata.rs`, `src/import/shared_strings.rs`,
  `src/import/styles.rs`, `src/import/workbook.rs`). Depends on the patch above. Tests:
  `test_parts_read_by_name_load_under_another_spelling` and
  `test_missing_workbook_parts_still_fail_the_import` in `tests/test.rs`.
- `PartEntries::entry_name` returns `AmbiguousPart` when no entry has the part's exact name
  and several spell it another way (`xl//sharedStrings.xml` and `XL/sharedStrings.xml`),
  instead of the part's own name, which opened as missing: every text cell loaded empty
  without an error. The importer fails such a file, whichever part it is
  (`src/import/part_names.rs`, `src/import/mod.rs`, `src/import/metadata.rs`,
  `src/import/worksheets.rs`). Depends on the two patches above. Tests:
  `a_spelling_two_entries_share_is_an_error_and_one_above_the_root_names_no_entry` in
  `src/import/part_names.rs` and `test_two_spellings_of_a_part_read_by_name_fail_the_import`
  in `tests/test.rs`.
- `load_from_xlsx_bytes_with_strings` loads a workbook with shared strings its caller has
  already read, and `read_shared_strings_from_string`, which reads them from XML, is public.
  A caller can then read a very large part piece by piece instead of holding its whole tree
  (`src/import/mod.rs`, `src/import/shared_strings.rs`). Stands on its own. Test:
  `given_shared_strings_take_the_place_of_the_part` in `src/import/mod.rs`.
- A shared string inside another, which the schema does not allow, fails the import. Each
  level held the text of the ones inside it, so a small file could ask for many gigabytes
  (`read_shared_strings_from_string` in `src/import/shared_strings.rs`). Stands on its own.
  Test: `test_an_item_inside_an_item_is_an_error` in the same file.
- A text a cell holds itself (`inlineStr` or `str`) finds its shared string in an index
  instead of being compared with every string, which grew with the square of their number
  (`SharedStrings` in `src/import/shared_strings.rs`, `src/import/worksheets.rs`,
  `src/import/mod.rs`). Of equal strings it takes the last, as the model does. Stands on its own; its
  test loads with `load_from_xlsx_bytes_with_strings`. Test:
  `a_text_in_a_cell_takes_the_number_of_the_last_string_equal_to_it` in `src/import/mod.rs`.
- The import splits the cell a formula is in, `<sheet>!<cell>`, at the last `!` instead of the
  first, so a workbook with a formula on a sheet such as `hey!` opens (`parse_reference` in
  `src/import/worksheets.rs`). Stands on its own. Test:
  `parse_reference_splits_at_the_last_exclamation_mark` in the same file.
- The import reads at most `MAX_RULES` conditional formatting rules, holding at most
  `MAX_TEXT_BYTES` of ranges, formulas, values and colors, over all the sheets of a workbook; a
  small part can hold hundreds of thousands, and each one costs memory and time at every
  calculation (`src/import/conditional_formatting.rs`, `src/import/worksheets.rs`).
  `load_from_xlsx_bytes_reporting` tells which sheets lack rules (`src/import/mod.rs`). Stands on
  its own. Tests: `rules_past_the_room_left_are_not_read_and_the_sheet_says_so` and those after it
  in `src/import/conditional_formatting.rs`.
- `load_from_xlsx_bytes_reporting` takes the error each value metadata index stands for, as the
  caller read them from the rich values: the index only counts them, and the import took 1 as
  `#CALC!` and 2 as `#SPILL!`, which it still does when given none (`src/import/rich_errors.rs`,
  `src/import/mod.rs`, `src/import/worksheets.rs`). Needs the patch above. Test:
  `an_index_stands_for_the_error_of_its_rich_value` in `src/import/rich_errors.rs`.
- A workbook that neither holds nor names a styles part, which the format allows, opens with the
  styles of a new one instead of failing. `DEFAULT_STYLES` is exposed so a caller can add the part
  when it saves (`src/import/styles.rs`, `src/import/mod.rs`). Tests:
  `the_default_styles_are_those_of_a_part_without_lists` in `src/import/styles.rs` and
  `crates/engine/tests/no_styles_part.rs`.
- `LoadedWorkbook` tells when a column has a style past `cellXfs`, which the import reads as the
  default one, so a caller does not copy the index beside new styles (`src/import/worksheets.rs`,
  `src/import/mod.rs`). Test: `a_column_style_past_cell_xfs_is_not_copied_beside_new_styles` in
  `crates/engine/tests/no_styles_part.rs`.
- The import keeps the attributes the schema gives a `<definedName>` besides its name and its sheet,
  such as `hidden` and `comment`, and the export writes them back with their `_xHHHH_` sequences as
  the file had them; both dropped them, so a hidden name showed. One with a value outside the schema
  is left out, and the export leaves out those that say which macro a name is (`function`,
  `vbProcedure`, `xlm`, `functionGroupId`, `shortcutKey`), as it writes no macros. The name of a
  sheet's AutoFilter is still written from the filter (`src/import/workbook.rs`,
  `src/export/workbook.rs`, `src/export/escape.rs`). Needs `DefinedName::attributes` of the
  `ironcalc_base` patch. Tests: `the_attributes_of_a_name_are_read_as_they_were_written` and
  `the_name_of_a_macro_is_written_as_a_plain_one` in `src/export/test/test_export.rs`,
  `an_attribute_of_a_name_outside_the_schema_is_not_kept` in `src/import/workbook.rs` and
  `crates/engine/src/name_attributes_tests.rs`.
- The import decodes the `_xHHHH_` escapes in the name of a table column, such as the `_x000a_` of
  a line break, which the header cell holds as the character. A formula may name the column either
  way: `decode_xlsx_escapes` moved to `expressions::utils` of `ironcalc_base`, where the lookup of a
  column and the formulas kept as text use it (`src/expressions/parser/mod.rs`, `src/line_edit/`).
  Tests: `a_column_name_is_read_without_its_escapes` in `src/import/tables.rs`,
  `a_name_the_formula_escapes_as_a_file_does_is_found` in `src/line_edit/renamed_columns.rs` and
  `crates/engine/tests/escaped_table_columns.rs`.
- The import decodes the `_xHHHH_` escapes in the texts and the column names of the formulas of
  cells, defined names and conditional formats, which the export already wrote: a text like
  `_x0041_` in a formula gained a `_x005F_` in each save (`src/import/worksheets.rs`,
  `src/import/workbook.rs`, `src/import/conditional_formatting.rs`). Needs `decode_formula_escapes`
  in `src/expressions/utils/mod.rs` of `ironcalc_base`. Tests: `formula_escape_tests` there and
  `crates/engine/tests/formula_text_escapes.rs`.

Zenkai-only, not for upstream:

- The empty `[workspace]` table in `Cargo.toml`, so the crate builds on its own
  while living inside Zenkai's workspace directory.
- The path-only `ironcalc` dev-dependency with the `mock_time` feature, which the published
  crate strips from `Cargo.toml`. Without it the generated tests compare templates holding
  `NOW()` and `TODAY()` against today's clock and fail as the date moves.
- `zip` without default features, only `deflate` and `time`: an xlsx never uses zstd,
  bzip2 or AES entries, and the zstd crates zip 0.6 pulls in carry RUSTSEC-2026-0403 and
  RUSTSEC-2026-0410.

## ironcalc_base 0.8.3

The crates.io release of [IronCalc](https://github.com/ironcalc/IronCalc)'s engine
(release commit 9bed9ec), with Zenkai's changes on top. The first commit that adds it is
the published crate unchanged, so `git log -p -- vendor/ironcalc_base` shows only our
changes. Zenkai builds it in place of the crates.io release through `[patch.crates-io]` in
the root `Cargo.toml`. Run its tests with:

```powershell
cargo test --manifest-path vendor\ironcalc_base\Cargo.toml --target-dir target\vendor
```

Meant for upstream, each with tests. Unless noted, each stands on its own:

- A caller can keep the shared strings with fonts of their own out of those a new text shares
  (`Model::keep_apart_strings_with_fonts` in `src/model.rs`, and the same in
  `src/user_model/common.rs`), and a cell given the text it holds keeps its string. Stands on
  its own. Tests: `src/test/test_strings_with_fonts.rs`.
- `column_to_number` saturates while it reads the letters, so a column identifier longer
  than any real one is `Column is not valid.` instead of overflowing, which panicked in
  debug builds and could wrap to a valid column in release (`src/expressions/utils/mod.rs`).
  Stands on its own. Test: `a_column_past_any_real_one_is_invalid_not_an_overflow` in
  `src/expressions/utils/test.rs`.
- The A1 lexer reads a name that reads as a cell but is followed by `[`, such as
  `Tbl1[Qty]`, as a structured reference instead of a cell followed by an illegal `[`, so a
  table whose name another application allowed resolves (`src/expressions/lexer/mod.rs`).
  Anything that is not a full structured reference, such as `A1[`, is read as before. Stands
  on its own. Tests: `src/expressions/lexer/test/test_tables.rs` and
  `src/expressions/parser/tests/test_tables.rs`.
- A reference to a sheet of another workbook as files write it without quotes, `[1]Sheet1!A1`,
  reads as `'[1]Sheet1'!A1` does, a reference to a sheet that is not there, instead of not
  parsing (`consume_linked_sheet` in `src/expressions/lexer/mod.rs`). The other cells of its
  formula then move with inserted lines and shift with a fill, and typed it gives `#REF!`, as
  the quoted form does. `[1]!Name`, `[1]Jan:Mar!A1` and `[Book.xlsx]Sheet1!A1` still do not parse.
  Stands on its own. Tests: `src/expressions/lexer/test/test_links.rs`.
- A structured reference whose column name has no closing `]`, such as `tbInfo[Qty`, is an
  illegal token instead of a reference to a column named `Qty`
  (`src/expressions/lexer/structured_references.rs`). Stands on its own. Test:
  `table_reference_without_its_closing_bracket_is_illegal` in
  `src/expressions/lexer/test/test_tables.rs`.
- Structured references are written back as they were read, such as `Sales[Qty]` or
  `Sales[[#This Row],[Qty]]`, instead of as the absolute range they resolve to (#552).
  The parser keeps a `StructuredReference` on the `ReferenceKind` or `RangeKind` it
  resolves to, which evaluation ignores (`src/expressions/parser/structured_reference.rs`,
  `src/expressions/parser/mod.rs`). Stringify writes it while a displacement leaves its
  cells in place and the moved range otherwise, unless the edit carries its table (see
  `carry_tables` below);
  `[#This Row]` is kept while whole rows move with its formula (`stringify.rs`). Cut and
  paste keep it while its cells stay (`move_formula.rs`). The R1C1 lexer reads structured
  references, so the internal form stores them (`src/expressions/lexer/mod.rs`).
  `[#This Row]` resolves to the row of the formula's cell instead of the row it was typed
  in, so a copied or filled formula reads its own row, as in Excel. A structured reference
  into a deleted sheet is `#REF!`. Renaming a sheet moves its tables with it, and a
  duplicated sheet reads its own cells instead of the table it copied
  (`src/new_empty.rs`). Conditional formats keep storing ranges, as Excel refuses a
  table in them (`src/model.rs`).
  Undoing a row or column edit writes back the formulas that held a structured reference
  before it, kept in a `Diff::RestoreFormulas` step (`src/user_model/`) in their stored
  R1C1 form, which is stored again without being read, so it holds even while the parser
  lacks the table (`Model::store_internal_formula`). Renaming a sheet renames the sheet of
  the parser's own tables too, instead of replacing them with `workbook.tables`.
  `forget_structured_references` lets a caller write ranges for tables a file drops.
  Needs the lexer patch above. Tests: `src/test/test_structured_references.rs`,
  `src/expressions/parser/tests/test_tables.rs` and
  `src/expressions/lexer/test/test_tables.rs`.
- `UserModel::rename_table_columns` gives columns of a table new names, all at once, in the
  formulas of the cells, in the defined names and in the tables of the parser, as one step of
  the history (`Diff::RenameTableColumns`). `ColumnRenames::in_formula` does it in the text of a
  formula (`src/line_edit/renamed_columns.rs`, `src/line_edit/lost_columns.rs`) (#1075). Needs
  the structured references patch above. Tests: `src/line_edit/renamed_columns.rs` and
  `crates/engine/tests/renamed_table_headers.rs`.
- In the formulas kept as text, `Sales[@x]` also names the column called `@x`, as Excel writes it in
  a file, when a column is renamed or deleted (`src/line_edit/renamed_columns.rs`,
  `src/line_edit/lost_columns.rs`). Needs the patch above. Test:
  `a_name_with_an_at_sign_is_told_from_the_row_of_the_formula`.
- Table names, column names and the special items of a structured reference match ignoring
  case, as in Excel, and the reference keeps the table's and column's own case
  (`src/expressions/parser/mod.rs`, `src/expressions/lexer/structured_references.rs`)
  (#554). Needs the structured references patch above. Tests: `table_and_column_names_match_ignoring_case`
  in `src/expressions/parser/tests/test_tables.rs` and
  `names_typed_in_any_case_evaluate_and_are_written_in_the_tables_case` in
  `src/test/test_structured_references.rs`.
- A structured reference to rows its table lacks, such as `[#Totals]` without a totals row
  or `[#Headers]` without a header row, evaluates to #REF! and keeps its text, as in Excel:
  `WrongRangeKind` carries the `StructuredReference` (`src/expressions/parser/mod.rs`,
  `structured_reference.rs`, `stringify.rs`, `move_formula.rs`) (#618). Needs the structured
  references patch above. Tests: `a_reference_to_rows_the_table_lacks_is_written_as_read` in
  `src/expressions/parser/tests/test_tables.rs` and
  `a_reference_to_rows_the_table_lacks_is_a_ref_error_that_keeps_its_text` in
  `src/test/test_structured_references.rs`.
- A table name with empty brackets or alone, such as `Sales[]` or `sales`, is the data of the
  table in any function, as in Excel, instead of `#NAME?`. Files and the internal form hold
  `Sales[]` and the shown text is `Sales`, unless that reads back as something else: a cell, a
  column, a boolean of the language or a defined name (`StructuredReference::reads_alone`)
  (`src/expressions/lexer/structured_references.rs`, `src/expressions/parser/mod.rs`,
  `structured_reference.rs`, `stringify.rs`) (#763). A defined name of the same name is still
  read first. The parser no longer makes a `Node::TableNameKind`. Needs the structured
  references patch above. Tests: `empty_brackets_name_the_whole_table` in
  `src/expressions/lexer/test/test_tables.rs`, `a_table_name_alone_is_the_data_of_the_table` and
  `a_table_whose_name_alone_reads_otherwise_keeps_its_brackets` in
  `src/expressions/parser/tests/test_tables.rs` and
  `structured_references_are_written_as_read_and_read_their_ranges` in
  `src/test/test_structured_references.rs`.
- Deleting a column named at either end of a structured span, such as `Price` in
  `Sales[[Qty]:[Price]]`, writes `#REF!`, as in Excel, instead of the range that is left,
  while plain ranges and references that name no column still shrink
  (`CellMove::loses_named_column` in `src/expressions/parser/displace.rs`) (#763).
  `TableMoves::delete_later` tells an edit which columns the same command deletes in later
  ones, as the first may write the reference as a range. A formula that becomes `#REF!` is
  always evaluated again (`src/line_plan.rs`). Needs `displace.rs` and `carry_tables` below.
  Test: `deleting_an_end_of_a_span_of_table_columns_gives_ref` in
  `src/test/test_structured_references.rs`, and Zenkai's
  `crates/engine/src/deleted_table_columns_tests.rs`.
- A formula naming a table whose `ref` does not read is a parse error that keeps its text,
  instead of a panic, and a table never reads outside its `ref`, whatever row counts or columns
  a file gives it: that is `#REF!` (`src/expressions/parser/mod.rs`). Needs the patch above for
  rows a table lacks. Tests: `crates/engine/tests/structured_references.rs`.
- Incremental recalculation: `src/dependency_index.rs`, `src/incremental.rs`,
  `src/user_model/recalculation.rs` and the hooks in `src/model.rs`, `src/new_empty.rs`,
  `src/lib.rs`, `src/user_model/{common,undo_redo,clipboard,mod}.rs`. Builds on
  ironcalc/IronCalc#1435. Tests: `src/test/test_incremental.rs`,
  `src/test/test_recalculation_fallbacks.rs`.
- `Model::full_evaluations` counts the evaluations of every formula, so a caller can tell
  whether an edit evaluated in full (`src/incremental.rs`, `src/model.rs`,
  `src/new_empty.rs`). Needs the incremental recalculation. Test:
  `full_evaluations_counts_only_full_evaluations` in `src/test/test_incremental.rs`.
- `Model::formula_evaluations` counts the formulas evaluated since the model was created, so a
  caller can check that an edit evaluates each one it reaches once and leaves the others alone
  (`src/model.rs`, `src/new_empty.rs`). Its tests need the incremental recalculation:
  `formula_evaluations_counts_each_formula_reached_once` and
  `formula_evaluations_counts_only_those_an_edit_reaches` in `src/test/test_incremental.rs`.
- A formula that evaluates to an empty cell reads as 0 the first time too (`src/model.rs`,
  `evaluate_cell`). Tests: `src/test/test_empty_formula_result.rs`.
- `UserModel::set_user_inputs` enters many scattered cells as one undo step evaluated once:
  the formulas are found by their text in a map, row heights are planned once for all the
  rows, a formula entered over a formula keeps the style of its cell, one entered over an array
  formula of a single cell stays an array formula, and a formula that does not parse is
  reported instead of stored (`src/user_model/set_inputs.rs`, which also takes the row
  height of an entered text out of `set_user_input`). Needs the incremental recalculation
  and the row entry changes. Tests: `src/test/user_model/test_set_user_inputs.rs`.
- The step of `UserModel::set_user_inputs` holds its cells in one list and their inputs in one
  text (`Diff::SetCellValues` and `EnteredCells` in `src/user_model/history.rs`), instead of a
  diff, a box and a string per cell, and takes its inputs one by one from an iterator, so a
  caller frees each as it is entered or stops part way (`src/user_model/set_inputs.rs`,
  `undo_redo.rs`, `recalculation.rs`). Needs `UserModel::set_user_inputs`. Tests:
  `a_batch_keeps_its_step_through_a_dump` and
  `a_step_of_many_inputs_reports_every_cell_it_changes` in
  `src/test/user_model/test_set_user_inputs.rs`.
- `UserModel::set_cells_number_format` gives scattered cells a number format as one undo step
  of two style indexes per cell (`src/user_model/set_inputs.rs`). Needs
  `UserModel::paint_format`. Test:
  `many_cells_take_a_number_format_and_keep_the_rest_of_their_style` in
  `src/test/user_model/test_set_user_inputs.rs`.
- Undo and redo move a step from one list to the other instead of copying it
  (`src/user_model/common.rs`, `src/user_model/history.rs`). Stands on its own. Covered by the
  history tests.
- `UserModel::undo_moves_lines` and `UserModel::redo_moves_lines` tell whether a step moves rows
  or columns without listing its cells (`src/user_model/common.rs`,
  `src/user_model/history.rs`). Stands on its own.
- Redoing a long step finds its formulas in an index of the shared formulas instead of
  scanning them for each cell (`KnownFormulas` in `src/model.rs`, `apply_diff_list` in
  `src/user_model/undo_redo.rs`). Needs the map lookup `Model::store_formula_known`. Test:
  `redoing_many_formulas_around_sheet_edits_gives_each_cell_its_own` in
  `src/test/user_model/test_set_user_inputs.rs`.
- A long paste, of text or of copied cells, finds its formulas in that index too, instead of
  comparing each with all the shared formulas of the sheet, which made pasting n distinct
  formulas quadratic (`src/user_model/clipboard.rs`, `KnownFormulas::worth_for` in
  `src/model.rs`). Needs the patch before this one. Tests:
  `pasting_many_formulas_does_not_compare_each_with_all_the_others`,
  `pasting_many_copied_formulas_does_not_compare_each_with_all_the_others`,
  `a_long_paste_stores_what_typing_each_cell_does` and
  `a_long_paste_of_copied_cells_stores_what_short_ones_do` in
  `src/test/user_model/test_paste_csv.rs`.
- `Model::entered_number` gives the number and format an input would be stored as
  (`src/model.rs`). Stands on its own.
- A workbook with circular references keeps its dependency index, and an edit is
  recalculated incrementally unless a cell it changes is, or reads, a cell a cycle was
  found at, or the workbook has a formula that reads cells found at run time
  (INDIRECT, OFFSET, CELL, INFO, names) (`src/incremental.rs`,
  `src/dependency_index.rs`, `Model::circular_cells`). The cells a cycle taints are kept
  up to `MAX_TAINTED_CELLS`; past that, or past the walk limit, the overflow is remembered
  until the index is rebuilt and such edits are evaluated in full without walking again.
  Needs the incremental recalculation. Tests: `src/test/test_incremental_cycles.rs`,
  `dependents_of_stops_past_the_cells_allowed` in `src/dependency_index.rs`.
- Conditional formatting is re-evaluated after an incremental recalculation only for the
  rules, and for rules that look at one cell at a time only for the cells, that the
  changed cells can affect; each rule keeps what it gave to its cells and
  `get_extended_style_for_cell` merges them in priority order, so the results are those of
  a full evaluation (`src/cf_runs.rs`, `src/conditional_formatting.rs`,
  `src/dependency_index.rs`, `src/incremental.rs`). Needs the incremental recalculation.
  Tests: `src/cf_runs.rs`, `src/dependency_index.rs`,
  `src/test/conditional_formatting/incremental.rs`.
- Collecting the spill anchors reads each row's cells in column order without allocating
  a vector per row, and the walks that look for formula cells or dynamic anchors skip a
  sheet with no formulas (`src/model.rs`, `get_formula_cells`, `collect_spill_cells`,
  `src/incremental.rs`, `build_dependencies`). Stands on its own. Tests:
  `src/test/test_full_evaluation_cells.rs`.
- A full evaluation orders a spill before the formulas that read its cells through others,
  names, OFFSET, INDIRECT, `B1:OFFSET(B1,9,0)` or the size SUMIF gives a range too, not only
  before the spills that read them directly; it
  starts again only for a spill that reached cells it did not cover, and records reads only
  while the spills are evaluated (`src/spill_reads.rs`, `src/model.rs`,
  `order_grown_spills`). Upstream has the fault. Tests:
  `src/test/dynamic_evaluation/test_evaluation_order.rs`.
- A formula that a spill blocked is evaluated again when that spill shrinks later in the same
  evaluation, instead of keeping `#SPILL!` over empty cells until the next one; each spill
  that shrinks repeats the evaluation of the spills once at most
  (`src/spill_reads.rs`, `evaluate_cells` and `set_cells_with_result` in `src/model.rs`).
  Needs the patch before this one. Tests:
  `src/test/dynamic_evaluation/test_spill_after_shrink.rs` and
  `only_a_spill_that_blocked_a_formula_frees_cells` in `src/spill_reads.rs`.
- Hiding or showing rows records the sheet instead of every cell of the rows, and the next
  evaluation starts at the formulas calling SUBTOTAL over that sheet, which the dependency
  index lists with the sheets they name, as it does at volatile ones, so no formula is
  indexed again; a conditional formatting rule calling SUBTOTAL keeps what it reads and is
  evaluated again in full only when rows of the sheets it names were shown or hidden
  (`src/user_model/recalculation.rs`, `src/dependency_index.rs`, `src/incremental.rs`,
  `src/cf_runs.rs`). Needs the incremental recalculation and its conditional formatting
  patch. Tests: `src/test/test_hidden_rows_recalculation.rs`, `src/incremental.rs`,
  `src/cf_runs.rs`.
- A sheet's AutoFilter in the model (`Worksheet::auto_filter`: range, per-column criteria,
  sort state, extension lists, the rows it hides listed apart from rows hidden by hand,
  and apart again the rows its kept rules hide), set through `UserModel::set_auto_filter`
  as one undoable diff that stores each side without its lists of rows and the rows it
  moves in or out of them, with `set_scattered_rows_hidden` hiding or showing any set of
  rows as one diff that stores only the rows it flips. Inserting or deleting rows and
  columns moves the filter, its rows and its sort, in a diff of its own after the move's so
  undo and redo restore it exactly; a filtered row the move leaves the filter no longer
  lists (the new header, or every row once the last criterion or the filter goes) is shown
  in the same step. A row shown by hand, one at a time or through `set_rows_hidden_in_bulk`,
  leaves the filter's list in the same step. Deleting a sheet and undoing brings its filter
  back (`src/auto_filter.rs`, `src/types.rs`, `src/model.rs`,
  `src/user_model/common.rs`, `src/user_model/history.rs`, `src/user_model/undo_redo.rs`).
  `MoveRows` and `MoveColumns` do not move it yet. A filter, or its sort, outside the sheet
  is refused by `set_auto_filter` and by `Model::from_workbook`, and a decoded history
  whose steps put one back is refused, so a workbook decoded from bytes cannot carry one. Needs the incremental recalculation and the hidden rows patch
  above: rows shown or hidden, and a filter that starts or ends, recalculate the formulas
  calling SUBTOTAL (`src/user_model/recalculation.rs`). Tests: `src/test/user_model/test_auto_filter.rs`.
- SUBTOTAL 1 to 11 leave out every hidden row of a sheet while a filter with criteria, the
  AutoFilter or that of a table, is on it, and count the rows hidden by hand otherwise, as
  Excel does (`is_filtering` in `src/functions/subtotal.rs`) (#884). A step that starts or ends
  a filter evaluates the SUBTOTAL over the sheet even when it hides or shows no row
  (`FilterFrames::start_or_end_filtering` in `src/auto_filter.rs`,
  `src/user_model/recalculation.rs`). The importer only says that a table has filters when a
  column of its filter holds a rule (`ironcalc/src/import/tables.rs`). Needs the AutoFilter
  model above. Tests: `crates/engine/src/subtotal_tables_tests.rs` in Zenkai and
  `src/test/user_model/test_filtered_subtotal.rs`.
- SUBTOTAL 110 and 111 leave out the rows hidden by hand, as 101 to 109 do
  (`src/functions/subtotal.rs`). Tests in the same file.
- Hiding or showing a sheet leaves nothing to recalculate: a sheet's visibility changes no
  value, so `Diff::SetSheetState` no longer makes the next evaluation a full one
  (`src/user_model/recalculation.rs`). Needs the incremental recalculation. Test:
  `hiding_and_showing_a_sheet_change_no_value` in `src/test/test_recalculation_fallbacks.rs`.
- Text criteria as in Excel: `<=` and `>=` compared the wrong way round, and `<>text`
  skipped non-text cells (`src/functions/util.rs`). Tests:
  `src/test/test_criteria_semantics.rs`.
- Text criteria matched without allocating per cell (`src/functions/util.rs`).
- SUMIF, COUNTIF and the rest of the family read each large range once per
  recalculation (`src/criteria_ranges.rs`, `src/functions/statistical/if_ifs.rs`). Tests:
  `src/test/test_criteria_ranges.rs`. Needs the incremental recalculation for
  `Model::circular_hits` and for turning the cache on around `evaluate_incremental`;
  without it, only the hooks in `Model::evaluate` remain.
- SUMIF and SUMIFS round the exact sum once instead of adding in order
  (`src/exact_sum.rs`), so the result does not depend on the order cells are added in;
  it can differ from upstream in the last bit. Tests: `src/exact_sum.rs`,
  `src/test/test_fn_sumifs.rs`.
- SUMIF, SUMIFS, COUNTIF and COUNTIFS keep their totals between recalculations and
  update them by what an edit changed instead of reading their ranges again
  (`src/criteria_totals.rs`, `src/criteria_ranges.rs`, `src/incremental.rs`,
  `Model::criteria_deltas`). Tests: `src/test/test_criteria_totals.rs`,
  `src/criteria_ranges.rs`. Needs the incremental recalculation, the exact sum and the
  per-evaluation criteria ranges above.
- COUNTIF and COUNTIFS walk the sheet for its used area only when a range is a whole
  row or column (`src/functions/statistical/if_ifs.rs`); the walk cost about 60 ms per
  call on a 3M-cell sheet. Covered by `src/test/test_criteria_semantics.rs`.
- COUNTIFS over a whole-sheet range like `A:XFD` counted its blank tail in i32, which
  overflowed (`src/functions/statistical/if_ifs.rs`). Tests:
  `src/test/test_criteria_semantics.rs`.
- VLOOKUP, HLOOKUP, MATCH, XLOOKUP and XMATCH compare a text lookup value without
  `*`, `?` or `~` with each cell directly instead of compiling a regex for it on every
  call (`wildcard_matcher` in `src/functions/util.rs`). Stands on its own. Tests in
  `src/functions/util.rs`.
- VLOOKUP, HLOOKUP, MATCH (match type 0) and XLOOKUP (exact match, first or last item)
  search a row or column of cells without formulas through an index from each value to its
  first and last position, built the second time an evaluation searches it and dropped when
  the evaluation ends or a spill writes cells of it (`src/lookup_indexes.rs`, the hooks in
  `src/model.rs`, `src/incremental.rs` and `src/new_empty.rs`). Each index keys values as
  the exact lookup rule below compares them; text with wildcards (in VLOOKUP, HLOOKUP and
  MATCH), infinite numbers, blank lookup values and sorted searches are still searched
  cell by cell. Needs the incremental recalculation for the `evaluate_incremental` hooks;
  without it, only the hooks in `Model::evaluate` remain. Tests:
  `src/test/test_lookup_indexes.rs`, `src/lookup_indexes.rs`.
- VLOOKUP, HLOOKUP, MATCH, XLOOKUP and XMATCH find an exact match by one rule, as Excel
  does: numbers by their exact value, 0 equal to -0, text in lowercase, booleans as they are,
  and a blank cell only for XLOOKUP's and XMATCH's blank lookup value, never for FALSE, 0
  or "". Sorted and approximate searches, LOOKUP included, order numbers by their exact value too
  (`compare_lookup_values` in `src/functions/util.rs`, `Ord` in `src/calc_result.rs`), so 0.1+0.2
  is above 0.3 there. Upstream compared blanks as FALSE, 0 and "", text in uppercase in XLOOKUP and
  numbers within `f64::EPSILON` or by 15 digits (`LookupKey` and `exact_matcher` in `src/functions/util.rs`,
  used by the functions and by `src/lookup_indexes.rs`). Needs the lookup index patch
  above, whose keys it replaces. Tests: `src/test/test_exact_number_lookups.rs`,
  `src/test/test_lookup_indexes.rs`,
  `src/functions/util.rs`, `src/lookup_indexes.rs`.
- XLOOKUP and XMATCH for the next smaller or larger item take a blank as larger than anything else, as
  Excel does; upstream compares it as FALSE, 0 and "" (`compare_neighbours` in `src/functions/util.rs`).
  The blanks after the data of a whole column or row count too (`neighbour_in_whole`). Needs the
  exact match patch above. Tests: `src/test/lookup_and_reference/test_neighbour_lookups.rs`.
- VLOOKUP, HLOOKUP, LOOKUP and MATCH (match types 1 and -1) search sorted values passing over
  blanks, errors and values of another type than the one searched, as Excel does. They
  find the last of equal values, and MATCH -1 the first. A blank searched counts as 0
  (#1089). Upstream compared a blank as 0, "" or FALSE, so a range longer than
  its data gave its last blank (`SearchedVector` in `src/functions/binary_search.rs`). Needs the exact
  match patch above. Tests in
  `src/test/lookup_and_reference/test_sorted_lookups.rs`.
- MATCH, VLOOKUP, HLOOKUP and LOOKUP with sorted values look first at the lower of the two cells in
  the middle, as Excel does, which gives its answer when the values are out of order
  (`SearchedVector::find_sorted` in `src/functions/binary_search.rs`, #1093). Needs the patch above.
  Tests: `src/test/lookup_and_reference/test_sorted_lookups.rs`.
- The binary searches of XLOOKUP and XMATCH for an equal or the next smaller item in values that
  ascend keep an equal value they have seen, as Excel does; upstream went on to its left and lost
  it when a blank, larger than anything else, was there (`binary_search_or_smaller` in
  `src/functions/binary_search.rs`, #1093). Stands on its own. Tests:
  `src/test/lookup_and_reference/test_binary_lookups.rs`.
- The binary searches of XLOOKUP and XMATCH for the next larger item in values that ascend halve the
  values as the one for the next smaller does, so both find the same of several equal values, as
  Excel does (`binary_search_ascending` in `src/functions/binary_search.rs`, #1093). Upstream walked
  back from the first one it met and stopped at the second cell. Needs the patch above. Tests:
  `src/test/lookup_and_reference/test_binary_lookups.rs`.
- A number, a text or a boolean is smaller than an empty argument, as it is than a blank cell; upstream
  took each as larger than the other (`Ord for CalcResult` in `src/calc_result.rs`, #1093). Stands on
  its own. Tests: `src/test/lookup_and_reference/test_binary_lookups.rs`.
- XLOOKUP and XMATCH look for an empty argument as for a blank cell, and a search for a blank in a
  whole column or row finds those after its data (`Model::evaluate_sought_value` in
  `src/functions/lookup_and_reference/mod.rs`, `src/functions/xlookup.rs` and `xmatch.rs`, #1093).
  Needs the patch of `neighbour_in_whole`. Tests:
  `src/test/lookup_and_reference/test_binary_lookups.rs`.
- XLOOKUP refuses wildcards in a binary search always, as XMATCH does; upstream refused them only
  when it found something (`Model::xlookup_position` in `src/functions/xlookup.rs`, #1093). Stands
  on its own. Tests: `src/test/lookup_and_reference/test_binary_lookups.rs`.
- The binary searches of XLOOKUP and XMATCH look at all of a whole column or row, as Excel does,
  and not only up to the last used cell. The cells after it count as blanks without being read or
  walked, so a search still halves (`SearchedCells` in `src/functions/binary_search.rs`, #1093).
  Needs the patch for the next smaller or larger item above, whose count of the
  whole line it uses, and the one that keeps an equal value. Tests: `src/test/test_binary_search.rs`,
  `src/test/lookup_and_reference/test_binary_lookups.rs`.
- VLOOKUP, HLOOKUP and MATCH with an exact match look for 0 when the value searched is blank or
  omitted, as Excel does (`blank_as_zero` in `src/functions/lookup_and_reference/mod.rs`, #632).
  Upstream gave `#N/A`. Tests in `src/test/test_lookup_indexes.rs`.
- `UserModel::range_clear_contents_of_areas` clears several areas of a sheet as one undo
  step, so a sparse selection clears only the cells it holds instead of every cell of its
  box; an array formula may span areas as long as it lies inside the given bounds
  (`src/user_model/common.rs`, `Model::arrays_inside` and `Model::clear_area_contents` in
  `src/model.rs`). Tests: `src/test/user_model/test_clear_areas.rs`.
- `Worksheet::sheet_data` is a `CellStore` (`src/cell_store.rs`) instead of nested
  `HashMap`s, so the cell layout can change without touching the callers; the importer
  and exporter of `ironcalc` use it too. No behaviour change, same bitcode encoding.
  Tests in the module.
- `CellStore` keeps each row as two sorted vectors (columns and cells) instead of a hash
  map per row, and `Cell` is 32 bytes instead of 80: the error detail of a formula value
  (`FormulaValue::error`) and the payloads of `Cell::ArrayFormula` and `Cell::SpillCell`
  (`Cell::new_array_formula`, `Cell::new_spill_cell`, `Cell::dynamic_range`,
  `Cell::spill_anchor`, `Cell::formula_value`) are boxed. A stored cell costs about 40 B
  instead of 147. The bitcode encoding of a `Cell` is unchanged (tests compare it with the
  inline fields); the encoding of a `CellStore` changed, so `.ic` files written by earlier
  builds do not load. Tests: `src/cell_store.rs` (random operations against the nested
  maps, size, encoding).
- `CellStore::append` moves the rows of another store into the first, so a caller that
  reads a sheet in pieces can build each piece in its own store and join them
  (`src/cell_store.rs`). Stands on its own. Test in the module.
- `CellStore::row_cells_between` gives the cells of one row between two columns, from either end,
  without reading the others (`src/cell_store.rs`). Needs the `CellStore` patch. Test:
  `the_cells_between_two_columns_of_a_row_are_read_from_either_end` in the module.
- `Model::delete_columns` removes the `CellStore` rows it leaves without cells, so the used
  range matches the cells; rows that were already empty and row height, style and hidden
  state (kept in `Worksheet::rows`) stay. Needs the `CellStore` patch. IronCalc's own
  exporter writes only `sheet_data` rows, so an emptied row's height or style reaches the
  file only through Zenkai's save, which re-adds every `Worksheet::rows` entry; an upstream
  PR must export those rows too. Tests:
  `delete_columns_drops_rows_left_without_cells` in `src/test/test_actions.rs` and
  `delete_column_undo_redo_restores_cells_and_used_range` in
  `src/test/user_model/test_multi_row_column.rs`.
- `StaticResult` derives `Clone`, `Debug` and `PartialEq`, so a caller can copy a
  sheet's parsed formulas, for instance to save them away from the model
  (`src/expressions/parser/static_analysis.rs`).
- `UserModel::fill_formula` writes the formula of one cell over an area by storing the
  same formula index in each cell, instead of printing, parsing and storing a text per
  cell. It leaves the cells alone and returns false when a reference would leave the sheet
  or invert a range, or the area holds an array or a spill, so the caller fills as text. A
  dynamic formula that gives one value is filled, and filled over, as a plain one.
  Undo restores the old cells and removes the ones that did not exist; redo reads the
  source cell again (new `Diff::FillFormula`).
  `UserModel::begin_edit_group` and `end_edit_group` join the edits between them into one
  undo step, evaluating once (`src/user_model/fill_formula.rs`, `common.rs`). Tests:
  `src/test/user_model/test_fill_formula.rs`.
- `UserModel::abandon_edit_group` ends an edit group by taking back what was edited in it,
  recording nothing, so a cancelled command leaves the undo and redo lists as they were.
  A group that evaluated nothing and changed no cell leaves the results as they stand
  instead of evaluating again, unless taking the edits back failed: the group keeps a copy of
  what was pending when it began (`src/user_model/common.rs`,
  `src/user_model/recalculation.rs`). Needs the edit group patch above. Tests:
  `an_abandoned_group_takes_back_its_edits_and_keeps_both_lists` in
  `src/test/user_model/test_fill_formula.rs`,
  `abandoning_rule_changes_evaluates_only_what_the_group_evaluated` and
  `abandoning_what_cannot_be_undone_evaluates_what_is_left` in
  `src/test/test_recalculation_fallbacks.rs`.
- `UserModel::end_edit_group` does not evaluate again a group that `evaluate` already
  evaluated after its last edit, so a caller can evaluate before choosing to end or
  abandon the group (`src/user_model/common.rs`, `src/user_model/recalculation.rs`). Needs
  the edit group patch above. Test: `rule_changes_in_an_edit_group_evaluate_the_rules_once`
  in `src/test/test_recalculation_fallbacks.rs`.
- `UserModel::evaluate_if_left_out` evaluates when an edit would have, had evaluation not been
  paused, so a caller can change the parser tables after an undo or redo and evaluate once,
  and not at all after one that needs no evaluation, and returns whether it did
  (`src/user_model/common.rs`). Needs the
  edit group patch above. Tests: `an_evaluation_left_out_is_made_up_for_once` in
  `src/test/user_model/test_evaluation.rs`, `what_needs_no_evaluation_leaves_none_out` in
  `src/test/test_recalculation_fallbacks.rs`, and Zenkai's
  `undo_and_redo_evaluate_each_subtotal_once` in `crates/engine/src/subtotal_tables_tests.rs`.
- `UserModel::fill_formula` remembers, for the whole fill, the style a cell gets from a
  formula's units (by the cell's style and the units' number format), instead of finding
  it for every cell by scanning every cell format, which clones a full style per entry.
  The answers are the ones the scan gave, as styles are only appended while a fill runs.
  Depends on the `fill_formula` patch above (`src/model.rs` `UnitsStyles`,
  `apply_formula_units`). Tests: `src/test/user_model/test_fill_formula.rs`.
- `UserModel::fill_formula_and_style` fills a formula and the whole cell format of its source
  as one edit and one diff, instead of writing every cell with `fill_formula`, working out a
  number format for each, and writing all of them again with `fill_style`. A fill of either
  kind looks each cell up once to write it, keeps nothing per cell for undo when the area was
  empty (`HeldCells::Nothing`), grows the vectors of a full row by the cells it adds or an
  eighth (`CellStore::insert_with_room`), and works out the format a formula takes from the cells it
  reads once for each combination of their styles (`src/formula_styles.rs`, `src/units.rs`
  `FormattedCell`). Depends on the `fill_formula`, `fill_style` and `UnitsStyles` patches above
  and on the cell store kept in blocks of rows (`src/user_model/fill_formula.rs`,
  `src/cell_store.rs`). Tests: `src/test/user_model/test_fill_formula_random.rs`,
  `src/test/user_model/test_fill_formula.rs` and in the modules.
- `UserModel::can_fill_formula` says, changing nothing, whether `fill_formula` would fill an
  area by sharing, so a caller can build the texts of an area it has to fill as text before
  it starts writing (`src/user_model/fill_formula.rs`). Depends on the `fill_formula` patch
  above. Test: `can_fill_formula_answers_as_fill_formula_does_and_changes_nothing` in
  `src/test/user_model/test_fill_formula.rs`.
- `UserModel::can_share_copies` says whether a formula text, copied to every cell of an area,
  is stored there as one formula, so a caller can enter the first copy and fill the others
  from it (`src/user_model/fill_formula.rs`). A formula stored as a dynamic array is not
  shared, as it has to be evaluated first. Depends on the `fill_formula` patch above.
  Tests: `copies_that_share_a_formula_match_each_copy_entered` and
  `copies_that_are_stored_apart_do_not_share_a_formula` in
  `src/test/user_model/test_fill_formula_random.rs`.
- `UserModel::fill_formula_keeping_styles` fills a formula and leaves each cell the format it
  has, as Excel's Paste Special does with formulas, instead of the number format the cell would
  take from what the formula reads (`FilledStyle::Kept` in `src/user_model/history.rs`,
  `UnquotedStyles` in `src/formula_styles.rs`, `src/user_model/fill_formula.rs`). Depends on the
  `fill_formula` and `fill_formula_and_style` patches above. Test:
  `a_fill_that_keeps_the_formats_matches_giving_each_cell_its_own_back` in
  `src/test/user_model/test_fill_formula_random.rs`.
- `UserModel::repeat_formulas` fills a block of a column with the formulas and whole cell formats
  of several cells of it, one under the other again and again, as the fill handle does from
  several rows, as one edit and one diff that keeps nothing per cell over an empty area (new
  `Diff::RepeatFormulas`). `can_repeat_formulas` says, changing nothing, whether it would; it is
  refused for what `fill_formula` is in any of its sources (`src/user_model/repeat_formulas.rs`).
  Depends on the `fill_formula`, `fill_formula_and_style` and redo patches around this one.
  Tests: `formulas_repeated_from_a_block_match_each_cell_filled_on_its_own` and
  `a_block_that_cannot_be_repeated_as_formulas_changes_nothing` in
  `src/test/user_model/test_fill_formula_random.rs`.
- Redoing a fill never fails for what an array covers or a formula gives at that moment, as
  neither is part of the step: an array in the area gives up its cells as when something is typed
  over them. In a group evaluated between its edits the redo failed there with part of the step
  done (`fill_formula_again` in `src/user_model/fill_formula.rs`, `src/user_model/undo_redo.rs`).
  Depends on the `fill_formula` patch above. Tests:
  `a_fill_over_cells_an_edit_of_its_group_freed_is_done_again`,
  `a_fill_over_cells_an_array_wants_back_is_done_again` and
  `a_fill_from_a_formula_that_shows_the_error_of_a_blocked_array_is_done_again` in
  `src/test/user_model/test_fill_formula.rs`.
- A filled area is recalculated as one: the pending edits keep it as an area, the dependency
  index holds its formula once with what it reads by offset (`FormulaRun`) instead of an
  entry per cell, its dependents are found an area at a time, and inserting or deleting rows
  or columns splits the run only where a formula parts from what it reads. Volatile formulas,
  SUBTOTAL, references resolved at run time, a range widened to the shape of another (as
  COUNTIF does), formulas that may spill, areas under `MIN_AREA_CELLS` and those past
  `MAX_AREAS` keep an entry per cell (`src/cell_areas.rs`, `src/formula_runs.rs`,
  `src/dependency_index.rs`, `src/incremental.rs`, `src/user_model/recalculation.rs`,
  `src/cell_store.rs` `iter_between`). Depends on the incremental recalculation, on its
  conditional formats by offset, on the line edits that keep the index and on the
  `fill_formula` patch above. Tests: `src/test/test_line_recalculation.rs` and in the modules;
  Zenkai's `crates/engine/tests/filled_area_recalc.rs`.
- The full evaluation lists the cells holding a formula instead of every cell, so a
  workbook of millions of values no longer builds a 12-byte index of each one first
  (`src/model.rs`, `get_formula_cells`). Stands on its own. Tests:
  `src/test/test_full_evaluation_cells.rs`.
- That list is counted before it is built, so it is allocated once instead of doubling,
  which held its old and new buffers together: about 250 MB at 21 million formulas
  (`src/model.rs`, `get_formula_cells`, now `pub(crate)` for its test). Builds on the
  patch above. Tests: `src/test/test_full_evaluation_cells.rs`.
- The full evaluation sizes the map of evaluated cells for every formula cell before it
  starts, so the map is never rehashed while it holds its old and new tables
  (`src/model.rs`, `Model::evaluate`). Stands on its own. No result changes, which the
  tests in `src/test/test_full_evaluation_cells.rs` check; the saving is measured with
  `measure_open`, as no test can see a rehash.
- `UserModel::sheets_moved_by_undo` and `sheets_moved_by_redo` say which sheets the next
  undo or redo inserts or deletes rows or columns on, or `None` when the step also adds,
  removes or moves sheets, so a caller tracking row moves need not assume the worst on
  every replay (`src/user_model/history.rs`, `common.rs`). Tests:
  `src/test/user_model/test_sheets_moved.rs`.
- `UserModel::lines_moved_by_undo` and `lines_moved_by_redo` list the rows and columns the next
  undo or redo inserts and deletes, in order (`MovedLines`), or `None` when the step moves some
  elsewhere or also adds, removes or moves sheets, so a caller that keeps the place of a cell
  can follow it (`src/user_model/history.rs`, `src/user_model/common.rs`). Stands on its own.
  Tests: `src/test/user_model/test_sheets_moved.rs`.
- `UserModel::undo_cells` and `UserModel::redo_cells` tell which cells the next undo or
  redo step can change (`StepCells`: cell areas and the sheets whose rows or columns move,
  or `None` for the workbook; size, visibility, style, pane and sheet-setting diffs add
  or remove no cell), so a caller that caches per-sheet facts keeps the ones the step cannot touch
  (`src/user_model/history.rs`, `src/user_model/common.rs`). Stands on its own. Tests:
  `src/test/user_model/test_step_cells.rs`.
- Deleting columns that start at the first column of a width or style range drops or
  shrinks that range instead of leaving one whose `max` is below its `min` (written to the
  file as `<col min="5" max="4">`), as undoing an insert after setting a width did
  (`src/line_edit.rs`, `moved_column_entries`). Stands on its own. Tests:
  `src/test/test_column_width.rs`.
- NOW and TODAY read the clock once per evaluation, as Excel does, so `=NOW()-NOW()` is
  always 0 (`src/model.rs` `evaluation_milliseconds`, `src/incremental.rs`, `src/tz/`).
  Tests: `src/test/test_now.rs`. Stands on its own.
- `UserModel::to_bytes_with_history` and `UserModel::from_bytes_with_history` write and read the 
  workbook together with its undo and redo history, which `to_bytes` leaves out. The dump 
  refuses while an edit group is open or evaluation is paused (`src/user_model/common.rs`).
  `UserModel::write_with_history` hands the same bytes to a sink one encoded section at a time
  (each part of the workbook and each worksheet on its own, then the two histories), and
  `UserModel::from_reader_with_history` reads them back one section at a time, so neither side
  holds the whole dump.
  Stands on its own. Tests: `src/test/user_model/test_bytes_with_history.rs`.
- `UserModel::extend_copied_value` forwards to `Model::extend_copied_value`, so a caller can
  shift typed text from one cell to another without writing the source cell first and
  undoing it (`src/user_model/common.rs`). Stands on its own. Tests:
  `src/test/user_model/test_extend_copied_value.rs`.
- Undoing an input typed over a spill cell gives the cell back its own style instead of
  the one the input gave it; the anchor spills into it again (`src/user_model/common.rs`,
  `set_user_input`). Stands on its own. Test:
  `undo_typed_input_into_spill_cell_keeps_its_style` in
  `src/test/user_model/test_undo_input_format.rs`.
- Undoing an input written where there was no cell removes the cell instead of leaving
  it empty with the style the input gave it, so `5%` or a date typed, pasted or filled
  into an empty cell and undone leaves no number format behind, as in Excel, and row and
  column styles apply to the cell again (`src/user_model/undo_redo.rs`). Needs the spill
  cell patch above, or a styled spill cell loses its style on undo. Undoing
  `fill_formula` removes such cells too (`src/user_model/fill_formula.rs`), as its tests
  compare it with filling as text. Tests: `src/test/user_model/test_undo_input_format.rs`,
  `undo_removes_filled_cells_that_did_not_exist` in
  `src/test/user_model/test_fill_formula.rs`.
- Undoing an array formula entered over a spill cell gives the cell back its own style
  instead of the one the formula gave it; the anchor spills into it again
  (`src/user_model/common.rs`, `set_user_array_formula`). Stands on its own. Test:
  `undo_array_formula_over_spill_cell_keeps_its_style` in
  `src/test/user_model/test_undo_input_format.rs`.
- Undoing an array formula entered over cells that did not exist removes those cells
  instead of leaving them empty with the style the formula gave them, so a value typed
  there later shows no number format from the formula, as in Excel, and row and column
  styles apply to the cells again (`src/user_model/undo_redo.rs`). Needs the array formula
  spill cell patch above, or a styled spill cell under the formula loses its style on
  undo. Tests: `undo_array_formula_removes_the_cells_that_did_not_exist` and
  `undo_array_formula_inherits_the_row_style_again` in
  `src/test/user_model/test_undo_input_format.rs`.
- A typed percentage gets Excel's built-in format `0%`, or `0.00%` when it has decimals
  (ids 9 and 10, so the saved file names no custom format), instead of `#,##0%` and
  `#,##0.00%` (`src/formatter/format.rs`, `parse_formatted_number`). Stands on its own; the
  tests of the undo patch above assert its format. Tests:
  `src/formatter/test/test_parse_formatted_number.rs`, `input_percentages` in
  `src/test/test_set_user_input.rs`.
- A percentage typed into a cell already formatted as a percentage keeps the cell's format,
  as a date typed into a date-formatted cell already does (`src/model.rs`,
  `set_user_input`; `is_likely_percent_number_format` in `src/formatter/lexer.rs`). Stands
  on its own. Tests: `input_percentage_keeps_a_percentage_format_only` in
  `src/test/test_set_user_input.rs`, `percent_number_formats` in
  `src/formatter/test/test_general.rs`.
- `LAST_COLUMN` is public, so the xlsx import and export of `ironcalc` can keep column
  ranges inside the sheet (`src/constants.rs`, `src/lib.rs`). Stands on its own.
- The cells a dynamic array stops spilling into, because it shrinks, is blocked, cleared,
  overwritten, cut, undone or reset before rows or columns move, are removed instead of
  left as empty cells, unless they have a style of their own, as in Excel; the empty cells
  stretched the sheet's dimension and were saved (`Worksheet::cell_clear_spill` in
  `src/worksheet.rs`, its callers in `src/model.rs`, `src/user_model/undo_redo.rs` and
  `src/user_model/clipboard.rs`). A re-evaluated spill is still cleared in place and only
  the cells left past its new range are removed (`Model::remove_cells_left_by_spill`), so a
  stable spill costs what it did. Clearing an area leaves a position without a cell as it
  is instead of writing an empty cell there, so deleting a whole spill keeps none of it.
  Stands on its own. Tests: `src/test/user_model/test_spill_leftover_cells.rs`.
- Overwriting or clearing a dynamic array clears only the cells it still spills into. One
  written since the last evaluation, as inside a paused edit or on redo, was lost with them
  (`Worksheet::clear_spill_of` in `src/worksheet.rs`, used in `src/model.rs`). Depends on the
  patch above. Upstream has the fault. Tests:
  `an_overwritten_array_leaves_what_was_entered_over_its_spill` and
  `redo_of_a_group_leaves_what_was_entered_over_a_spill` in the same file.
- Date serials below 61 carry Excel's 1900 labels: serial 1 is 1/1/1900, 60 the fictitious
  2/29/1900 and 0 is 1/0/1900, in number formats and TEXT, DAY, MONTH, YEAR and WEEKDAY,
  and DATE, DATEVALUE and typed dates give those serials back; a typed date before 1/1/1900
  stays text (`src/formatter/dates.rs`, `src/formatter/format.rs`,
  `src/functions/date_and_time.rs`, `src/conditional_formatting.rs`). Serials from 61 on are
  unchanged. `DATE(1899, 12, 31)` now gives `#NUM!` instead of 1 (Excel reads the year
  as 3799, which neither does; the next entry fixes that). Upstream labels them as Google Sheets does (serial 1 is
  12/31/1899), on purpose, so it may not take this as is. Stands on its own. Tests:
  `src/formatter/test/test_early_serials.rs`, `src/test/test_early_date_serials.rs`,
  `src/test/test_date_and_time.rs`.
- Every other date function reads serials 0 to 60 with the same Excel labels: EDATE, EOMONTH,
  WEEKNUM, ISOWEEKNUM, YEARFRAC, DATEDIF, the day counting of NETWORKDAYS, WORKDAY and their
  `.INTL` variants (weekday from the serial, holidays matched by serial), and the financial
  functions through `from_excel_date`, which now maps serials 1 to 59 to Excel's 1900 dates
  (it returns an error for 0 and 60, which no real date can hold, so financial functions give
  `#NUM!` there). Known deviation: the bond functions' February month-end checks use real leap
  years, so they treat 2/28/1900 as a month end where Excel does not (a `NaiveDate` cannot hold
  2/29/1900). New helpers `ymd_to_excel_serial`, `excel_days_in_month` and
  `add_months_to_ymd` in `src/formatter/dates.rs`. `DATE` adds 1900 to a year from 0 to 1899,
  so `DATE(99, 1, 1)` is 1/1/1999 and `DATE(1899, 12, 31)` is 12/31/3799. Depends on the
  entry above. Upstream may not take it as is for the same reason. Tests:
  `src/test/test_early_serial_date_functions.rs`.
- `UserModel::fill_style` gives every cell of an area the whole cell format of one cell, as one
  undo step, storing the style index once and each cell's old one (8 bytes) instead of a
  full style per cell (new `Diff::FillStyle`). Stands on its own (`src/user_model/fill_style.rs`).
  Tests: `src/test/user_model/test_fill_style.rs`.
- `UserModel::fill_style_index` does the same with a style index the caller read earlier, so a
  format a later edit cleared can be put back, and refuses an index the workbook's styles lack;
  `fill_style` now reads its source's index and calls it. Needs the `fill_style` patch above
  (`src/user_model/fill_style.rs`). Tests: `fill_style_index_puts_back_a_format_read_before_it_was_cleared`
  and `fill_style_index_rejects_a_style_the_workbook_lacks` in
  `src/test/user_model/test_fill_style.rs`.
- `UserModel::set_cells_style_index` gives scattered cells a style index each, as one undo step of
  the cells it changes; a cell that already shows its format is neither written nor created
  (`src/user_model/fill_style.rs`). `set_cells_number_format` works out its styles and calls it.
  Needs `UserModel::paint_format` and the `set_cells_number_format` patch above. Tests:
  `scattered_cells_take_styles_and_only_those_that_change_are_written` and
  `a_style_the_workbook_lacks_or_a_cell_outside_the_sheet_changes_nothing` in
  `src/test/user_model/test_fill_style.rs`.
- `UserModel::set_row_heights`, `set_rows_hidden_in_bulk`, `set_column_widths`,
  `set_column_widths_by_default` (which does not mark them as set by hand) and
  `set_columns_hidden_in_bulk` change many rows or columns in one pass over the sheet's
  entries and one diff (`Diff::SetRowEntries`, which stores each changed row's entry before
  and after, and `Diff::SetColumnEntries`, the column entries before and after), where the
  per-line setters scan the entries for every line. Each edit changes the first entry of a
  row or column where it stands, the one IronCalc reads, and keeps the entries it does not
  touch in order, so undo restores them exactly; hiding and showing a column keep its width
  and custom flag, and showing drops an entry left with nothing to say. A call that changes
  nothing is still one undo step, as with the per-line setters. A change of visibility
  recalculates what reads the rows; the AutoFilter patch above also takes rows shown in bulk
  out of the filter. The bitcode encoding of the history changes. Needs the patch that
  recalculates what reads rows hidden or shown (`src/line_entries.rs`,
  `src/user_model/common.rs`, `history.rs`, `undo_redo.rs`, `recalculation.rs`). Tests:
  `src/test/user_model/test_line_entries.rs`.
- `UserModel::fit_row_heights` gives rows the height their content needs without marking them
  as set by hand (`plan_row_heights` takes a `by_hand` flag; `set_row_heights` passes true):
  a row with a custom height or hidden keeps its entry, a row without one gets the height
  with `custom_height` false and keeps its style, and undo restores or removes the entry. One
  pass, one diff. Builds on the bulk row and column entry edits above (`src/line_entries.rs`,
  `src/user_model/common.rs`). Test:
  `a_fit_never_changes_a_custom_or_hidden_row_and_keeps_the_style_of_the_others` in
  `src/test/user_model/test_line_entries.rs`.
  `UserModel::set_user_input` grows the row of a multi-line text through the same fit, so the
  row is not marked as set by hand and a row with its own height keeps it. Test:
  `entering_several_lines_grows_the_row_without_marking_it_set_by_hand`.
  A row that keeps its height is told apart before the plan, which goes over every row entry;
  `a_write_into_a_hidden_row_leaves_its_entry_as_it_was` guards that the result is the same.
- `UserModel::clear_column_styles` and `UserModel::clear_row_styles` take the style off many
  columns or rows in one pass and one diff and leave every cell alone, so a caller can clear
  the formats of whole columns in time that follows the sheet's entries and cells, where
  `range_clear_formatting` reads the style of every row entry and data row once per column;
  a column keeps its width and whether it is hidden.
  `Worksheet::column_styles` gives the style each column of a range takes from its first
  entry, in one pass. Needs the bulk row and column entry edits (`src/line_entries.rs`,
  `src/user_model/common.rs`). Tests: `clearing_column_styles_*` and `clearing_row_styles_*`
  in `src/test/user_model/test_line_entries.rs`.
- `UserModel::is_evaluation_paused` says whether evaluation is paused, by a pause or an open
  edit group, so a caller that pauses it for a batch of edits can leave it as it found it.
  Stands on its own (`src/user_model/common.rs`). Test: `evaluation_is_paused_by_a_pause_or_a_group`
  in `src/test/user_model/test_fill_formula.rs`.
- A formula that makes a dynamic array anchor evaluate, when an earlier anchor reads it
  through that formula, gets the `#SPILL!` or `#CALC!` the anchor stores when its array
  cannot be written, instead of the array's first value (`src/model.rs`, `evaluate_cell`).
  Stands on its own. Tests: `src/test/dynamic_evaluation/test_blocked_spill_reads.rs`.
- Undoing a column width gives the column back the width and custom flag of the entry that
  covered it, or removes the column's entry when none did, instead of writing the width
  `get_column_width` reported: the default for a column without a custom width, which
  left an entry behind, and 0 for a hidden one, which kept it at zero once shown again
  (`Diff::SetColumnWidth` in `src/user_model/history.rs`, `Worksheet::restore_column_width`).
  The bitcode encoding of the history changes. Stands on its own. Tests:
  `src/test/test_column_width.rs`.
- Showing a column that was hidden without a prior entry drops the entry hiding made (default
  width, no custom width, no style), so undoing a hide leaves no entry behind
  (`Worksheet::set_column_hidden`). Adds `Col::has_default_width`, the test for that entry.
  Stands on its own. Tests: `src/test/test_column_width.rs`.
- `Worksheet::set_column_style` keeps the width of a hidden column (`get_actual_column_width`,
  not `get_column_width`, which reports 0 for it), and `Worksheet::set_column_width` marks the
  entry `custom_width` even at the default width, so a width the user sets is never read as
  IronCalc's own default entry. Stand on their own. Tests: `src/test/test_column_width.rs`.
- Undoing a row height restores the entry the row had, or removes the row's entry when it
  had none, instead of writing back the height
  `get_row_height` reported (`Diff::SetRowHeight` in `src/user_model/history.rs`,
  `Worksheet::restore_row_height`). The bitcode encoding of the history changes. Stands on
  its own. Tests: `src/test/test_row_height.rs`.
- Undoing a style or a border on whole rows removes the entry of a row that had none
  (`Worksheet::remove_row_entry`) instead of leaving a default one behind. The undo of an
  earlier step that expects no entry then added a second one, and the row stayed hidden
  after undoing a hide (`src/worksheet.rs`, `src/user_model/undo_redo.rs`). Needs the sorted
  row entries patch below. Test: `undoing_a_row_style_or_border_takes_back_the_entry_it_made`
  in `src/test/test_row_entries.rs`.
- A format or a border on whole columns, and taking it off, is one `Diff::SetColumnStyles`
  that keeps the column entries the sheet had, instead of one diff with the old style for each
  column, so undo gives back whether each column is hidden, its width and its group
  (`src/user_model/column_styles.rs`). `Worksheet::set_column_style` and `delete_column_style`
  change only the style: the first ignored it inside a group and dropped a width not marked as
  custom, the second showed a hidden column. The diffs of whole rows keep the old row entry,
  so undo gives back a style with `customFormat="0"` (`Worksheet::restore_row_style`). The
  bitcode encoding of the history changes. Needs the bulk row and column entry edits above and
  the sorted row entries patch below (`src/worksheet.rs`,
  `src/user_model/{common,border,history,undo_redo,recalculation}.rs`). Tests:
  `src/test/user_model/test_whole_column_formats.rs`,
  `undoing_a_row_format_leaves_a_style_the_file_does_not_apply_unapplied` in
  `src/test/test_row_entries.rs`.
- A format or a border on whole rows starts from the default style when the row has one with
  `customFormat="0"`, as Excel does: `Model::get_row_style` returned the style the file does not
  apply (`src/model.rs`). Test: `a_row_format_does_not_start_from_a_style_the_file_does_not_apply`
  in `crates/engine/tests/undo_line_formats.rs` of Zenkai.
- `UserModel::set_widths_in_newest_step` gives columns a width in the undo step of the edit just
  made, without an evaluation (`src/user_model/common.rs`). Needs the bulk row and column entry
  edits above. Tests: `crates/engine/tests/undo_line_formats.rs` of Zenkai.
- `UserModel::range_clear_formatting` over the whole sheet takes the style off the rows as well
  as off the columns, and off the cells that have one (`clear_sheet_formatting` in
  `src/user_model/common.rs`). It cleared column by column, so a row with a style got a cell
  in each of the 16,384 columns. Needs the bulk row entry edits above. Test:
  `clearing_the_formats_of_a_sheet_makes_no_cells` in
  `src/test/user_model/test_whole_column_formats.rs`.
- `Worksheet::rows` is kept sorted by row, the entries of a row in the order the file gave
  them, so `Worksheet::row_entry` finds the first one, the entry IronCalc reads, by binary
  search, without walking the others however many times a file repeats the row, and
  `Worksheet::row_entries_in` gives the entries of a range of rows as a slice.
  The style of a cell without its own (`get_cell_style_index`, `Worksheet::get_style`),
  row heights, hidden rows, `get_row_style`, SUBTOTAL's hidden check and the row setters
  read through it; they walked every entry, so a filter that gave a million hidden rows an
  entry made each read of an empty cell a scan of all of them. `Model::from_workbook`
  sorts the entries of every sheet (stable, so the first stays in force and a save writes
  the same rows), as does undoing a sheet's deletion; new entries are inserted in order and
  moving a row sorts the entries it renumbers; a step decoded from bytes whose entry names
  another row puts it with that row's entries. Undoing a row deletion now puts the entries
  back where they were instead of at the end (`src/worksheet.rs`, `src/model.rs`,
  `src/actions.rs`, `src/auto_filter.rs`, `src/line_entries.rs`,
  `src/functions/subtotal.rs`, `src/user_model/{common,undo_redo,remove_duplicates}.rs`).
  Needs the bulk row and column entry edits and the AutoFilter patch, whose helpers it
  changes. Tests: `src/test/test_row_entries.rs` (lookups and ranges against a scan over
  entries read in any order, after random edits with undo and redo, after undoing a sheet
  deletion read from bytes, and over a row repeated 20,000 times),
  `src/test/user_model/test_line_entries.rs`.

- Hiding, showing and forgetting scattered rows, which a filter does, walks the row entries
  and the listed rows together, both in row order, instead of keeping hash sets of the rows:
  `ListedRows` in `src/auto_filter.rs` (`Worksheet::{remove_row_entries,flip_rows_hidden}`,
  `AutoFilter::mark_filtered_rows`), `drop_bare_rows` in `src/line_entries.rs`,
  `insert_row_entries` in `src/worksheet.rs` and `UserModel::set_scattered_rows_hidden` in
  `src/user_model/common.rs`. `Worksheet::hidden_rows` lists the hidden rows in order. The
  undo step and its bytes are unchanged. Needs the sorted row entries patch and the
  AutoFilter patch. Tests: `src/test/user_model/test_scattered_rows.rs` (random entries,
  repeated and bare ones too, against looking each row up, with undo and redo).
- SUBTOTAL works out once per range which rows it counts, as runs, instead of asking for
  every cell whether its row is hidden and by what (`src/functions/subtotal.rs`), and jumps
  over the repeated entries of a row (`EntriesInForce` in `src/worksheet.rs`). Needs
  the sorted row entries. Tests:
  `subtotal_counts_the_rows_each_looked_up_on_its_own_would_give` and
  `subtotal_jumps_over_the_repeated_entries_of_a_row`.
- `Model::get_formatted_value_of` gives the text of a cell the caller already has, and
  formatting a value reads its number format without copying the rest of the style
  (`src/model.rs`, `src/styles.rs`). Independent. Test:
  `a_cell_already_read_shows_what_its_place_and_whole_style_say` in
  `src/test/test_number_format.rs`.
- Undoing the deletion of a sheet puts back the whole `Worksheet` the step kept
  (`Model::insert_worksheet` in `src/new_empty.rs`, `src/user_model/undo_redo.rs`) instead of
  copying its fields one by one into a new sheet, which lost the conditional formats, the
  comments, the views, the dimension and the rows without cells. A sheet whose name a new one
  could not take, such as one over 31 characters read from a file, comes back too. Sorting its
  row entries needs the sorted row entries patch above; the rest stands on its own. Tests:
  `undoing_a_sheet_deletion_gives_back_the_whole_sheet` and
  `undoing_the_deletion_of_a_sheet_with_a_long_name_gives_it_back` in
  `src/test/user_model/test_sheets_undo_redo.rs`.
- Deleting a sheet deletes the names local to it, as Excel does, and undo puts them back in
  their places in `Workbook::defined_names` (`Diff::DeleteSheet` keeps them, so the bitcode
  encoding of the history changes). They stayed behind, and a new sheet with the same id took
  them. `Model::get_new_sheet_id` also skips the ids that names use, since a file can hold
  names of a chart sheet (`src/new_empty.rs`, `src/user_model/{common,history,undo_redo}.rs`).
  Needs the whole sheet undo above. Tests:
  `deleting_a_sheet_takes_its_names_and_undo_gives_them_back_in_place`,
  `a_deleted_sheet_read_back_from_bytes_returns_with_its_names` and
  `a_new_sheet_does_not_take_a_name_whose_sheet_is_not_a_worksheet` in
  `src/test/user_model/test_defined_names.rs`.
- A name that refers to a sheet the workbook lacks, or to `#REF!`, evaluates to `#REF!`, as
  in Excel, instead of `#NAME?` (`ParsedDefinedName::MissingReference` in `src/model.rs`,
  `src/new_empty.rs`, `src/functions/information/mod.rs`). Stands on its own. Test:
  `delete_sheet` in `src/test/user_model/test_defined_names.rs`.
- The number format lexer reads a locale-only section such as `[$-409]` as no token, so a format like `[$-409]d-mmm-yy` is a date format instead of an error (`src/formatter/lexer.rs`). Stands on its own. Tests: `src/formatter/test/test_special_dollar.rs`.
- `to_excel_precision` and `to_precision` return a number whose shortest decimal already has
  at most the requested digits (up to 15) without formatting and parsing it, which every
  numeric comparison, ROUND and the lookup indexes paid twice (`src/number_format.rs`).
  Same results bit for bit. Stands on its own. Tests: `rounding_shortcut_*` in the module.
- Comparing two texts uppercases them character by character instead of allocating two
  uppercase copies (`cmp_uppercase` in `src/functions/util.rs`). Stands on its own. Test in
  the module.
- `&`, CONCAT, CONCATENATE, TEXTJOIN and SUBSTITUTE return `#VALUE!`, as Excel does, when
  their result would be longer than 32,767 characters counted in UTF-16 code units, and
  measure it before building it; they built it whole, so a formula joining a long text with
  itself took tens of gigabytes. CONCAT, CONCATENATE and TEXTJOIN still read every argument
  after the text grew too long and give an error one of them holds instead. CONCAT appends to
  one buffer instead of copying the text so far for each piece, and TEXTJOIN no longer copies
  every piece before joining them. `&` over
  arrays also gives `#VALUE!` for an array that would pass 256 MiB (`MAX_TEXT_ARRAY_BYTES`),
  its texts plus `BYTES_PER_ELEMENT` for each element, and for a row broadcast against a
  column past the million elements SEQUENCE allows (`check_array_size`, now reachable through
  a `pub(crate)` `math_and_trigonometry`), limits Excel does not have (`src/text_limit.rs`,
  `src/arithmetic.rs`, `src/functions/text/common.rs`). Stands on its own. Tests:
  `src/test/test_text_limit.rs`, `src/text_limit.rs`.
- LEN, MID, FIND, SEARCH and REPLACE count a character outside the Basic Multilingual Plane, such
  as an emoji, as two in a workbook of Excel's compatibility Version 1, the one of a file that says
  nothing, and as one in Version 2 (`CompatibilityVersion`, `WorkbookSettings::compatibility_version`
  in `src/types.rs`). They counted it as one always. In both versions LENB counts it as two and a `?`
  of SEARCH stands for half of it, as in Excel; LEFT and RIGHT never did and stay. Version 1 lets MID
  and REPLACE cut it in two, and U+FFFD stands for each half, which a text here cannot hold
  (`src/functions/text/counting.rs`). The bitcode encoding of `WorkbookSettings` changed, so `.ic`
  files written by earlier builds do not load. Needs the text limit patch above, for `text_length`;
  the import in `ironcalc` needs it. Tests: `src/test/text_functions/compatibility_version.rs`,
  `src/functions/text/counting.rs`.
- `evaluate_cell` reads a value cell, or a formula cell already evaluated, in place instead
  of cloning it first (`src/model.rs`). Stands on its own.
- `Model::parsed_formulas` holds each sheet's formulas behind an `Arc`, so evaluating a
  formula holds its tree instead of copying it for every cell (`src/model.rs`,
  `src/new_empty.rs`). Callers that take the formulas as a slice are unchanged; Zenkai's
  engine adapts four lines. Stands on its own.
- SUMIF, SUMIFS, COUNTIF, COUNTIFS, AVERAGEIF(S), MINIFS and MAXIFS visit only the cells
  their first criterion can match when it matches by equality alone (text without
  wildcards, a number, a date) and its area was read whole: from the second such
  criterion on an area in one evaluation, an index from each value to its cells, in the
  order of a full read, answers it. The index is dropped when the evaluation ends or a
  spill writes cells of the area, and its bytes come from the kept values' budget (`src/criteria_ranges.rs`,
  `criterion_keys` and `value_keys` in `src/functions/util.rs`,
  `src/functions/statistical/if_ifs.rs`). Needs the per-evaluation criteria ranges. Tests:
  `src/test/test_criteria_index.rs` (each formula through the index against the same one
  alone), `a_keyed_criterion_matches_only_values_with_its_key` in `src/functions/util.rs`,
  the index tests in `src/criteria_ranges.rs`.
- The evaluation's cell state map hashes coordinates with a cheap
  mixing hasher instead of SipHash (`src/cell_hash.rs`), seeded once per process so a
  file cannot choose coordinates that collide. Stands on its own. Test in the module.
  The criteria indexes key their values with it too, which needs the criteria index patch.
- REPT compares the length of its result with the 32,767 character limit in 64 bits, so a
  long text repeated many times is `#VALUE!` instead of overflowing past the limit
  (`src/functions/text/common.rs`). Stands on its own. Test:
  `a_long_text_repeated_past_the_limit_is_an_error_not_an_overflow` in
  `src/test/test_fn_rept.rs`.
- REPT measures its text, and TEXTBEFORE and TEXTAFTER whether the delimiter is longer than the
  text, with `text_length` and no longer in bytes, so `REPT("é",20000)` is not `#VALUE!`
  (`src/functions/text/common.rs`). Needs the text limit patch. Tests:
  `src/test/test_fn_rept.rs`, `src/test/text_functions/fn_textbefore.rs`.
- TEXTBEFORE, TEXTAFTER and TEXTSPLIT without case, and SEARCH, keep as they are the letters that
  take other bytes in lower case, as `Ⱥ` does, so a match has its place in the text
  (`src/functions/text/util.rs`, `textsplit.rs`, `common.rs`). Stands on its own. Tests:
  `src/test/text_functions/fn_textbefore.rs`, `src/test/text_functions/fn_textsplit.rs`.
- TEXTBEFORE and TEXTAFTER with a negative instance look at the first letter of the text too, so
  `TEXTAFTER("aXb","a",-1)` is `Xb` and not `#N/A` (`text_sensitive_reverse` in
  `src/functions/text/util.rs`). Stands on its own. Tests: the same file and
  `src/test/text_functions/fn_textbefore.rs`.
- BASE returns `#NUM!`, as Excel does, for a minimum length past 255 instead of padding its
  result to whatever length a file asks for
  (`src/functions/math_and_trigonometry/mathematical.rs`). Stands on its own. Tests:
  `src/test/mathematical/test_base.rs`.
- FIXED and DOLLAR return `#VALUE!`, as Excel does, for more than 127 decimals instead of
  padding their result to whatever width a file asks for
  (`src/functions/text/string_format.rs`). The most negative decimals a file can give no
  longer overflow when negated; they round to 0 as any count past 308 does. Like Excel they
  show at most 15 significant digits and pad the decimals past them with zeros, where the
  digits past 19 decimals overflowed (`FIXED(1.5,25)` gave `1.0000018446744073709551615`)
  and those past the 15th printed the binary noise of the number. Stands on its own. Tests:
  `test_fixed_*` and `test_fixed_and_dollar_*` in `src/test/text_functions/mod.rs`.
- ARRAYTOTEXT builds its text piece by piece through `LimitedText` and returns `#VALUE!`, as
  Excel does, once it would pass 32,767 characters, instead of formatting every element,
  joining each row and then the rows, about three times the result at its peak
  (`src/functions/text/arraytotext.rs`, `LimitedText::is_too_long` in `src/text_limit.rs`).
  Needs the text limit patch. Tests: `src/test/text_functions/fn_arraytotext.rs`.
- LEFT, RIGHT and MID return `#VALUE!` for an array result that is larger than every operand
  and past the million elements SEQUENCE allows (`check_array_size`), as `&` does, and for
  one whose texts pass the 256 MiB `&` allows an array (`MAX_TEXT_ARRAY_BYTES`, counting
  `BYTES_PER_ELEMENT` for each element), limits Excel does not have; a column broadcast
  against a row built every pair (`broadcast_text` in `src/functions/text/common.rs`). Needs
  the text limit patch for the `&` limits. Tests: `broadcast_*` in
  `src/test/text_functions/fn_left_right_mid_arrays.rs`.
- LEFT, RIGHT and MID borrow each element's text instead of copying it, walk only the
  characters a cut needs (RIGHT from the end, MID up to its end), and an array they broadcast
  charges the bytes each element walked to that byte cap, so cutting from a long text a
  million times is cheap when the cuts are short and `#VALUE!` when they walk gigabytes
  (`src/functions/text/common.rs`). Needs the broadcast limits above. Tests:
  `cuts_count_characters_not_bytes` and `broadcast_cuts_walk_only_what_they_need` in
  `src/test/text_functions/fn_left_right_mid_arrays.rs`.
- CONCAT, and TEXTJOIN when an empty cell adds nothing to its text, read only the cells a
  range holds (`RangeCells` in `src/range_cells.rs`, `CellStore::next_run` and
  `CellStore::last_row`), instead of evaluating every cell of it, 1.7e10 for a whole sheet.
  The worksheet is read as the walk goes, so a spill written while it runs is read as before.
  TEXTJOIN with `ignore_empty` FALSE and a delimiter reads every cell until its text passes
  32,767 characters. TEXTJOIN no longer cuts a whole row or column at the used area, which
  dropped the delimiters of its empty cells: like Excel it is `#VALUE!` for a whole column
  with `ignore_empty` FALSE (`src/functions/text/common.rs`). Needs the text limit patch and
  `LimitedText::is_too_long` from the ARRAYTOTEXT patch. Tests: `src/test/test_range_walk.rs`
  (each function over a range against the same cells listed one by one, on random sheets
  with spills), `next_run_ends_at_a_gap_or_at_the_last_column` in `src/cell_store.rs`.
- TEXTJOIN with `ignore_empty` TRUE skips empty texts, such as a cell holding `=""`, as Excel
  does, not only empty cells (`src/functions/text/common.rs`). Stands on its own. Test:
  `ignore_empty_skips_empty_texts` in `src/test/text_functions/fn_textjoin.rs`.
- REGEXREPLACE returns `#VALUE!`, as Excel does, for a result past 32,767 characters. It
  reads the replacement once into text and group references, as `Captures::expand` reads it,
  and adds each match's pieces to a `LimitedText`, so a replacement repeating `$0` over a long
  match no longer builds hundreds of megabytes (`src/functions/text/regex_functions.rs`).
  Needs the text limit patch and `LimitedText::is_too_long` from the ARRAYTOTEXT patch.
  Tests: the module (against `Regex::replace_all` on random replacements) and
  `test_regexreplace_*` in `src/test/text_functions/fn_regex.rs`.
- `Model::evaluate_range` returns the `#VALUE!` of the calling cell, before building any
  element, for a range whose nodes would pass the 256 MiB an `&` array may hold
  (`MAX_TEXT_ARRAY_BYTES` over `BYTES_PER_ELEMENT`, 6,710,886 elements of 40 bytes on the
  pinned compiler): six whole columns or 409 whole rows fit, seven columns, 410 rows or the
  whole sheet do not. Every range a function turns into an array goes through it, the
  arithmetic operands of
  `get_number_or_array` included, which built their own copy; functions that read a range
  cell by cell, such as SUM, are unchanged (`src/model.rs`, `src/cast.rs` and the callers in
  `src/functions`). A limit Excel does not have. Needs the text limit patch for the
  constants. Tests: `src/test/test_range_array_limit.rs`. The texts of the range count
  toward the same budget as they are copied, since every cell holding one shared string got
  its own copy: a million cells of one 32,767 character string took 32 GB. A range holding
  more than about 200 MiB of text is now `#VALUE!` where Excel gives a result.
- An array that a formula builds takes at most 1 GiB, and past it the function is `#VALUE!`
  before the array is built, a limit Excel does not have (`src/array_room.rs`,
  `max_array_bytes` in `src/model.rs`). It counts what the array holds: 24 bytes for each
  element, 40 more for each row, and each text with 16 more, so about 41 whole columns of
  numbers fit. Asked by the operators over two arrays, IF, IFERROR, IFNA, DATE, MMULT, CHOOSE,
  EXPAND, WRAPROWS, WRAPCOLS, HSTACK, VSTACK, CHOOSECOLS, CHOOSEROWS, TOCOL, TRANSPOSE,
  TEXTSPLIT, TEXT, UPPER, LOWER, MAP, SCAN, BYROW, BYCOL and MAKEARRAY, so EXPAND, WRAPROWS
  and WRAPCOLS, whose sizes come from their arguments, are limited too. The same limit holds
  for the numbers read from a reference by the functions that pair two of them by position
  (`values_from_range` in `src/functions/statistical/chisq.rs`: CORREL, SLOPE, COVARIANCE.P,
  SUMX2MY2, T.TEST and others) and by LINEST, LOGEST, TREND and GROWTH
  (`collect_matrix_from_node` in `src/functions/statistical/linest.rs`), at 16 and 8 bytes for
  each cell. LARGE, SMALL, MODE, FREQUENCY, PROB, TRIMMEAN, Z.TEST, F.TEST and those of ranks,
  percentiles and quartiles keep only the numbers (`numbers_from_range`, tests in
  `src/test/test_numbers_of_ranges.rs`), so blank cells take no room and there is no limit.
  It is not a limit of every vector that a function builds. Rows are also reserved
  at their size (`Model::evaluate_range`, `src/arithmetic.rs`, `src/functions/macros.rs`), as
  one that grows reserves four elements for a single one. Stands on its own. Tests:
  `src/test/test_array_room.rs`.
- PROB pairs its two ranges by position and leaves out a pair with a blank or a text on either side,
  as Excel does; upstream dropped the blanks of each range on its own, so a value could take the
  probability of another row (`PlacedNumbers` in `src/functions/statistical/prob.rs`, #1064). Ranges
  with another number of cells are `#N/A`. Needs the patch above, whose sparse reading it uses
  (`visit_numbers` in `src/functions/statistical/chisq.rs`). Tests:
  `src/test/test_numbers_of_ranges.rs`.
- The 1 GiB is for the arrays that a formula holds at once, and not for each one: `live_bytes` in
  `src/model.rs` counts them, the arrays of LET variables, waiting operands and the result being
  built included. `Model::evaluate_node_in_context` leaves only the value of a node counted once
  it ends (`leave_only` in `src/array_room.rs`), and so must any other way to read an argument
  (`src/reference_operand.rs`, `evaluate_noting_cell` in `src/functions/logical/let.rs`,
  `read_first_cells` in `src/functions/one_value.rs`). `Model::evaluate_formula_node` starts each
  cell from 0, so a value does not depend on which formula evaluated the cell. What a node takes
  is counted until it ends, so a function that is done with an argument before the next one (SUM,
  MAX, AND, CONCAT and the like), with a step (REDUCE, SCAN, MAP, BYROW, BYCOL, MAKEARRAY, CHOOSE)
  or with an element (`Model::lift_values`) must set `live_bytes` back, or formulas that fit are
  refused. A refused array makes its formula `#VALUE!` whatever the functions around it do with
  the error (`is_array_refused` in `src/model.rs`), as COUNT would skip it and ISNUMBER give a
  value for it. Only IFERROR, ISERROR, ISERR and ERROR.TYPE take it (`Model::take_refusal`), and a
  refused variable of LET or LAMBDA counts only where it is read. SORT, SORTBY, UNIQUE, FILTER,
  TAKE, DROP and TRIMRANGE move the rows they keep, and INDEX and XLOOKUP count what they copy.
  MULTINOMIAL and XIRR count one number for each cell of a range, blank or not. Other limits hold
  elsewhere. Needs the patch above. Tests: `src/test/test_live_bytes.rs`.
- MAP, REDUCE, SCAN and MAKEARRAY move their values into the parameters of the LAMBDA instead of
  copying them (`src/functions/logical/lambda.rs`). Stands on its own. Test: the steps of REDUCE
  in `src/test/test_live_bytes.rs`.
- The `errors` test of `src/test/user_model/test_to_from_bytes.rs` checks only IronCalc's
  `Error parsing workbook: ` prefix, since bitcode replaces its reason with `bitcode error`
  without debug assertions, so the test failed under `cargo test --release`. Stands on its own.
- Date and time formats accept fractional seconds (`.0`, `.00`, `.000`) after a seconds token, rounding the serial to that precision with carry and using the locale decimal separator (`src/formatter/parser.rs`, `src/formatter/format.rs`; tests in `src/formatter/test/test_time.rs`). Stands on its own.
- XLOOKUP returns the row of return_array at the match for a lookup_array that is a column,
  and the column for one that is a row, as a reference the way INDEX does, so a return_array
  of several columns (or rows) spills it as in Excel instead of giving `#VALUE!`; return_array
  must still have as many rows (or columns) as lookup_array. A one-cell lookup_array returns a
  one-row return_array whole, as for a table with one row. A typed XLOOKUP is stored as a
  plain formula only when its return_array and if_not_found are sure to give one cell, as
  Excel writes a single-value XLOOKUP; any shape the parser cannot see (a name, a table, a
  function, a range whose ends mix `$`) makes it a dynamic formula, as for INDEX, and one in a
  plain cell of a file gets the `@` legacy Excel reads it with (`src/functions/xlookup.rs`,
  `static_analysis_xlookup` in `src/expressions/parser/static_analysis.rs`). Applies on top of
  the lookup index patch, whose code it shares; its tests use `Cell::dynamic_range` from the
  `CellStore` patch. Tests: `src/test/lookup_and_reference/test_fn_xlookup.rs`,
  `xlookup_in_a_plain_cell_keeps_its_text` in
  `src/expressions/parser/tests/test_implicit_intersection_export.rs`.
- `to_excel_array_string` stringifies the formula of an array or dynamic array cell keeping
  every `@` as `_xlfn.SINGLE`, since importing one adds no implicit intersection; the export
  of `ironcalc` uses it (`src/expressions/parser/stringify.rs`). Stands on its own. Test:
  `array_formulas_keep_every_intersection` in
  `src/expressions/parser/tests/test_implicit_intersection_export.rs`.
- Moving string cells (inserting or deleting rows or columns, `move_columns_action`,
  `move_rows_action`) keeps them strings, and `extend_to` gives a string cell with the quote
  prefix style — or any string cell whose text `set_user_input` would retype, such as after
  Clear Formats drops the quote prefix — as `'text`, so sorting, filling and the fill handle
  keep it a string too. They read the text back through `set_user_input`, so a text cell
  holding `00123` became the number 123 and one holding `=1+1` became a formula
  (`src/line_edit.rs`; `src/model.rs`, `extend_to`, `text_would_retype`). Stands on its own. Tests:
  `test_moving_a_text_cell_keeps_it_text`,
  `test_moving_columns_and_rows_keeps_text_cells_text`,
  `test_extending_a_text_cell_gives_text_to_type_again` and
  `test_extending_a_string_cell_without_quote_prefix_keeps_it_text` in
  `src/test/test_actions.rs`.
- Pasting a copied string cell without the quote prefix types it as `'text` when
  `set_user_input` would retype it, and the style of the source follows, so `=1+1` or `00123`
  of a file stays text (`src/user_model/clipboard.rs`). Needs `text_would_retype` above.
  Test: `pasting_an_unquoted_text_that_would_be_typed_as_something_else_stays_text` in
  `src/test/user_model/test_cut_n_paste.rs`.
- The text of a copy keeps the blank cells before its first value, which `trim` dropped, so
  the rest moved to the left or up in the program that pasted it
  (`src/user_model/clipboard.rs`). Stands on its own. Test:
  `the_text_of_a_copy_keeps_the_blank_cells_before_the_first_value` in
  `src/test/user_model/test_cut_n_paste.rs`.
- `Model::input_for_text` gives what `set_user_input` needs for a cell to hold a text as it
  is, for callers that enter texts of other cells (`src/model.rs`). Needs
  `text_would_retype` above. Tested by the Paste Values tests of `crates/app`.
- `Model::get_localized_cell_content` returns the empty string for an empty cell with the quote
  prefix style instead of a lone `'`, so a cell whose contents were cleared (the style stays)
  reads back empty to the formula bar, Find and the fill handle; a cell holding an empty string
  typed as `'` keeps it (`src/model.rs`). Stands on its own. Tests:
  `an_emptied_quote_prefixed_cell_reads_back_empty` and
  `a_cell_typed_as_a_lone_apostrophe_keeps_it` in `src/test/test_quote_prefix.rs`.
- `Model::set_user_input` checks the cell's effective number format (cell style, else row
  style, else column style) for `@` before leading-apostrophe handling, as Excel does, so
  typing `0008`, `08/10/2026`, `=1+1` or `'abc` into a Text-formatted cell, row or column
  keeps it text verbatim and clears any prior `quote_prefix`. `Model::extend_to` omits the
  leading `'` when the target has effective `@`, and `UserModel::paste_from_clipboard` applies
  the pasted style before `set_user_input` when either side uses `@`, for literal text only
  (`ClipboardCell::input`, `Literal` for a string cell; a payload without it keeps the text
  of an `@` cell as it always did). A formula, number, boolean or error is typed under
  General first and gets its style after, so a copy or cut
  of an `@` cell keeps it, as Excel does; the three diffs replay in that order on redo
  (`src/model.rs`, `set_user_input`, `extend_to`; `src/user_model/clipboard.rs`,
  `paste_from_clipboard`; `src/styles.rs`, `style_is_text_format`). Stands on its own. Tests:
  `input_under_text_format_stays_text` and
  `leading_apostrophe_under_text_format_stays_literal` in `src/test/test_set_user_input.rs`;
  the `pasting_*` and `undo_and_redo_of_a_paste_that_sets_the_text_format_first` tests in
  `src/test/user_model/test_cut_n_paste.rs`.
- `Model::set_cell_with_string` is public so callers importing known strings (such as CSV
  Text columns) can store them with their style without a per-cell style lookup
  (`src/model.rs`). Stands on its own.
- `number_format::get_num_fmt_str` returns the format code for a `numFmtId` as `&str` without
  allocating, handling negative ids as `"general"`, and `get_num_fmt` delegates to it
  (`src/number_format.rs`). Stands on its own.
- Formula cells whose formula calls a function IronCalc does not know keep their cached
  value from an opened file (`FormulaValue::Cached(Box<CachedValue>)`, preserving the
  32-byte `Cell` size) and are never recalculated on open or after later edits, while
  dependents read the kept value; replacing a cell evaluates normally and undoing restores
  the kept value and not-recalculable state; `Model::unknown_functions` and
  `UserModel::unknown_functions` report the deduplicated, uppercase, sorted names found on
  open, and `unparsed_formulas` in both how many cells kept their value because their formula
  did not parse; `stringify` keeps the original spelling of `NamedFunctionKind` instead of
  lowercasing it (`src/unknown_functions.rs`, `src/types.rs`, `src/cell.rs`,
  `src/cell_store.rs`, `src/model.rs`, `src/incremental.rs`, `src/criteria_ranges.rs`,
  `src/actions.rs`, `src/new_empty.rs`, `src/open_budget.rs`,
  `src/expressions/parser/stringify.rs`, `src/user_model/common.rs`). Needs the `CellStore`,
  incremental recalculation, criteria ranges and `from_reader_with_history` patches. Tests
  in `src/unknown_functions.rs`.
- A formula of any length is written, copied, compared, dropped and read for its references on
  the stack of any thread: each node holds the ones inside of it in a `Child`, and the
  functions that call themselves for each level go on in a thread with a large stack when theirs
  runs short. `tell_stack_size` is for a thread that has a large one already, and
  `with_large_stack` moves the work over many formulas once (`src/stack_room.rs`, `src/expressions/parser/child.rs`,
  `src/expressions/parser/mod.rs`, `src/expressions/parser/lambda.rs`,
  `src/expressions/parser/stringify.rs`, `src/expressions/parser/static_analysis.rs`,
  `src/dependency_index.rs`, `src/functions/one_value.rs`). `2^3^2` is written back without the
  brackets it was given, as Excel reads it from left to right too. Stands on its own. Tests:
  `src/expressions/parser/tests/test_long_chains.rs` and those of `src/stack_room.rs`.
- A function the model does not know whose name one it knows shares, such as `TRUE()` typed
  in Spanish, is written `_xludf.TRUE()`, as Excel writes it, and `_xludf.` before a known
  name reads back as that unknown function; before, keeping the spelling above made its
  stored formula text that of the known function, so it took the known function's shared
  formula (`is_known_function` and `unknown_function_name` in
  `src/expressions/parser/mod.rs`, `src/expressions/parser/stringify.rs`,
  `src/expressions/parser/move_formula.rs`, `src/unknown_functions.rs`). Needs the unknown
  function cached values patch. Tests: `simple_language` and
  `an_unknown_function_marked_as_one_reads_back_as_unknown` in
  `src/expressions/parser/tests/test_languages.rs`, `spanish` in
  `src/test/test_language.rs`.
- The FORECAST.ETS stubs, which only return `#N/IMPL!`, count as unknown functions, so their
  cached values are kept, and an `_xll.` add-in prefix is dropped from a reported name
  (`Function::is_stub` in `src/functions/mod.rs`, `src/unknown_functions.rs`). Needs the
  unknown function cached values patch. Test:
  `forecast_ets_stubs_and_xll_add_in_calls_keep_their_cached_values` in
  `src/unknown_functions.rs`.
- A formula that calls a defined LAMBDA name whose body reaches an unknown function, through
  any chain of names, keeps its cached value too. Each name's body is walked once per sheet,
  without recursion, and a loop of names ends the walk (`src/unknown_functions.rs`). Needs
  the unknown function cached values patch. Test:
  `a_lambda_name_whose_body_calls_an_unknown_function_keeps_the_cached_value` in
  `src/unknown_functions.rs`.
- A formula from an opened file that IronCalc cannot parse, such as a reference to a missing
  table or several table specifiers at once, keeps its cached value like an unknown function
  instead of evaluating to `#ERROR!`, and dependents read the kept value; no name is reported
  for it (`src/unknown_functions.rs`). Needs the unknown function cached values patch and
  the R1C1 parse patch below. Test:
  `formulas_that_do_not_parse_keep_their_cached_values` in `src/unknown_functions.rs`.
- A formula from an opened file that reads another workbook, itself or through a name that is a
  link, keeps its cached value like an unknown function instead of evaluating to `#REF!` or
  `#NAME?`, and dependents read the kept value; no name is reported for it. A reference to a
  sheet this workbook lacks is still `#REF!`. `reads_a_link` tells such a formula, and
  `reads_a_name_over_names` one whose names may be links further down
  (`src/unknown_functions.rs`, `reads_another_workbook` in `src/line_edit/name_text.rs`,
  `src/lib.rs`). Needs the unknown function cached values patch. Tests:
  `formulas_that_read_another_workbook_keep_their_cached_values` in `src/unknown_functions.rs`
  and `a_name_reads_another_workbook_only_through_a_link` in `src/line_edit/name_text.rs`.
- A sheet comes before a name or a table called like it as the first one of a reference over
  several sheets: `Sales:Costs!A1` is no range from the table Sales. It gives `#NAME?`, as any
  other reference over several sheets without quotes (`src/expressions/parser/mod.rs`). Depends
  on no other patch. Test:
  `a_sheet_comes_before_a_name_or_a_table_in_a_reference_over_several_sheets` in
  `src/expressions/parser/tests/test_tables.rs`.
- A formula from an opened file with a reference over several sheets, `Sheet1:Sheet3!A1` or
  `'Sheet1:My Sheet'!A1`, or with a name of several sheets or areas, keeps its cached value like an
  unknown function instead of evaluating to `#NAME?` or `#REF!`, and dependents read the kept
  value. `Model::unparsed_formulas` counts it, also when a name leads there. A reference over
  several sheets keeps naming its cells when Remove Duplicates moves the value
  (`src/unknown_functions.rs`, `reads_several_at_once` in `src/line_edit/name_text.rs`). Needs the
  unknown function cached values patch, the two above, and the one that keeps the links of a
  moved value. Tests:
  `formulas_that_read_several_sheets_or_areas_at_once_keep_their_cached_values` in
  `src/unknown_functions.rs`, `a_name_of_several_sheets_or_areas_is_told_from_one_that_is_broken`
  in `src/line_edit/name_text.rs` and `crates/engine/tests/several_sheet_references.rs`.
- Deleting rows, columns or a sheet leaves to the evaluation the values kept for a name that lost
  an area, which then give `#REF!`; undo gives them back (`src/user_model/common.rs`). What a name
  reads is told by the text it has in the workbook and not by the one in the parsed formulas, which
  a line edit does not change (`Names` in `src/unknown_functions.rs`). Needs the patch above.
  Tests: `a_kept_value_goes_when_an_area_of_its_name_is_deleted` and
  `a_kept_value_goes_by_the_text_its_name_has_now` in `src/unknown_functions.rs`.
- `Model::left_to_excel` tells whether some cell has a formula that Excel calculates and the
  evaluation here does not: over several sheets or areas at once, or with FORECAST.ETS and its
  kin, AGGREGATE, BAHTTEXT, DBCS, HYPERLINK, PHONETIC or USDOLLAR, itself or through names. Not
  when another cell keeps the value of a function that Excel may not know (`called_functions` in
  `src/line_edit/name_text.rs` looks for them in what does not parse). A kept value of
  GETPIVOTDATA is told apart, as Excel needs the pivot table in the file.
  `UserModel::has_cell_edits` tells whether a step that is not undone may have changed a cell, here
  or in Excel, which hides a row of height 0 (`changes_cells` in
  `src/user_model/recalculation.rs`). Zenkai asks for `fullCalcOnLoad` with both. Needs the patches of the values kept for several sheets above.
  Tests: `formulas_left_to_excel_are_told`, `a_kept_value_of_a_pivot_table_is_told_apart` and
  `formulas_excel_may_not_know_are_not_left_to_it` in `src/unknown_functions.rs`,
  `the_functions_a_text_calls_are_found` in `src/line_edit/name_text.rs`,
  `src/test/user_model/test_cell_edits.rs` and `crates/engine/tests/calculation_requests.rs`.
- A reference over several sheets, `Sheet1:Sheet3!A1`, keeps its text when rows, columns or cells
  move on one of the sheets, as the one with quotes already did: the parser holds its cells as those
  of a sheet that is missing (`held_over_several_sheets` in `src/expressions/parser/mod.rs`). Needs
  the two patches above that read a sheet first and keep the values. Tests:
  `a_reference_over_several_sheets_stays_when_cells_of_one_of_them_move` in
  `src/unknown_functions.rs` and `crates/engine/tests/several_sheet_references.rs`.
- Renaming a sheet follows in the references over several sheets that start or end at it, in the
  formulas of cells and names, with quotes around both sheets when one needs them
  (`rename_sheet_at_ends` in `src/sheet_references.rs`, `with_sheets_renamed_among` in
  `src/line_edit/name_text.rs`, `quote_sheets` in `src/expressions/utils/mod.rs`). Rules and data
  validations, which cannot hold them, stay. Needs the patch above. Tests:
  `a_renamed_sheet_is_followed_by_the_references_over_several_sheets` in
  `src/unknown_functions.rs`,
  `the_ends_of_a_reference_over_several_sheets_take_their_new_names` in
  `src/line_edit/name_text.rs` and `crates/engine/tests/several_sheet_references.rs`.
- A first sheet called as a column, as in `Jan:Dec!A1`, is read and written without quotes, as Excel
  writes it: in A1 mode a column followed by `:`, a word and `!` is a name and no range of columns
  (`Lexer::is_before_last_sheet` in `src/expressions/lexer/mod.rs`, `quote_sheets` in
  `src/expressions/utils/mod.rs`). Depends on the references over several sheets above. Tests:
  `src/expressions/lexer/test/test_links.rs`, `src/expressions/utils/mod.rs`.
- Deleting or moving a sheet follows in the references over several sheets that start or end at it,
  in the formulas, the names and the conditional formats: as in Excel, the next sheet inside takes
  the place of an end that is deleted or that goes past the other one, the last one left is an
  ordinary reference, and with none it is `#REF!` (`SheetTaken` in `src/line_edit/sheet_taken.rs`,
  `delete_sheet_and_references` and `move_sheet_and_references` in `src/sheet_references.rs`).
  `Diff::MoveSheet` holds what it wrote over, as `Diff::DeleteSheet` does, and undo gives it back.
  `SheetTaken::in_formula` and `ends_over_several_sheets` are public, for what the model does not
  hold. Depends on the rename above. Tests: `src/line_edit/sheet_taken.rs`,
  `src/unknown_functions.rs`.
- A cell that keeps the value of its file because its formula reads several sheets leaves it to the
  evaluation when deleting or moving a sheet rewrites the formula, or a name it reads: no value is
  known for what is left (`cells_with_outdated_values` in `src/unknown_functions.rs`,
  `release_values_of_taken_sheet` in `src/user_model/common.rs`). One whose text stays keeps it, as
  after an edit of a cell it reads. The dump with the history tells whether the workbook kept any,
  as undo may bring one back that no formula there tells of. Depends on the patch before. Tests:
  `src/unknown_functions.rs`.
- `Cell::shows_circular_error` tells whether a cell shows `#CIRC!` as the result of a formula, its
  own or of the array that fills it (`src/cell.rs`). Needs `FormulaValue::Circular` and
  `CachedValue`. Test: `crates/engine/tests/circular_saves.rs`.
- In an opened file that asks for `fullCalcOnLoad`, a circle whose cells hold only zeros, or no
  value, shows `#CIRC!`: that is how the export writes it, and Excel a circle it does not
  iterate. The request then leaves the settings, so a later export asks again only for a circle
  that is still there, unless another formula has no value or keeps a 0 that cannot be
  calculated here. A circle with any other number keeps its values, and the cells of a file that
  does not ask are not looked at
  (`Model::without_value_if_asked` and `Model::restore_circles` in `src/circles.rs`,
  `src/open_budget.rs`). Needs the calculation settings patch and the values of circles below.
  Tests: `src/test/user_model/test_circular_values.rs` and
  `crates/engine/tests/circular_saves.rs`.
- `Model::formulas_that_keep_file_values` tells which formulas of a sheet lead to a function not
  known here or to another workbook, themselves or through names, as opening a file decides it
  (`src/unknown_functions.rs`). Needs the unknown function cached values patch. Test:
  `a_circle_through_a_name_is_saved_as_0_unless_it_leads_to_a_function_not_known` in
  `crates/engine/tests/circular_saves.rs`.
- A formula reads a cell that holds `#CIRC!` as a constant as `#VALUE!`, which is what the export
  writes for it, so only the formulas of a circle, and what reads them, show `#CIRC!`
  (`Model::get_cell_value` in `src/model.rs`). Stands on its own. Test:
  `a_circular_error_pasted_as_a_value_is_no_circle` in `crates/engine/tests/circular_saves.rs`.
- The cells of a circular reference of an opened file keep its values (`FormulaValue::Circular`)
  instead of evaluating to `#CIRC!`, and what reads them is evaluated from those. `evaluate_opened`
  holds the values of the file from the first circle it meets, up to `MAX_OPENED_BYTES`, finds the
  whole circle in the dependency index and evaluates again. A circle is kept whole or not at all:
  not when a cell of it has no value, an error Excel does not leave in one, or fills other cells,
  when a reference it writes reads a circle that is not kept, or when only an `OFFSET` or an `INDIRECT` closes it.
  No circle is kept, and nothing says so as this crate has no log, past `MAX_CIRCULAR_CELLS`
  (100,000 cells met twice), `MAX_WALKED_CELLS` (1,000,000 cells followed) or
  `MAX_DEPENDENT_VISITS` (4,000,000 readers looked at); past `MAX_OPENED_BYTES` (64 MB), none
  with a value that did not fit.
  A `UserModel` edit that reaches what a circle reads leaves its cells to the evaluation, as steps
  of the same edit, so undo gives the values back; undo and redo never do it themselves, nor does
  a table change that follows no edit, as after a dump is read. Row and column inserts keep the
  values where blank cells change nothing (`other_values` of a line plan). A name whose formula asks for the sheets of the book, itself or through others, tells it in
  `depends_on_the_sheets`. Once no cell keeps a value the edits stop looking for circles
  (`keeps_circles`) until undo or redo may give one back (`history_keeps_circles`).
  The dump with the history says whether it may hold such values, so its layout changed
  (`src/circles.rs`, `src/incremental.rs`, `src/line_plan.rs`, `src/name_formulas.rs`,
  `src/user_model/common.rs`, `src/user_model/undo_redo.rs`, `src/user_model/history.rs`,
  `src/types.rs`; `ironcalc` writes the value in
  `src/export/worksheets.rs`). Needs the unknown function cached values patch, the incremental
  recalculation patches and the patch below. Tests: `src/circles.rs`,
  `src/test/user_model/test_circular_values.rs`, `crates/engine/tests/circular_values.rs` and
  `crates/engine/tests/incremental_recalc.rs`.
- A circle through a range with an end in `INDEX`, such as `A1:INDEX(C1:C3,1)`, is made of the
  cells the range covers in the evaluation that met it, not of every cell it could cover, so an
  error in one it never reads does not cost the circle its values. The end is worked out again
  from the settled cells, and only where its positions read no name and
  nothing volatile or that reads a circle, themselves or through other cells, and where no array
  reads any of that; elsewhere, and past `MAX_POSITION_CELLS` (4,000,000 cells the positions may
  read and areas kept), the range counts as the widest it can be. The dependency index does not change, so an edit of any cell the range could cover still ends the
  values (`Model::read_through_index` in `src/circles.rs`, `ranges_to_index` and `areas_read` in
  `src/dependency_index.rs`). Needs the patch above and the one that follows ranges to `INDEX`.
  Tests: `src/test/user_model/test_circles_through_index.rs`, `src/circles.rs` and
  `crates/engine/tests/circular_values.rs`.
- Once the circles of an opened file have their values back, only what reads them and the
  volatile formulas, with what reads those, are evaluated again, and the dependency index is
  kept. The whole workbook is evaluated again, as before, when it holds a formula that spills or
  one of the cells to evaluate is an array, when a circle was left without its values or another
  comes to light, and past `MAX_EVALUATED_AGAIN` (1,000,000 cells) or `MAX_DEPENDENT_VISITS`
  readers looked at. After an edit, as when those cells are evaluated again on opening, a
  rule looks only at the changed cells of the sheets it covers or reads, and at none away from the
  box around them. The conditional formats are applied whole when those looks pass
  `MAX_FORMATS_CHECKS` (50,000,000) and also `CHECKS_PER_CELL` (175) for each cell of the ranges
  of every rule, `CHECKS_PER_FORMULA_CELL` (325) for those of a formula rule or
  `CHECKS_PER_RANKED_CELL` (50) for those of a top or bottom rule (`update_formats` in
  `src/cf_runs.rs`). Otherwise, the cells of a formula rule that read the changed ones are listed
  once for all the changed cells they read through an absolute reference, and the rule is
  evaluated over its whole range past `MAX_LISTED_READERS` (16,777,216) readers listed, which only
  several long references that move with the cell reach
  (`evaluate_over_circles` in `src/incremental.rs`, `src/circles.rs`, `src/open_budget.rs`,
  `src/dependency_index.rs`, `is_whole_pass_cheaper` and `cells_reading` in `src/cf_runs.rs`). Needs
  the patch above and the conditional formatting one of the incremental recalculation.
  Tests: `src/test/test_circle_evaluation.rs`, `src/cf_runs.rs`,
  `src/test/conditional_formatting/incremental.rs`.
- `N` and `T` count as functions that give the same value wherever their formula is, so a row or
  column edit does not evaluate them again (`src/line_plan.rs`). Needs the patch that works out
  which formulas such an edit may change. Test: `src/test/test_line_recalculation.rs`.
- The direct dependents of a cell include the formulas that keep the value of the file because
  they read another workbook or do not parse, which the dependency index leaves out as it does
  those that call an unknown function (`Model::keeps_file_values` in `src/model.rs`, set in
  `src/unknown_functions.rs` and read in `src/trace.rs`, `src/new_empty.rs`). Needs the three
  patches that keep those values. Test:
  `a_formula_that_keeps_the_value_of_a_link_depends_on_the_cells_it_reads` in `src/trace.rs`.
- `any_node`, `Function` and `may_keep_stored_value`, which tells whether opening a file may keep
  the value it stores for a formula, are public, so the export can judge a formula
  (`src/expressions/parser/structured_reference.rs`, `src/unknown_functions.rs`, `src/lib.rs`).
  Tests: `crates/engine/tests/excel_refusals.rs`.
- `has_parse_error` tells whether a parse error stands anywhere in a parsed formula, so the
  export can write such a formula whole (`src/unknown_functions.rs`, exported from
  `src/lib.rs`). Needs the patch above. Tested through the export patch that uses it.
- Parsing R1C1 text, which is always a stored formula, is a parse error when text is left
  after the expression. A formula that did not parse is stored as written, and reading it
  back stopped at the first name, so `Missing[Qty]` became the name `Missing` (`#NAME?`),
  and a sheet or name rename wrote that shorter text back (`parse` in
  `src/expressions/parser/mod.rs`). Stands on its own. Test:
  `table_references_that_do_not_parse_stay_parse_errors_in_r1c1` in
  `src/expressions/parser/tests/test_tables.rs`.
- Parsing A1 text is a parse error too when text is left after the expression, so a typed
  `=A1;B1` or `=SUM(A1))` is kept as typed and evaluates to `#ERROR!` instead of being
  stored as `=A1`, and a defined name or conditional format formula with text left over is
  refused instead of cut short (`parse` in `src/expressions/parser/mod.rs`). Needs the R1C1
  parse patch above. Tests: `a1_text_left_after_the_expression_is_a_parse_error` in
  `src/expressions/parser/tests/test_general.rs` and
  `defined_name_with_text_after_the_lambda_is_refused` in `src/test/test_fn_lambda.rs`.
- A cell with a cached value moves as it is when rows or columns are inserted, deleted or
  moved, its formula stored again where it lands, and a cached dynamic or CSE array moves as
  one block: the anchor keeps its kind, range and value. A cached
  dynamic array is kept whole like a CSE array, so a step that would split it is refused.
  `Model::store_formula` is split out of `set_cell_with_formula` for this. The undo of a
  row or column delete, and of an array formula entered over cells, keeps the cells of a
  cached array as they were instead of their style alone, since no evaluation brings them
  back (`src/line_edit.rs`, `src/model.rs`, `src/cell.rs`, `src/user_model/common.rs`). Needs
  the unknown function cached values patch. Tests:
  `src/test/user_model/test_cached_arrays.rs`.
- Inserting, deleting and moving rows and columns moves every cell as it is stored
  (`Model::edit_lines` in `src/line_edit.rs`, `CellStore::move_rows` and `move_columns` in
  `src/cell_store.rs`). Each cell used to be written as text and typed again where it
  landed, which rounded its number to 15 digits and, under a Text format, made text of
  numbers and formulas. References are displaced in the parsed formula
  (`src/expressions/parser/displace.rs`) instead of through its text, so a formula that
  moves with what it reads keeps its shared formula. A range or a conditional format that
  loses an edge shrinks and one that loses every line becomes `#REF!` or goes, as in Excel,
  where IronCalc wrote `#REF!` for the edge and left the rule alone. Everything that can
  fail is worked out before the first cell is written. `Diff::RestoreLineLosses` holds what
  the opposite edit does not give back: formulas that lost a reference or an edge, and the
  rules, column entries and row entries it changed. `to_string_displaced_carrying` is gone.
  Needs the cached array moves above, and `carry_tables` and the AutoFilter patch for the
  tables and `LineMove`. Tests: `src/test/test_line_edits.rs`, which compares the edits with
  the former path, and `crates/engine/tests/line_edits.rs` and `line_edits_excel.rs`.
- Merged ranges follow the rows and columns inserted, deleted and moved
  (`Worksheet::move_merges` in `src/line_edit/merges.rs`), where IronCalc left them in place.
  They move and widen as a range in a formula does, one left with a single cell stops being
  merged, and moving lines that would split one is refused. `LineLosses` keeps the list when
  the opposite edit would not give it back, so the bitcode encoding of an undo step changed.
  Needs the patch above that moves cells as they are stored. Tests:
  `crates/engine/tests/line_merges.rs` and `crates/engine/tests/line_edits.rs`.
- Defined names follow the rows and columns inserted, deleted and moved
  (`Model::displace_names` in `src/line_edit/names.rs`), where IronCalc left them pointing at
  the old cells. Only the lines of absolute references change in the text of a name
  (`src/line_edit/name_text.rs`), so a list of areas and `$A$1:INDEX($A:$A,3)`, which do not
  parse, follow too, and one over several sheets stays whole. A lost area becomes
  `Sheet1!#REF!`, as Excel writes it, or `#REF!` in a name with functions, and a name that
  holds one and calls no function gives `#REF!`. A relative reference is left as it is.
  Renaming a sheet renames it in the names that do not parse. `LineLosses` keeps the formulas
  the opposite edit would not give back, so the bitcode encoding of an undo step changed.
  Needs the patch above that moves cells as they are stored. Tests: in the module,
  `crates/engine/tests/line_names.rs` and `crates/engine/tests/line_edits.rs`.
- `LineLosses` also keeps the conditional formats and the column entries that reach the last
  row or column when an insert leaves them as they were, which the opposite edit would shrink.
  Needs the patch above that moves cells as they are stored. Test:
  `crates/engine/tests/line_edits.rs`.
- `UserModel::insert_rows` and `insert_columns` give the new lines the format of the row above
  or of the column on the left, as Excel does (#778), where IronCalc left them without one:
  the style of the row or column, and an empty cell where a cell has another one
  (`src/line_edit/formats.rs`, `CellStore::insert_empty_runs` in `src/cell_store.rs`). The
  quote prefix is left out, as it belongs to the text. `Diff::InsertRows` and
  `Diff::InsertColumns` keep no format: redo reads the same line again, and undo deletes the
  new ones with what they hold. `UserModel::insert_rows_with_formats` takes the columns whose
  new cells look like the row below instead (`RowInsert::from_below`), the ones of a table
  whose header is above; `Diff::InsertRows` keeps them for redo, so the bitcode encoding of an
  undo step changed. An insert that would make more than 16 columns of such cells is refused
  before it changes anything, and `UserModel::check_row_inserts` and `check_column_inserts` tell
  it for several inserts together. The new lines also take the height set by hand of the row
  above, or the width of the column on the left when it is not the default one, and are shown
  even when that line is hidden. A new column with a style and no such width gets the width the
  caller says a column without an entry has (`UserModel::insert_columns_of_width`), not marked
  as set by hand. The column entries go in a `Diff::SetColumnEntries` of the same step.
  `Model::insert_rows` and `insert_columns`, and undoing a deletion, give neither. Needs the patch above that moves cells as they are stored. Tests:
  in the module, `crates/engine/tests/line_formats.rs` and `crates/engine/tests/line_edits.rs`.
- `CellStore` gives the room of its rows back when an undo takes cells out and more than one cell
  for each row of a full sheet (`SPARE_CELLS`, 38 MB) would stay empty: after undoing an insertion
  of columns, and every 1,048,576 cells undone one by one, which can leave just under 76 MB. Both
  come on top of the slack of rows that grew cell by cell. Before, each row kept the capacity it
  grew to (#925). An edit that deletes cells keeps the room: its undo step holds them, and growing
  the rows again made that undo 66 % slower. `CellStore::move_columns` and `insert_empty_runs` run
  over up to eight threads, which pays for it, and `CellStore::spare_cells` counts that room
  (`src/cell_store.rs`, `src/user_model/undo_redo.rs`). The count of cells undone is not encoded.
  Needs the patches that split the rows into blocks and give inserted lines a format. Tests: in
  the module and `crates/engine/src/spare_room_tests.rs`.
- `ironcalc::export::get_defined_name_formulas` gives the text of a `<definedName>` element,
  split out of `get_workbook_xml` (`src/export/workbook.rs`), so a caller that keeps the
  workbook part can write the names that moved. Stands on its own. Test:
  `crates/engine/tests/line_names.rs`.
- `ironcalc::export::get_package_parts` takes `keeps_table`, so a caller that writes the part of a
  table gets the defined names that read it by its name (`src/export/mod.rs`,
  `src/export/workbook.rs`). Needs the patch above. Test: `crates/engine/tests/whole_save_tables.rs`.
- Redo makes a new or duplicated sheet again with the shared formulas it held when undo
  removed it (`formulas` in `Diff::NewSheet` and `Diff::DuplicateSheet`,
  `Model::number_formulas_as` in `src/new_empty.rs`). Undo steps keep cells with their
  formula as an index into that list, and the sheet came back with a list numbered anew, so
  undoing a delete, a clear or an overwrite on it gave a cell another formula or none.
  Stands on its own. Tests: `crates/engine/tests/sheet_history.rs` and
  `undo_and_redo_restore_each_sheet_exactly` in `crates/engine/tests/line_edits.rs`.
- `CellStore` keeps its rows sorted in blocks of up to 1,024 instead of in a hash map, so
  inserting or deleting rows renumbers the ones below (`CellStore::open_rows` and
  `close_rows` in `src/cell_store.rs`), `rows` and `iter` come in order, and
  `Worksheet::dimension` reads the ends of each row instead of every cell
  (`src/worksheet.rs`). The bitcode encoding of a `CellStore` changed again. Needs the patch
  above that moves cells as they are stored. Tests: `src/cell_store.rs` (random operations
  against a map).
- Inserting or deleting rows or columns works out a formula many cells share once per
  stretch of cells it changes alike in, and looks for arrays in the same scan
  (`src/line_plan.rs`). Needs the patch above that moves cells as they are stored. Test:
  `every_cell_of_a_stretch_changes_alike` in the module, which compares each stretch with
  its cells one by one, also at the limits of the sheet, and
  `a_spilled_cell_whose_array_was_overwritten_still_follows_its_rows` in
  `crates/engine/tests/hostile_files.rs`.
- After rows or columns are inserted or deleted, only the formulas whose value the edit can
  change are evaluated, with what reads them: `src/line_plan.rs` tells which,
  `DependencyIndex::shift` in `src/dependency_index.rs` carries the dependency index along,
  and `PendingRecalculation::lines_moved` in `src/user_model/recalculation.rs` keeps what was
  pending. A function takes part once it is listed in `line_plan::reads`; any other is
  evaluated, and so is one with a range where a function takes one value
  (`line_plan::takes_one_value`). An array, a spill, a circular reference or a block that moves still evaluates
  everything. The map of evaluated cells is dropped after a full evaluation
  (`Model::settled`), as its keys would have to move too. Needs the two patches above and the
  incremental recalculation. Past `MAX_PENDING_CELLS` pending cells the workbook is
  evaluated instead. Tests: `src/test/test_line_recalculation.rs`, which compares
  any history of edits with a full evaluation, and the index carried along with one built
  again, `src/user_model/recalculation.rs`, `src/test/test_recalculation_fallbacks.rs`
  and `crates/engine/tests/incremental_recalc.rs`.
- A cell of a cached dynamic array other than its anchor cannot be typed over or cleared on
  its own, as a CSE array, while typing over or clearing the anchor replaces the whole array.
  The undo step of that edit, and of a paste over the anchor, puts back the anchor and every
  cell of the array, since no evaluation brings them back
  (`Model::cached_arrays_reaching_out` and `arrays_inside` in `src/model.rs`,
  `UserModel::cached_array_restores` in `src/user_model/common.rs`,
  `src/user_model/clipboard.rs`, `src/actions.rs`). Needs the cached array moves above.
  Tests: `src/test/user_model/test_cached_arrays.rs`.
- A cut and paste moves a cell that keeps a cached value, and the cells of a cached array,
  as they are, with formulas rewritten for where they land; a cut that would split a cached
  array or drop it onto its own cells is refused. A copy stays a new formula that is
  evaluated. `Diff::SetCell` records a cell written as it is, and
  `UserModel::set_kept_cells` lets a caller write such cells, the spill cells of a cached
  array among them, as one undo step (`src/user_model/clipboard.rs`, `src/user_model/common.rs`,
  `src/user_model/history.rs`, `src/user_model/undo_redo.rs`,
  `src/user_model/recalculation.rs`, `src/model.rs`). Needs the cached array patches above.
  Tests: `src/test/user_model/test_cached_arrays.rs`.
- `UserModel::paste_cut_area` pastes a cut of which the clipboard holds only the used part: the
  references to all of it follow. The sizes and formats of whole rows or columns move too, and
  nothing stays of the lines they land on (`Diff::RemoveCells`). A name of whole rows or columns is
  written as `$D:$D` after a cut, and `arrays_inside` reads only the cells there are
  (`src/user_model/clipboard.rs`, `src/user_model/cut_lines.rs`, `src/line_entries.rs`,
  `src/cut_paste.rs`, `src/model.rs`). Needs the cut patches above. Tests:
  `crates/engine/tests/cut_formulas.rs`.
- `UserModel::paint_styles` gives each cell of an area one of the formats it is given, in one
  `Diff::PaintFormat` step, and can leave the quote of a text: the blank cells of a copy land with
  the formats of their rows and columns. `paint_format_keeping_quotes` does as `paint_format` and
  leaves the quotes of the texts it paints (`src/user_model/paint_format.rs`). Needs the
  `paint_format` patch. Test: `src/test/user_model/test_paint_format.rs`.
- A paste refuses a formula that would be longer than the 8,192 characters Excel takes, before
  it writes any cell: references grow as a copy moves, and a cut to another sheet adds the name
  of the old one. A cut that makes a formula reading the moved cells, a name or a rule of a
  conditional format too long is refused too, and taken back (`check_formula_length` in
  `src/cut_paste.rs`, `src/user_model/clipboard.rs`). Needs the cut and cached array patches
  above. Tests: `crates/engine/tests/paste_formula_limit.rs`,
  `src/test/user_model/test_cut_n_paste.rs` and `src/test/user_model/test_cached_arrays.rs`.
- A formula value a file wrote that the model reads as an error keeps what the file wrote
  (`ErrorValue::stored`: its `t` of `e`, `s` or `d`, the text of its `<v>` and its `vm`)
  whenever the error would not write it back: an error with no name in the model, such as
  `#GETTING_DATA`, an error with value metadata, a shared string or a date
  (`FormulaValue::read_as_error` in `src/types.rs`, `src/open_budget.rs`). Stands on its
  own; the xlsx export of `ironcalc` writes it for cached values. Test:
  `cached_values_the_model_reads_as_errors_export_as_the_file_wrote_them` in `ironcalc`'s
  `src/export/test/test_export.rs`.
- `implemented_function_names` lists the English name of every function the model evaluates, leaving out the FORECAST.ETS family that only returns `#N/IMPL!`, so a caller can offer them without keeping its own list (`src/functions/mod.rs`, `src/lib.rs`). Stands on its own. Tests: `implemented_function_names_resolve_and_are_listed_once` and `implemented_function_names_leave_out_exactly_the_stubs` in `src/functions/mod.rs`.
- `UserModel::remove_duplicate_rows` removes the rows of an area, below its header rows, whose
  cells in the chosen columns match an earlier row's, as Excel's Remove Duplicates does: cells
  match on the text they show, lowercased, so the number 1 and the text "1" match and so do
  blank cells; the first of each set is kept, the rows below move up within the area only,
  formats moving with them and formulas rewritten for their new row, and the freed rows at
  the bottom are emptied. Row entries stay with the sheet row, so a slot without a cell moved
  to a row whose own style differs is written as an empty cell with the style it showed. One
  `Diff::RemoveDuplicateRows` undo step keeps the area's cells from the first removed row on
  and the rows removed; redo compacts again from those rows, and a write that fails while
  compacting puts the cells back. Nothing is written when no row matches. It refuses, with a
  typed `RemoveDuplicatesError` and changing nothing, no key column, a key column outside the
  area, merged cells in the area, an array of more than one cell in the rows that would move,
  and `TooManyCells`: more than 20,000,000 rows times key columns (80 MB of keys), or more
  than 4,000,000 empty cells to write for the moved styles; it returns the rows removed,
  remaining and removed from hidden rows in `RemovedRows`
  (`src/user_model/remove_duplicates.rs`, `src/user_model/history.rs`,
  `src/user_model/undo_redo.rs`, `src/user_model/recalculation.rs`,
  `src/user_model/mod.rs`, `src/lib.rs`). Moved formulas are stored through
  `Model::store_formula_known`, which checks the formula's own shared formula first and then
  a map of the sheet's shared formulas by text built once, instead of `store_formula`'s scan
  of all of them, which made moving n distinct formulas quadratic; `store_formula` shares its
  parsing and storing with it (`src/model.rs`). The style a slot without a cell shows is
  read through `Worksheet::row_styles` and `Worksheet::column_styles`. Needs the `CellStore`,
  incremental recalculation, `undo_cells` and cached array move (`Model::store_formula`,
  `Cell::set_formula`) patches, and builds on the bulk row/column line-entries patch and the
  `paint_format` patch, which adds `Worksheet::row_styles`. Tests:
  `src/test/user_model/test_remove_duplicates.rs` and the module's own.
- `UserModel::reorder_rows` permutes rows of an area, given as `(source, target)` pairs, as
  Excel's sort moves them: values and formats move together, formulas are rewritten for
  their new row, and rows left out of the pairs stay where they are, as the rows a filter
  hides do. One `Diff::ReorderRows` undo step keeps the cells of the rows that move; undo
  puts them back, redo permutes again from the pairs, a write that fails puts the cells
  back, and the incremental recalculation reads where each recorded cell was and where it
  landed. Nothing is written when no row moves. It refuses, changing nothing, pairs that
  are not a permutation of distinct rows inside the area, an array of more than one cell in
  the moving rows that evaluation does not spill again, the spill of an array anchored
  outside them, and more than 4,000,000 empty cells to write for the moved styles; a
  dynamic array anchored in them is folded and spills again where its anchor lands. It
  shares the row moving of `remove_duplicate_rows`, split into reading every moving row
  before writing any (`prepare_row_move`, `apply_row_move`) and narrowed to the rows that
  move (`rows_cells`, `restore_rows_in`, `fold_spills_in`, `restyled_slots_for`)
  (`src/user_model/remove_duplicates.rs`, `src/user_model/history.rs`,
  `src/user_model/undo_redo.rs`, `src/user_model/recalculation.rs`). Needs the
  `remove_duplicate_rows` patch. Tests: `src/test/user_model/test_reorder_rows.rs`.
- `UserModel::cells_reordering_restyles` tells at most how many empty cells `reorder_rows` writes to
  keep the style of the slots it moves, so a caller can hold the sheet to a limit of its own before
  anything is written (`src/user_model/remove_duplicates.rs`). Needs the `reorder_rows` patch. Test:
  `the_blank_cells_a_reorder_writes_are_told_before_it` in
  `src/test/user_model/test_reorder_rows.rs`.
- `UserModel::duplicate_rows` tells the rows `remove_duplicate_rows` would remove, so a caller
  can move or refuse what it keeps beside the cells before anything is written; the removal
  reads its rows through it (`src/user_model/remove_duplicates.rs`). Needs the
  `remove_duplicate_rows` patch. Test: `the_rows_to_remove_are_told_without_removing_them` in
  `src/test/user_model/test_remove_duplicates.rs`.
- A row that `remove_duplicate_rows` or `reorder_rows` moves leaves the references to another
  workbook as they are in a cell that keeps the value of the file, as that value came from the
  cells they name, and moves those of this workbook as usual
  (`Model::formula_moved_with_kept_value` in `src/unknown_functions.rs`,
  `src/user_model/remove_duplicates.rs`; `Model::parsed_formula_node` in `src/trace.rs` is seen
  by the crate). Needs the `reorder_rows` patch, the one that keeps the value of a formula that
  reads another workbook, and `change_leaves`. Test:
  `a_kept_value_moves_with_the_cells_of_another_workbook_it_came_from` in
  `src/test/user_model/test_remove_duplicates.rs`.
- `UserModel::paint_format` copies the full cell style of a source range onto a target range by Excel's tiling rule in a single `Diff::PaintFormat` undo step, returning `Some(Area)` when a diff was recorded or `None` when nothing changed, leaving values, formulas, conditional formatting, merges, sizes and hidden flags untouched, refusing, with a typed `PaintFormatError` (`PastSheetEdge`, `PatternNotSupported`, `TooManyCells`), blocks past the sheet edge, patterns that cannot cover whole columns or the whole sheet, more than a million changes (a cell style or a row entry each, counted as planned so memory follows the cap) and plans that would look at more than 2^24 positions, snapshotting the source before writing when ranges overlap, using row and column styles (`plan_column_styles`, `plan_row_styles` with a change limit, `Worksheet::row_styles` and `Worksheet::column_styles` read from the first entries) for whole-row, whole-column and whole-sheet ranges, walking only source columns while keeping only cells whose style differs from the covering row or column style, skipping rows outside 1 to 1,048,576 that IronCalc's own reader can leave, checking every cell change before writing so a paint, undo or redo applies whole or not at all, and keeping the first of a row's repeated entries in place when it clears its style (`src/user_model/paint_format.rs`, `src/line_entries.rs`, `src/user_model/history.rs`, `src/user_model/undo_redo.rs`, `src/user_model/recalculation.rs`, `src/user_model/mod.rs`, `src/lib.rs`). Keeps its own `extent` tiling helper in `src/user_model/paint_format.rs` because `ironcalc_base` cannot depend on Zenkai crates (Zenkai shares `zenkai_engine::tiled_extent` and `tiled_range`). `Area` derives `Debug` and `PartialEq` so the tests can compare painted areas (`src/expressions/types.rs`). Builds on the bulk row/column line-entries patch. Tests: `src/test/user_model/test_paint_format.rs`.
- Excel's 1904 date system: `WorkbookSettings::date_system` (`DateSystem::Date1900` or
  `Date1904`, `src/types.rs`), set by the xlsx import. Every conversion in
  `src/formatter/dates.rs` keeps working on 1900 serials; `DateSystem::to_1900` and
  `from_1900` move a workbook's serials into that system where they are read and back where
  a date is returned (a 1904 serial is the 1900 serial of the same day minus 1462, and no
  1904 serial is negative, so a negative one stays out of range). Number formats
  (`format_number_with_date_system`; `format_number` keeps the 1900 system), TEXT, typed
  dates, VALUE, text coerced to a number, criteria (`build_criteria` and `criterion_keys` take
  the date system), every date function, the financial functions that count on a calendar
  (bonds, ACCRINT, AMORLINC, AMORDEGRC, TBILL*, XNPV, XIRR), and time period rules of conditional
  formatting read it. As in Excel, a negative date or time of the 1904 system shows its size
  after a minus sign, a function result before 1 January 1904 is `#NUM!` and a typed date
  before it stays text. Builds on the early date serial patches (`excel_serial_to_ymd`,
  `ymd_to_excel_serial`) and the kept SUMIF totals patch, whose criteria it passes the date
  system; the `date1904` import and export in `ironcalc` need it. Tests: `src/formatter/dates.rs`, `src/formatter/test/test_date_system.rs`,
  `src/test/test_date_system.rs`, `a_date_criterion_reads_the_serial_of_the_workbook_date_system`
  in `src/test/test_criteria.rs` and the 1904 tests at the end of
  `src/test/conditional_formatting/time_period.rs`.
- `WorkbookSettings::calculation` (`CalculationSettings`, `src/types.rs`) holds the calculation
  options of a file for its next export; IronCalc calculates in the same way with any of them.
  `WorkbookSettings` is no longer `Eq`, as it holds a number, and its bitcode encoding changed, so
  `.ic` files written by earlier builds do not load. Stands on its own; the `calcPr` import and
  export in `ironcalc` need it.
- `Font::sz` is an `f64`, so a size such as 10.5 points is kept; the `font.size` style path
  takes one and refuses a size outside Excel's 1 to 409 points, as the other font size paths
  do (`src/types.rs`, `src/user_model/common.rs`, `src/builtin_styles.rs`). Stands on its own.
  Tests: `fractional_font_size` and `font_size_errors` in `src/test/user_model/test_styles.rs`.
- `Font::u` is a `FontUnderline` (none, single, double, single accounting, double
  accounting) instead of a flag, so a style change that does not touch the underline keeps
  its kind; the `font.u` style path takes the kind names, and `true` and `false` still mean
  single and none (`src/types.rs`, `src/user_model/common.rs`, `src/styles.rs`). Stands on
  its own; the serde form of `u` is now the kind name. Test: `underline_kinds` in
  `src/test/user_model/test_styles.rs`.
- The `font.name` style path sets a font's typeface and drops its theme scheme, which would
  otherwise make Excel draw the theme's font (`src/user_model/common.rs`). Stands on its
  own. Test: `font_name` in `src/test/user_model/test_styles.rs`.
- The `font.size_delta` style path stops at Excel's range, 1 to 409 points, as Excel's grow
  and shrink font buttons do, instead of refusing a size below 1 and taking any size above
  409, which overflowed the automatic row height (`src/constants.rs`,
  `src/user_model/common.rs`). Needs the fractional font size patch. Test:
  `font_size_delta_stops_at_the_ends_of_the_range` in `src/test/user_model/test_styles.rs`.
- Typing a multi-line cell in a huge font grows its row to Excel's tallest row, 409.5
  points, and no further, instead of a height Excel repairs (`src/user_model/common.rs`,
  `set_user_input`, capped at `MAX_ROW_HEIGHT * ROW_HEIGHT_FACTOR` in the units
  `get_row_height` reports; `MAX_ROW_HEIGHT` in `src/constants.rs`). Test:
  `an_automatic_height_never_passes_excels_tallest_row` in `crates/engine/src/workbook.rs`.
- `Worksheet::set_row_height` refuses a height that is not finite, as it refuses a negative
  one, so no infinite or NaN height is stored and saved (`src/worksheet.rs`). Stands on its
  own. Test: `test_set_row_height` in `src/test/test_general.rs`.
- `UserModel::disable_send_queue` stops queueing diffs for `flush_send_queue` and drops
  those not flushed, so a model no other model is kept in sync with holds each undo step
  once, in its history, instead of a second copy in the queue for as long as it lives; a
  model starts with the queue on, as upstream (`src/user_model/common.rs`). Stands on its
  own; it also covers `end_edit_group`, which comes from the edit group patch. Tests in
  `src/test/user_model/test_diff_queue.rs` (they use the edit group and `paint_format`
  patches).
- `Alignment` gains `shrink_to_fit` (Excel's Shrink to fit), set through `update_range_style`
  with `alignment.shrink_to_fit` and omitted when false (`src/types.rs`,
  `src/user_model/common.rs`). Stands on its own. Tests: `basic_shrink_to_fit` in
  `src/test/user_model/test_styles.rs`, `alignment_default` in `src/test/test_types.rs`.
- `Alignment` gains `text_rotation`, the file's raw `textRotation` (Excel's Orientation), set
  through `update_range_style` with `alignment.text_rotation`, an empty value clearing it
  (`src/types.rs`, `src/user_model/common.rs`). Stands on its own. Tests:
  `text_rotation_sets_clears_and_keeps_its_raw_value` in `src/test/user_model/test_styles.rs`,
  `alignment_default` in `src/test/test_types.rs`.
- A cellIs rule compares as Excel's comparison operators: text is above every number and
  booleans above text, text compares without case, a blank is 0, "" or FALSE (so Less Than
  5 formats empty cells), an error in the cell or in a bound formats nothing, and a bound
  may be text or a boolean; Between takes its bounds in either order, as before. A position
  of the range without a cell, or with one kept only for its style, is not recorded one by
  one: each rule keeps one result for its blanks (`CfRun::blanks`, `cf_blank_results`),
  which `cf_results` gives to an empty position inside its areas, so a rule over whole
  columns keeps no entry per row, and a style change (a cut leaves one at its source),
  which an incremental update does not see, changes no result. A rule
  past `MAX_CHECKED_RANGES` areas formats no blank (`src/conditional_formatting.rs`,
  `src/cf_runs.rs`, `Model::evaluate_formula_value` in `src/model.rs`). Needs the
  conditional formatting runs patch. Tests: the end of
  `src/test/conditional_formatting/cell_is.rs`.
- A text rule reads cells as the formula Excel writes for it does: contains, does not
  contain, begins with and ends with read a number or a boolean as its text, every text rule
  reads a blank as "" (so does not contain formats empty cells, through the rule's blank
  result), an error matches only does not contain (ISERROR), and equals compares text only
  (`text_rule_matches` in `src/conditional_formatting.rs`). Needs the cellIs comparison
  patch above for the blank results. Tests: the end of
  `src/test/conditional_formatting/text.rs`.
- Adding, removing, changing or reordering a conditional formatting rule, and undoing or
  redoing it, evaluates the edited cells incrementally and then every rule
  (`PendingRecalculation::CellsAndRules`), instead of the whole workbook, since a rule
  changes no value (`src/user_model/recalculation.rs`, `UserModel::evaluate` in
  `src/user_model/common.rs`). Needs the incremental recalculation. Tests:
  `conditional_formatting_rules` and
  `a_rule_change_evaluates_the_rules_without_the_formulas` in
  `src/test/test_recalculation_fallbacks.rs`.
- `Model::conditional_formatting_evaluations` counts the passes over every conditional
  formatting rule since the model was created, as `full_evaluations` counts full
  evaluations, so a caller can check that a batch of rule edits evaluates the rules once
  (`src/cf_runs.rs`, `src/incremental.rs`, `src/model.rs`, `src/new_empty.rs`). Needs
  the conditional formatting runs patch, and its test the edit group one. Test:
  `rule_changes_in_an_edit_group_evaluate_the_rules_once` in
  `src/test/test_recalculation_fallbacks.rs`.
- `conditional_formatting_matches` (on `Model` and `UserModel`) returns the cells inside a
  shown rectangle that a rule would format over a range, without storing the rule or
  touching the stored results, for a live preview: a rule that looks at one cell at a time
  visits only the shown cells, one that compares with the whole range (duplicates, top 10,
  averages, scales) reads all of it. `conditional_formatting_formula_to_internal` puts a
  typed formula in the stored form, so a caller can build a `CfRule` to preview or compare
  with the stored ones (`src/cf_runs.rs`, `src/conditional_formatting.rs`,
  `src/user_model/conditional_formatting.rs`). Needs the conditional formatting runs patch
  and the cellIs comparison patch (blank results). Tests:
  `src/test/conditional_formatting/preview.rs`.
- `set_conditional_formatting_range` (on `Model` and `UserModel`, one
  `UpdateConditionalFormatting` undo step) changes only the range of a rule, keeping its
  format (no new dxf, unlike `update_conditional_formatting`) and priority; the relative
  references of a formula or cellIs rule move with the top-left cell of its areas, so
  every cell keeps reading what it read, for trimming a rule to the cells outside a
  selection (`src/conditional_formatting.rs`,
  `src/user_model/conditional_formatting.rs`). Stands on its own. Tests:
  `src/test/conditional_formatting/range.rs`.
- The rules that format a cell are found through an index instead of looking at every rule
  of the sheet: by cell for the rules with a result there, and through a tree of boxes over
  the areas of the rules that format blanks, so a lookup follows the rules that reach the
  cell. The index is kept with the results (`CfSheet`, `CfIndex`): each change of a rule's
  results updates its cells, and the tree is built again only when a rule starts or stops
  formatting blanks. It holds four bytes per result plus a map entry of about 70 to 110
  bytes per formatted cell, against about 400 for a result, and 24 to 48 bytes per area that
  formats blanks, against 16 for the area (`src/cf_index.rs`, `src/cf_runs.rs`). Needs the
  conditional formatting runs patch and the cellIs comparison patch (blank results). Tests:
  the end of `src/cf_runs.rs`.
- A cell that many rules over one area reach takes only the results that tell how it looks: the
  last one to change each part of a format, from the last rule that stops the others on
  (`src/cf_parts.rs`, `Model::cf_results` in `src/cf_runs.rs`). A blank looks at few of the rules.
  A cell with a value goes back from the last rule with a result for it until all that the rules of
  the sheet may change is decided, which may take every one of them. The tree of the areas that format
  blanks keeps, for each node with halves, the last rule below it to change each part, so a blank
  finds those without listing the rest, and equal areas end up together in it
  (`src/cf_index.rs`). It adds at most 14 bytes per area and 4 per rule. The same results as
  applying every rule. Needs the rule index above. Tests:
  `a_blank_that_many_rules_format_looks_at_few_of_them`,
  `many_rules_over_the_same_cells_look_as_applying_every_one`,
  `results_of_every_kind_at_one_cell_look_as_applying_every_one` and
  `the_indexed_lookup_gives_what_looking_at_every_rule_gives` in `src/cf_runs.rs`.
- What the conditional formatting rules give takes no more than what the open budget leaves beside
  what the workbook keeps, or `LEAST_RULES_SHARE_PERCENT` of that budget when that is more
  (`src/cf_room.rs`). The budget covers the peak of reading a file, most of which is free again when
  the rules are evaluated. What the workbook keeps is counted by the types and the room of the lists
  that hold it, with its formulas and names estimated and the undo history added
  (`src/kept_bytes.rs`): at every full evaluation, and once an eighth of the cells was written since
  the last count. Each sheet is evaluated
  from the rule that wins on, and the first one that does not fit is left out whole, with every rule
  it wins over, as soon as its results pass what is left. The count is the memory of the tables and
  lists that hold the results (`src/cf_results.rs`), of the index of their cells, once for all the
  rules of a sheet, and of the areas of the rules that format blanks, and what is known of each rule,
  which is never refused, as the file bounds it. Results go to their place as they are found, so
  evaluating a rule keeps no second copy of them, and a table or list that lost many gives its room
  back. An edit that passes the limit evaluates every
  rule again to tell which to leave out, as does one after which a rule of an earlier sheet fits
  only in the place of those of a later one, and one that gives room back tries the first rule left out
  again: at once for a short rule, after more changed cells or at the next whole pass for a long one.
  The rules stay in the workbook. `Model::conditional_formatting_rules_left_out` tells how many are
  left out and `Model::limit_conditional_formatting` lowers the limit. Needs the two patches above
  and the open budget. Tests: `result_limit.rs` and `memory_share.rs` in
  `src/test/conditional_formatting`, and `src/kept_bytes.rs`.
- `Model::is_conditionally_formatted` tells whether a rule gave something to a cell, so a
  caller that already read the cell's own style reads no other for a cell no rule formats
  (`src/conditional_formatting.rs`). Needs the rule index above to be cheap. Test:
  `a_cell_is_conditionally_formatted_where_a_rule_gave_something` in `src/cf_runs.rs`.
- `UserModel::limit_history` holds the undo and redo steps to a number of bytes: an edit that
  passes it drops the oldest steps whole, never the one the next undo takes; an undo or a
  redo drops none. Each step is counted once, when it is made, by walking what it holds (`src/user_model/history/size.rs`),
  so an edit pays for its own step and not for the history. `UserModel::history_bytes` tells
  the count, `UserModel::dropped_steps` how many went, and `UserModel::undo_depth` counts them
  too, so what a caller keeps beside the history stays in its place.
  `UserModel::limit_next_edits` sets the limit and drops nothing until the next edit, for a
  model read with a history that an undo had left past it.
  `UserModel::weigh_undo_step` and `UserModel::weigh_redo_step` add the bytes a caller keeps
  there to those of its step. The steps an edit drops are freed by the next one, and until
  then `UserModel::restore_dropped_steps` gives them back for an edit that is taken back
  (`UserModel::forgotten_steps` counts the freed ones). `UserModel::free_dropped_steps` frees
  them sooner, before an edit builds its step. The dump of
  `UserModel::write_with_history` keeps their number. A new model has no limit
  (`src/user_model/history.rs`, `src/user_model/common.rs`). Needs the history dump and the
  `undo_depth` patches. Tests: `src/test/user_model/test_history_limit.rs`.
- `UserModel::undo_depth` returns how many steps undo can take and `UserModel::clear_redo`
  forgets those redo could take, so a caller that keeps a change outside the history can
  order it among the steps and end the redo side as an edit would
  (`src/user_model/common.rs`). Stands on its own. Tests:
  `undo_after_a_persistent_ignore_and_an_edit_goes_in_strict_order` and
  `an_ignore_after_an_undone_edit_leaves_nothing_to_redo` in
  `crates/engine/tests/number_text.rs`.
- A Text number format (`@`) gives no units, so a formula that reads a Text cell keeps
  General instead of taking `@` (`src/units.rs`). Stands on its own. Test:
  `a_formula_reading_a_text_cell_does_not_take_the_text_format` in
  `src/test/test_set_user_input.rs`.
- `UserModel::copy_range_to_clipboard` copies a range the caller gives with `&self`, so a
  copy leaves the selection as it is and other readers go on meanwhile. It is cut at a last
  row and column the caller gives too, so a caller that tracks the sheet's dimension copies
  many small areas without walking every cell of the sheet once per copy, and a callback
  before each row can end it. `copy_to_clipboard` passes the selection and the walked
  dimension and copies as before. `Clipboard::data` is public, so a caller can serialize
  the rows one at a time (`src/user_model/clipboard.rs`). Stands on its own. Tests:
  `copy_of_a_range_matches_the_copy_of_the_selection_and_leaves_it`,
  `copy_of_a_range_stops_at_the_given_last_row_and_column`,
  `copy_of_a_range_ends_at_the_row_before_which_it_is_told_to` and
  `copy_of_a_range_of_a_missing_sheet_is_an_error` in
  `src/test/user_model/test_cut_n_paste.rs`.
- `Model::set_parser_tables` and `UserModel::set_parser_tables` replace the table map the
  formula parser resolves structured references against without changing `workbook.tables`,
  and `internal_formula_to_display` reads `self.parser.tables()` so localized display
  formulas use the same table definitions (`Parser::tables` and `Parser::set_tables` in
  `src/expressions/parser/mod.rs`, `src/model.rs`, `src/user_model/common.rs`). Stands on
  its own. Test: `test_set_parser_tables_updates_structured_references_and_display` in
  `src/model.rs`.
- A row entry records whether it holds a height of its own (`Row::has_height`). Hiding a
  row that had no entry makes one without a height, and showing it again (Unhide or a
  filter, with undo and redo through `FlipRowsHidden`'s `dropped`) takes back an entry
  that holds nothing, so a save no longer writes `ht="16"` for every row a filter touched.
  The import reads a `hidden="1"` row without `ht` as having no height, and the export
  writes no `ht` for such an entry (`src/types.rs`, `src/line_entries.rs`,
  `src/auto_filter.rs`, `src/worksheet.rs`, `src/user_model/`, `ironcalc/src/import/worksheets.rs`,
  `ironcalc/src/export/worksheets.rs`).
  Tests: `showing_rows_takes_back_the_entries_hiding_gave_and_undo_and_redo_give_them_again`
  and `a_row_the_file_hides_without_a_height_has_no_entry_once_shown_and_one_with_a_height_keeps_it`
  in `src/test/user_model/test_line_entries.rs`.
- A copy keeps the conditional formats over the copied area (`Clipboard`'s
  `conditional_formats`), and `UserModel::paste_from_clipboard_with_conditional_formats`
  pastes those instead of reading the source again, so pasting the copy several times
  over its own source never copies a rule an earlier paste placed;
  `paste_from_clipboard` reads the source's rules before writing anything. A rule pasted
  onto the exact range where the same rule already is is not added again
  (`src/user_model/clipboard.rs`, `src/cut_paste.rs`). Stands on its own. Tests:
  `copy_keeps_the_part_of_each_rule_inside_the_copied_area`,
  `paste_takes_the_rules_the_copy_took` and `paste_onto_its_own_place_adds_no_rule` in
  `src/test/user_model/test_conditional_formatting.rs`.
- `parse_formatted_number` keeps the minus of a `-<currency>` input with an exponent:
  `-$1E3` entered 1000 instead of -1000. The `$-1E3` and `-1E3$` combinations already
  kept theirs, and parenthesised inputs stay rejected (`src/formatter/format.rs`).
  Stands on its own. Tests: `negative_currency_exponents_keep_their_sign` in
  `src/formatter/test/test_parse_formatted_number.rs`, `test_negative_currency_exponent`
  in `src/test/test_set_user_input.rs`.
- `SHEET(reference)` reads the sheet of the reference instead of the value of the cell it
  points at, and `SHEETS(reference)` counts the sheets the reference spans (1 for the
  single-sheet references, ranges, defined names and tables this engine resolves) instead
  of returning `#N/IMPL!`; a defined name resolves to its cell or range directly, as
  `SHEET` already did, because evaluating a one-cell name gives the cell's value.
  `SHEETS` with a non-reference argument (a number, text or a boolean) returns `#REF!`,
  as Microsoft documents, instead of `#VALUE!` (`src/functions/information/mod.rs`).
  Stands on its own. Tests: `arguments`, `sheet`, `sheets_reference`,
  `sheets_defined_name_and_table` and `hidden_sheets_are_counted` in
  `src/test/test_cell_info_n_sheets.rs`.
- `SHEET` and `SHEETS` take their argument as a reference (Vector signature, scalar
  result), so an xlsx import no longer adds `@` to it, both read through a typed
  `@`, and both take the reference an `INDEX` argument gives instead of its
  value (`fn_index` is split into `index_reference`). Depends on the entry above. Tests: `imported_reference_arguments`,
  `explicit_intersection_argument`, `sheets_over_a_range_is_not_a_dynamic_array` and
  `sheets_counts_every_sheet_a_span_covers`, `reference_functions_as_argument` and
  `imported_intersection_over_a_value_is_that_value` in `src/test/test_cell_info_n_sheets.rs`,
  `sheet_functions_take_a_reference` in `src/expressions/parser/tests/test_implicit_intersection_export.rs`.
  Where a reference is read, `@` over a value now gives that value instead of `#ERROR!`
  (`evaluate_node_with_reference` in `src/model.rs`). `INDEX` nested in another function,
  as in `SHEETS(CHOOSE(1,INDEX(...)))`, still gives a value.
- `SHEET` reads every defined name as a reference argument, so a lost one gives `#REF!`, and an array
  gives `#N/A`; `ISFORMULA` of a value gives `#VALUE!` and of an error that error. Upstream gives
  `#ERROR!` (`src/functions/information/mod.rs`). Both take the reference IF, IFS, SWITCH,
  CHOOSE and XLOOKUP give.
  Depends on the two entries above. Tests:
  `src/test/test_sheet_and_isformula_of_no_reference.rs`.
- A typed formula that gives one value through `INDIRECT`, `INDEX`, `CELL` or `INFO` is
  stored, and saved to xlsx, as a plain formula, as Excel saves it, instead of a one-cell
  dynamic array (`cm="1"`, `t="array"`). `INDIRECT` of a bare A1 address such as `"B2"`
  gets the new `StaticResult::SingleCell`: it never spills, but a scalar argument still
  takes it through an implicit intersection, so the xlsx import adds the same `@` as
  before. `INDEX` is `Scalar` when no index can pick a whole row or column of more than
  one cell (a number from 1, `MATCH` or `XMATCH`, or a side of one cell), `CELL` always,
  and `INFO` for a literal other than IronCalc's `"TIMEZONES"`; the import no longer adds
  `@` to those. `StaticResult::may_spill` makes the choice in `store_formula`,
  `store_formula_known` and `fill_formula` (`src/expressions/parser/static_analysis.rs`,
  `src/model.rs`, `src/user_model/fill_formula.rs`). Applies on top of the XLOOKUP patch,
  whose span helpers it uses, and the `fill_formula` patch; its tests use
  `Cell::dynamic_range` from the `CellStore` patch. Tests: `src/test/test_typed_formula_kind.rs`,
  `one_cell_reference_and_information_functions` in
  `src/expressions/parser/tests/test_add_implicit_intersection.rs`, `cell_is_a_plain_formula`
  in `src/test/test_cell.rs`, and in `ironcalc`
  `typed_formulas_that_give_one_value_are_written_as_plain_formulas` in
  `src/export/test/test_export.rs`. `imported_intersection_over_a_value_is_that_value` now
  reads its row from a cell, since the import no longer adds `@` over `INDEX(A1:A5,2)`.
- Implicit intersection (`@`, which an xlsx import adds to `INDIRECT` and other scalar
  arguments) over a reference on another sheet takes the cell of that sheet at the
  formula's row or column, as Excel does, instead of `#VALUE!`; a single cell is that
  cell, and a range spanning several sheets is still `#VALUE!`
  (`src/implicit_intersection.rs`). Stands on its own. Tests: `cell_on_another_sheet`,
  `range_on_another_sheet` and `range_on_the_same_sheet` in
  `src/test/test_implicit_intersection.rs`.
- `parse_formatted_number` keeps the minus of a `-<currency>` input with an exponent:
  `-$1E3` entered 1000 instead of -1000. The `$-1E3` and `-1E3$` combinations already
  kept theirs, and parenthesised inputs stay rejected (`src/formatter/format.rs`).
  Stands on its own. Tests: `negative_currency_exponents_keep_their_sign` in
  `src/formatter/test/test_parse_formatted_number.rs`, `test_negative_currency_exponent`
  in `src/test/test_set_user_input.rs`.
- A row entry records whether it holds a height of its own (`Row::has_height`). Hiding a
  row that had no entry makes one without a height, and showing it again (Unhide or a
  filter, with undo and redo through `FlipRowsHidden`'s `dropped`) takes back an entry
  that holds nothing, so a save no longer writes `ht="16"` for every row a filter touched.
  The import reads a `hidden="1"` row without `ht` as having no height, and the export
  writes no `ht` for such an entry (`src/types.rs`, `src/line_entries.rs`,
  `src/auto_filter.rs`, `src/worksheet.rs`, `src/user_model/`, `ironcalc/src/import/worksheets.rs`,
  `ironcalc/src/export/worksheets.rs`).
  Tests: `showing_rows_takes_back_the_entries_hiding_gave_and_undo_and_redo_give_them_again`
  and `a_row_the_file_hides_without_a_height_has_no_entry_once_shown_and_one_with_a_height_keeps_it`
  in `src/test/user_model/test_line_entries.rs`.
- `Model::set_parser_tables` and `UserModel::set_parser_tables` replace the table map the
  formula parser resolves structured references against without changing `workbook.tables`,
  and `internal_formula_to_display` reads `self.parser.tables()` so localized display
  formulas use the same table definitions (`Parser::tables` and `Parser::set_tables` in
  `src/expressions/parser/mod.rs`, `src/model.rs`, `src/user_model/common.rs`).
  `Model::parser_tables` reads that map. When the map changes, the shared formulas that may
  read a table defined anew are parsed again, as formulas store a structured reference as
  its text: those naming it, those that did not parse, and those reading `#REF!` when a
  table's sheet is gone (`may_read_tables` in `structured_reference.rs`). The model returns
  them and `UserModel` evaluates only their cells and what depends on them, unless the
  whole workbook is pending anyway (`Model::cells_with_formulas`,
  `PendingRecalculation::add_cells`). Deleting a sheet records a `Diff::RestoreFormulas`
  step for the formulas naming its tables, which read `#REF!` and which a later row or
  column edit writes so.
  `set_parser_tables_keeping_dropped_reads` first points each cell whose formula names a
  table the new map lacks at that formula written with the ranges it reads, leaving the
  shared formula itself for the cells the undo history holds. Needs the structured
  reference patch above. Tests: `test_set_parser_tables_updates_structured_references_and_display`,
  `test_set_parser_tables_moves_stored_structured_references`,
  `test_set_parser_tables_parses_again_only_formulas_naming_changed_tables`,
  `test_defined_names_hold_no_table_to_drop`,
  `test_rename_sheet_keeps_the_parser_tables`,
  `test_dropped_parser_tables_leave_their_ranges_in_formulas` and
  `test_undo_restores_structured_formulas_while_the_table_is_away` in `src/model.rs`.
- `UserModel::carry_tables` (and `Model::carry_tables`) hands the next row or column insert
  or delete the tables it carries along, each with the range it covers after the edit
  (`TableMoves` in `structured_reference.rs`). The edit takes them first thing: `displace`
  keeps the structured references to those tables as written, as Excel does when a table
  grows or moves, and the parser then reads the tables at their new ranges, parsing again
  only the formulas naming them (`edit_lines` and `move_parser_tables` in
  `src/line_edit.rs`, `CellMove` in `displace.rs`). The edit's `Diff::RestoreFormulas`
  keeps the moves, and redo hands them to the edit again, so redo writes what the edit
  wrote. Without moves an edit writes the moved range, as before. Needs the parser tables
  patch above. Tests: `test_row_edit_carrying_a_table_keeps_its_structured_references` and
  `test_row_edit_carrying_no_table_writes_the_moved_range` in `src/model.rs`.
- `TableMoves::set_columns` hands an edit the columns a carried table is left with, so a
  column deleted inside it keeps the references to the others and turns those naming it
  into `#REF!`, in formulas (`displace.rs`) and in defined names (`src/line_edit/names.rs`)
  (#785). `LostColumns` (`src/line_edit/lost_columns.rs`) takes the lost columns out of a
  formula kept as text; it is public for the formulas of a table part. The parser reads the
  table with those columns (`columns_named` in `structured_reference.rs`). Redo hands the
  moves over also when no cell names a table. Needs the patch above and the `#REF!` one for
  the ends of a span. Tests: `deleting_a_column_of_a_carried_table_keeps_references_to_the_others`
  and `a_reference_to_missing_totals_is_lost_with_the_column_it_names` in
  `src/test/test_structured_references.rs`, and Zenkai's
  `crates/engine/src/deleted_table_columns_tests.rs`.
- `LostColumns::insert_table` takes a whole table out of a formula kept as text, also where it is
  named without brackets, and a table of another workbook, as in `[1]!Sales[Price]`, is no longer
  taken for one of this one (`src/line_edit/lost_columns.rs`). Needs the patch above. Tests:
  `references_to_a_lost_table_become_errors` in that file and Zenkai's
  `crates/engine/tests/deleted_sheet_tables.rs`.
- `LostColumns::replaced` hands out the text of each such reference, to write something else than
  `#REF!` in its place and leave the rest of the formula as it is (`src/line_edit/lost_columns.rs`).
  Needs the patch above. Tests: `each_reference_to_a_lost_table_is_written_apart` in that file and
  Zenkai's `crates/engine/tests/dropped_table_columns.rs`.
- Deleting a sheet also turns its tables into `#REF!` in the defined names that read them, and undo
  gives the names back (`lose_sheet_in_names` in `src/sheet_references.rs`). Needs the patch above.
  Test: Zenkai's `names_lose_the_tables_of_a_deleted_sheet` in
  `crates/engine/tests/deleted_sheet_names.rs`.
- SUBTOTAL looks for the filters of tables in the tables of the parser instead
  of in `workbook.tables`, so it follows a table a row or column edit moved
  (`src/functions/subtotal.rs`). `UserModel::set_parser_tables` and its variant that keeps
  dropped reads evaluate the SUBTOTAL over a sheet whose filtered tables changed, as if rows
  had been hidden or shown on it (`sheets_filtered_otherwise` in `src/user_model/common.rs`)
  (#793). The tables are looked through once per range, not once per hidden row.
  Needs the parser tables patch above. Tests:
  `subtotal_follows_the_filtered_tables_of_the_parser` in
  `src/test/user_model/test_scattered_rows.rs`, and Zenkai's
  `crates/engine/src/subtotal_tables_tests.rs`.
- A copy keeps the conditional formats over the copied area (`Clipboard`'s
  `conditional_formats`), and `UserModel::paste_from_clipboard_with_conditional_formats`
  pastes those instead of reading the source again, so pasting the copy several times
  over its own source never copies a rule an earlier paste placed;
  `paste_from_clipboard` reads the source's rules before writing anything. A rule pasted
  onto the exact range where the same rule already is is not added again
  (`src/user_model/clipboard.rs`, `src/cut_paste.rs`). Stands on its own. Tests:
  `copy_keeps_the_part_of_each_rule_inside_the_copied_area`,
  `paste_takes_the_rules_the_copy_took` and `paste_onto_its_own_place_adds_no_rule` in
  `src/test/user_model/test_conditional_formatting.rs`.
- A formula keeps the parentheses it was written with, as Excel does: the parser reads
  `(expr)` as a `Node::ParenthesesKind` that stringifies, moves and exports as `(` and `)`
  around its child, so `=(A1*2)+1` no longer reads back as `=A1*2+1`. Evaluation, static
  analysis and every walker look through it; a check on a node's shape (a reference given
  to SUM, COUNT, ISREF or `get_reference`, nested SUBTOTALs, OFFSET and INDEX analysis, LET
  variables) uses `Node::without_parentheses`, so `=SUM((A1))` still reads A1 as a
  reference. Parentheses inside an array constant (`{(1),2}`) or around a LAMBDA parameter
  are now refused, as Excel does (`src/expressions/parser/`, `src/model.rs`, `src/cast.rs`,
  `src/functions/`,
  and the walkers in `src/dependency_index.rs`, `src/trace.rs`, `src/units.rs`,
  `src/unknown_functions.rs`, `src/user_model/fill_formula.rs`). Stands on its own. Tests:
  `src/test/test_parentheses.rs`,
  `parentheses_survive_the_import_and_export` in
  `src/expressions/parser/tests/test_implicit_intersection_export.rs`, and the stringify
  tests updated to the text as written.
- `Locale` and the structs it holds derive `Clone`, so a caller can build a locale that
  differs from a bundled one in a few names (`src/locale/mod.rs`). Stands on its own. Test:
  `src/test/test_locale_names.rs`.
- `Model::get_formatted_cell_value_with_locale` formats a cell as
  `get_formatted_cell_value` does with the names and symbols of a locale the caller gives,
  so a cell can be shown in another language without changing the model's locale, which
  formulas and parsing also read (`src/model.rs`). Stands on its own. Test:
  `a_cell_is_formatted_with_the_locale_given` in `src/test/test_locale_names.rs`.
- `Model::get_formatted_value_of_with_locale` is the same for a cell the caller already has.
  Zenkai: `the_list_shows_and_searches_the_month_names_the_cells_show` in
  `crates/engine/tests/auto_filter.rs`.
- ROUND, ROUNDUP, ROUNDDOWN and TRUNC round the 15 significant digits Excel shows of a number
  instead of its scaled binary value, so `ROUND(1.005,2)` is 1.01, and any count of digits works
  (`src/functions/math_and_trigonometry/decimal_rounding.rs`). ROUNDUP adds its step in binary
  as Excel does, so `ROUNDUP(0.25,1)` is the f64 of 0.2+0.1. A result past the largest number is
  `#NUM!`. The digits come from the shortest decimal of the number, without allocating, and from
  the exact one only when that is a tie. Stands on its own. Tests: in the module and
  `src/test/test_rounding_excel.rs`, with values computed by Excel.
- ROWS and COLUMNS measure an array or a scalar as well as a reference, so `ROWS(UNIQUE(A1:A9))`
  is a count instead of `#VALUE!`; a reference is still measured without evaluating its cells
  (`src/functions/lookup_and_reference/mod.rs`). Stands on its own. Tests:
  `src/test/test_rows_columns.rs`, with values computed by Excel.
- DATEDIF with "md" counts the days left in the month before the end date when the start day has
  not come yet, as Excel does, so it can be zero or negative after a month too short for the
  start day (`src/functions/date_and_time.rs`). Needs `excel_days_in_month` from the early
  serials patch above. Test: `test_datedif_md_gives_the_values_excel_computes` in
  `src/test/test_datedif_leap_month_end.rs`.
- DATEDIF with "yd" adds the days from the start month to the month the whole months reach and the
  "md" days, which counts the start date's year instead of the end date's, as Excel does
  (`src/functions/date_and_time.rs`). A February of 2100 or another century year after the start
  year has 29 days there, as in Excel. Needs the "md" patch above. Tests:
  `test_datedif_yd_gives_the_values_excel_computes` in `src/test/test_datedif_leap_month_end.rs`
  and `crates/engine/tests/datedif_excel.rs`.
- INT rounds down the 15 significant digits Excel shows of a number, so `INT(2.3*100)` is 230 and
  not 229; a whole number is returned as it is (`src/functions/math_and_trigonometry/mathematical.rs`).
  Needs the ROUND patch above. Test: `int_gives_the_values_excel_computes` in
  `src/test/test_rounding_excel.rs`.
- A sheet name goes without quotes only when the lexer can read it that way, so `'R&D'!A1` and
  `'100%'!A1` keep theirs (`src/expressions/utils/mod.rs`). Stands on its own. Test:
  `test_quote_name` in the same file.
- Renaming or duplicating a sheet leaves alone the ranges of a sheet that is not there, instead of
  pointing them at the renamed one (`src/expressions/parser/stringify.rs`). Stands on its own.
  Test: `crates/engine/tests/missing_sheet_ranges.rs` in Zenkai.
- `#REF!` takes the cells written after it, as in `#REF!A1`, which Excel shows for a cell of a
  deleted sheet (`src/expressions/lexer/mod.rs`, `src/expressions/lexer/ranges.rs`). Stands on
  its own. Tests: `cells_of_a_lost_sheet_are_read_with_the_error` and
  `what_follows_an_error_and_is_no_cell_is_read_on_its_own` in
  `src/expressions/lexer/test/test_ranges.rs`.
- Deleting a sheet turns the references to it into `#REF!` in formulas, names and conditional
  formats, as Excel does, instead of leaving them to read any sheet that takes the name later
  (`src/sheet_references.rs`). The cells are pointed at new formulas and the old ones stay in
  the list, so undo only keeps which formula each run of cells had (`SheetLosses` in
  `Diff::DeleteSheet`, so the bitcode encoding of the history changes). Undoing the addition of
  a sheet removes it without touching what names it (`Model::remove_added_sheet`). Needs the
  names that follow line edits. Tests: `src/test/user_model/test_sheet_references.rs`,
  `references_to_a_deleted_sheet_become_errors` in `src/line_edit/name_text.rs` and
  `any_text_takes_line_edits_renames_and_deletions` in `src/line_edit/names.rs`.
- Renaming a sheet changes only the cells and names that read it, in the same way, and undo
  gives those back (`SheetLosses` in `Diff::RenameSheet`). Undo used to rename back, which took
  along the formulas that already named a missing sheet by the new name. Needs the patch above.
  Tests: `a_rename_takes_no_formula_of_a_missing_sheet_along_when_undone` and
  `a_history_read_from_bytes_gives_the_references_back` in
  `src/test/user_model/test_sheet_references.rs`.
- Renaming a sheet gives the conditional formats that read it the new name, as Excel does, and undo
  gives back the text they had (`src/sheet_references.rs`, `src/new_empty.rs`). They kept the old
  name, on screen and in the file. Needs the patch above. Test:
  `rules_follow_a_renamed_sheet_and_come_back` in `src/test/user_model/test_sheet_references.rs`.
- `with_sheet_renamed` and `with_sheet_lost` are public, so a program that keeps formulas the model
  does not hold, as Zenkai keeps data validations, rewrites them in the same way
  (`src/line_edit.rs`, `src/lib.rs`). Needs the two sheet patches above. Test:
  `crates/engine/src/data_validations.rs` in Zenkai.
- `with_sheets_renamed` renames several sheets in a formula at once, so two can swap their names, and
  tells a formula that cannot be read from one that does not change (`src/line_edit/name_text.rs`).
  Needs the patch above. Test: `two_sheets_swap_their_names_at_once` in the same file.
- A sheet name without quotes in the text of a defined name takes the symbols beside it, as
  `Sales📈!$A$1`, which Excel quotes and other writers do not. Read as another sheet and cells before,
  it was renamed or moved by the edits of the wrong sheet. A name beside an invisible character is not
  read (`src/line_edit/name_text.rs`). Needs the patch that moves the names a row or column edit
  touches. Tests: `a_name_without_quotes_takes_the_symbols_beside_it`,
  `a_name_without_a_clear_edge_is_not_read` and, in `names.rs`,
  `the_symbols_beside_a_sheet_name_belong_to_it`.
- An error in the text of a defined name is read whole, as `#REF!` was, so `#VALUE!` is not taken for a
  reference to a sheet called Value (`src/line_edit/name_text.rs`, `src/language/mod.rs`). Needs the
  patch that moves the names a row or column edit touches. Test: `no_error_is_read_as_a_sheet` in the
  first file.
- A formula of a cell that does not parse follows a renamed sheet in its text, as a defined name does,
  and comes back with the undo (`src/sheet_references.rs`). Needs the patch that gives a rename back.
  Test: `a_formula_that_does_not_parse_follows_a_renamed_sheet` in
  `src/test/user_model/test_sheet_references.rs`.
- A formula of a cell that does not parse gets `#REF!` for a deleted sheet in its text, as a defined
  name does, and comes back with the undo (`src/sheet_references.rs`). Needs the patch that turns the
  references to a deleted sheet into `#REF!`. Test:
  `a_formula_that_does_not_parse_loses_a_deleted_sheet` in
  `src/test/user_model/test_sheet_references.rs`.
- The tables of a deleted sheet are left without a sheet until the deletion is undone, so a sheet that
  takes the name later, and is renamed or undone, no longer takes them along (`tables` in
  `SheetLosses`, so the bitcode encoding of the history changes). Needs the patch that turns the
  references to a deleted sheet into `#REF!`. Test:
  `the_tables_of_a_deleted_sheet_do_not_follow_another_that_takes_its_name` in
  `src/test/user_model/test_sheet_references.rs`.
- MROUND rounds up a quotient less than 5E-15 below a tie, as the values Excel computes show, so
  `MROUND(0.285,0.01)` is 0.29 while `MROUND(1.005,0.01)` stays 1
  (`src/functions/math_and_trigonometry/mathematical.rs`). Stands on its own. Test:
  `mround_gives_the_values_excel_computes` in `src/test/test_rounding_excel.rs`.
- FIXED and DOLLAR round the 15 significant digits Excel shows of a number, so `FIXED(1.005,2)` is
  1.01, and pad them with zeros at any size instead of printing the binary value (`FIXED(1E+23,0)`).
  FIXED shows no minus sign for a number that rounds to zero, and a text past 255 characters is
  `#VALUE!` (`src/functions/text/string_format.rs`). Needs the ROUND patch above. Tests:
  `test_fixed_*` and `test_fixed_and_dollar_*` in `src/test/text_functions/mod.rs`.
- Two numbers are equal when their 15 significant digits are, as Excel compares them, at any size:
  `1E-20=0` is FALSE and `0.1+0.2=0.3` is TRUE. Upstream took any two numbers closer than
  `f64::EPSILON` as equal and ordered the numbers of criteria by their exact value. The comparison
  operators, SWITCH, SORT, number criteria and database criteria share the rule (`same_number` in
  `src/functions/util.rs`, `src/functions/database.rs`), and only numbers close enough to be equal
  are rounded. The keys of the criteria index follow it, so numbers below 2 are indexed too; that part
  needs the criteria index patch above. Lookups do not follow it: they compare the exact number. Tests: `src/test/test_small_numbers.rs`,
  `src/test/test_criteria_index.rs`, `src/test/test_criteria_totals.rs`, `src/functions/util.rs`.
- A date or time is rounded to its nearest whole second, or to the last fraction its format
  shows, before it is split into parts, and HOUR, MINUTE and SECOND round the same way, so
  `44730.9923611111` is 23:49 and never 23:48 or `:60`. A time that rounds to midnight belongs
  to the next day in every date format and in DAY, MONTH, YEAR and WEEKDAY, and one that rounds
  past 31 December 9999 is an error, except in the elapsed minutes and seconds (`[m]`, `[s]`;
  Excel was measured for `[m]`). WEEKNUM, ISOWEEKNUM, EDATE, EOMONTH, NETWORKDAYS, WORKDAY,
  DATEDIF and DAYS cut the time, as Excel does (`split_serial` in `src/formatter/dates.rs`,
  `src/formatter/format.rs`, `src/functions/date_and_time.rs`). Needs the fractions of a second
  and the 1904 date system patches above. Tests: `src/formatter/test/test_time.rs` and
  `src/test/test_fn_time.rs`, with values computed by Excel.
- A minus sign before a range or a `%` after it applies to each of its cells, as the binary
  operators already do, instead of giving `#N/IMPL!` (`UnaryKind` in `src/model.rs`). Stands on its
  own. Test: `signs_apply_to_every_cell_of_a_range` in `src/test/test_rows_columns.rs`.
- `:` takes the reference INDEX or a name gives without reading its cell, and gives the smallest
  range that holds both sides in any order, so `SUM(C1:INDEX(C:C,4))` works; ROWS and COLUMNS measure
  INDEX and a name the same way (`src/reference_operand.rs`, called from `src/model.rs` and
  `src/functions`). Needs the ROWS patch above. Tests: `src/test/test_rows_columns.rs` and
  `crates/engine/tests/range_arguments_excel.rs`.
- A range that starts with any cell can end in a function, a name or a cell with its sheet, such as
  `Sheet1!B1:INDEX(Sheet1!B:B,3)` or `A$1:INDEX(A:A,5)`. The lexer gives the cell and leaves the `:` to
  the parser, in A1 and in R1C1; before, only a cell without sheet or `$` did, and the rest was a parse
  error (`consume_last_cell` in `src/expressions/lexer/ranges.rs`). A right side of the sheet of the
  formula after a left side with its sheet is written in parentheses, `Sheet2!A1:(B2)`, so it is not
  read back as a cell of Sheet2 (`src/expressions/parser/stringify.rs`). Needs the `:` patch above.
  Tests: `test_ranges.rs` in `src/expressions/lexer/test` and `src/expressions/parser/tests`,
  `src/test/test_rows_columns.rs` and `crates/engine/tests/ranges_to_functions.rs`.
- A range between two references, each written there or in INDEX, such as `A$1:INDEX(A:A,ROW())`, is
  followed as the smallest range that holds both, since what INDEX gives lies inside its first
  argument. It was evaluated after every edit. OFFSET, INDIRECT, a name or a computed argument at an end, two sheets, LET,
  LAMBDA, SUMIF and AVERAGEIF with a range to add, and a name that holds such a range inside COUNTIF
  and the like are still evaluated after every edit (`visit_range_between` in
  `src/dependency_index.rs`). Needs the incremental recalculation patches. Tests:
  `src/test/test_bounded_ranges.rs` and `crates/engine/tests/bounded_ranges_recalc.rs`.
- Every minus of a formula is kept, so `--x` turns text and booleans into numbers and is written
  back; the parser dropped them in pairs, and `SUMPRODUCT(--(A1:A3>0))` gave 0
  (`src/expressions/parser/mod.rs`). Past 64 nested signs a run is read as the one or two that give
  the same value, so a hostile formula cannot nest thousands deep. A sign or a `%` after `^` is
  written without the parentheses it did not have (`src/expressions/parser/stringify.rs`). Over
  ranges it needs the minus patch above. Tests: `src/expressions/parser/tests/test_double_minus.rs`
  and `crates/engine/tests/double_minus.rs`.
- Arithmetic reads the text of an array element by the same rules as the text of a cell, so `"5%"`,
  `"1,000"`, dates and spaces around a number work in both, and `inf` and `nan` are never numbers
  (`src/arithmetic.rs`, `src/cast.rs`). Stands on its own. Test:
  `a_text_gives_the_same_number_alone_and_inside_an_array` in `crates/engine/tests/double_minus.rs`.
- COUNT counts the numbers of an array argument, constant or computed, instead of ignoring the array,
  so `COUNT(A1:A3*1)` no longer gives 0. Booleans, text and errors inside an array do not count
  (`src/functions/statistical/count_and_average.rs`). Stands on its own. Test:
  `test_fn_count_only_counts_the_numbers_of_an_array` in `src/test/test_fn_count.rs`.
- Functions of one value take a range or an array one element at a time, with the shapes broadcast as
  the operators do and `#N/A` where they do not fit: the IS functions, ISODD, ISEVEN, ERROR.TYPE, NOT,
  FIND, SEARCH, LEN, TRIM, UNICODE, VALUE, EXACT, SUBSTITUTE and the B forms. They answered for the
  whole range as if it were one value, or gave `#N/IMPL!`. One shared walk, `Model::lift` in
  `src/functions/lift.rs`, holds the byte and size limits. TYPE of an array is 64. N and T read the
  first cell of a range and every element of an array, as in Excel. SUBSTITUTE with two arguments is
  an error instead of a panic. Needs the text length patch and the array byte budget above. Tests:
  `src/test/test_one_value_functions_over_arrays.rs` and `crates/engine/tests/array_arguments.rs`.
- N, T, ISODD and ISEVEN take a range alone without an `@`, but one cell of a range they compute on,
  so `N(A1:A3*1)` is `N(@A1:A3*1)` in a plain formula (`Signature::WholeRange` in
  `src/expressions/parser/static_analysis.rs`). Needs the array argument patches. Test: `src/expressions/parser/tests/test_add_implicit_intersection.rs`.
- A range with only one end anchored, such as `$A$1:$A3`, never counts as one cell, so a function over
  it is stored as a formula that may spill (`src/expressions/parser/static_analysis.rs`). Stands on
  its own. Test: `a_range_with_one_moving_end_spills` in `src/test/test_typed_formula_kind.rs`.
- COUNTIF, COUNTIFS, SUMIFS, AVERAGEIF, AVERAGEIFS, MAXIFS and MINIFS give one answer per criterion of a
  range or an array, as SUMIF did, with several criteria broadcast against each other; they gave 0
  for the whole array (`src/functions/statistical/criteria_arrays.rs` and `if_ifs.rs`). The areas are
  found once per call and a repeated criterion is answered once, so `COUNTIF(A:A,A:A)` does not read
  the column a million times. A plain formula of a file still intersects a range criterion, now also
  in SUMIF and COUNTIFS, and a name of an anchored range too
  (`src/expressions/parser/static_analysis.rs`). Needs the array argument patch above. Tests:
  `src/test/test_criteria_arrays.rs` and `crates/engine/tests/array_arguments.rs`.
- What a name points at, one cell, a range or a constant, counts wherever the name is, so `ABS(rate)`
  and `COUNTIFS(A:A,">="&rate)` are plain formulas, as in Excel, and do not drop the kept criteria
  values as a formula that may spill does (`shape_of_name` in
  `src/expressions/parser/static_analysis.rs`). Stands on its own. Tests:
  `a_formula_over_a_name_of_one_cell_is_plain` in `src/test/test_typed_formula_kind.rs` and
  `names_of_ranges` in `src/expressions/parser/tests/test_add_implicit_intersection.rs`.
- A criterion that comes from INDEX, OFFSET or INDIRECT is taken for one value until it gives a range,
  so a column of them keeps its totals (`StaticResult::OneCellOrMore` in
  `src/expressions/parser/static_analysis.rs` and `single_criterion` in
  `src/functions/statistical/criteria_arrays.rs`). Needs the patch for late spills. Tests:
  `src/test/test_typed_formula_kind.rs` and
  `a_column_of_criteria_from_names_and_references_keeps_its_totals` in
  `src/test/test_criteria_totals.rs`.
- The cells a formula reads through a name count when the spills are put in order, as the ones it
  names itself do (`record_support` in `src/model.rs`). Stands on its own. Test:
  `a_spill_into_an_area_being_counted_is_seen_by_every_criterion` in
  `src/test/test_criteria_arrays.rs`.
- A plain cell whose formula gives an array holds its first element, as in Excel, instead of `#VALUE!`
  and a debug assertion (`src/model.rs`). Stands on its own. Test:
  `a_plain_formula_of_a_file_shows_the_first_element_of_an_array` in
  `crates/engine/tests/array_arguments.rs`.
- A sign over a range, and IFS and SWITCH with a range to give, are analysed as arrays, so a typed
  function of them spills (`src/expressions/parser/static_analysis.rs`). Stands on its own. Tests:
  `src/test/test_typed_formula_kind.rs` and `src/test/test_one_value_functions_over_arrays.rs`.
- A plus before a range is kept as `OpUnary::Plus` and makes an array of it, as in Excel, where
  `ISODD(A1:A3)` is `#VALUE!` and `ISODD(+A1:A3)` answers for every cell; before a single value it is
  still dropped (`src/expressions/parser/mod.rs`, `src/model.rs` and `src/functions/information`).
  Needs the array argument patch above. Tests: `a_plus_over_a_range_is_written_back` in
  `src/expressions/parser/tests/test_double_minus.rs` and
  `src/test/test_one_value_functions_over_arrays.rs`.
- MATCH, XMATCH, XLOOKUP, VLOOKUP, HLOOKUP and LOOKUP give one answer per value to look for of a range or
  an array, and per match type, mode or index; with several values VLOOKUP and HLOOKUP read only the
  first index and XLOOKUP gives only the first cell of each row, as in Excel. XLOOKUP searches
  computed arrays. The searched values are read once per call and a single value keeps its index
  (`src/functions/lookup_and_reference` and `src/functions/xlookup.rs`). Needs the criteria patch
  above. Test: `src/test/test_lookup_arrays.rs`.
- PRODUCT, NPV, CONCAT, TEXTJOIN and AVERAGEA read arrays, LARGE and SMALL an array of positions, SWITCH
  and IFS one element at a time, SUBTOTAL an array of functions and ISFORMULA every cell of a range;
  SUBTOTAL 2 and 102 and COUNTBLANK refuse a computed array. The averages and MAXA and MINA skip the
  booleans inside an array, AVERAGEA with them (`src/functions/statistical`, `src/functions/logical`
  and `src/functions/subtotal.rs`). Needs the array argument patch above. Tests:
  `src/test/test_aggregates_over_arrays.rs` and `src/test/test_choices_over_arrays.rs`.
- COUNTIFS, SUMIFS, AVERAGEIFS, MAXIFS and MINIFS are `#VALUE!` over ranges of different sizes, and a
  criterion whose shape does not fit matches nothing (`src/functions/statistical/if_ifs.rs`). Needs
  the criteria patch above. Test: `src/test/test_criteria_arrays.rs`.
- An implicit intersection over an array takes its top left value, as Excel does, instead of giving
  the whole array, which a plain cell shows as `#VALUE!` (`src/model.rs`). Stands on its own. Test:
  `an_array_gives_its_top_left_value` in `src/test/test_implicit_intersection.rs`.
- The xlsx import adds no `@` inside an argument Excel evaluates as an array in a plain formula too,
  at any depth, so `SUMPRODUCT(ABS(A1:A3))` reads the three cells, and the export keeps an `@` typed
  there (`is_array_argument` in `src/expressions/parser/static_analysis.rs`). Needs the patch above
  for `INDEX(ABS(A1:A3),0)` in a plain cell. Tests: `array_arguments_are_never_intersected`,
  `arguments_beside_an_array_argument_are_intersected`,
  `an_explicit_intersection_in_an_array_argument_is_kept` and
  `functions_nested_in_an_array_argument_stay_whole` in
  `src/expressions/parser/tests/test_implicit_intersection_export.rs`.
- The xlsx import and export follow how Excel 2021 reads each argument of a plain formula (`Context`,
  `is_reference_argument` and `spans_of` in `src/expressions/parser/static_analysis.rs`): one cell of
  each operand in `SUM(A1:A3*B1:B3)` and `ABS(A1:A3*2)`; one cell to decide in IF, IFS, SWITCH,
  CHOOSE, IFERROR and IFNA even inside SUMPRODUCT, and the whole range they give; one lookup value in
  VLOOKUP, one position in INDEX and one criterion in SUMIF; one cell in
  `SUMPRODUCT(MIN(ABS(A1:A3)))` though `SUMPRODUCT(MAX((A1:A3>0)*B1:B3))` reads all; every holiday of WORKDAY. Extends the patch above.
  A name of a range is read as the range, anchored or not, and `A1#` as one too, so the parser reads
  back `@A1#` (`src/expressions/parser/mod.rs`). N and T take a range without an `@` and read its
  first cell (`src/functions/information/mod.rs`).
  Tests, with the answers of Excel: those that use `check_shown_by_excel` in
  `src/expressions/parser/tests/test_implicit_intersection_export.rs`.
- CELL takes its second argument as a reference, so `CELL("address",C1:C3)` is read back without an
  `@` (`args_signature_cell` in `src/expressions/parser/static_analysis.rs`). Stands on its own.
  Test: `cell_takes_a_reference` in
  `src/expressions/parser/tests/test_implicit_intersection_export.rs`.
- A typed formula that the xlsx import would change by adding an `@` is stored and saved as a
  dynamic array, as Excel saves `SUM(ABS(A1:A3))`; any other that gives one value stays plain
  (`is_dynamic_when_typed` in `src/expressions/parser/static_analysis.rs`). Needs the patches above
  on the arguments of plain formulas. Tests: `src/test/test_typed_formula_kind.rs`.
- A dynamic formula that gives one value costs what a plain one does: it is evaluated with the plain
  formulas, recalculated incrementally, filled by sharing and keeps the lookup indexes
  (`Model::may_spill` in `src/model.rs`, `src/incremental.rs`, `src/user_model/fill_formula.rs`). One
  that spills unannounced makes the evaluation run again with its spill first (`late_spills`).
  Needs the patches above on incremental recalculation, lookup indexes and filling by sharing.
  Tests: `src/test/test_incremental.rs`, `src/test/test_typed_formula_kind.rs` and
  `src/test/user_model/test_fill_formula.rs`.
- A `#SPILL!` that such a formula read from another cell no longer puts it before the plain ones
  (`Model::is_evaluated_first` in `src/model.rs`), which gave a circle another error until the next
  full evaluation. Needs the patch above. Tests: `src/test/test_incremental_cycles.rs`.
- ROW and COLUMN give one number per row or column of a range, so `SUM(LARGE(A1:A9,ROW(1:3)))` adds
  three values; they gave only the first. A plain formula takes the first one unless an array
  argument reads it, as `SUMPRODUCT(LARGE(A1:A9,ROW(1:3)))` does, and `@ROW(A:A)` never builds the
  array (`src/functions/lookup_and_reference/mod.rs`, `src/model.rs` and
  `src/expressions/parser/static_analysis.rs`). Needs the array argument patches above. Tests:
  `src/test/test_aggregates_over_arrays.rs` and
  `src/expressions/parser/tests/test_implicit_intersection_export.rs`.
- SUM, AVERAGE, MIN, MAX, COUNT and COUNTA share what they read of a range of 1,024 cells or more
  during one evaluation, and a range that starts at the same cell and goes further down continues
  from the last row read, so a running sum reads each row once (`src/range_totals.rs`, the hooks in
  `src/model.rs`, `src/incremental.rs` and `src/new_empty.rs`). The numbers are added in the same
  order, so the results keep their bits. A total is kept only when its cells were all finite and no
  circular reference was met, and a spill drops them all. The conditional formatting rules share
  theirs too (`src/cf_runs.rs`). Whole rows, SUBTOTAL and the other aggregates still read every
  cell. Needs the incremental recalculation and the conditional formatting runs above for their
  hooks, and the order of spills (`src/spill_reads.rs`), which records the whole range of each reader.
  Tests: `src/range_totals.rs`, `src/test/test_range_totals.rs`.
- Functions over whole columns take the last used row from the rows of the sheet, once per
  evaluation, instead of walking every cell (`Model::last_used_row` in `src/range_totals.rs`).
  Needs the patch above.
- A spill drops only the lookup indexes and the kept criteria ranges, with their indexes and totals,
  that hold a cell it writes or clears besides its anchor, instead of all of them, and an array of one
  cell drops none (`src/spill_writes.rs`, `src/lookup_indexes.rs`, `src/criteria_ranges.rs`,
  `src/criteria_totals.rs`, the hooks in `src/model.rs`). Past 4,096 lookup indexes, or totals when
  it drops a range, it drops them all, which bounds the work of each spill. What a call still holds
  of a dropped range makes no index and no total. The totals of SUM and the functions like it are
  still all dropped, and no total passes to the next evaluation after a spill. Needs the lookup index, criteria ranges, criteria totals,
  criteria index and range totals patches above. Tests: `src/test/test_indexes_over_spills.rs` (every
  answer against a model that keeps nothing, and how many indexes are built), `src/spill_writes.rs`,
  `src/lookup_indexes.rs` and `src/criteria_ranges.rs`.
- RANK, RANK.EQ, RANK.AVG, LARGE, SMALL, PERCENTILE, QUARTILE and PERCENTRANK (each with its .INC and
  .EXC), and MEDIAN of one argument, share the numbers of a range of 64 cells or more in order during
  one evaluation, or one run of the conditional formatting rules (`src/ordered_ranges.rs`, the hooks
  in `src/model.rs`, `src/incremental.rs`, `src/cf_runs.rs`, `src/new_empty.rs` and
  `src/spill_writes.rs`). The first formula over a range reads it as before and the second keeps it,
  within 64 MB, or keeps where its first error is. It is kept only when every number was finite, no
  circular reference was met and no spill wrote while it was read. The numbers still count for the
  bytes that a formula holds, and a name evaluated again still reads each cell, so the limits refuse
  the same formulas. Needs the patches above on the numbers of a range, the bytes of a formula, the
  work of names, the range totals, for the places of its hooks, and what a spill drops. Tests:
  `src/ordered_ranges.rs` and `src/test/test_ordered_ranges.rs` (against a model that keeps nothing,
  and how many times a range is ordered).
- The functions that take one value answer once per element of a range or an array, so
  `SUMPRODUCT((MOD(ROW(A1:A9),2)=0)*B1:B9)` adds instead of giving `#N/IMPL!`. One table says which
  arguments of which functions (`src/functions/one_value.rs`), used by `Model::evaluate_function`
  and by `src/expressions/parser/static_analysis.rs`. The functions of the old Analysis ToolPak
  refuse a range, as in Excel, and take no `@` before one in a plain formula. INDEX gives one value
  per position, the first cell of a whole row or column. OFFSET and INDIRECT with several positions
  give one area each inside SUBTOTAL, N, T, COUNTBLANK and the criteria functions, and the first
  cell of each inside SUM, MAX, STDEV, NPV and the totals like them, also through IF, CHOOSE or
  IFERROR; COUNT counts none of those cells, COUNTA all, SUMPRODUCT adds none and AND gives `#N/A`.
  Anywhere else they give `#VALUE!`. A plain formula cuts an array constant that is a position of
  INDEX, or of an OFFSET in a total. A single value costs one look at the arguments
  and at the calls inside them, three deep; a name, INDEX or XLOOKUP there is evaluated to tell.
  `MAX_CELLS_READ` and `MAX_TEXT_WALKED` limit what is read again for every element, the ranges and
  arrays that are the same for all included; a range counts for its part inside the used area of
  the sheet, which `Model::used_end` (`src/range_cells.rs`) finds and SUBTOTAL reads no more than,
  and the range SUMIF or AVERAGEIF adds in the shape of the criteria range (`cells_added`).
  Needs the
  patches above on functions over arrays, criteria and ROW. Tests:
  `src/test/test_arrays_in_one_value_arguments.rs`.
- NPV leaves out the text or boolean of a cell that INDEX, XLOOKUP, a choice such as IF or CHOOSE or a
  name of one cell gives, as that of a cell named by its address; one of its own still counts
  (`evaluate_argument` in `src/reference_operand.rs`; the choices and XLOOKUP take how to read what
  they give, in `src/functions/logical`, `src/functions/lookup_and_reference/mod.rs` and
  `src/functions/xlookup.rs`). Tests: `src/test/test_aggregates_over_arrays.rs`.
- AVERAGE, AND, OR and XOR leave out the text of a cell that a name of one cell, a variable of LET, INDEX,
  XLOOKUP or a choice such as IF or CHOOSE gives, as Excel does, and AVERAGE its boolean too
  (`evaluate_to_noted_cell` in `src/functions/logical/let.rs`). Needs the patch that notes the cell of
  a variable. Test: `src/test/test_text_of_a_given_cell.rs`.
- A plain formula typed while a name pointed at one cell takes the cell of its row or column once the
  name points at a range, as Excel does, and stays plain and written without an `@`; it gave an array
  its cell could not hold. Filling it keeps it plain (`src/name_cuts.rs`, `cut_range_names` in
  `src/expressions/parser/static_analysis.rs`, `src/user_model/fill_formula.rs`). Needs the array
  formula patches above. Test: `src/test/test_names_redefined.rs`.
- In a plain formula the values and the result of LET keep a range whole, and what computes on it, or
  on a variable that may hold one, takes the cell of the row through an `@`, as Excel reads it; upstream
  took the first cell (`intersect_let` and `may_give_several` in
  `src/expressions/parser/static_analysis.rs`). Needs the array argument patches. Tests:
  `a_let_keeps_a_range_whole_and_takes_one_cell_of_it_to_compute` in
  `src/expressions/parser/tests/test_implicit_intersection_export.rs`.
- COUNTIF, SUMIF and the functions like them take a reference to one cell, or one that INDEX, a
  choice such as IF, XLOOKUP, a name or a variable gives, as a range of one cell instead of refusing
  its value (`criteria_area` in `src/functions/statistical/if_ifs.rs`, through `evaluate_argument`
  in `src/reference_operand.rs`; LET and LAMBDA remember the cell in `variable_cells`, also the one
  that IF, IFS, SWITCH, INDEX or XLOOKUP picks: `evaluate_noting_cell`). SUMIF and
  AVERAGEIF add as many cells as the criteria range has, whatever the size of the range to add, and
  keep that total. `src/dependency_index.rs` knows those cells, also where a variable of LET or
  LAMBDA is written as a range, and takes the formula as volatile where only the evaluation tells
  them. The dependencies need the incremental recalculation patch above. Tests:
  `src/test/test_criteria_over_one_cell.rs`.
- A LET or a LAMBDA called where it is written that gives one value whatever its variables hold, a
  total for example, is recalculated alone after an edit, instead of the whole workbook as for a
  formula that may spill (`gives_one_value` in `src/expressions/parser/static_analysis.rs`, used by
  `Model::may_spill`); it is still saved as a dynamic array. Needs the incremental recalculation
  patch above. Tests: `src/test/test_criteria_over_one_cell.rs`.
- A formula a cut moves is printed by `stringify`, not by a second printer that wrote `{1,2}` as
  `{{1;2}}`, `2*50%` as `2*(50%)`, commas between arguments in every locale, booleans in English and
  optional LAMBDA parameters without their brackets. `moved_node` changes the references in the
  parsed formula and says whether it changed any
  (`src/expressions/parser/move_formula.rs`, `stringify.rs`). Needs the structured references and
  the row and column edits above, for `change_leaves` and `any_node`. Tests:
  `src/expressions/parser/tests/test_moved_formula_text.rs`.
- A cut points the formulas that read the cells it moves at their new place without typing them
  again: `Model::move_formulas_reading_cut` changes only the shared formula of their cells, which
  keep their value, style and kind, and `Diff::SetFormulas` undoes it. The other formulas and
  conditional format rules are left alone, and so are the cells just pasted, whose references had
  moved already (`src/cut_paste.rs`, `src/user_model/clipboard.rs`, `history.rs`, `undo_redo.rs`,
  `recalculation.rs`). Needs the patch above. Tests: `src/test/user_model/test_cut_formulas.rs`.
- A cut to another sheet is followed by the formulas and names that read its cells, and the formulas
  it moves keep reading the other cells of the sheet they left (`src/cut_paste.rs`,
  `src/user_model/clipboard.rs`, `src/expressions/parser/move_formula.rs`). Needs the two patches
  above. Tests: `a_cut_to_another_sheet_*` and
  `a_cut_to_the_same_cell_of_another_sheet_is_followed` in
  `src/test/user_model/test_cut_formulas.rs`.
- The cells a cut moves take their part of a conditional format with them, also to another sheet,
  and its formulas read what is as far from their new place, as in Excel. In one sheet it stays one
  rule. The part that stays, and the rules of the other sheets, follow the cells that their first
  cell reads. The rules of the target leave the cells where a rule lands (`src/cut_rules.rs`,
  `UserModel::cut_rules` in `src/user_model/clipboard.rs`). Needs the patches of the cut above and
  `rule_formulas` of the row and column edits. Tests: `src/test/user_model/test_cut_rules.rs`.
- A cut moves an array formula whole, with its kind and size, also onto itself, with the cells it
  reads and to another sheet. `UserModel::check_arrays_stay_whole` refuses a cut of part of one, and
  a paste over part of one, before anything is written. The arrays a cut moves are cleared first and
  the clearing of the pasted area is a step of its own, so redo works over a whole array too. A paste
  that fails later is undone (`src/user_model/clipboard.rs`, `src/model.rs`). Needs the cached arrays
  and the cut patches above. Tests: `src/test/user_model/test_cut_array_formulas.rs`.
- A spill cell that an undo puts back goes away unless its anchor is there and, once evaluated, spills
  into it. In an edit group that evaluates between edits, the value may come from a formula the same
  group wrote, and it stayed in a cell that had been empty. The value is still put back first, as it
  decides which of two spills that want a cell gets it (`UserModel::remove_spill_cells_without_anchor`
  in `src/user_model/undo_redo.rs`, called there and in `UserModel::evaluate`). Needs the patch that
  removes the cells a spill leaves. Tests: `a_paste_into_*`, `a_text_paste_into_*` and
  `a_blank_pasted_over_*` in `src/test/user_model/test_spill_leftover_cells.rs`.
- Undoing a format gives a cell that had no style of its own, and that holds a value by then, the style
  of its row or column instead of the default one, which hid it once the cell was empty again
  (`Diff::SetCellStyle` in `src/user_model/undo_redo.rs`, `restore_styles` in
  `src/user_model/fill_style.rs`). Stands on its own. Test:
  `undoing_a_format_under_a_new_spill_gives_the_column_format_back` in
  `src/test/user_model/test_fill_style.rs`.
- `Model::update_defined_name` checks a name only when it changes, so one a file brought, such as
  `Área`, can follow its cells (`src/model.rs`). Stands on its own. Test:
  `a_cut_is_followed_by_a_name_this_engine_would_not_accept` in the same file.
- What a cut makes of each reference is decided in one place, `after_cut`, as Excel 2021 does: one
  whose cells all move follows them, one whose cells are all overwritten becomes `#REF!`, a range the
  target covers past one edge loses those cells, and a range with a whole edge cut goes around
  what is left and where the edge landed, or keeps what is left when it went to another sheet
  (`src/expressions/parser/cut_range.rs`, `move_formula.rs`, `src/cut_paste.rs`). Names of one cell or
  range use it too. Structured references and conditional format formulas change only when all they
  read moves. Needs the cut patches above. Tests: `src/test/user_model/test_cut_over_cells.rs` and
  those in `cut_range.rs`, and Excel's answers to 59 cuts in
  `src/expressions/parser/tests/test_cut_range.rs`.
- An error in a formula, such as `#REF!`, is written in the language of the model, as the lexer reads
  it. In English the text did not parse again in a Spanish model, so a formula that held one broke
  when it was cut (`src/expressions/parser/stringify.rs`). Stands on its own. Test:
  `a_formula_that_is_cut_loses_a_cell_in_the_language_of_the_model` in
  `src/test/user_model/test_cut_over_cells.rs`.
- A defined name that holds a constant or a formula, such as `=0.21` or
  `=SUM(Sheet1!$A$1:$A$5)*2`, is evaluated in the cell that uses it instead of giving `#NAME?`
  (`src/name_formulas.rs`, `src/model.rs`, `src/new_empty.rs`). Its relative references read from
  that cell. A name that reads itself, directly or through others, gives `#NAME?` as in Excel, and
  so do chains of names that nest or multiply past a limit. While a cell uses a name, each name
  it reads is evaluated once, unless it calls RAND, gives a LAMBDA, was refused a LAMBDA call or its
  value does not fit in `MAX_KEPT_BYTES`.
  What is evaluated again is counted, in nodes, elements and cells read, and past `MAX_WORK` the
  use gives `#NAME?` (`src/name_use.rs`, which wraps `evaluate_node_in_context` and
  `evaluate_cell`). One that does not parse, or has a reference with no sheet, still gives
  `#NAME?` and keeps its text. The functions that take a reference find the one the name gives
  (`src/reference_operand.rs`, `src/functions/information/mod.rs`), a plain formula takes one cell
  of a name that may give several (`src/name_cuts.rs`, `src/expressions/parser/static_analysis.rs`),
  one that reaches an unknown function through a name keeps the value of the file
  (`src/unknown_functions.rs`), and a cut moves the references of the name (`src/cut_paste.rs`).
  A typed formula that computes on a name that may give several is stored as a dynamic array, as
  Excel does, also over one that gives one value, but an edit no longer evaluates everything for
  that one (`Model::may_spill`).
  Needs the cut, unknown function and name cut patches. Tests: in `src/name_formulas.rs`,
  `src/test/user_model/test_name_formulas.rs` and `src/test/test_typed_formula_kind.rs`.
- A variable of a LET or a parameter of a LAMBDA hides the defined name called like it, as in Excel,
  where the LET gave `#VALUE!` and the LAMBDA did not parse, also when it is called and whatever its
  case (`src/expressions/parser/hidden_names.rs`). The value of a LET variable does not see the
  variable, so `LET(f,LAMBDA(x,f(x)),f(1))` gives `#NAME?` where it overflowed the stack
  (`src/functions/logical/let.rs`, `src/expressions/parser/stringify.rs`,
  `src/unknown_functions.rs`). Stands on its own. Tests:
  `a_variable_hides_the_defined_name_called_like_it` in `src/expressions/parser/tests/test_let.rs`
  and `the_value_of_a_variable_calls_the_name_the_variable_hides_after_it` in
  `src/test/user_model/test_name_formulas.rs`.
- Renaming a defined name renames it in the names that read it, and undoing the edit or deletion
  of a name gives its formula back as it was stored, which was read again in the language of the
  model (`src/model.rs`, `src/user_model/undo_redo.rs`, `src/user_model/clipboard.rs`). Undoing a
  rename gives back the text of every formula and name it wrote again, and a rename after which a
  LET or LAMBDA would read a variable of its own for the name is refused (`src/name_rename.rs`).
  Needs the two patches above. Tests: those about a rename and
  `undo_gives_a_decimal_back_in_a_language_that_writes_a_comma` in
  `src/test/user_model/test_name_formulas.rs`.
- Renaming a name that holds a LAMBDA renames its calls too, which gave `#NAME?` after it: in the
  cells, in other names and in its own formula. A call to a variable called like the name stays,
  and so does one that reaches the name of its sheet. A rename to the name of a function is refused
  when a formula calls the name, as the call would be one to the function, and so is one when a
  LAMBDA of the workbook calls the name and another scope has one called like it, as that LAMBDA
  takes the names of the sheet that uses it (`src/name_rename.rs`, `src/name_formulas.rs`,
  `src/model.rs`). `rename_defined_name_in_node` is replaced by `Renamed`,
  and `push_children_mut` holds the walk of `change_leaves_and_calls`
  (`src/expressions/parser/structured_reference.rs`). Needs the patch above. Tests: those about a
  LAMBDA that is renamed in `src/test/user_model/test_name_formulas.rs`.
- A formula that uses a name is no longer volatile. The dependency index keeps what a name reads
  once, as a node of its own that the cells using it read, joined in areas of a column: 20 bytes
  for each stretch of rows, and one entry for a filled area. A constant name adds nothing, and
  inserting or deleting lines does not evaluate the cells that use one. What a name with relative
  references reads is added for each cell. Names are read again after an edit of lines moves
  their cells. Still volatile: a name that calls a volatile function, reads a table, is a LAMBDA
  or has a relative reference and more than `MAX_NODES_PER_CELL` nodes, and a formula that passes
  a name of several cells to SUMIF or its family or uses one with LET or LAMBDA. Undoing or
  redoing a change of a name builds the index again, which was left to the next edit
  (`src/name_dependencies.rs`, `src/dependency_index.rs`, `src/formula_runs.rs`,
  `src/incremental.rs`, `src/line_plan.rs`, `src/name_formulas.rs`,
  `src/user_model/undo_redo.rs`). Needs the names with formulas and the filled areas above. Tests: `src/test/test_name_dependencies.rs`,
  `src/test/test_line_recalculation.rs`, in `src/name_dependencies.rs` and Zenkai's
  `crates/engine/tests/incremental_recalc.rs`.
- A cell that keeps the value of the file because a name led it to an unknown function is evaluated
  once an edit of the names leads it to none, directly or through another name, instead of keeping
  that value for ever and saving it. Undo gives the value back, with every cell of an array
  (`src/unknown_functions.rs`, `src/types.rs`, `src/user_model/common.rs`,
  `src/user_model/undo_redo.rs`). Needs the names with a formula patch. Tests:
  `src/test/user_model/test_released_values.rs`.
- A defined name that reads a table follows it as the formulas of the cells do: it keeps its text,
  and is written as the cells it reads, with their sheet, when the parser drops the table, a row or
  column edit does not carry it, or the sheet is copied, and undo gives the text back
  (`src/table_names.rs`, `displace_tables` in `src/expressions/parser/displace.rs`,
  `forget_tables_in_name` in `src/expressions/parser/structured_reference.rs`,
  `src/line_edit/names.rs`, `src/new_empty.rs`, `src/user_model/`). `Model::set_parser_tables` also
  returns the formulas that use a name when one may read a table that changed, and
  `Model::tables_in_names` tells a caller which tables a file has to hold. `ironcalc` exports such a
  name as the cells the table covers now, not the ones it had on open
  (`ironcalc/src/export/workbook.rs`). Needs the structured references and the names with a formula
  patches. Tests: `src/test/user_model/test_names_of_tables.rs` and Zenkai's
  `crates/engine/tests/names_of_tables.rs`.
- A LAMBDA that calls itself past 16,380 / (parameters + 1) calls deep, the limit users found in
  Excel, gives `#NUM!`, as there, instead of ending the process (`src/lambda_use.rs`). So does a
  formula that makes more than 16 million LAMBDA calls, and one whose nested calls hold more than
  512 MB in their arguments and in the copy of its body each makes. The LAMBDAs a formula defines
  count too, called or not, and one that does not fit is not copied. The counts are of each formula,
  so what a cell gives does not depend on which is evaluated first. A model with a LAMBDA is
  evaluated on a thread with a stack of 512 MB, or 64 or 16 when that cannot be reserved, started
  once per evaluation. When less than an eighth is free it goes on in another, up to four at once;
  past that a call gives `#NUM!`, so a chain of cells that each recurse and use all four gives it or
  not by where the evaluation starts. Stands on its own. Tests: `src/test/test_lambda_limits.rs`.
- The LAMBDAs a call or a formula defines are dropped when it ends, instead of when the next
  evaluation starts, and the ids of its variables are used again (`Model::evaluate_formula_node` in
  `src/lambda_use.rs`). Needs the patch above. Test: `nothing_is_left_after_the_error` in the same
  file.
- `@` over a value that is not a range or an array evaluates it once and not twice, which doubled the
  work of a LAMBDA at each call it makes to itself (`src/model.rs`). Stands on its own; its test
  needs the limits above. Test: `an_implicit_intersection_calls_a_lambda_once` in the same file.
- LET unbinds its variables when a name is repeated, as it does in its other error (`fn_let` in
  `src/functions/logical/let.rs`). Stands on its own. Test: `nothing_is_left_after_the_error` in the
  same file.
- A criterion that writes a time, or a date and a time, such as `10:30` or `>1/1/2020 10:30`, is
  compared as its number, as one that writes a date was, in COUNTIF, SUMIF, the functions like them
  and the database functions. It was compared as text, so it found no time. The reader is strict and
  `24:00` is a whole day, unlike in `parse_time_string`; Zenkai reads typed times with it too
  (`src/formatter/clock.rs`, `criterion_number` in `src/functions/util.rs`,
  `src/functions/database.rs`). `parse_date` allocates nothing until its format is asked for
  (`src/formatter/format.rs`). Needs the date system patch. Tests: `src/test/test_time_criteria.rs`.
- A criterion that is a number, a date or a time matches by equality a text that reads as it, as in
  Excel, where only a text that parses as a plain number did, and none in the database functions.
  `<>` still counts every text, and `<` and `>` none. A text always matches itself, whatever is
  read in it, and one such as `5/3/2026`, whose day and month could be swapped, matches nothing
  else. A criterion has up to two keys in the index (`text_as_number`, `criterion_keys` and
  `value_keys` in `src/functions/util.rs`, `src/criteria_ranges.rs`,
  `src/functions/database.rs`). Needs the patch above and the criteria index patch. Tests:
  `src/test/test_time_criteria.rs`, `src/test/test_criteria_index.rs`, `src/functions/util.rs` and
  `crates/engine/tests/criteria_texts.rs`.
- A time or two rows after a sign, such as `-10:30` or `-10:300`, are entered as text. They were a
  formula over those rows, which may read its own cell. This is a choice, not Excel's measured
  behaviour (`is_signed_time_or_rows` in `src/formatter/clock.rs`, `formula_without_prefix` in
  `src/model.rs`). A formula written with `=` is read as before. Needs the patch above that reads
  times. Tests: `src/test/test_signed_times.rs`.
- The xlsx export writes `_xlfn.` before `DAYS`, `FORECAST.LINEAR`, `GAMMA.DIST`, `GAUSS`,
  `IMSECH` and `PERCENTOF`, which lacked it, and no longer before `CEILING`, `GAMMALN` and
  `ISO.CEILING`, which the format writes bare (`to_xlsx_string` in `src/functions/mod.rs`).
  Tests: `only_the_functions_excel_writes_bare_lack_the_prefix` in that file and
  `functions_are_saved_with_the_prefix_excel_expects` in `ironcalc`'s
  `src/export/test/test_export.rs`.
- The xlsx export writes the formulas of conditional formats with those prefixes too, and an `@` as
  `_xlfn.SINGLE` (`get_rules_for_excel` in `ironcalc`'s `src/export/conditional_formatting.rs`,
  which `write_worksheet_xml` now takes the rules from). They were written as stored. A formula the
  prefixes do not change keeps its text. Needs the patch above. Tests: in
  `src/export/test/test_cf.rs`, from `rule_formulas_are_saved_with_the_prefixes_excel_expects` on,
  but the one of the next patch.
- A threshold of a color scale, data bar or icon set of type number, percent or percentile may be a
  formula, as Excel writes `=$C$1`. `Cfvo::Formula` has the type it came with (`CfvoFormulaType`),
  and a value that is no number is kept as the file has it and saved with its type, in `cfvo` and in
  `x14:cfvo`; it was read as 0 (`src/cf_types.rs`, `src/cf_runs.rs`, `src/line_edit.rs`,
  `src/conditional_formatting.rs`, `src/user_model/history/size.rs`; in `ironcalc`,
  `src/import/conditional_formatting.rs` and `src/export/conditional_formatting.rs`). An empty cell
  counts as 0 and a threshold that gives a text, a logical or an error leaves its rule without
  effect, as in Excel; it counted as 0 (`Model::evaluate_formula`). One that gives a reference to one
  cell, as `OFFSET` does, is read from that cell. Needs the conditional formatting
  runs patch, the one above and `decode_formula_escapes`. Tests:
  `src/test/conditional_formatting/threshold_cells.rs`,
  `a_threshold_read_from_a_cell_keeps_its_type_in_the_file` in `ironcalc`'s
  `src/export/test/test_cf.rs` and `crates/engine/tests/threshold_references.rs`.
- A cut that makes the formula of a threshold longer than Excel allows is refused, as for the other
  rules (`check_rule_length` in `src/cut_paste.rs`). Needs the patch that refuses those. Test:
  `a_cut_that_lengthens_a_threshold_past_the_formula_limit_is_refused` in
  `src/test/user_model/test_cut_n_paste.rs`.
- A formula or cellIs rule whose formula gives a reference to one cell, as `OFFSET`, `INDIRECT` and
  `CHOOSE` do, takes the value of that cell, as a threshold does (`Model::value_of_one_cell` in
  `src/model.rs`, `src/conditional_formatting.rs`). It formatted nothing. Needs the cellIs comparison
  patch and the one of the thresholds. Tests: those with `one_cell_reference` in their name in
  `src/test/conditional_formatting/cell_is.rs` and `src/test/conditional_formatting/formula.rs`.
- The import reads a text rule without its `text` attribute from its formula instead of as one that
  looks for an empty text (`ironcalc`'s `src/import/conditional_formatting.rs`). Needs
  `decode_formula_escapes`.
  Test: `a_text_rule_that_lacks_its_text_is_read_from_its_formula` in the same file.
- `Model::parse_reference` splits `<sheet>!<cell>` at the last `!` instead of the first, and reads
  the sheet name as text instead of byte by byte, so sheets such as `hey!` and `Año` are found
  (`src/model.rs`). Stands on its own. Tests: `src/test/test_exclamation_sheet_names.rs`.
- The parser finds the sheet a reference names whatever its case, as `Model` already did, and gives
  the reference the name as the sheet spells it, so `=sales!A1` reads `Sales` and is shown as
  `=Sales!A1` (`sheet_of_reference` in `src/expressions/parser/mod.rs`). Stands on its own. Tests:
  `src/test/test_sheet_names.rs` and `crates/engine/tests/sheet_name_case.rs`.
- A number read as a text has at most 15 digits, as in Excel, so `LEN(0.1+0.2)` is 3 and
  `(0.1+0.2)&""` is `0.3` (`number_text` in `src/cast.rs`; used in `src/functions/text`,
  `src/functions/database.rs` and `src/conditional_formatting.rs`), and `TYPE` of a range of one
  cell is the type of the cell (`src/functions/information/mod.rs`). Stands on its own. Tests:
  `src/test/test_one_value_functions_over_arrays.rs`, `src/test/test_fn_type.rs`,
  `src/test/test_database.rs` and `src/test/conditional_formatting/text.rs`.
- A number under Text (`@`) is written as under General instead of rounded; `[$ARS]` and other
  currencies of several letters are read, and a currency is written where the format has it, not
  always before the number; `e` is the whole year, as Excel shows it outside the Japanese calendar
  (`src/formatter/lexer.rs`, `src/formatter/parser.rs`, `src/formatter/format.rs`). Stands on its
  own. Tests: `src/formatter/test/test_shown_as_excel.rs`.
- A number under a fraction format (`# ?/?`, `# ??/16`, `0/0`) is shown as Excel shows it instead of
  as its digits with a bar between them or `#VALUE!` (`src/formatter/fraction.rs`,
  `src/formatter/lexer.rs`, `src/formatter/parser.rs`, `src/formatter/format.rs`). Stands on its
  own. Tests: `src/formatter/test/test_fractions.rs`.
- A time held as text, or a date with a time, is a number where one is needed, as in Excel:
  `="12:30"*24` gives 12.5 and gave `#VALUE!` (`cast_number` in `src/cast.rs`). It is read as a
  criterion reads it, but with no space other than after it. Needs the times of a criterion. Tests:
  `src/test/test_time_text.rs`.
- VALUE reads the times, the dates with a time and the currency of the locale that arithmetic reads
  (`value_of_text` in `src/cast.rs`, `fn_value` in `src/functions/text/common.rs`), so
  `VALUE("12:30")` is no longer `#VALUE!`. It takes the spaces before them too, which arithmetic
  does not. Needs the patch above. Tests: `src/test/test_time_text.rs`.
- NUMBERVALUE reads a date or a time where the text is no number (`fn_numbervalue` in
  `src/functions/text/string_format.rs`). Needs the patch above. Tests:
  `src/test/test_time_text.rs`.
- IMSUM and IMPRODUCT take any number of values, ranges and arrays, as Excel does, and not exactly
  two (`combine_complex` in `src/functions/engineering/complex.rs`; their arguments are vectors in
  `src/expressions/parser/static_analysis.rs`). A blank cell is zero and a real number goes with
  both suffixes. In a plain formula they read one cell of a range they compute on, as SUM does,
  which needs the reference arguments (`is_reference_argument`) of the plain formulas above. Tests:
  `src/test/engineering/test_complex.rs`, `src/test/test_arrays_in_one_value_arguments.rs`.
- An `@` inside a function leaves one cell of a range or one value of an array, as it does at the
  start of a formula (`Model::intersect` in `src/reference_operand.rs`), so `SUM(IF(TRUE,@A1:A3))`
  reads one cell. SUBTOTAL refuses any other value under it. LET gives the cell its last argument
  names, also to FORMULATEXT and ISFORMULA, and a plain ISFORMULA of a range is read whole with the
  `@` before it. INDEX takes a reference of one cell and a single value too. Tests in
  `src/test/test_intersection_in_functions.rs`.
- FORMULATEXT, MUNIT, INFO, the first argument of CELL and the field of the D functions give one
  answer for each element, as in Excel, which refuses a range as the field; FORMULATEXT takes the
  `@` of a plain formula on the whole call (`static_analysis_of_each_cell` in
  `src/expressions/parser/static_analysis.rs`, `src/functions/one_value.rs`). LEFTB, RIGHTB and
  MIDB are known to spill. Tests: `src/test/test_functions_over_ranges.rs`.
- A reference written for a cell from which it reads past the last row is `#REF!`, as one before the
  first row or past the last column was already, and not a row no sheet has, which was read again as
  a name. A range with one corner off the sheet is `#REF!` whole, as in Excel, and not `#REF!:C3`
  (`stringify_reference` and `range_of_corners` in `src/expressions/parser/stringify.rs`). Stands on
  its own. Tests: `src/expressions/parser/tests/test_general.rs`.
- A formula that `UserModel::reorder_rows` moves is written as a sort of Excel writes it, and no
  longer as a copy: a reference with the name of a sheet, its own one too, goes on reading the
  cells it read, and a range that is partly off the sheet where the formula lands keeps the part
  that is on it (`Model::sorted_formula` in `src/sorted_formulas.rs`, `MovedBy` in
  `src/user_model/remove_duplicates.rs`). Needs the `reorder_rows` patch. Tests:
  `src/test/user_model/test_reorder_rows.rs`.
- `UserModel::push_empty_step` records an undo step with no cell changes, or marks an open edit
  group to record one even when no cell diff was added, without evaluating the model;
  `end_edit_group` no longer evaluates a group with no diffs and nothing pending
  (`src/user_model/common.rs`). Stands on its own. Tests:
  `src/test/user_model/test_empty_step.rs`.
- `ArrayKind::DataTable` is the what-if data table of a file, a block of results of a formula for
  other values of its inputs, as an array formula with the text `TABLE(row input,column input)`.
  `DataTable` holds the attributes of its formula element, in the order of the file; its range and
  inputs are read from the cell and its formula (`src/data_table.rs`, `src/types.rs`,
  `src/worksheet.rs`, `src/incremental.rs`, `src/user_model/common.rs`,
  `src/user_model/history/size.rs`). Depends on the patches that keep the values of the formulas
  of a file. Tests: those of `src/data_table.rs`.
- The values of a data table are kept as the file had them and never calculated, and
  `data_tables()` counts the tables (`src/unknown_functions.rs`, `src/model.rs`,
  `src/new_empty.rs`). Needs the patch above. Test: `a_data_table_keeps_its_values_and_is_counted`
  in `src/test/user_model/test_data_tables.rs`.
- In `ironcalc`, the import reads a data table it can write back exactly, with a value for each of
  its cells, and fails on any other; the export writes it with the attributes it had
  (`src/import/data_tables.rs`, `src/import/worksheets.rs`, `src/export/worksheets.rs`). Needs the
  two patches above. Tests: `crates/engine/tests/data_tables.rs`.
- Lines are not inserted or deleted between a data table and the line before it, which holds the
  values of its input, a data table is not cut, and the rows of one of a single cell are not
  removed as duplicates, as the array formulas of more cells (`src/line_edit.rs`,
  `src/data_table.rs`, `src/user_model/clipboard.rs`, `src/user_model/remove_duplicates.rs`).
  Needs the first of these patches. Tests: `an_edit_that_would_break_a_data_table_changes_nothing`
  and `a_data_table_goes_whole_with_its_header` in `src/test/user_model/test_data_tables.rs`.
- An edit that deletes an input cell of a data table, cuts other cells over it or cuts it to another
  sheet fails, as the table could not be written without it (`src/cut_paste.rs`, `src/line_plan.rs`,
  `src/data_table.rs`). Needs the first of these patches. Tests:
  `an_edit_that_would_break_a_data_table_changes_nothing` and
  `a_data_table_and_its_inputs_move_with_their_lines` in the same file.
- `UserModel::set_kept_cells` puts back no data table whose formula lacks an input, and writes
  nothing when one of its cells is refused (`src/actions.rs`, `src/user_model/common.rs`). Needs the
  patch above and the one that adds it. Test:
  `a_kept_data_table_is_not_put_back_without_its_inputs` in the same file.
- A copy or a fill of cells of a data table takes their values, as its formula is only for the
  cell it is in, and `Model::get_copied_cell_content` gives the content of one
  (`src/data_table.rs`, `src/cell.rs`, `src/model.rs`, `src/user_model/clipboard.rs`). Needs the
  first of these patches. Test: `copies_of_its_cells_are_values` in the same file.
- `Model::left_to_excel` counts a data table as a formula that only Excel calculates, by its cell
  and not by the name of its function (`src/unknown_functions.rs`). Needs the patch that adds it
  and the first two of these patches. Tests: `a_data_table_is_left_to_excel_while_it_is_there` in
  the same file and `crates/engine/tests/calculation_requests.rs`.
- `DefinedName::attributes` holds what a file says of a name besides its text, and follows it: a name
  that is renamed, moved to another scope or given another formula keeps them, a copied sheet takes
  them with its names, and undoing the deletion of a name gives them back
  (`Diff::DeleteDefinedName` keeps them, so the bitcode encoding of the workbook and of the history
  changes) (`src/types.rs`, `src/model.rs`, `src/new_empty.rs`,
  `src/user_model/{common,history,undo_redo}.rs`, `src/user_model/history/size.rs`). Stands on its
  own. Test: `the_attributes_of_a_name_follow_it` in `src/test/user_model/test_defined_names.rs`.

Zenkai-only, not for upstream:

- `src/open_budget.rs` estimates the peak memory of opening a workbook (per cell,
  formula cell, distinct formula shape and row, measured with the `measure_open`
  instrument; one set for the streaming reader and a higher one for IronCalc's
  importer; plus, at 1.2x, the text cells hold past 200 bytes per formula: cached
  results, spilled text and error messages, counted by `cell_text_bytes`) and
  `Model::from_workbook` refuses with a needs-about message that also
  names the allowance, past sixty percent of RAM, instead of hanging the machine. Tests
  in the module.
- `Model::evaluate_opened` (and `UserModel::evaluate_opened`) runs the first evaluation of
  a model `from_workbook` built and refuses it with the same message when the text its
  formulas return grows past what the estimate left: each formula's charge pays for 200
  bytes, less the text the cells already hold, which the estimate charged; the rest comes
  from the budget's headroom at the same 1.2x margin, so a shrinking cell only refunds
  charged bytes. Growth is
  charged where `set_cells_with_result` writes a value and refunded where a spill is
  cleared; a cell or row a spill adds costs what the estimate charges one read from the
  file. Past the budget no spill writes another cell and `evaluate_cell` evaluates
  nothing more (`src/model.rs`,
  `src/incremental.rs`, `src/open_budget.rs`). `from_workbook_within` takes the budget
  instead of reading the machine's. Needs the open budget above. Tests in
  `src/open_budget.rs`.
- The `sysinfo` dependency in `Cargo.toml`, used by `open_budget` to read physical RAM.
- `build.rs` reports the crate version instead of asking `git describe`, which here
  would describe Zenkai's repository.
- The empty `[workspace]` table in `Cargo.toml`, so the crate builds on its own while
  living inside Zenkai's workspace directory.
- `LICENSE-MIT` and `LICENSE-Apache-2.0`, taken from the upstream repository root
  because the published crate does not include them.
