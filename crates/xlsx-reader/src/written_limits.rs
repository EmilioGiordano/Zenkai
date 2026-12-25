use crate::ReadError;
use crate::stream::{Budgets, local_part, name_end, whole_too_big};
use crate::string_items::ItemEnds;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WrittenPart {
    Worksheet,
    SharedStrings,
    Other,
}

// Watches a part a save wrote, as it is inflated to be verified, for what makes an open
// refuse it. The open holds most parts whole; it streams the rows of a worksheet and keeps
// what follows them, and reads the shared strings a piece at a time.
pub(crate) enum OpenLimits<'p> {
    Within,
    Items(ItemEnds<'p>),
    AfterRows(SheetTail),
    Refused(ReadError),
}

impl<'p> OpenLimits<'p> {
    // Charges the part as the open will and refuses at once what its size alone decides.
    pub(crate) fn admit(
        part: &'p str,
        kind: WrittenPart,
        size: u64,
        budgets: &Budgets,
    ) -> Result<OpenLimits<'p>, ReadError> {
        let cap = budgets.whole_cap();
        match kind {
            WrittenPart::Worksheet => budgets.admit_to_total(size)?,
            WrittenPart::SharedStrings => budgets.admit_written(part, size)?,
            WrittenPart::Other => {
                budgets.admit_written(part, size)?;
                if size > cap {
                    return Err(whole_too_big(part, cap));
                }
            }
        }
        Ok(match (kind, size.checked_sub(cap)) {
            (WrittenPart::SharedStrings, Some(1..)) => OpenLimits::Items(ItemEnds::new(part, cap)),
            (WrittenPart::Worksheet, Some(past @ 1..)) => {
                OpenLimits::AfterRows(SheetTail::new(past))
            }
            _ => OpenLimits::Within,
        })
    }

    pub(crate) fn push(&mut self, chunk: &[u8]) {
        match self {
            OpenLimits::Within | OpenLimits::Refused(_) => {}
            OpenLimits::AfterRows(tail) => tail.push(chunk),
            OpenLimits::Items(ends) => {
                if let Err(error) = ends.push(chunk) {
                    *self = OpenLimits::Refused(error);
                }
            }
        }
    }

    pub(crate) fn finish(self, part: &str, budgets: &Budgets) -> Result<(), ReadError> {
        match self {
            OpenLimits::Refused(error) => Err(error),
            OpenLimits::AfterRows(tail) if !tail.found => {
                Err(whole_too_big(part, budgets.whole_cap()))
            }
            OpenLimits::Within | OpenLimits::Items(_) | OpenLimits::AfterRows(_) => Ok(()),
        }
    }
}

// Whether a sheetData tag starts in the last bytes of a worksheet, as many as the open may
// keep whole: what follows the rows then fits. The bytes before them are not looked at.
pub(crate) struct SheetTail {
    skip: u64,
    // The last tag of the previous chunk, from its '<', when its name was cut.
    cut: Vec<u8>,
    found: bool,
}

// Longer than any tag name a save writes, so `cut` never grows with the file.
const MAX_CUT_BYTES: usize = 1024;

impl SheetTail {
    fn new(skip: u64) -> SheetTail {
        SheetTail {
            skip,
            cut: Vec::new(),
            found: false,
        }
    }

    fn push(&mut self, chunk: &[u8]) {
        let skipped = self.skip.min(chunk.len() as u64);
        self.skip -= skipped;
        let chunk = &chunk[skipped as usize..];
        if self.found || chunk.is_empty() {
            return;
        }
        let mut window = std::mem::take(&mut self.cut);
        window.extend_from_slice(chunk);
        let mut from = 0;
        while let Some(length) = window[from..].iter().position(|byte| *byte == b'<') {
            let at = from + length;
            from = at + 1;
            let rest = &window[from..];
            let name = rest.strip_prefix(b"/").unwrap_or(rest);
            match name_end(name) {
                Some(end) if local_part(&name[..end]) == b"sheetData" => {
                    self.found = true;
                    return;
                }
                Some(_) => {}
                None if window.len() - at <= MAX_CUT_BYTES => {
                    self.cut = window[at..].to_vec();
                    return;
                }
                None => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::CellBudget;

    const CAP: u64 = 100;

    fn accepted(part: &str, kind: WrittenPart, xml: &str, step: usize) -> Result<(), ReadError> {
        let budgets = Budgets::with_whole_cap(CellBudget::max_cells_for_test(u64::MAX), CAP);
        let mut limits = OpenLimits::admit(part, kind, xml.len() as u64, &budgets)?;
        for chunk in xml.as_bytes().chunks(step) {
            limits.push(chunk);
        }
        limits.finish(part, &budgets)
    }

    fn assert_refused(result: Result<(), ReadError>) {
        let error = result.unwrap_err();
        assert!(matches!(error, ReadError::Unsafe(_)), "{error}");
        assert!(error.to_string().contains("kept whole"), "{error}");
    }

    #[test]
    fn a_part_the_open_holds_whole_must_fit() {
        for part in ["xl/styles.xml", "xl/workbook.xml", "xl/comments1.xml"] {
            let kind = WrittenPart::Other;
            accepted(part, kind, &"a".repeat(100), 7).unwrap();
            assert_refused(accepted(part, kind, &"a".repeat(101), 7));
        }
    }

    #[test]
    fn shared_strings_may_pass_the_cap_but_not_one_item() {
        let part = "xl/sharedStrings.xml";
        let kind = WrittenPart::SharedStrings;
        let many = format!("<sst>{}</sst>", "<si><t>a</t></si>".repeat(50));
        let long = format!("<sst><si/><si><t>{}</t></si></sst>", "a".repeat(100));
        for step in [1, 7, 64, 1_000] {
            accepted(part, kind, &many, step).unwrap();
            let error = accepted(part, kind, &long, step).unwrap_err();
            assert!(error.to_string().contains("shorten it"), "{error}");
        }
    }

    #[test]
    fn shared_strings_past_the_cap_must_start_their_items_early() {
        const HEAD_BYTES: usize = 64 * 1024;
        let part = "xl/sharedStrings.xml";
        let cap = 2 * HEAD_BYTES as u64;
        let check = |head: usize| {
            let filler = "x".repeat(head - "<!---->".len() - "<sst>".len());
            let items = "<si><t>a</t></si>".repeat(10_000);
            let xml = format!("<!--{filler}--><sst>{items}</sst>");
            let budgets = Budgets::with_whole_cap(CellBudget::max_cells_for_test(u64::MAX), cap);
            let size = xml.len() as u64;
            let mut limits =
                OpenLimits::admit(part, WrittenPart::SharedStrings, size, &budgets).unwrap();
            limits.push(xml.as_bytes());
            limits.finish(part, &budgets)
        };
        check(HEAD_BYTES).unwrap();
        let error = check(HEAD_BYTES + 1).unwrap_err();
        assert!(
            error.to_string().contains("before its first item"),
            "{error}"
        );
    }

    #[test]
    fn a_worksheet_may_pass_the_cap_but_not_what_follows_its_rows() {
        let part = "xl/worksheets/sheet1.xml";
        let kind = WrittenPart::Worksheet;
        let rows = "<row><c><v>1</v></c></row>".repeat(20);
        let merges = "<mergeCell/>".repeat(20);
        for step in [1, 7, 64, 1_000] {
            for (open, close) in [
                ("<sheetData>", "</sheetData>"),
                ("<x:sheetData >", "</x:sheetData >"),
            ] {
                let short = format!("<worksheet>{open}{rows}{close}<a/></worksheet>");
                accepted(part, kind, &short, step).unwrap();
                let long = format!("<worksheet>{open}{rows}{close}{merges}</worksheet>");
                assert_refused(accepted(part, kind, &long, step));
            }
            let empty = format!("<worksheet>{rows}<sheetData/></worksheet>");
            accepted(part, kind, &empty, step).unwrap();
            let named = format!("<worksheet>{rows}/sheetData sheetData></worksheet>");
            assert_refused(accepted(part, kind, &named, step));
        }
    }
}
