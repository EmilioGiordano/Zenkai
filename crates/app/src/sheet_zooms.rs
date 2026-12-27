use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use zenkai_engine::{Engine, Workbook};
use zenkai_types::{SheetId, SheetZoom};

use crate::document::write_after_readers;

// The zooms chosen while a job held the workbook, by sheet key. Whoever gets the workbook for
// writing first takes them all: the window, or the job that is about to save it.
#[derive(Clone, Debug, Default)]
pub struct WaitingZooms(Arc<Mutex<Vec<(u32, SheetZoom)>>>);

impl WaitingZooms {
    // Held only to move a few entries, never while a workbook is waited for.
    fn lock(&self) -> MutexGuard<'_, Vec<(u32, SheetZoom)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    fn push(&self, key: u32, zoom: SheetZoom) {
        let mut waiting = self.lock();
        waiting.retain(|(waits, _)| *waits != key);
        waiting.push((key, zoom));
    }

    pub fn give_to(&self, workbook: &mut Workbook) {
        for (key, zoom) in self.lock().drain(..) {
            workbook.set_zoom(key, zoom);
        }
    }

    // For a job in the background: it waits for whoever is reading the workbook.
    pub fn settle(&self, shared: &RwLock<Workbook>) {
        if !self.is_empty() {
            self.give_to(&mut write_after_readers(shared));
        }
    }
}

// The zoom of every sheet, by position, kept beside the workbook so a sheet is shown at its own
// also while a job holds the workbook.
#[derive(Debug)]
pub struct SheetZooms {
    sheets: Vec<(Option<u32>, SheetZoom)>,
    waiting: WaitingZooms,
}

impl SheetZooms {
    pub fn read(workbook: &Workbook) -> SheetZooms {
        SheetZooms {
            sheets: sheets_of(workbook),
            waiting: WaitingZooms::default(),
        }
    }

    // The sheets as they are now, with the zooms the workbook does not have yet.
    pub fn reread(&self, workbook: &Workbook) -> SheetZooms {
        let mut sheets = sheets_of(workbook);
        self.waiting.lock().retain(|(key, zoom)| {
            let sheet = sheets.iter_mut().find(|(found, _)| *found == Some(*key));
            sheet.map(|(_, shown)| *shown = *zoom).is_some()
        });
        SheetZooms {
            sheets,
            waiting: self.waiting.clone(),
        }
    }

    pub fn of(&self, sheet: SheetId) -> SheetZoom {
        usize::try_from(sheet.0)
            .ok()
            .and_then(|index| self.sheets.get(index))
            .map_or_else(SheetZoom::default, |(_, zoom)| *zoom)
    }

    pub fn all(&self) -> Vec<SheetZoom> {
        self.sheets.iter().map(|(_, zoom)| *zoom).collect()
    }

    pub fn waiting(&self) -> &WaitingZooms {
        &self.waiting
    }

    pub fn set(&mut self, sheet: SheetId, zoom: SheetZoom) {
        if let Some((key, shown)) = usize::try_from(sheet.0)
            .ok()
            .and_then(|index| self.sheets.get_mut(index))
        {
            *shown = zoom;
            if let Some(key) = key {
                self.waiting.push(*key, zoom);
            }
        }
    }
}

fn sheets_of(workbook: &Workbook) -> Vec<(Option<u32>, SheetZoom)> {
    workbook
        .sheets()
        .iter()
        .map(|sheet| (workbook.sheet_key(sheet.id), workbook.zoom(sheet.id)))
        .collect()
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
    use std::sync::{Arc, RwLock};
    use std::time::{Duration, Instant};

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
        let zooms = zooms.reread(&book);
        assert_eq!(zooms.all(), [zoom(70), zoom(100)]);
        assert!(!zooms.waiting().is_empty());
        zooms.waiting().give_to(&mut book);
        assert!(zooms.waiting().is_empty());
        assert_eq!(book.zoom(SheetId(0)), zoom(70));
    }

    #[test]
    fn a_job_waits_for_the_reader_and_takes_the_last_zoom_chosen() {
        let shared = Arc::new(RwLock::new(two_sheets()));
        let mut zooms = SheetZooms::read(&shared.read().unwrap());
        let reading = shared.read().unwrap();
        zooms.set(SheetId(0), zoom(70));
        let job = {
            let (waiting, shared) = (zooms.waiting().clone(), Arc::clone(&shared));
            std::thread::spawn(move || waiting.settle(&shared))
        };
        zooms.set(SheetId(0), zoom(80));
        let read_until = Instant::now() + Duration::from_millis(100);
        while Instant::now() < read_until {
            assert!(shared.try_read().is_ok(), "the job keeps other readers out");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(reading.zoom(SheetId(0)), zoom(100));
        drop(reading);
        job.join().unwrap();
        assert!(zooms.waiting().is_empty());
        assert_eq!(shared.read().unwrap().zoom(SheetId(0)), zoom(80));
    }

    #[test]
    fn a_zoom_waiting_for_a_deleted_sheet_is_forgotten() {
        let mut book = two_sheets();
        let mut zooms = SheetZooms::read(&book);
        zooms.set(SheetId(1), zoom(70));
        book.delete_sheet(SheetId(1)).unwrap();
        let zooms = zooms.reread(&book);
        assert_eq!(zooms.all(), [zoom(100)]);
        assert!(zooms.waiting().is_empty());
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
