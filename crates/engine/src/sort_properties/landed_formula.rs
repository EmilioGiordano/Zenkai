// A formula as the sheet keeps it, in R1C1, once its row lands on another one.

use zenkai_types::MAX_ROWS;

#[derive(Clone, Copy)]
struct Corner<'a> {
    fixed: bool,
    // The row itself when it is fixed, else how far it is.
    row: i32,
    column: &'a str,
}

impl Corner<'_> {
    fn read_from(&self, row: i32) -> i32 {
        if self.fixed { self.row } else { row + self.row }
    }

    fn on_sheet(&self, row: i32) -> bool {
        (1..=i32::try_from(MAX_ROWS).unwrap()).contains(&self.read_from(row))
    }

    // From `row`, what it read from `source`.
    fn read_again(&mut self, source: i32, row: i32) {
        if !self.fixed {
            self.row += source - row;
        }
    }

    fn cut(&mut self, row: i32) {
        if !self.fixed {
            self.row = self
                .read_from(row)
                .clamp(1, i32::try_from(MAX_ROWS).unwrap())
                - row;
        }
    }

    fn text(&self) -> String {
        if self.fixed {
            format!("R{}{}", self.row, self.column)
        } else {
            format!("R[{}]{}", self.row, self.column)
        }
    }
}

// `text` past a number, in brackets when it is a distance.
fn number(text: &str) -> Option<(bool, i32, &str)> {
    let (fixed, digits) = match text.strip_prefix('[') {
        Some(distance) => (false, distance),
        None => (true, text),
    };
    let end = digits
        .find(|next: char| !next.is_ascii_digit() && next != '-')
        .unwrap_or(digits.len());
    let number = digits[..end].parse().ok()?;
    let rest = &digits[end + usize::from(!fixed)..];
    Some((fixed, number, rest))
}

fn corner(text: &str) -> Option<(Corner<'_>, &str)> {
    let (fixed, row, rest) = number(text.strip_prefix('R')?)?;
    let (_, _, after) = number(rest.strip_prefix('C')?)?;
    let column = &rest[..rest.len() - after.len()];
    Some((Corner { fixed, row, column }, after))
}

// The sheet named before the first cell that a formula of this row and column reads, with its row
// and column.
pub(super) fn first_read(formula: &str, row: i32, column: i32) -> Option<(&str, i32, i32)> {
    formula.char_indices().find_map(|(start, _)| {
        let (read, _) = corner(&formula[start..])?;
        let (fixed, distance, _) = number(read.column.strip_prefix('C')?)?;
        let named = formula[..start].strip_suffix('!').unwrap_or("");
        let name = named.rfind(|letter: char| !letter.is_alphanumeric());
        let sheet = &named[name.map_or(0, |letter| letter + 1)..];
        let read_column = if fixed { distance } else { column + distance };
        Some((sheet, read.read_from(row), read_column))
    })
}

// The distances stay, and the upper row of a range is its first. What has the name of a sheet goes
// on reading the same cells. Of a range that is partly off the sheet, the part on it stays.
pub(super) fn landed_on(formula: &str, source: i32, row: i32) -> String {
    let mut landed = String::new();
    let mut rest = formula;
    while let Some(next) = rest.chars().next() {
        let Some((mut one, after)) = corner(rest) else {
            landed.push(next);
            rest = &rest[next.len_utf8()..];
            continue;
        };
        rest = after;
        let mut two = after.strip_prefix(':').and_then(corner);
        if let Some((_, after)) = two {
            rest = after;
        }
        if landed.ends_with('!') {
            one.read_again(source, row);
            if let Some((two, _)) = &mut two {
                two.read_again(source, row);
            }
        }
        if !one.on_sheet(row) && two.as_ref().is_none_or(|(two, _)| !two.on_sheet(row)) {
            landed.push_str("#REF!");
            continue;
        }
        if let Some((two, _)) = &mut two {
            one.cut(row);
            two.cut(row);
            if one.read_from(row) > two.read_from(row) {
                std::mem::swap(&mut one.fixed, &mut two.fixed);
                std::mem::swap(&mut one.row, &mut two.row);
            }
        }
        landed.push_str(&one.text());
        if let Some((two, _)) = two {
            landed.push(':');
            landed.push_str(&two.text());
        }
    }
    landed
}
