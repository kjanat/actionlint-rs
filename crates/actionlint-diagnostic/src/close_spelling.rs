use std::collections::BTreeSet;

use crate::FixApplicability;

pub const MOST_EDITS_TO_A_CLOSE_SPELLING: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpellingDifference {
    CaseOrSeparatorsOnly,
    FewEdits,
}

impl SpellingDifference {
    pub fn rename_applicability(self) -> FixApplicability {
        match self {
            Self::CaseOrSeparatorsOnly => FixApplicability::Safe,
            Self::FewEdits => FixApplicability::NeedsReview,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CloseSpelling<'candidate> {
    pub candidate: &'candidate str,
    pub difference: SpellingDifference,
}

fn spelling_without_case_and_separators(text: &str) -> String {
    text.chars()
        .map(|character| match character {
            '_' => '-',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

fn edits_allowed_for(written: &str) -> usize {
    MOST_EDITS_TO_A_CLOSE_SPELLING.min(written.chars().count() / 3)
}

/// The difference between a written text and a candidate, when the candidate is a close spelling
/// of it.
///
/// A candidate is close when it equals the written text apart from ASCII case and the choice
/// between `-` and `_`, or when at most [`MOST_EDITS_TO_A_CLOSE_SPELLING`] edits, and at most one
/// edit per three characters of the written text, turn one into the other.
pub fn spelling_difference(written: &str, candidate: &str) -> Option<SpellingDifference> {
    if written == candidate {
        return None;
    }
    let written_spelling = spelling_without_case_and_separators(written);
    let candidate_spelling = spelling_without_case_and_separators(candidate);
    if written_spelling == candidate_spelling {
        return Some(SpellingDifference::CaseOrSeparatorsOnly);
    }
    let edits = strsim::levenshtein(&written_spelling, &candidate_spelling);
    (edits <= edits_allowed_for(written)).then_some(SpellingDifference::FewEdits)
}

/// The one candidate that is a close spelling of the written text.
///
/// A candidate that differs only in case or separators wins over a candidate that needs edits.
/// When two distinct candidates are equally close, no candidate is the one, and the result is
/// `None`.
pub fn single_close_spelling<'candidate>(
    written: &str,
    candidates: impl IntoIterator<Item = &'candidate str>,
) -> Option<CloseSpelling<'candidate>> {
    let distinct: BTreeSet<&'candidate str> = candidates.into_iter().collect();
    if distinct.contains(written) {
        return None;
    }
    let written_spelling = spelling_without_case_and_separators(written);
    let mut closest: Vec<(usize, CloseSpelling<'candidate>)> = distinct
        .into_iter()
        .filter_map(|candidate| {
            let difference = spelling_difference(written, candidate)?;
            let edits = match difference {
                SpellingDifference::CaseOrSeparatorsOnly => 0,
                SpellingDifference::FewEdits => strsim::levenshtein(
                    &written_spelling,
                    &spelling_without_case_and_separators(candidate),
                ),
            };
            Some((
                edits,
                CloseSpelling {
                    candidate,
                    difference,
                },
            ))
        })
        .collect();
    closest.sort_by_key(|(edits, _)| *edits);
    match closest.as_slice() {
        [(_, only)] => Some(*only),
        [(fewest, first), (next, _), ..] if fewest < next => Some(*first),
        _ => None,
    }
}

/// The candidate that the fewest edits turn into the written text, when at most
/// [`MOST_EDITS_TO_A_CLOSE_SPELLING`] edits do.
///
/// A difference in case or between `-` and `_` counts as an edit. Of equally close candidates the
/// first in alphabetical order is the closest.
pub fn closest_spelling_counting_every_edit<'candidate>(
    written: &str,
    candidates: impl IntoIterator<Item = &'candidate str>,
) -> Option<&'candidate str> {
    candidates
        .into_iter()
        .map(|candidate| (strsim::levenshtein(written, candidate), candidate))
        .filter(|(edits, _)| *edits <= MOST_EDITS_TO_A_CLOSE_SPELLING)
        .min()
        .map(|(_, candidate)| candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_candidate_that_differs_only_in_case_or_separators_is_a_safe_rename() {
        similar_asserts::assert_eq!(
            actual: single_close_spelling("runs_on", ["runs-on", "run-on"]),
            expected: Some(CloseSpelling {
                candidate: "runs-on",
                difference: SpellingDifference::CaseOrSeparatorsOnly,
            })
        );
        similar_asserts::assert_eq!(
            actual: single_close_spelling("Timeout-Minutes", ["timeout-minutes"])
                .map(|close| close.difference.rename_applicability()),
            expected: Some(FixApplicability::Safe)
        );
    }

    #[test]
    fn the_single_candidate_within_the_allowed_edits_is_a_rename_that_needs_review() {
        similar_asserts::assert_eq!(
            actual: single_close_spelling("runs-onn", ["runs-on", "needs", "steps"]),
            expected: Some(CloseSpelling {
                candidate: "runs-on",
                difference: SpellingDifference::FewEdits,
            })
        );
        similar_asserts::assert_eq!(
            actual: single_close_spelling("pull_requst", ["pull_request", "pull_request_target"])
                .map(|close| close.difference.rename_applicability()),
            expected: Some(FixApplicability::NeedsReview)
        );
    }

    #[test]
    fn two_equally_close_candidates_give_no_candidate() {
        similar_asserts::assert_eq!(actual: single_close_spelling("rad", ["read", "red"]), expected: None);
        similar_asserts::assert_eq!(actual: single_close_spelling("A_B", ["a-b", "A-B"]), expected: None);
    }

    #[test]
    fn a_fewer_edit_candidate_wins_over_one_with_more_edits() {
        similar_asserts::assert_eq!(
            actual: single_close_spelling("stepss", ["step", "steps"]),
            expected: Some(CloseSpelling {
                candidate: "steps",
                difference: SpellingDifference::FewEdits,
            })
        );
    }

    #[test]
    fn a_short_text_allows_fewer_edits_and_an_exact_candidate_gives_nothing() {
        similar_asserts::assert_eq!(actual: single_close_spelling("ab", ["if"]), expected: None);
        similar_asserts::assert_eq!(actual: single_close_spelling("idd", ["id"]).map(|close| close.candidate), expected: Some("id"));
        similar_asserts::assert_eq!(actual: single_close_spelling("abcde", ["axcye"]), expected: None);
        similar_asserts::assert_eq!(actual: single_close_spelling("read", ["read", "reads"]), expected: None);
        similar_asserts::assert_eq!(actual: spelling_difference("read", "read"), expected: None);
    }

    #[test]
    fn the_closest_spelling_counts_case_and_separators_and_takes_the_first_of_equally_close_ones() {
        similar_asserts::assert_eq!(
            actual: [
                closest_spelling_counting_every_edit("emtpy-run", ["job-id", "empty-run"]),
                closest_spelling_counting_every_edit("rad", ["red", "read"]),
                closest_spelling_counting_every_edit("ab", ["if"]),
                closest_spelling_counting_every_edit("runs_on", ["runs-on"]),
                closest_spelling_counting_every_edit("RUNS-ON", ["runs-on"]),
                closest_spelling_counting_every_edit("stepping", ["steps"]),
            ],
            expected: [Some("empty-run"), Some("read"), Some("if"), Some("runs-on"), None, None]
        );
    }
}
