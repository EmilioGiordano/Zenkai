// The sheets that some of the checks need, made from any other.

use zenkai_types::Range;

use super::beside::OnTheRows;
use super::{COLUMNS, Case, Command, Content, Header, Place, Width};
use crate::sort_properties::pos;

const MANY_ROWS: usize = 2_500;

impl Case {
    // In the last column of the range, which is then no key and holds no title.
    pub(in crate::sort_properties) fn with_a_number_on_each_row(mut self) -> Case {
        for (index, row) in (0u32..).zip(&mut self.rows) {
            let cells = row
                .cells
                .get_or_insert_with(|| vec![(Content::Blank, None); usize::from(COLUMNS)]);
            cells[usize::from(self.last)] = (Content::Number(1000.0 + f64::from(index)), None);
        }
        self.blank = 0;
        self.key = self.key.min(self.last - 1);
        self.header = Header::Nothing;
        self
    }

    // The same rows over and over, for more than two blocks of the cell store. Few formulas, as
    // each is typed apart.
    pub(in crate::sort_properties) fn over_many_rows(mut self, width: Width) -> Case {
        if let Width::WholeRows = width {
            (self.first, self.last) = (0, COLUMNS - 1);
            self.on_the_rows.clear();
        }
        let rows = std::mem::take(&mut self.rows);
        self.rows = rows.iter().cloned().cycle().take(MANY_ROWS).collect();
        for row in &mut self.rows[rows.len()..] {
            for (content, _) in row.cells.iter_mut().flatten() {
                if matches!(content, Content::Formula(_) | Content::Error(_)) {
                    *content = Content::Number(1.5);
                }
            }
        }
        self.place = Place::Top;
        self
    }

    // Every row that can move does, and the two rows given are blank in the first column of the
    // range and in the one before it.
    pub(in crate::sort_properties) fn reversed_around_two_blank_rows(mut self) -> (Case, Range) {
        self.first = self.first.max(1);
        self.last = self.last.max(self.first + 1);
        self.filter = None;
        self.command = Command::Sort;
        self.on_the_rows
            .retain(|beside| *beside != OnTheRows::Spill);
        let mut case = self.with_a_number_on_each_row();
        case.key = case.last;
        case.descending = true;
        let first = case.above as usize + 1;
        for row in &mut case.rows[first..first + 2] {
            row.carried = None;
            // A hidden one stays when the filter sorts.
            row.hidden = false;
            for cell in row
                .cells
                .iter_mut()
                .flatten()
                .take(usize::from(case.first) + 1)
            {
                *cell = (Content::Blank, None);
            }
        }
        let row = case.range().start.row.get() + 1;
        let over = Range::new(pos(row, case.first), pos(row + 1, case.first));
        (case, over)
    }

    pub(in crate::sort_properties) fn by_the_next_column(&self) -> Case {
        let key = if self.key == self.last {
            self.first
        } else {
            self.key + 1
        };
        Case {
            key,
            ..self.clone()
        }
    }

    // The same sort from its range, which a filter is over if it has one.
    pub(in crate::sort_properties) fn asked_from_its_range(self) -> Case {
        Case {
            command: Command::Sort,
            ..self
        }
    }

    // The same sort from the list of a filter.
    pub(in crate::sort_properties) fn of_filter(&self) -> Case {
        Case {
            command: Command::OfFilter,
            ..self.clone()
        }
    }
}
