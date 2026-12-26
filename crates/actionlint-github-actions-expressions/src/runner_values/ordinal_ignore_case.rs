use std::cmp::Ordering;

use crate::runner_values::simple_uppercase_table::SIMPLE_UPPERCASE_RUNS;

pub(crate) struct SimpleUppercaseRun {
    pub(crate) first_lowercase: u32,
    pub(crate) last_lowercase: u32,
    pub(crate) stride: u32,
    pub(crate) first_uppercase: u32,
}

pub fn ordinal_ignore_case_scalar(scalar: char) -> char {
    if scalar.is_ascii() {
        return scalar.to_ascii_uppercase();
    }
    let code = u32::from(scalar);
    let index = SIMPLE_UPPERCASE_RUNS.partition_point(|run| run.last_lowercase < code);
    match SIMPLE_UPPERCASE_RUNS.get(index) {
        Some(run)
            if code >= run.first_lowercase && (code - run.first_lowercase) % run.stride == 0 =>
        {
            char::from_u32(run.first_uppercase + (code - run.first_lowercase)).unwrap_or(scalar)
        }
        _ => scalar,
    }
}

pub fn ordinal_ignore_case_key(text: &str) -> String {
    text.chars().map(ordinal_ignore_case_scalar).collect()
}

pub fn equals_ordinal_ignore_case(left: &str, right: &str) -> bool {
    left.chars()
        .map(ordinal_ignore_case_scalar)
        .eq(right.chars().map(ordinal_ignore_case_scalar))
}

pub fn compare_ordinal_ignore_case(left: &str, right: &str) -> Ordering {
    left.chars()
        .map(ordinal_ignore_case_scalar)
        .cmp(right.chars().map(ordinal_ignore_case_scalar))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const UNICODE_17_GARAY_CAPITAL_LETTERS: std::ops::RangeInclusive<u32> = 0x10D50..=0x10D65;
    const UNICODE_17_GARAY_SMALL_LETTERS: std::ops::RangeInclusive<u32> = 0x10D70..=0x10D85;
    const UNICODE_17_BERIA_ERFE_CAPITAL_LETTERS: std::ops::RangeInclusive<u32> = 0x16EA0..=0x16EB8;
    const UNICODE_17_BERIA_ERFE_SMALL_LETTERS: std::ops::RangeInclusive<u32> = 0x16EBB..=0x16ED3;

    const GREEK_LOWERCASE_WITH_IOTA_SUBSCRIPT_RANGES: [std::ops::RangeInclusive<u32>; 3] =
        [0x1F80..=0x1F87, 0x1F90..=0x1F97, 0x1FA0..=0x1FA7];
    const GREEK_LOWERCASE_WITH_IOTA_SUBSCRIPT_SINGLES: [(u32, u32); 3] =
        [(0x1FB3, 0x1FBC), (0x1FC3, 0x1FCC), (0x1FF3, 0x1FFC)];

    const STANDARD_LIBRARY_FOLDS_BUT_DOTNET_8_DOES_NOT: [u32; 20] = [
        0x277, 0x27C, 0xAB4B, 0xAB4C, 0x1DF41, 0x1DF49, 0x1DF4B, 0x1DF4E, 0x1DF52, 0x1DF69,
        0x1DF6B, 0x1DF6D, 0x1DF6F, 0x1DF73, 0x1DF75, 0x1DF77, 0x1DF79, 0x1DF7B, 0x1DF7D, 0x1DF7F,
    ];

    const STRING_KEY_CASES: [(&str, &str); 9] = [
        ("", ""),
        ("abcXYZ019", "ABCXYZ019"),
        ("\u{e9}", "\u{c9}"),
        ("\u{c9}", "\u{c9}"),
        ("\u{df}", "\u{df}"),
        ("SS", "SS"),
        ("\u{131}\u{17f}", "\u{131}\u{17f}"),
        ("\u{212a}k", "\u{212a}K"),
        ("\u{3c3}\u{3c2}", "\u{3a3}\u{3a3}"),
    ];

    fn every_scalar_value() -> impl Iterator<Item = char> {
        (0..=0x10FFFF).filter_map(char::from_u32)
    }

    fn scalar(code: u32) -> char {
        char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
    }

    fn standard_library_simple_uppercase(scalar: char) -> char {
        let mut uppercase = scalar.to_uppercase();
        match (uppercase.next(), uppercase.next()) {
            (Some(single), None) if scalar.is_ascii() || !single.is_ascii() => single,
            _ => scalar,
        }
    }

    fn kept_apart_small_letters() -> Vec<(u32, u32)> {
        UNICODE_17_GARAY_CAPITAL_LETTERS
            .zip(UNICODE_17_GARAY_SMALL_LETTERS)
            .chain(UNICODE_17_BERIA_ERFE_CAPITAL_LETTERS.zip(UNICODE_17_BERIA_ERFE_SMALL_LETTERS))
            .collect()
    }

    fn greek_iota_subscript_pairs() -> Vec<(u32, u32)> {
        GREEK_LOWERCASE_WITH_IOTA_SUBSCRIPT_RANGES
            .iter()
            .flat_map(|range| range.clone().map(|lowercase| (lowercase, lowercase + 8)))
            .chain(GREEK_LOWERCASE_WITH_IOTA_SUBSCRIPT_SINGLES)
            .collect()
    }

    #[test]
    fn dotnet_8_keeps_forty_seven_unicode_17_case_pairs_apart() {
        let pairs = kept_apart_small_letters();
        similar_asserts::assert_eq!(actual: pairs.len(), expected: 47);
        for (capital, small) in pairs {
            let (capital, small) = (scalar(capital), scalar(small));
            similar_asserts::assert_eq!(
                actual: [capital, small].map(ordinal_ignore_case_scalar),
                expected: [capital, small],
            );
            assert!(
                !equals_ordinal_ignore_case(&capital.to_string(), &small.to_string()),
                "{capital:?} {small:?}"
            );
            assert_ne!(
                compare_ordinal_ignore_case(&capital.to_string(), &small.to_string()),
                Ordering::Equal,
                "{capital:?} {small:?}"
            );
        }
    }

    #[test]
    fn every_scalar_value_agrees_with_the_standard_library_except_the_documented_deviations() {
        let deviating: BTreeSet<u32> = every_scalar_value()
            .filter(|scalar| {
                ordinal_ignore_case_scalar(*scalar) != standard_library_simple_uppercase(*scalar)
            })
            .map(u32::from)
            .collect();
        let documented: BTreeSet<u32> = kept_apart_small_letters()
            .into_iter()
            .map(|(_, small)| small)
            .chain(
                greek_iota_subscript_pairs()
                    .into_iter()
                    .map(|(lower, _)| lower),
            )
            .chain(STANDARD_LIBRARY_FOLDS_BUT_DOTNET_8_DOES_NOT)
            .collect();
        similar_asserts::assert_eq!(actual: documented.len(), expected: 47 + 27 + 20);
        similar_asserts::assert_eq!(actual: deviating, expected: documented);
    }

    #[test]
    fn greek_lowercase_with_iota_subscript_maps_to_its_single_scalar_titlecase_form() {
        let pairs = greek_iota_subscript_pairs();
        similar_asserts::assert_eq!(actual: pairs.len(), expected: 27);
        for (lowercase, titlecase) in pairs {
            similar_asserts::assert_eq!(
                actual: [lowercase, titlecase].map(|code| ordinal_ignore_case_scalar(scalar(code))),
                expected: [scalar(titlecase); 2],
            );
        }
    }

    #[test]
    fn non_ascii_scalars_never_fold_to_ascii() {
        let non_ascii_scalars_with_an_ascii_fold: Vec<char> = every_scalar_value()
            .filter(|scalar| !scalar.is_ascii() && ordinal_ignore_case_scalar(*scalar).is_ascii())
            .collect();
        similar_asserts::assert_eq!(actual: non_ascii_scalars_with_an_ascii_fold, expected: []);
        similar_asserts::assert_eq!(
            actual: ['\u{131}', '\u{17f}', '\u{212a}'].map(ordinal_ignore_case_scalar),
            expected: ['\u{131}', '\u{17f}', '\u{212a}'],
        );
        similar_asserts::assert_eq!(
            actual: ('a'..='z')
                .map(ordinal_ignore_case_scalar)
                .collect::<String>(),
            expected: ('A'..='Z').collect::<String>(),
        );
    }

    #[test]
    fn folding_is_idempotent_and_lands_on_scalar_values() {
        let scalars_whose_fold_folds_again: Vec<char> = every_scalar_value()
            .filter(|scalar| {
                let folded = ordinal_ignore_case_scalar(*scalar);
                ordinal_ignore_case_scalar(folded) != folded
            })
            .collect();
        similar_asserts::assert_eq!(actual: scalars_whose_fold_folds_again, expected: []);
    }

    #[test]
    fn simple_uppercase_runs_are_sorted_disjoint_and_cover_1456_scalars() {
        let runs = &SIMPLE_UPPERCASE_RUNS;
        let malformed_runs: Vec<(u32, u32, u32)> = runs
            .iter()
            .filter(|run| {
                run.first_lowercase > run.last_lowercase
                    || (run.last_lowercase - run.first_lowercase) % run.stride != 0
                    || !(1..=2).contains(&run.stride)
            })
            .map(|run| (run.first_lowercase, run.last_lowercase, run.stride))
            .collect();
        similar_asserts::assert_eq!(actual: malformed_runs, expected: []);
        let neighbours_out_of_order: Vec<(u32, u32)> = runs
            .windows(2)
            .filter(|pair| pair[0].last_lowercase >= pair[1].first_lowercase)
            .map(|pair| (pair[0].last_lowercase, pair[1].first_lowercase))
            .collect();
        similar_asserts::assert_eq!(actual: neighbours_out_of_order, expected: []);
        let covered: u32 = runs
            .iter()
            .map(|run| (run.last_lowercase - run.first_lowercase) / run.stride + 1)
            .sum();
        similar_asserts::assert_eq!(actual: covered, expected: 1456);
    }

    #[test]
    fn ordinal_ignore_case_key_table_from_dotnet_8() {
        for (text, expected) in STRING_KEY_CASES {
            similar_asserts::assert_eq!(actual: ordinal_ignore_case_key(text), expected: expected, "{text:?}");
        }
    }

    #[test]
    fn case_insensitive_string_equality_table() {
        assert!(equals_ordinal_ignore_case("ADMIN", "admin"));
        assert!(!equals_ordinal_ignore_case("\u{df}", "SS"));
        assert!(!equals_ordinal_ignore_case("\u{131}", "I"));
        assert!(!equals_ordinal_ignore_case("\u{17f}", "S"));
        assert!(equals_ordinal_ignore_case("\u{c9}", "\u{e9}"));
        assert!(!equals_ordinal_ignore_case("a", "ab"));
    }

    #[test]
    fn comparison_follows_scalar_value_order_of_the_uppercase_forms() {
        for (left, right, expected) in [
            ("a", "A", Ordering::Equal),
            ("a", "B", Ordering::Less),
            ("b", "A", Ordering::Greater),
            ("ab", "abc", Ordering::Less),
            ("\u{10000}", "\u{ff61}", Ordering::Greater),
            ("\u{ff61}", "\u{10000}", Ordering::Less),
            ("", "", Ordering::Equal),
        ] {
            similar_asserts::assert_eq!(
                actual: compare_ordinal_ignore_case(left, right),
                expected: expected,
                "{left:?} {right:?}"
            );
        }
    }
}
