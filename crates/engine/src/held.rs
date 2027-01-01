// A patch save can lose only what a rewritten worksheet owns: its own elements and what
// its relationships point at, when it is written without them. A full save loses
// everything here but the elements it writes too (`Elements::left_in`).

use std::collections::{BTreeSet, HashMap, HashSet};

use zenkai_xlsx_reader::{LinkOwners, PackageLayout, SheetLink, SheetLinks};

use crate::error::EngineError;
use crate::file::Unsupported;
use crate::save::rejected;
use crate::saved::arranged;
use crate::sheet_elements::Relationships;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Held {
    // Found in parts other than worksheets. A patch save copies them whole, even those
    // only a rewritten sheet pointed at, so a later open still finds them there.
    book: BTreeSet<Unsupported>,
    // By position, as the file's worksheets.
    sheets: Vec<Owned>,
    owners: LinkOwners,
    // Lowercase archive part names that produced `Unsupported::Images`.
    image_parts: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Owned {
    // Found in the sheet's own part.
    elements: BTreeSet<Unsupported>,
    // Reached through its relationships part.
    linked: BTreeSet<Unsupported>,
    // What is around its rows in the file may read several sheets at once.
    several_sheets: bool,
    // Zenkai added notes to a sheet whose relationships already led to an image. The notes'
    // own drawing counts as one too, and it stays where the other goes.
    images_beside_notes: bool,
}

impl Owned {
    fn all(&self) -> BTreeSet<Unsupported> {
        self.elements.union(&self.linked).copied().collect()
    }

    fn rewritten(&self, written: BTreeSet<Unsupported>, relationships: Relationships) -> Owned {
        let printer_settings = written.contains(&Unsupported::PrinterSettings);
        Owned {
            elements: written,
            images_beside_notes: self.images_beside_notes && relationships == Relationships::Kept,
            linked: match relationships {
                // A page setup written without the id of its printer settings loses them even
                // while the part stays.
                Relationships::Kept => self
                    .linked
                    .iter()
                    .copied()
                    .filter(|kind| *kind != Unsupported::PrinterSettings || printer_settings)
                    .collect(),
                Relationships::TablesOnly => self
                    .linked
                    .iter()
                    .copied()
                    .filter(|kind| *kind == Unsupported::Tables)
                    .collect(),
                Relationships::NotesOnly => self
                    .linked
                    .iter()
                    .copied()
                    .filter(|kind| OF_NOTES.contains(kind))
                    .collect(),
                Relationships::NotesAndTables => self
                    .linked
                    .iter()
                    .copied()
                    .filter(|kind| *kind == Unsupported::Tables || OF_NOTES.contains(kind))
                    .collect(),
                Relationships::Dropped => BTreeSet::new(),
            },
            // An element kept as the file had it goes on reading them.
            several_sheets: self.several_sheets,
        }
    }

    // Compared source by source: an element written without, such as a slicer list, is lost
    // even while the relationships still point at parts of the same kind.
    fn lost_in(&self, after: &Owned) -> BTreeSet<Unsupported> {
        let images_lost = self.images_beside_notes && !after.images_beside_notes;
        self.elements
            .difference(&after.elements)
            .chain(self.linked.difference(&after.linked))
            .copied()
            .chain(images_lost.then_some(Unsupported::Images))
            .collect()
    }
}

// What a sheet's relationships can point at, whether the reader lists the relationship or
// not. Everything else lives in parts a patch save copies whole.
const LINKABLE: [Unsupported; 9] = [
    Unsupported::Images,
    Unsupported::Charts,
    Unsupported::PivotTables,
    Unsupported::Comments,
    Unsupported::Tables,
    Unsupported::Hyperlinks,
    Unsupported::Slicers,
    Unsupported::QueryTables,
    Unsupported::PrinterSettings,
];

// Those whose parts nothing but a sheet can show.
const SHOWN_BY_SHEETS: [Unsupported; 5] = [
    Unsupported::Images,
    Unsupported::Charts,
    Unsupported::PivotTables,
    Unsupported::Comments,
    Unsupported::PrinterSettings,
];

// The drawing that shows the notes counts as an image, and beside the notes kept on their own
// there is no other.
const OF_NOTES: [Unsupported; 2] = [Unsupported::Comments, Unsupported::Images];

// A cell reference rides on a drawing or a hyperlink, whose kind reports its loss.
fn kind_of(link: SheetLink) -> Option<Unsupported> {
    match link {
        SheetLink::Drawing | SheetLink::Image => Some(Unsupported::Images),
        SheetLink::Chart => Some(Unsupported::Charts),
        SheetLink::PivotTable => Some(Unsupported::PivotTables),
        SheetLink::Comments => Some(Unsupported::Comments),
        SheetLink::Table => Some(Unsupported::Tables),
        SheetLink::Hyperlink => Some(Unsupported::Hyperlinks),
        SheetLink::PrinterSettings => Some(Unsupported::PrinterSettings),
        SheetLink::CellReference => None,
    }
}

impl Held {
    // `found` holds every kind found in a part, by the part's name in the archive. Names are
    // compared without case, as the package format and the relationships reader do.
    pub(crate) fn of(found: &[(String, Unsupported)], layout: &PackageLayout) -> Held {
        let mut by_part: HashMap<String, BTreeSet<Unsupported>> = HashMap::new();
        for (name, kind) in found {
            by_part
                .entry(name.to_ascii_lowercase())
                .or_default()
                .insert(*kind);
        }
        let worksheets: HashSet<String> = layout
            .worksheets
            .iter()
            .map(|part| part.to_ascii_lowercase())
            .collect();
        let book: BTreeSet<Unsupported> = by_part
            .iter()
            .filter(|(name, _)| !worksheets.contains(*name))
            .flat_map(|(_, kinds)| kinds.iter().copied())
            .collect();
        let sheets = layout
            .worksheets
            .iter()
            .zip(&layout.sheet_links)
            .map(|(part, links)| Owned {
                elements: by_part
                    .get(&part.to_ascii_lowercase())
                    .cloned()
                    .unwrap_or_default(),
                linked: match links {
                    SheetLinks::Known(links) => links.iter().filter_map(|l| kind_of(*l)).collect(),
                    // Whatever the other parts hold that a sheet can point at may hang off it.
                    SheetLinks::Unknown => book
                        .iter()
                        .copied()
                        .filter(|kind| LINKABLE.contains(kind))
                        .collect(),
                },
                several_sheets: false,
                images_beside_notes: false,
            })
            .collect();
        // What a sheet with unknown links shows may be in parts no kind was found in.
        let owners = match layout.sheet_links.contains(&SheetLinks::Unknown) {
            true => LinkOwners::OthersToo,
            false => layout.link_owners,
        };
        let image_parts = found
            .iter()
            .filter(|(_, kind)| *kind == Unsupported::Images)
            .map(|(name, _)| name.to_ascii_lowercase())
            .collect();
        Held {
            book,
            sheets,
            owners,
            image_parts,
        }
    }

    pub(crate) fn all(&self) -> BTreeSet<Unsupported> {
        self.sheets
            .iter()
            .flat_map(Owned::all)
            .chain(self.book.iter().copied())
            .collect()
    }

    pub(crate) fn of_sheet(&self, index: usize) -> BTreeSet<Unsupported> {
        self.sheets.get(index).map(Owned::all).unwrap_or_default()
    }

    // A file a full save wrote holds only the elements it wrote, by sheet.
    pub(crate) fn written_whole(elements: Vec<BTreeSet<Unsupported>>) -> Held {
        Held {
            book: BTreeSet::new(),
            sheets: elements
                .into_iter()
                .map(|elements| Owned {
                    elements,
                    ..Owned::default()
                })
                .collect(),
            owners: LinkOwners::Worksheets,
            image_parts: BTreeSet::new(),
        }
    }

    // With each sheet where `origins` puts the one it was. A new one holds nothing yet, but can
    // be a copy of any.
    pub(crate) fn arranged(&self, origins: &[Option<usize>]) -> Held {
        let new = Owned {
            several_sheets: self.sheets.iter().any(|owned| owned.several_sheets),
            ..Owned::default()
        };
        Held {
            book: self.book.clone(),
            sheets: arranged(&self.sheets, origins, new),
            owners: self.owners,
            image_parts: self.image_parts.clone(),
        }
    }

    pub(crate) fn images_only_in(&self, note_drawings: &BTreeSet<String>) -> bool {
        !self.image_parts.is_empty()
            && self
                .image_parts
                .iter()
                .all(|part| note_drawings.contains(part))
            && self
                .sheets
                .iter()
                .all(|owned| !owned.elements.contains(&Unsupported::Images))
    }

    pub(crate) fn with_external_links(mut self) -> Held {
        self.book.insert(Unsupported::ExternalLinks);
        self
    }

    pub(crate) fn note_parts_added(&mut self, index: usize, drawing: &str) {
        if let Some(owned) = self.sheets.get_mut(index) {
            owned.images_beside_notes |= owned.linked.contains(&Unsupported::Images);
            owned.linked.extend(OF_NOTES);
        }
        self.book.extend(OF_NOTES);
        self.image_parts.insert(drawing.to_ascii_lowercase());
    }

    pub(crate) fn in_other_parts(&self, kind: Unsupported) -> bool {
        self.book.contains(&kind)
    }

    // Whether `kind` goes with the worksheets that held it, once none left does.
    pub(crate) fn goes_with_sheets(&self, kind: Unsupported) -> bool {
        match SHOWN_BY_SHEETS.contains(&kind) {
            true => self.owners == LinkOwners::Worksheets,
            false => !self.book.contains(&kind),
        }
    }

    pub(crate) fn has_element(&self, index: usize, kind: Unsupported) -> bool {
        self.sheets
            .get(index)
            .is_some_and(|owned| owned.elements.contains(&kind))
    }

    // The settings of a sheet found an element that the scan of its part could not tell.
    pub(crate) fn element_found(&mut self, index: usize, kind: Unsupported) {
        if let Some(owned) = self.sheets.get_mut(index) {
            owned.elements.insert(kind);
        }
    }

    // The relationships of the sheet may lead to printer settings, and its page setup to none:
    // no save of the sheet can lose them.
    pub(crate) fn printer_settings_unused(&mut self, index: usize) {
        if let Some(owned) = self.sheets.get_mut(index) {
            owned.linked.remove(&Unsupported::PrinterSettings);
        }
    }

    pub(crate) fn several_sheets_found(&mut self, index: usize) {
        if let Some(owned) = self.sheets.get_mut(index) {
            owned.several_sheets = true;
        }
    }

    // For a file written whole with the sheets that `before` held where `origins` tells.
    pub(crate) fn still_reading_several_sheets(
        mut self,
        before: &Held,
        origins: &[Option<usize>],
    ) -> Held {
        let before = before.arranged(origins);
        for (owned, was) in self.sheets.iter_mut().zip(&before.sheets) {
            owned.several_sheets |= was.several_sheets;
        }
        self
    }

    pub(crate) fn reads_several_sheets(&self, index: usize) -> bool {
        self.sheets
            .get(index)
            .is_some_and(|owned| owned.several_sheets)
    }

    pub(crate) fn linked(&self, index: usize) -> BTreeSet<Unsupported> {
        self.sheets
            .get(index)
            .map(|owned| owned.linked.clone())
            .unwrap_or_default()
    }

    pub(crate) fn links_to(&self, index: usize, kind: Unsupported) -> bool {
        self.sheets
            .get(index)
            .is_some_and(|owned| owned.linked.contains(&kind))
    }

    pub(crate) fn any_sheet_links_to(&self, kind: Unsupported) -> bool {
        self.sheets.iter().any(|owned| owned.linked.contains(&kind))
    }

    // The save links the tables of the sheet again.
    pub(crate) fn link_tables(&mut self, index: usize) {
        if let Some(owned) = self.sheets.get_mut(index) {
            owned.linked.insert(Unsupported::Tables);
        }
    }

    // Sheet `index` is rewritten with elements that hold `written`, keeping its
    // relationships part or not. Returns what it held and no longer does.
    pub(crate) fn rewrite(
        &mut self,
        index: usize,
        written: BTreeSet<Unsupported>,
        relationships: Relationships,
    ) -> Result<BTreeSet<Unsupported>, EngineError> {
        let owned = self
            .sheets
            .get_mut(index)
            .ok_or_else(|| rejected("a rewritten sheet is not in the file it is written into"))?;
        let after = owned.rewritten(written, relationships);
        let lost = owned.lost_in(&after);
        *owned = after;
        Ok(lost)
    }

    // What `rewrite` would return.
    pub(crate) fn lost_if_rewritten(
        &self,
        index: usize,
        written: BTreeSet<Unsupported>,
        relationships: Relationships,
    ) -> BTreeSet<Unsupported> {
        self.sheets
            .get(index)
            .map(|owned| owned.lost_in(&owned.rewritten(written, relationships)))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use zenkai_xlsx_reader::{NamesPlace, PartNames, SharedStrings, StyleCounts, StylesShape};

    use super::*;

    fn layout(sheet_links: Vec<SheetLinks>) -> PackageLayout {
        PackageLayout {
            worksheets: (1..=sheet_links.len())
                .map(|n| format!("xl/worksheets/sheet{n}.xml"))
                .collect(),
            shared_strings: SharedStrings::Absent,
            styles: StyleCounts {
                num_fmts: 0,
                fonts: 1,
                fills: 2,
                borders: 1,
                cell_style_xfs: 1,
                cell_xfs: 1,
                cell_styles: 1,
                dxfs: 0,
                shape: StylesShape::Appendable,
            },
            part_names: PartNames::Unique,
            names_place: NamesPlace::Found,
            sheet_links,
            link_owners: LinkOwners::Worksheets,
            shared_formulas: Vec::new(),
            text_runs: Default::default(),
            refused_values: Vec::new(),
        }
    }

    fn found() -> Vec<(String, Unsupported)> {
        [
            ("xl/worksheets/sheet1.xml", Unsupported::SheetProtection),
            ("xl/pivotTables/pivotTable1.xml", Unsupported::PivotTables),
            ("xl/vbaProject.bin", Unsupported::Macros),
        ]
        .map(|(name, kind)| (name.to_string(), kind))
        .to_vec()
    }

    fn set(kinds: &[Unsupported]) -> BTreeSet<Unsupported> {
        kinds.iter().copied().collect()
    }

    #[test]
    fn a_rewritten_sheet_loses_only_what_it_is_written_without() {
        let pivot = SheetLinks::Known(set_of_links(&[SheetLink::PivotTable]));
        let none = SheetLinks::Known(BTreeSet::new());
        let mut held = Held::of(&found(), &layout(vec![none, pivot]));
        assert!(held.links_to(1, Unsupported::PivotTables));
        assert!(!held.links_to(0, Unsupported::PivotTables));
        assert!(
            held.rewrite(1, BTreeSet::new(), Relationships::Kept)
                .unwrap()
                .is_empty()
        );
        let protection = set(&[Unsupported::SheetProtection]);
        assert!(
            held.rewrite(0, protection, Relationships::Kept)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            held.rewrite(0, BTreeSet::new(), Relationships::Kept)
                .unwrap(),
            set(&[Unsupported::SheetProtection])
        );
        assert_eq!(
            held.rewrite(1, BTreeSet::new(), Relationships::Dropped)
                .unwrap(),
            set(&[Unsupported::PivotTables])
        );
        assert!(
            held.rewrite(2, BTreeSet::new(), Relationships::Kept)
                .is_err()
        );
        assert!(!held.links_to(1, Unsupported::PivotTables));
        assert_eq!(
            held.all(),
            set(&[Unsupported::PivotTables, Unsupported::Macros])
        );
    }

    #[test]
    fn part_names_match_without_case() {
        let found = [(
            "XL/Worksheets/Sheet1.xml".to_string(),
            Unsupported::SheetProtection,
        )];
        let mut held = Held::of(&found, &layout(vec![SheetLinks::Known(BTreeSet::new())]));
        assert_eq!(
            held.rewrite(0, BTreeSet::new(), Relationships::Kept)
                .unwrap(),
            set(&[Unsupported::SheetProtection])
        );
        assert_eq!(held.all(), BTreeSet::new());
    }

    #[test]
    fn a_sheet_with_unknown_links_may_own_any_part_a_sheet_can_point_at() {
        let mut found = found();
        found.extend(
            [
                ("xl/workbook.xml", Unsupported::WorkbookProtection),
                ("xl/connections.xml", Unsupported::Connections),
                ("xl/slicers/slicer1.xml", Unsupported::Slicers),
            ]
            .map(|(name, kind)| (name.to_string(), kind)),
        );
        let mut held = Held::of(&found, &layout(vec![SheetLinks::Unknown]));
        assert_eq!(
            held.rewrite(0, BTreeSet::new(), Relationships::Dropped)
                .unwrap(),
            set(&[
                Unsupported::PivotTables,
                Unsupported::SheetProtection,
                Unsupported::Slicers
            ])
        );
        assert!(held.all().contains(&Unsupported::WorkbookProtection));
    }

    #[test]
    fn an_element_written_without_is_lost_while_its_relationships_stay() {
        let found = [
            ("xl/worksheets/sheet1.xml".to_string(), Unsupported::Slicers),
            ("xl/slicers/slicer1.xml".to_string(), Unsupported::Slicers),
        ];
        let mut held = Held::of(&found, &layout(vec![SheetLinks::Unknown]));
        assert_eq!(
            held.rewrite(0, BTreeSet::new(), Relationships::Kept)
                .unwrap(),
            set(&[Unsupported::Slicers])
        );
        assert_eq!(held.all(), set(&[Unsupported::Slicers]));
    }

    #[test]
    fn a_rewritten_sheet_keeps_its_printer_settings_while_its_page_setup_does() {
        let found = [(
            "xl/printerSettings/printerSettings1.bin".to_string(),
            Unsupported::PrinterSettings,
        )];
        let printer = SheetLinks::Known(set_of_links(&[SheetLink::PrinterSettings]));
        let read = Held::of(&found, &layout(vec![printer]));
        let settings = set(&[Unsupported::PrinterSettings]);
        let none = BTreeSet::new();

        let mut held = read.clone();
        for (written, lost) in [
            (&settings, &none),
            (&settings, &none),
            (&none, &settings),
            (&none, &none),
        ] {
            let told = held.rewrite(0, written.clone(), Relationships::Kept);
            assert_eq!(told.unwrap(), *lost);
            assert_eq!(held.all(), settings);
        }

        let mut held = read.clone();
        held.rewrite(0, settings.clone(), Relationships::Kept)
            .unwrap();
        let told = held.rewrite(0, none.clone(), Relationships::Dropped);
        assert_eq!(told.unwrap(), settings);

        let mut unused = read;
        unused.printer_settings_unused(0);
        assert_eq!(unused.all(), settings);
        let told = unused.rewrite(0, none.clone(), Relationships::Kept);
        assert_eq!(told.unwrap(), none);
    }

    #[test]
    fn a_sheet_that_loses_its_tables_still_links_its_notes() {
        let links = set_of_links(&[SheetLink::Comments, SheetLink::Drawing, SheetLink::Table]);
        let mut held = Held::of(&[], &layout(vec![SheetLinks::Known(links)]));
        let mut rewrite = |relationships| {
            held.rewrite(0, BTreeSet::new(), relationships)
                .unwrap()
                .into_iter()
                .collect::<Vec<_>>()
        };
        assert_eq!(rewrite(Relationships::NotesAndTables), []);
        assert_eq!(rewrite(Relationships::NotesOnly), [Unsupported::Tables]);
        assert_eq!(rewrite(Relationships::NotesOnly), []);
        assert_eq!(
            held.linked(0),
            set(&[Unsupported::Comments, Unsupported::Images])
        );
    }

    #[test]
    fn a_file_written_whole_loses_nothing_when_a_sheet_is_rewritten() {
        let mut held = Held::written_whole(vec![BTreeSet::new(); 2]);
        assert!(
            held.rewrite(1, BTreeSet::new(), Relationships::Dropped)
                .unwrap()
                .is_empty()
        );
        assert!(held.all().is_empty());
        assert!(
            held.rewrite(2, BTreeSet::new(), Relationships::Dropped)
                .is_err()
        );
    }

    #[test]
    fn a_sheet_written_again_may_still_read_several_sheets() {
        let marked = |held: &Held| [0, 1, 2].map(|index| held.reads_several_sheets(index));
        let mut held = Held::written_whole(vec![BTreeSet::new(); 2]);
        held.several_sheets_found(1);
        for index in [0, 1] {
            held.rewrite(index, BTreeSet::new(), Relationships::Dropped)
                .unwrap();
        }
        assert_eq!(marked(&held), [false, true, false]);
        // The last one is new.
        let origins = [Some(1), Some(0), None];
        assert_eq!(marked(&held.arranged(&origins)), [true, false, true]);
        let whole = Held::written_whole(vec![BTreeSet::new(); 3]);
        assert_eq!(marked(&whole), [false; 3]);
        let whole = whole.still_reading_several_sheets(&held, &origins);
        assert_eq!(marked(&whole), [true, false, true]);
        let unmarked = Held::written_whole(vec![BTreeSet::new(); 2]);
        assert_eq!(marked(&unmarked.arranged(&origins)), [false; 3]);
    }

    #[test]
    fn a_file_written_whole_still_holds_the_validations_written() {
        let validations = set(&[Unsupported::DataValidation]);
        let mut held = Held::written_whole(vec![validations.clone(), BTreeSet::new()]);
        assert_eq!(held.all(), validations);
        assert!(held.has_element(0, Unsupported::DataValidation));
        assert!(!held.has_element(1, Unsupported::DataValidation));
        assert!(!held.in_other_parts(Unsupported::DataValidation));
        let lost = held.rewrite(0, BTreeSet::new(), Relationships::Dropped);
        assert_eq!(lost.unwrap(), validations);
    }

    #[test]
    fn a_cell_reference_is_reported_through_what_carries_it() {
        let links = set_of_links(&[
            SheetLink::Drawing,
            SheetLink::Hyperlink,
            SheetLink::CellReference,
        ]);
        let mut held = Held::of(&[], &layout(vec![SheetLinks::Known(links)]));
        assert_eq!(
            held.rewrite(0, BTreeSet::new(), Relationships::Dropped)
                .unwrap(),
            set(&[Unsupported::Images, Unsupported::Hyperlinks])
        );
    }

    fn set_of_links(links: &[SheetLink]) -> BTreeSet<SheetLink> {
        links.iter().copied().collect()
    }
}
