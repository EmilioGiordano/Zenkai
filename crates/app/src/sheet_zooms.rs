use zenkai_engine::{Engine, Workbook};
use zenkai_types::{SheetId, SheetZoom};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    InWorkbook,
    // Chosen while a job held the workbook, which does not have it yet.
    Waiting,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    key: Option<u32>,
    zoom: SheetZoom,
    state: State,
}

// The zoom of every sheet, by position, kept beside the workbook so a sheet is shown at its own
// also while a job holds the workbook.
#[derive(Debug)]
pub struct SheetZooms(Vec<Entry>);

impl SheetZooms {
    pub fn read(workbook: &Workbook) -> SheetZooms {
        let entry = |sheet| Entry {
            key: workbook.sheet_key(sheet),
            zoom: workbook.zoom(sheet),
            state: State::InWorkbook,
        };
        SheetZooms(
            workbook
                .sheets()
                .iter()
                .map(|info| entry(info.id))
                .collect(),
        )
    }

    // The sheets as they are now, with the zooms the workbook does not have yet.
    pub fn reread(&self, workbook: &Workbook) -> SheetZooms {
        let mut now = SheetZooms::read(workbook);
        for waiting in self.waiting() {
            if let Some(entry) = now.0.iter_mut().find(|entry| entry.key == waiting.key) {
                *entry = *waiting;
            }
        }
        now
    }

    pub fn of(&self, sheet: SheetId) -> SheetZoom {
        usize::try_from(sheet.0)
            .ok()
            .and_then(|index| self.0.get(index))
            .map_or_else(SheetZoom::default, |entry| entry.zoom)
    }

    pub fn all(&self) -> Vec<SheetZoom> {
        self.0.iter().map(|entry| entry.zoom).collect()
    }

    pub fn set(&mut self, sheet: SheetId, zoom: SheetZoom) {
        if let Some(entry) = usize::try_from(sheet.0)
            .ok()
            .and_then(|index| self.0.get_mut(index))
        {
            entry.zoom = zoom;
            entry.state = State::Waiting;
        }
    }

    fn waiting(&self) -> impl Iterator<Item = &Entry> {
        self.0.iter().filter(|entry| entry.state == State::Waiting)
    }

    pub fn has_waiting(&self) -> bool {
        self.waiting().next().is_some()
    }

    pub fn write_to(&self, workbook: &mut Workbook) {
        for entry in self.waiting() {
            if let Some(key) = entry.key {
                workbook.set_zoom(key, entry.zoom);
            }
        }
    }

    pub fn written(&mut self) {
        for entry in &mut self.0 {
            entry.state = State::InWorkbook;
        }
    }
}

// Gives a workbook that comes back to memory the zooms it had when it left. A file whose sheets
// are others now keeps its own.
pub fn put_back(workbook: &mut Workbook, zooms: &[SheetZoom]) {
    let sheets = workbook.sheets();
    if sheets.len() != zooms.len() {
        return;
    }
    for (sheet, zoom) in sheets.iter().zip(zooms) {
        if let Some(key) = workbook.sheet_key(sheet.id) {
            workbook.set_zoom(key, *zoom);
        }
    }
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{Engine, Workbook};
    use zenkai_types::{SheetId, SheetZoom};

    use super::{SheetZooms, put_back};

    fn zoom(percent: u16) -> SheetZoom {
        SheetZoom::new(percent).unwrap()
    }

    fn two_sheets() -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        book.add_sheet().unwrap();
        book
    }

    #[test]
    fn a_zoom_chosen_while_the_workbook_was_busy_follows_its_sheet() {
        let mut book = two_sheets();
        let mut zooms = SheetZooms::read(&book);
        zooms.set(SheetId(1), zoom(70));
        book.move_sheet(SheetId(1), 0).unwrap();
        let mut zooms = zooms.reread(&book);
        assert_eq!(zooms.all(), [zoom(70), zoom(100)]);
        assert!(zooms.has_waiting());
        zooms.write_to(&mut book);
        zooms.written();
        assert!(!zooms.has_waiting());
        assert_eq!(book.zoom(SheetId(0)), zoom(70));
    }

    #[test]
    fn a_zoom_waiting_for_a_deleted_sheet_is_forgotten() {
        let mut book = two_sheets();
        let mut zooms = SheetZooms::read(&book);
        zooms.set(SheetId(1), zoom(70));
        book.delete_sheet(SheetId(1)).unwrap();
        let zooms = zooms.reread(&book);
        assert_eq!(zooms.all(), [zoom(100)]);
        assert!(!zooms.has_waiting());
    }

    #[test]
    fn zooms_go_back_only_to_a_workbook_with_as_many_sheets() {
        let mut book = two_sheets();
        put_back(&mut book, &[zoom(60)]);
        assert_eq!(book.zoom(SheetId(0)), zoom(100));
        put_back(&mut book, &[zoom(60), zoom(300)]);
        assert_eq!(SheetZooms::read(&book).all(), [zoom(60), zoom(300)]);
    }
}
