use crate::functions::binary_search::*;

#[test]
fn test_binary_search() {
    let t = vec![1, 2, 3, 40, 55, 155];
    assert_eq!(
        binary_search_or_smaller(t.len(), |index| t[index].cmp(&40)),
        Some(3)
    );
    assert_eq!(
        binary_search_or_greater(t.len(), |index| t[index].cmp(&40)),
        Some(3)
    );
    assert_eq!(
        binary_search_or_smaller(t.len(), |index| t[index].cmp(&45)),
        Some(3)
    );
    assert_eq!(
        binary_search_or_greater(t.len(), |index| t[index].cmp(&45)),
        Some(4)
    );
}

#[test]
fn test_binary_search_descending() {
    let t = vec![100, 33, 23, 14, 5, -155];
    assert_eq!(
        binary_search_descending_or_smaller(t.len(), |index| t[index].cmp(&23)),
        Some(2)
    );
    assert_eq!(
        binary_search_descending_or_greater(t.len(), |index| t[index].cmp(&23)),
        Some(2)
    );
    assert_eq!(
        binary_search_descending_or_smaller(t.len(), |index| t[index].cmp(&25)),
        Some(2)
    );
    assert_eq!(
        binary_search_descending_or_greater(t.len(), |index| t[index].cmp(&25)),
        Some(1)
    );
}

#[test]
fn test_binary_search_multiple() {
    let t = vec![1, 2, 3, 40, 40, 40, 40, 55, 155];
    assert_eq!(
        binary_search_or_smaller(t.len(), |index| t[index].cmp(&40)),
        Some(3)
    );
    assert_eq!(
        binary_search_or_smaller(t.len(), |index| t[index].cmp(&39)),
        Some(2)
    );
    assert_eq!(
        binary_search_or_greater(t.len(), |index| t[index].cmp(&40)),
        Some(3)
    );
    assert_eq!(
        binary_search_or_greater(t.len(), |index| t[index].cmp(&41)),
        Some(7)
    );
}
