// How many results the rules evaluated by this thread have offered, kept or not.
#[cfg(test)]
pub(crate) mod offered {
    use std::cell::Cell;

    thread_local! {
        static OFFERED: Cell<usize> = const { Cell::new(0) };
    }

    pub(crate) fn count() {
        OFFERED.with(|total| total.set(total.get() + 1));
    }

    pub(crate) fn take() -> usize {
        OFFERED.with(|total| total.replace(0))
    }
}
