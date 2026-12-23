// What a pass over the rows of one column keeps for each shared string.

use std::collections::HashMap;

// With more strings than this many times the rows read, a value for every string would cost
// more to clear than the rows cost to read. A map entry takes up to 40 bytes with its
// headroom, so at the limit the map is no larger than a table of one-byte values.
const STRINGS_PER_ROW_FOR_A_MAP: usize = 40;

// Holds nothing until the first string is asked for.
pub(crate) enum PerString<T> {
    Table {
        strings: usize,
        values: Vec<T>,
    },
    Map {
        strings: usize,
        values: HashMap<usize, T>,
    },
}

impl<T: Clone + Default> PerString<T> {
    pub(crate) fn new(strings: usize, rows: usize) -> PerString<T> {
        if strings / STRINGS_PER_ROW_FOR_A_MAP > rows {
            PerString::Map {
                strings,
                values: HashMap::new(),
            }
        } else {
            PerString::Table {
                strings,
                values: Vec::new(),
            }
        }
    }

    // `None` for an index that is not of a shared string.
    pub(crate) fn get_mut(&mut self, string: usize) -> Option<&mut T> {
        match self {
            PerString::Table { strings, values } => {
                if values.is_empty() {
                    values.resize(*strings, T::default());
                }
                values.get_mut(string)
            }
            PerString::Map { strings, values } => {
                (string < *strings).then(|| values.entry(string).or_default())
            }
        }
    }

    // Every value kept by the index of its string, some of them the default one, in no order.
    pub(crate) fn drain(&mut self) -> Box<dyn Iterator<Item = (usize, T)> + '_> {
        match self {
            PerString::Table { values, .. } => Box::new(values.drain(..).enumerate()),
            PerString::Map { values, .. } => Box::new(values.drain()),
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        match self {
            PerString::Table { values, .. } => values.len(),
            PerString::Map { values, .. } => values.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PerString, STRINGS_PER_ROW_FOR_A_MAP};

    #[test]
    fn a_map_and_a_table_per_string_keep_the_same_values() {
        const ROWS: usize = 3;
        let strings = (ROWS + 1) * STRINGS_PER_ROW_FOR_A_MAP;
        for (strings, held) in [(strings - 1, strings - 1), (strings, 2)] {
            let mut kept: PerString<u32> = PerString::new(strings, ROWS);
            assert_eq!(kept.len(), 0);
            for string in [7, 2, 7] {
                *kept.get_mut(string).unwrap() += 1;
            }
            assert_eq!(kept.get_mut(strings), None);
            assert_eq!(kept.len(), held);
            let mut counted: Vec<_> = kept.drain().filter(|(_, count)| *count > 0).collect();
            counted.sort_unstable();
            assert_eq!(counted, [(2, 1), (7, 2)]);
            assert_eq!(kept.len(), 0);
        }
    }
}
