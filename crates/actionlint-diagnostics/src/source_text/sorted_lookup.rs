use std::ops::Range;

/// The positions of the items of a sorted slice that lie neither before nor after a place.
///
/// The items that lie before the place stand first, and those that lie after it stand last.
pub fn positions_between<Item>(
    sorted: &[Item],
    lies_before: impl FnMut(&Item) -> bool,
    mut lies_after: impl FnMut(&Item) -> bool,
) -> Range<usize> {
    let first = sorted.partition_point(lies_before);
    let count = sorted[first..].partition_point(|item| !lies_after(item));
    first..first + count
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn the_positions_leave_out_the_items_before_and_after_the_place() {
        let sorted = [1, 3, 3, 5, 8];
        let between = |first: i32, last: i32| {
            positions_between(&sorted, |item| *item < first, |item| *item > last)
        };
        similar_asserts::assert_eq!(
            actual: [between(3, 5), between(0, 9), between(4, 4), between(9, 9), between(6, 2)],
            expected: [1..4, 0..5, 3..3, 5..5, 4..4]
        );
    }

    #[test]
    fn a_lookup_among_a_million_items_reads_few_of_them() {
        let items_read = |count: usize| {
            let sorted: Vec<usize> = (0..count).collect();
            let read = Cell::new(0);
            let counted = |answer: bool| {
                read.set(read.get() + 1);
                answer
            };
            let wanted = count / 2;
            let found = positions_between(
                &sorted,
                |item| counted(*item < wanted),
                |item| counted(*item > wanted),
            );
            similar_asserts::assert_eq!(actual: found, expected: wanted..wanted + 1);
            read.get()
        };
        let read = [1_000, 1_000_000].map(items_read);
        assert!(read.iter().all(|read| *read < 60), "{read:?}");
    }
}
