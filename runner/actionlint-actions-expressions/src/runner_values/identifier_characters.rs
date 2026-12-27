use crate::runner_values::letter_or_digit_table::LETTER_OR_DECIMAL_DIGIT_CODE_UNIT_RANGES;

pub fn is_dotnet_letter_or_digit(scalar: char) -> bool {
    let Ok(code_unit) = u16::try_from(u32::from(scalar)) else {
        return false;
    };
    let index =
        LETTER_OR_DECIMAL_DIGIT_CODE_UNIT_RANGES.partition_point(|&(_, last)| last < code_unit);
    LETTER_OR_DECIMAL_DIGIT_CODE_UNIT_RANGES
        .get(index)
        .is_some_and(|&(first, _)| first <= code_unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_basic_multilingual_plane_scalars_like_dotnet_8() {
        for (scalar, expected) in [
            ('a', true),
            ('Z', true),
            ('0', true),
            ('9', true),
            ('_', false),
            ('$', false),
            ('-', false),
            (' ', false),
            ('\u{0}', false),
            ('\u{E9}', true),
            ('\u{660}', true),
            ('\u{2160}', false),
            ('\u{FFFF}', false),
            ('\u{10400}', false),
            ('\u{1D7CE}', false),
            ('\u{10FFFF}', false),
        ] {
            similar_asserts::assert_eq!(actual: is_dotnet_letter_or_digit(scalar), expected: expected, "{scalar:?}");
        }
    }

    #[test]
    fn no_supplementary_plane_scalar_is_a_letter_or_digit() {
        let supplementary_letters_or_digits: Vec<char> = (0x10000..=0x10FFFF)
            .filter_map(char::from_u32)
            .filter(|scalar| is_dotnet_letter_or_digit(*scalar))
            .collect();
        similar_asserts::assert_eq!(actual: supplementary_letters_or_digits, expected: []);
    }

    #[test]
    fn every_listed_range_is_ordered_and_disjoint() {
        let ranges = &LETTER_OR_DECIMAL_DIGIT_CODE_UNIT_RANGES;
        let reversed_ranges: Vec<(u16, u16)> = ranges
            .iter()
            .copied()
            .filter(|&(first, last)| first > last)
            .collect();
        similar_asserts::assert_eq!(actual: reversed_ranges, expected: []);
        let touching_or_overlapping_neighbours: Vec<((u16, u16), (u16, u16))> = ranges
            .windows(2)
            .filter(|pair| pair[0].1 + 1 >= pair[1].0)
            .map(|pair| (pair[0], pair[1]))
            .collect();
        similar_asserts::assert_eq!(actual: touching_or_overlapping_neighbours, expected: []);
    }

    #[test]
    fn range_boundaries_are_inclusive() {
        let boundaries_outside_the_class: Vec<u16> = LETTER_OR_DECIMAL_DIGIT_CODE_UNIT_RANGES
            .iter()
            .flat_map(|&(first, last)| [first, last])
            .filter(|&code| {
                char::from_u32(u32::from(code))
                    .is_some_and(|scalar| !is_dotnet_letter_or_digit(scalar))
            })
            .collect();
        similar_asserts::assert_eq!(actual: boundaries_outside_the_class, expected: []);
    }
}
