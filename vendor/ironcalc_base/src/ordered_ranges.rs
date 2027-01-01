// What the tests need to compare an evaluation that keeps ordered ranges with one that does not.
pub(crate) struct OrderedRanges {
    pub(crate) built: u32,
}

impl OrderedRanges {
    pub(crate) fn new() -> OrderedRanges {
        OrderedRanges { built: 0 }
    }

    pub(crate) fn set_enabled(&mut self, _enabled: bool) {}
}
