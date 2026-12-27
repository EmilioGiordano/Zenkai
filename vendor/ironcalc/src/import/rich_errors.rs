use ironcalc_base::expressions::token::{get_error_by_english_name, Error};

/// The error each value metadata index of a file stands for, the first one first. `None` for a
/// value the engine has no error for: a newer error, or a picture placed in a cell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RichErrors(Vec<Option<Error>>);

/// Whether an error is the value of its cell or the result of a formula there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorOf {
    Cell,
    Formula,
}

impl RichErrors {
    pub fn new(by_index: Vec<Option<Error>>) -> RichErrors {
        RichErrors(by_index)
    }

    fn error(&self, index: &str) -> Option<Error> {
        let index = index.parse::<usize>().ok()?.checked_sub(1)?;
        self.0.get(index)?.clone()
    }
}

/// The error a file stores as `value` with the value metadata index `vm`. Excel writes those
/// newer than the file format as `#VALUE!` with one. Without `rich` the first index is taken as
/// `#CALC!` and the second as `#SPILL!`.
pub fn stored_error(
    value: Option<&str>,
    vm: Option<&str>,
    of: ErrorOf,
    rich: Option<&RichErrors>,
) -> Error {
    let error = get_error_by_english_name(value.unwrap_or("#ERROR!")).unwrap_or(Error::ERROR);
    let Some(vm) = vm.filter(|_| error == Error::VALUE) else {
        return error;
    };
    let Some(rich) = rich else {
        return match vm {
            "1" => Error::CALC,
            "2" => Error::SPILL,
            _ => error,
        };
    };
    match (rich.error(vm), of) {
        (Some(error), _) => error,
        // As a code the engine does not know: no save writes back the value of the file, and
        // this is what makes it tell.
        (None, ErrorOf::Cell) => Error::ERROR,
        // The formula gives its error again.
        (None, ErrorOf::Formula) => error,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn an_index_stands_for_the_error_of_its_rich_value() {
        let rich = RichErrors::new(vec![Some(Error::SPILL), None, Some(Error::CALC)]);
        let read = |value, vm, of| stored_error(Some(value), vm, of, Some(&rich));
        for of in [ErrorOf::Cell, ErrorOf::Formula] {
            assert_eq!(read("#VALUE!", Some("1"), of), Error::SPILL);
            assert_eq!(read("#VALUE!", Some("3"), of), Error::CALC);
            assert_eq!(read("#VALUE!", None, of), Error::VALUE);
            assert_eq!(read("#N/A", Some("1"), of), Error::NA);
        }
        for unknown in ["0", "2", "4", "x", "-1"] {
            assert_eq!(read("#VALUE!", Some(unknown), ErrorOf::Cell), Error::ERROR);
            assert_eq!(
                read("#VALUE!", Some(unknown), ErrorOf::Formula),
                Error::VALUE
            );
        }
    }
}
