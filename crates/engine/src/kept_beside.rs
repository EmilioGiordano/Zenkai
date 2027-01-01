use std::collections::HashSet;
use std::sync::Arc;

// What an allocator takes for each allocation besides the bytes asked for.
const ALLOCATION_BYTES: usize = 16;

// The bytes kept outside the model for the undo or redo of one of its steps. A text the
// workbook still holds is only shared with it and costs nothing: it is counted for the step
// that made the workbook let go of it, which is the last to hold it.
#[derive(Default)]
pub(crate) struct Weight {
    seen: HashSet<*const u8>,
    bytes: usize,
}

impl Weight {
    pub(crate) fn still_held<'a>(&mut self, texts: impl Iterator<Item = &'a Arc<str>>) {
        self.seen.extend(texts.map(address));
    }

    pub(crate) fn still_held_shared<T: ?Sized>(&mut self, shared: &Arc<T>) {
        self.seen.insert(address(shared));
    }

    pub(crate) fn texts<'a>(&mut self, texts: impl Iterator<Item = &'a Arc<str>>) {
        for text in texts {
            if self.seen.insert(address(text)) {
                self.allocation(text.len());
            }
        }
    }

    pub(crate) fn shared<T: ?Sized>(&mut self, shared: &Arc<T>, weigh: impl FnOnce(&mut Weight)) {
        if self.seen.insert(address(shared)) {
            weigh(self);
        }
    }

    pub(crate) fn string(&mut self, text: &String) {
        self.allocation(text.capacity());
    }

    pub(crate) fn list<T>(&mut self, list: &Vec<T>) {
        self.allocation(list.capacity() * size_of::<T>());
    }

    pub(crate) fn allocation(&mut self, bytes: usize) {
        if bytes > 0 {
            self.bytes += bytes + ALLOCATION_BYTES;
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }
}

fn address<T: ?Sized>(shared: &Arc<T>) -> *const u8 {
    Arc::as_ptr(shared).cast()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{ALLOCATION_BYTES, Weight};

    #[test]
    fn a_shared_text_counts_once_and_not_while_the_workbook_holds_it() {
        let (held, gone): (Arc<str>, Arc<str>) = ("held".into(), "gone text".into());
        let twice = [Arc::clone(&gone), Arc::clone(&gone), Arc::clone(&held)];
        let mut weight = Weight::default();
        weight.still_held([&held].into_iter());
        weight.texts(twice.iter());
        assert_eq!(weight.bytes(), "gone text".len() + ALLOCATION_BYTES);
    }
}
