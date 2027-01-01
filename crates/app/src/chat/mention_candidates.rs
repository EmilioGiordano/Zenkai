use super::mention_catalog::{Catalog, Used, has_spreadsheet_extension};
use super::mention_parse::{SELECTION, sheet_text, workbook_text};
use super::name_guard::{can_hold_external_sheet, is_safe_name};
use super::reference::external_sheet;
use crate::accents::Query;

const MAX_CANDIDATES: usize = 40;
pub(super) const MAX_SHEETS_PER_BOOK: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Selection,
    Sheets,
    Workbooks,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hint {
    Address(String),
    UsedRange(String),
    Pending,
    EmptySheet,
    Open,
    WorkingFolder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub group: Group,
    pub book: Option<String>,
    pub label: String,
    pub hint: Hint,
    pub insert: String,
}

pub fn candidates(query: &str, catalog: &Catalog) -> Vec<Candidate> {
    let wanted = Query::new(query.trim_matches('\''));
    let matches = |name: &str| is_safe_name(name) && wanted.is_in(name);
    let mut found = Vec::new();
    if let Some(book) = &catalog.active {
        if let Some(selection) = book.selection.as_ref().filter(|_| matches(SELECTION)) {
            found.push(Candidate {
                group: Group::Selection,
                book: None,
                label: format!("@{SELECTION}"),
                hint: Hint::Address(selection.text()),
                insert: format!("@{SELECTION} "),
            });
        }
        for sheet in book.sheets.iter().filter(|sheet| matches(&sheet.name)) {
            // A sheet named like a file is written in the external form, so it never reads as a workbook.
            let file_like = has_spreadsheet_extension(&sheet.name);
            if file_like && !can_hold_external_sheet(&book.book.name) {
                continue;
            }
            let insert = if file_like {
                external_sheet(&book.book.name, &sheet.name)
            } else {
                sheet_text(&sheet.name)
            };
            found.push(Candidate {
                group: Group::Sheets,
                book: None,
                label: format!("@{}", sheet.name),
                hint: match sheet.used {
                    Used::Unknown => Hint::Pending,
                    Used::Empty => Hint::EmptySheet,
                    Used::Range(range) => Hint::UsedRange(range.to_string()),
                },
                insert: format!("@{insert} "),
            });
        }
    }
    let active_id = catalog.active.as_ref().map(|active| active.book.id);
    for book in &catalog.open {
        let book_hit = matches(&book.name);
        if book_hit {
            found.push(Candidate {
                group: Group::Workbooks,
                book: None,
                label: format!("@{}", book.name),
                hint: Hint::Open,
                insert: format!("@{} ", workbook_text(&book.name)),
            });
        }
        if !can_hold_external_sheet(&book.name) {
            continue;
        }
        // The active workbook's sheets that match by name are already listed above.
        let is_active = Some(book.id) == active_id;
        let sheets = book.sheets.iter().filter(|sheet| {
            is_safe_name(sheet)
                && if is_active {
                    book_hit && !matches(sheet)
                } else {
                    matches(sheet) || book_hit
                }
        });
        for sheet in sheets.take(MAX_SHEETS_PER_BOOK) {
            found.push(Candidate {
                group: Group::Workbooks,
                book: Some(book.name.clone()),
                label: format!("@{sheet}"),
                hint: Hint::Pending,
                insert: format!("@{} ", external_sheet(&book.name, sheet)),
            });
        }
    }
    for file in catalog.folder_only().filter(|file| matches(file)) {
        if found.len() >= MAX_CANDIDATES {
            break;
        }
        found.push(Candidate {
            group: Group::Workbooks,
            book: None,
            label: format!("@{file}"),
            hint: Hint::WorkingFolder,
            insert: format!("@{} ", workbook_text(file)),
        });
        // Listing every folder file's sheets for an empty query would bury the files themselves.
        if wanted.is_empty() {
            continue;
        }
        let Some(sheets) = catalog
            .folder_sheets
            .get(file)
            .filter(|_| can_hold_external_sheet(file))
        else {
            continue;
        };
        for sheet in sheets
            .iter()
            .filter(|sheet| is_safe_name(sheet))
            .take(MAX_SHEETS_PER_BOOK)
        {
            found.push(Candidate {
                group: Group::Workbooks,
                book: Some(file.clone()),
                label: format!("@{sheet}"),
                hint: Hint::Pending,
                insert: format!("@{} ", external_sheet(file, sheet)),
            });
        }
    }
    found.truncate(MAX_CANDIDATES);
    found
}

#[cfg(test)]
mod tests {
    use zenkai_types::WorkbookId;

    use super::super::mention_catalog::OpenBook;
    use super::super::mention_catalog::sample::*;
    use super::*;

    #[test]
    fn candidates_group_selection_sheets_and_workbooks() {
        let found = candidates("", &catalog());
        let labels: Vec<&str> = found.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "@selection",
                "@Sales",
                "@Sales summary",
                "@selection",
                "@sales-q3.xlsx",
                "@sales-archive.xlsx",
                "@reports/budget 2026.xlsx",
            ]
        );
        assert_eq!(found[0].hint, Hint::Address("Sales!B4:D12".to_string()));
        assert_eq!(found[1].hint, Hint::UsedRange("A1:H240".to_string()));
        assert_eq!(found[3].hint, Hint::EmptySheet);
        assert_eq!(found[3].insert, "@'selection' ");
        assert_eq!(found[4].hint, Hint::Open);
        assert_eq!(found[5].hint, Hint::WorkingFolder);
        assert_eq!(found[2].insert, "@'Sales summary' ");
        assert_eq!(found[6].insert, "@'reports/budget 2026.xlsx' ");
    }

    #[test]
    fn typing_narrows_the_candidates_and_ignores_quotes_and_case() {
        let labels = |query: &str| -> Vec<String> {
            candidates(query, &catalog())
                .into_iter()
                .map(|c| c.label)
                .collect()
        };
        assert_eq!(labels("ARCH"), ["@sales-archive.xlsx"]);
        assert_eq!(labels("'Sales su"), ["@Sales summary"]);
        assert!(labels("Sales!A1").is_empty());
        assert!(labels("zzz").is_empty());
    }

    #[test]
    fn a_sheet_whose_used_range_is_not_known_yet_has_no_hint() {
        let mut catalog = catalog();
        if let Some(active) = catalog.active.as_mut() {
            active.sheets[0].used = Used::Unknown;
        }
        assert_eq!(candidates("", &catalog)[1].hint, Hint::Pending);
    }

    #[test]
    fn names_with_control_characters_are_not_offered() {
        let mut catalog = catalog();
        if let Some(active) = catalog.active.as_mut() {
            active.sheets.push(sheet("evil\nname", None));
        }
        catalog.folder.push("bad\u{7}.xlsx".to_string());
        let labels: Vec<String> = candidates("", &catalog)
            .into_iter()
            .map(|candidate| candidate.label)
            .collect();
        assert!(
            labels
                .iter()
                .all(|l| !l.contains("evil") && !l.contains("bad"))
        );
    }

    fn with_budget_book() -> Catalog {
        let mut catalog = catalog();
        catalog.open.push(OpenBook {
            id: WorkbookId(4),
            name: "Budget_vs_Actual_FY2026.xlsx".to_string(),
            sheets: vec!["monthly".to_string(), "Summary".to_string()],
        });
        catalog
    }

    #[test]
    fn a_workbook_that_matches_is_listed_with_its_sheets() {
        let found = candidates("budget_vs", &with_budget_book());
        let rows: Vec<(Option<&str>, &str)> = found
            .iter()
            .map(|c| (c.book.as_deref(), c.label.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                (None, "@Budget_vs_Actual_FY2026.xlsx"),
                (Some("Budget_vs_Actual_FY2026.xlsx"), "@monthly"),
                (Some("Budget_vs_Actual_FY2026.xlsx"), "@Summary"),
            ]
        );
        assert_eq!(found[2].insert, "@'[Budget_vs_Actual_FY2026.xlsx]Summary' ");
    }

    #[test]
    fn a_sheet_name_matches_in_any_open_workbook_without_listing_its_siblings() {
        let found = candidates("summ", &with_budget_book());
        let rows: Vec<(Option<&str>, &str)> = found
            .iter()
            .map(|c| (c.book.as_deref(), c.label.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                (None, "@Sales summary"),
                (Some("Budget_vs_Actual_FY2026.xlsx"), "@Summary"),
            ]
        );
    }

    #[test]
    fn working_folder_files_stay_workbook_only_and_the_list_is_bounded() {
        let mut catalog = with_budget_book();
        catalog.open[1].sheets = (0..100).map(|n| format!("sheet {n}")).collect();
        let found = candidates("", &catalog);
        assert!(found.len() <= MAX_CANDIDATES);
        let book_sheets = found.iter().filter(|c| c.book.is_some()).count();
        assert_eq!(book_sheets, MAX_SHEETS_PER_BOOK);
        assert!(found.iter().any(|c| c.hint == Hint::WorkingFolder));
        assert!(
            found
                .iter()
                .filter(|c| c.hint == Hint::WorkingFolder)
                .all(|c| c.book.is_none())
        );
    }

    #[test]
    fn sheets_of_a_workbook_with_control_characters_or_brackets_are_not_offered() {
        let mut catalog = with_budget_book();
        catalog.open[1].name = "odd]name.xlsx".to_string();
        assert!(
            candidates("summary", &catalog)
                .iter()
                .all(|c| c.book.is_none())
        );
        catalog.open[1].name = "fine.xlsx".to_string();
        catalog.open[1].sheets.push("evil\nsheet".to_string());
        assert!(candidates("evil", &catalog).is_empty());
    }

    #[test]
    fn querying_by_workbook_name_never_offers_unsafe_sheet_names() {
        let mut catalog = with_budget_book();
        catalog.open[1]
            .sheets
            .extend(["evil\nsheet".to_string(), "rtl\u{202E}sheet".to_string()]);
        let labels: Vec<String> = candidates("budget_vs", &catalog)
            .into_iter()
            .map(|c| c.label)
            .collect();
        assert!(
            labels
                .iter()
                .all(|l| !l.contains("evil") && !l.contains("rtl"))
        );
        assert!(labels.contains(&"@Summary".to_string()));
    }

    #[test]
    fn an_active_sheet_named_like_a_file_is_inserted_in_the_external_form() {
        let mut catalog = catalog();
        if let Some(active) = catalog.active.as_mut() {
            active.sheets.push(sheet("Plan.xlsx", None));
        }
        let found = candidates("plan.x", &catalog);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].insert, "@'[sales-q3.xlsx]Plan.xlsx' ");
        catalog.open[0].name = "[a] b.xlsx".to_string();
        if let Some(active) = catalog.active.as_mut() {
            active.book.name = "[a] b.xlsx".to_string();
        }
        assert!(candidates("plan.x", &catalog).is_empty());
    }

    #[test]
    fn a_folder_file_that_is_already_open_is_listed_once() {
        let found = candidates("q3", &catalog());
        let workbooks = found.iter().filter(|c| c.book.is_none()).count();
        assert_eq!(workbooks, 1);
        assert_eq!(found[0].hint, Hint::Open);
    }

    #[test]
    fn a_workbook_name_match_lists_the_sheets_of_the_active_workbook_too() {
        let found = candidates("q3", &catalog());
        let sheets: Vec<&str> = found
            .iter()
            .filter(|c| c.book.as_deref() == Some("sales-q3.xlsx"))
            .map(|c| c.label.as_str())
            .collect();
        assert_eq!(sheets, ["@Sales", "@Sales summary", "@selection"]);
        assert_eq!(found[1].insert, "@'[sales-q3.xlsx]Sales' ");
    }

    fn with_folder_sheets() -> Catalog {
        let mut catalog = catalog();
        catalog.folder_sheets.insert(
            "reports/budget 2026.xlsx".to_string(),
            vec![
                "Plan".to_string(),
                "evil
name"
                    .to_string(),
                "Actual".to_string(),
            ],
        );
        catalog
    }

    #[test]
    fn a_folder_workbook_that_matches_lists_its_fetched_sheets() {
        let found = candidates("budget", &with_folder_sheets());
        let rows: Vec<(Option<&str>, &str)> = found
            .iter()
            .map(|c| (c.book.as_deref(), c.label.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                (None, "@reports/budget 2026.xlsx"),
                (Some("reports/budget 2026.xlsx"), "@Plan"),
                (Some("reports/budget 2026.xlsx"), "@Actual"),
            ]
        );
        assert_eq!(found[1].insert, "@'[reports/budget 2026.xlsx]Plan' ");
    }

    #[test]
    fn a_sheet_name_alone_does_not_list_the_sheets_of_a_folder_workbook() {
        assert!(candidates("plan", &with_folder_sheets()).is_empty());
        let all = candidates("", &with_folder_sheets());
        assert!(all.iter().all(|c| c.book.is_none()));
    }

    #[test]
    fn fetched_sheets_of_an_unusable_folder_book_name_are_not_offered() {
        let mut catalog = with_folder_sheets();
        let sheets = catalog.folder_sheets.remove("reports/budget 2026.xlsx");
        catalog.folder = vec!["odd[1].xlsx".to_string()];
        catalog
            .folder_sheets
            .insert("odd[1].xlsx".to_string(), sheets.unwrap_or_default());
        assert!(candidates("odd", &catalog).iter().all(|c| c.book.is_none()));
    }

    #[test]
    fn the_sheets_of_a_folder_workbook_are_capped() {
        let mut catalog = with_folder_sheets();
        catalog.folder_sheets.insert(
            "reports/budget 2026.xlsx".to_string(),
            (0..50).map(|n| format!("s{n}")).collect(),
        );
        let listed = candidates("budget", &catalog)
            .iter()
            .filter(|c| c.book.is_some())
            .count();
        assert_eq!(listed, MAX_SHEETS_PER_BOOK);
    }

    #[test]
    fn a_name_is_listed_as_it_is_written_whatever_the_accents_typed() {
        let mut catalog = catalog();
        catalog.folder.push("Año.xlsx".to_string());
        for query in ["ano", "año"] {
            let found = candidates(query, &catalog);
            assert_eq!(found.len(), 1, "{query}");
            assert_eq!(found[0].label, "@Año.xlsx");
        }
    }

    #[test]
    fn an_active_sheet_that_matches_by_name_is_not_listed_twice() {
        let found = candidates("sales", &catalog());
        let sales = found.iter().filter(|c| c.label == "@Sales").count();
        assert_eq!(sales, 1);
    }
}
