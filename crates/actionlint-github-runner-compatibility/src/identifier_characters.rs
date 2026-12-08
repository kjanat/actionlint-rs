use crate::letter_or_digit_table::LETTER_OR_DECIMAL_DIGIT_CODE_UNIT_RANGES;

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
            assert_eq!(is_dotnet_letter_or_digit(scalar), expected, "{scalar:?}");
        }
    }

    #[test]
    fn no_supplementary_plane_scalar_is_a_letter_or_digit() {
        assert!(
            (0x10000..=0x10FFFF)
                .filter_map(char::from_u32)
                .all(|scalar| !is_dotnet_letter_or_digit(scalar))
        );
    }

    #[test]
    fn every_listed_range_is_ordered_and_disjoint() {
        let ranges = &LETTER_OR_DECIMAL_DIGIT_CODE_UNIT_RANGES;
        assert!(ranges.iter().all(|&(first, last)| first <= last));
        assert!(ranges.windows(2).all(|pair| pair[0].1 + 1 < pair[1].0));
    }

    #[test]
    fn range_boundaries_are_inclusive() {
        for &(first, last) in &LETTER_OR_DECIMAL_DIGIT_CODE_UNIT_RANGES {
            assert!(
                [first, last]
                    .into_iter()
                    .filter_map(|code| char::from_u32(u32::from(code)))
                    .all(is_dotnet_letter_or_digit)
            );
        }
    }
}
