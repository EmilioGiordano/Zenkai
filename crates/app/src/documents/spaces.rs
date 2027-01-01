use std::path::PathBuf;

use zenkai_grid::ViewState;
use zenkai_types::{SheetId, WorkbookId};

use super::Documents;
use crate::entry::{Entry, Link, LinkStatus, Slot};
use crate::space_appearance::{NewSpaceColor, SpaceOverride};
use crate::spaces::{Neighbour, SpaceColor, SpaceId, Spaces};
use crate::text_document::{DocumentKind, ViewMode};

impl Documents {
    pub fn spaces(&self) -> &Spaces {
        &self.spaces
    }

    pub fn members(&self, space: SpaceId) -> impl Iterator<Item = Entry<'_>> {
        self.entries().filter(move |entry| entry.space() == space)
    }

    pub fn add_space(&mut self, name: &str, color: NewSpaceColor) -> SpaceId {
        self.spaces.add_for_user(name, color)
    }

    pub fn rename_space(&mut self, id: SpaceId, name: &str) -> bool {
        self.spaces.rename(id, name)
    }

    pub fn is_saved(&self, id: WorkbookId) -> bool {
        self.entry(id).is_some_and(|entry| entry.path().is_some())
    }

    pub fn set_space_color(&mut self, id: SpaceId, color: SpaceColor) {
        self.spaces.set_color(id, color);
    }

    pub fn set_space_appearance(&mut self, id: SpaceId, appearance: SpaceOverride) {
        self.spaces.set_appearance(id, appearance);
    }

    pub fn toggle_space(&mut self, id: SpaceId) {
        self.spaces.toggle(id);
    }

    pub fn expand_space(&mut self, id: SpaceId, expanded: bool) {
        self.spaces.expand(id, expanded);
    }

    // Its entries are never closed: they go to the neighbouring space.
    pub fn delete_space(&mut self, id: SpaceId) -> bool {
        let Some(heir) = self.spaces.remove(id) else {
            return false;
        };
        if let Some(active) = self.active.as_deref_mut().filter(|a| a.space == id) {
            active.space = heir;
        }
        if self.empty_space == id {
            self.empty_space = heir;
        }
        self.before
            .iter_mut()
            .chain(self.after.iter_mut())
            .filter(|slot| slot.as_entry().space() == id)
            .for_each(|slot| slot.set_space(heir));
        true
    }

    // A file that appeared in the agent's folder, listed in the current space without loading it.
    pub fn add_link(&mut self, path: PathBuf, size: Option<u64>, mode: ViewMode) -> WorkbookId {
        let id = self.take_id();
        let kind = DocumentKind::of(&path);
        self.after.push(Slot::Link(Box::new(Link {
            id,
            space: self.current_space(),
            untitled: 0,
            path: Some(path),
            recovery: None,
            dirty: false,
            read_only: false,
            unsupported: Vec::new(),
            copy_lacks: None,
            sheet: SheetId(0),
            view: ViewState::default(),
            size,
            status: LinkStatus::NotLoaded,
            recovery_lost: false,
            origin: None,
            kind,
            mode,
            csv: None,
            base: None,
            pdf: Default::default(),
            text_zoom: Default::default(),
            rested: None,
        })));
        id
    }

    pub fn move_to_space(&mut self, id: WorkbookId, space: SpaceId) -> bool {
        self.spaces.get(space).is_some() && self.set_space(id, space)
    }

    pub fn shift_space(&mut self, id: WorkbookId, side: Neighbour) -> bool {
        let Some(current) = self.entry(id).map(Entry::space) else {
            return false;
        };
        match self.spaces.neighbour(current, side) {
            Some(target) => self.move_to_space(id, target),
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::*;
    use super::*;

    fn member_names(documents: &Documents, space: SpaceId) -> Vec<String> {
        documents.members(space).map(Entry::name).collect()
    }

    #[test]
    fn a_new_document_joins_the_space_of_the_one_before_it() {
        let mut documents = busy();
        let second = documents.add_space("Q3", NewSpaceColor::None);
        let first = documents.active_id().unwrap();
        documents.move_to_space(first, second);
        open_file(&mut documents, "a.xlsx");
        assert_eq!(member_names(&documents, second), ["Book1", "a.xlsx"]);
    }

    #[test]
    fn moving_changes_the_space_without_touching_the_order_of_documents() {
        let mut documents = busy();
        let q3 = documents.add_space("Q3", NewSpaceColor::None);
        let a = open_file(&mut documents, "a.xlsx");
        open_file(&mut documents, "b.xlsx");
        assert!(documents.move_to_space(a, q3));
        assert_eq!(member_names(&documents, q3), ["a.xlsx"]);
        assert_eq!(names(&documents), ["Book1", "a.xlsx", "b.xlsx"]);
        assert!(!documents.move_to_space(a, SpaceId(99)));
        assert!(!documents.move_to_space(WorkbookId(99), q3));
    }

    #[test]
    fn shifting_moves_to_the_neighbouring_space_and_stops_at_the_ends() {
        let mut documents = documents();
        let first = documents.spaces().first();
        let second = documents.add_space("Q3", NewSpaceColor::None);
        let id = documents.active_id().unwrap();
        assert!(!documents.shift_space(id, Neighbour::Previous));
        assert!(documents.shift_space(id, Neighbour::Next));
        assert_eq!(documents.active().unwrap().space, second);
        assert!(!documents.shift_space(id, Neighbour::Next));
        assert!(documents.shift_space(id, Neighbour::Previous));
        assert_eq!(documents.active().unwrap().space, first);
    }

    #[test]
    fn deleting_a_space_keeps_its_documents_in_the_neighbour() {
        let mut documents = documents();
        let first = documents.spaces().first();
        let second = documents.add_space("Q3", NewSpaceColor::None);
        let id = documents.active_id().unwrap();
        documents.move_to_space(id, second);
        assert!(documents.delete_space(second));
        assert_eq!(documents.active().unwrap().space, first);
        assert_eq!(documents.len(), 1);
        assert!(!documents.delete_space(first));
    }
}
