use std::ops::ControlFlow;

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

fn spelling_without_case_and_separators(text: &str) -> Vec<char> {
    let mut spelling = Vec::with_capacity(text.len());
    spelling.extend(text.chars().map(|character| match character {
        '_' => '-',
        other => other.to_ascii_lowercase(),
    }));
    spelling
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CandidateSpelling<Candidate> {
    without_case_and_separators: Vec<char>,
    candidate: Candidate,
}

/// Candidates in the order of their spelling, for a search that reads only those whose first
/// characters are close to the written text.
///
/// A candidate is a close spelling when it equals the written text apart from ASCII case and the
/// choice between `-` and `_`, or when at most [`MOST_EDITS_TO_A_CLOSE_SPELLING`] edits, and at
/// most one edit per three characters of the written text, turn one into the other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellingCandidates<Candidate> {
    by_spelling: Vec<CandidateSpelling<Candidate>>,
}

impl<Candidate> Default for SpellingCandidates<Candidate> {
    fn default() -> Self {
        Self {
            by_spelling: Vec::new(),
        }
    }
}

const COUNTS_IN_A_ROW: usize = 2 * MOST_EDITS_TO_A_CLOSE_SPELLING + 1;

/// More edits than any search allows.
const TOO_MANY_EDITS: usize = MOST_EDITS_TO_A_CLOSE_SPELLING + 1;

/// The number of edits between the wanted spelling and each start of a candidate.
///
/// Row `length` holds the Levenshtein distances between the first `length` characters of the
/// candidate and the starts of the wanted spelling that are at most
/// [`MOST_EDITS_TO_A_CLOSE_SPELLING`] characters shorter or longer. Every other start needs more
/// edits than a search allows.
struct EditCounts<'wanted> {
    wanted: &'wanted [char],
    rows: Vec<[usize; COUNTS_IN_A_ROW]>,
}

impl<'wanted> EditCounts<'wanted> {
    fn new(wanted: &'wanted [char]) -> Self {
        let first_row = std::array::from_fn(|column| {
            column
                .checked_sub(MOST_EDITS_TO_A_CLOSE_SPELLING)
                .filter(|length| *length <= wanted.len())
                .unwrap_or(TOO_MANY_EDITS)
        });
        Self {
            wanted,
            rows: vec![first_row],
        }
    }

    fn keep_the_first_characters(&mut self, length: usize) {
        self.rows.truncate(length + 1);
    }

    /// Adds the row of one more character of the candidate and gives its lowest count.
    fn add_character(&mut self, character: char) -> usize {
        let length = self.rows.len();
        let previous = self.rows[length - 1];
        let mut row = [TOO_MANY_EDITS; COUNTS_IN_A_ROW];
        for column in 0..COUNTS_IN_A_ROW {
            let Some(wanted_length) = (length + column)
                .checked_sub(MOST_EDITS_TO_A_CLOSE_SPELLING)
                .filter(|wanted_length| *wanted_length <= self.wanted.len())
            else {
                continue;
            };
            let removed = previous
                .get(column + 1)
                .map_or(TOO_MANY_EDITS, |edits| edits + 1);
            let kept_or_added = match wanted_length.checked_sub(1) {
                None => TOO_MANY_EDITS,
                Some(last) => {
                    let replaced = previous[column] + usize::from(self.wanted[last] != character);
                    let added = column
                        .checked_sub(1)
                        .map_or(TOO_MANY_EDITS, |left| row[left] + 1);
                    replaced.min(added)
                }
            };
            row[column] = removed.min(kept_or_added).min(TOO_MANY_EDITS);
        }
        self.rows.push(row);
        row.into_iter().min().unwrap_or(TOO_MANY_EDITS)
    }

    fn between_the_whole_spellings(&self) -> usize {
        let candidate_length = self.rows.len() - 1;
        (self.wanted.len() + MOST_EDITS_TO_A_CLOSE_SPELLING)
            .checked_sub(candidate_length)
            .and_then(|column| self.rows.last()?.get(column).copied())
            .unwrap_or(TOO_MANY_EDITS)
    }
}

impl<Candidate: AsRef<str> + Ord> SpellingCandidates<Candidate> {
    pub fn new(candidates: impl IntoIterator<Item = Candidate>) -> Self {
        let mut by_spelling: Vec<CandidateSpelling<Candidate>> = candidates
            .into_iter()
            .map(|candidate| CandidateSpelling {
                without_case_and_separators: spelling_without_case_and_separators(
                    candidate.as_ref(),
                ),
                candidate,
            })
            .collect();
        by_spelling.sort_unstable();
        by_spelling.dedup();
        Self { by_spelling }
    }

    /// The one candidate that is a close spelling of the written text.
    ///
    /// A candidate that differs only in case or separators wins over a candidate that needs edits.
    /// When two distinct candidates are equally close, no candidate is the one, and the result is
    /// `None`.
    pub fn single_close_spelling(&self, written: &str) -> Option<CloseSpelling<'_>> {
        self.single_close_spelling_among(written, |_| true)
    }

    /// [`Self::single_close_spelling`] of the candidates for which `counts` is true.
    pub fn single_close_spelling_among(
        &self,
        written: &str,
        counts: impl Fn(&str) -> bool,
    ) -> Option<CloseSpelling<'_>> {
        let (candidate, difference) = self.single_close_candidate(written, counts)?;
        Some(CloseSpelling {
            candidate: candidate.as_ref(),
            difference,
        })
    }

    fn single_close_candidate(
        &self,
        written: &str,
        counts: impl Fn(&str) -> bool,
    ) -> Option<(&Candidate, SpellingDifference)> {
        if self.holds(written) && counts(written) {
            return None;
        }
        let wanted = spelling_without_case_and_separators(written);
        let most_edits = MOST_EDITS_TO_A_CLOSE_SPELLING.min(wanted.len() / 3);
        for edits in 0..=most_edits {
            let mut closest: Option<&Candidate> = None;
            let mut is_the_only_one = true;
            self.read_candidates_within(&wanted, edits, |candidate| {
                if !counts(candidate.as_ref()) {
                    return ControlFlow::Continue(());
                }
                if closest.replace(candidate).is_none() {
                    return ControlFlow::Continue(());
                }
                is_the_only_one = false;
                ControlFlow::Break(())
            });
            if let Some(candidate) = closest {
                let difference = if edits == 0 {
                    SpellingDifference::CaseOrSeparatorsOnly
                } else {
                    SpellingDifference::FewEdits
                };
                return is_the_only_one.then_some((candidate, difference));
            }
        }
        None
    }

    fn holds(&self, written: &str) -> bool {
        let wanted = spelling_without_case_and_separators(written);
        let first = self
            .by_spelling
            .partition_point(|candidate| candidate.without_case_and_separators < wanted);
        self.by_spelling[first..]
            .iter()
            .take_while(|candidate| candidate.without_case_and_separators == wanted)
            .any(|candidate| candidate.candidate.as_ref() == written)
    }

    /// Gives each candidate that at most `most_edits` edits turn into the wanted spelling, in order,
    /// until the caller has enough. The result is the number of characters that it compared with
    /// the wanted spelling.
    ///
    /// Neighbours share their first characters, so the edit counts of those are kept. Where the
    /// first characters already need too many edits, every candidate that starts with them is
    /// skipped.
    fn read_candidates_within<'candidates>(
        &'candidates self,
        wanted: &[char],
        most_edits: usize,
        mut close: impl FnMut(&'candidates Candidate) -> ControlFlow<()>,
    ) -> usize {
        let mut counts = EditCounts::new(wanted);
        let mut compared_characters = 0;
        let mut previous: &[char] = &[];
        let mut unread = self.by_spelling.as_slice();
        while let Some((next, after)) = unread.split_first() {
            let spelling = next.without_case_and_separators.as_slice();
            let shared = previous
                .iter()
                .zip(spelling)
                .take_while(|(left, right)| left == right)
                .count();
            counts.keep_the_first_characters(shared);
            let too_far =
                spelling
                    .iter()
                    .enumerate()
                    .skip(shared)
                    .find_map(|(index, character)| {
                        compared_characters += 1;
                        (counts.add_character(*character) > most_edits)
                            .then_some(&spelling[..=index])
                    });
            previous = spelling;
            unread = match too_far {
                Some(start) => {
                    let skipped = after.partition_point(|candidate| {
                        candidate.without_case_and_separators.starts_with(start)
                    });
                    &after[skipped..]
                }
                None => {
                    if counts.between_the_whole_spellings() <= most_edits
                        && close(&next.candidate).is_break()
                    {
                        break;
                    }
                    after
                }
            };
        }
        compared_characters
    }
}

/// [`SpellingCandidates::single_close_spelling`] for one written text.
pub fn single_close_spelling<'candidate>(
    written: &str,
    candidates: impl IntoIterator<Item = &'candidate str>,
) -> Option<CloseSpelling<'candidate>> {
    let length = written.chars().count();
    let of_a_close_length = candidates.into_iter().filter(|candidate| {
        candidate.chars().count().abs_diff(length) <= MOST_EDITS_TO_A_CLOSE_SPELLING
    });
    SpellingCandidates::new(of_a_close_length)
        .single_close_candidate(written, |_| true)
        .map(|(candidate, difference)| CloseSpelling {
            candidate,
            difference,
        })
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
    }

    fn close_candidates_by_comparing_each(written: &str, candidates: &[String]) -> Vec<String> {
        let text = |text: &str| -> String {
            spelling_without_case_and_separators(text)
                .into_iter()
                .collect()
        };
        candidates
            .iter()
            .filter(|candidate| {
                strsim::levenshtein(&text(written), &text(candidate))
                    <= MOST_EDITS_TO_A_CLOSE_SPELLING.min(written.chars().count() / 3)
            })
            .cloned()
            .collect()
    }

    #[test]
    fn the_search_in_spelling_order_finds_the_candidates_that_a_comparison_with_each_finds() {
        let mut candidates: Vec<String> = [
            "",
            "a",
            "build",
            "Build",
            "build-1",
            "build_1",
            "build-12",
            "built",
            "bulid",
            "guild",
            "deploy",
            "deploy-site",
            "deploy_sites",
            "dépôt",
            "test",
            "tests",
            "text",
            "unit-test",
        ]
        .map(str::to_owned)
        .into();
        candidates.extend((0..120).map(|number| format!("job{number}")));
        let search = SpellingCandidates::new(candidates.iter().map(String::as_str));
        for written in [
            "",
            "a",
            "ab",
            "buil",
            "build",
            "BUILD_1",
            "buidl",
            "xbuild",
            "job",
            "jbo7",
            "job77",
            "job119x",
            "jobb11",
            "deploysite",
            "depot",
            "tesst",
            "unit_tst",
            "something-else",
        ] {
            let wanted = spelling_without_case_and_separators(written);
            let most_edits = MOST_EDITS_TO_A_CLOSE_SPELLING.min(wanted.len() / 3);
            let mut found: Vec<String> = Vec::new();
            search.read_candidates_within(&wanted, most_edits, |candidate| {
                found.push((*candidate).to_owned());
                ControlFlow::Continue(())
            });
            found.sort_unstable();
            let mut expected = close_candidates_by_comparing_each(written, &candidates);
            expected.sort_unstable();
            similar_asserts::assert_eq!(actual: found, expected: expected, "{written}");
        }
    }

    fn compared_characters(names: &[String], written: &str, most_edits: usize) -> usize {
        SpellingCandidates::new(names.iter().map(String::as_str)).read_candidates_within(
            &spelling_without_case_and_separators(written),
            most_edits,
            |_| ControlFlow::Continue(()),
        )
    }

    fn numbered_names(start: &str, count: usize) -> Vec<String> {
        (0..count)
            .map(|number| format!("{start}{number}"))
            .collect()
    }

    /// Ten thousand of these names already have every start that is close to the written one.
    #[test]
    fn a_search_compares_no_more_characters_when_ten_times_as_many_names_resemble_the_written_one()
    {
        let names_with_binary_numbers = |count: usize| -> Vec<String> {
            (0..count).map(|number| format!("s{number:b}")).collect()
        };
        let compared = [10_000, 100_000].map(|count| {
            [
                compared_characters(&numbered_names("candidate-", count), "another-9", 2),
                compared_characters(&numbered_names("s", count), "s77x", 1),
                compared_characters(&names_with_binary_numbers(count), "s101xyz", 2),
            ]
        });
        similar_asserts::assert_eq!(actual: compared, expected: [[5, 551, 55]; 2]);
    }

    #[test]
    fn a_search_asks_about_two_of_the_equally_close_candidates() {
        let names = numbered_names("s", 1000);
        let asked_about = std::cell::RefCell::new(Vec::new());
        let candidates = SpellingCandidates::new(names.iter().map(String::as_str));
        let close = candidates.single_close_spelling_among("s7x", |candidate| {
            asked_about.borrow_mut().push(candidate.to_owned());
            true
        });
        similar_asserts::assert_eq!(
            actual: (close, asked_about.into_inner()),
            expected: (None, vec!["s7".to_owned(), "s70".to_owned()])
        );
    }

    #[test]
    fn a_search_leaves_out_the_candidates_that_the_caller_leaves_out() {
        let candidates = SpellingCandidates::new(["build", "built", "deploy"]);
        let close_to = |written: &str, left_out: &str| {
            candidates
                .single_close_spelling_among(written, |candidate| candidate != left_out)
                .map(|close| close.candidate)
        };
        similar_asserts::assert_eq!(
            actual: [
                close_to("builx", ""),
                close_to("builx", "built"),
                close_to("build", ""),
                close_to("build", "build"),
            ],
            expected: [None, Some("build"), None, Some("built")]
        );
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
