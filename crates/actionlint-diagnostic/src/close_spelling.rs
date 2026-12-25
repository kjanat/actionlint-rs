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

/// The number of edits between the wanted spelling and each start of a candidate.
///
/// The count `wanted_length` of row `length` is the Levenshtein distance between the first `length`
/// characters of the candidate and the first `wanted_length` characters of the wanted spelling.
struct EditCounts<'wanted> {
    wanted: &'wanted [char],
    /// The rows one after the other, each of `wanted.len() + 1` counts.
    rows: Vec<usize>,
}

impl<'wanted> EditCounts<'wanted> {
    fn new(wanted: &'wanted [char]) -> Self {
        Self {
            wanted,
            rows: (0..=wanted.len()).collect(),
        }
    }

    fn keep_the_first_characters(&mut self, length: usize) {
        self.rows.truncate((length + 1) * (self.wanted.len() + 1));
    }

    /// Adds the row of one more character of the candidate and gives its lowest count.
    fn add_character(&mut self, character: char) -> usize {
        let previous = self.rows.len() - self.wanted.len() - 1;
        let mut left = self.rows[previous] + 1;
        let mut fewest = left;
        self.rows.push(left);
        for (index, wanted) in self.wanted.iter().enumerate() {
            let replaced = self.rows[previous + index] + usize::from(*wanted != character);
            left = replaced
                .min(self.rows[previous + index + 1] + 1)
                .min(left + 1);
            fewest = fewest.min(left);
            self.rows.push(left);
        }
        fewest
    }

    fn between_the_whole_spellings(&self) -> Option<usize> {
        self.rows.last().copied()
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
        let mut fewest: Option<(usize, &Candidate)> = None;
        let mut is_the_only_one = true;
        self.read_close_candidates(written, |edits, candidate| {
            if !counts(candidate.as_ref()) {
                return;
            }
            match fewest {
                Some((earlier, _)) if earlier < edits => {}
                Some((earlier, _)) if earlier == edits => is_the_only_one = false,
                Some(_) | None => {
                    fewest = Some((edits, candidate));
                    is_the_only_one = true;
                }
            }
        });
        let (edits, candidate) = fewest.filter(|_| is_the_only_one)?;
        if self.holds(written) && counts(written) {
            return None;
        }
        let difference = if edits == 0 {
            SpellingDifference::CaseOrSeparatorsOnly
        } else {
            SpellingDifference::FewEdits
        };
        Some((candidate, difference))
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

    /// Reads the candidates in order and gives each close one with its number of edits. The result
    /// is the number of characters that it compared with the written text.
    ///
    /// Neighbours share their first characters, so the edit counts of those are kept. Where the
    /// first characters already need too many edits, every candidate that starts with them is
    /// skipped.
    fn read_close_candidates<'candidates>(
        &'candidates self,
        written: &str,
        mut close: impl FnMut(usize, &'candidates Candidate),
    ) -> usize {
        let wanted = spelling_without_case_and_separators(written);
        let most_edits = MOST_EDITS_TO_A_CLOSE_SPELLING.min(wanted.len() / 3);
        let mut counts = EditCounts::new(&wanted);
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
                    if let Some(edits) = counts.between_the_whole_spellings()
                        && edits <= most_edits
                    {
                        close(edits, &next.candidate);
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
            let mut found: Vec<String> = Vec::new();
            search.read_close_candidates(written, |_, candidate| {
                found.push((*candidate).to_owned());
            });
            found.sort_unstable();
            let mut expected = close_candidates_by_comparing_each(written, &candidates);
            expected.sort_unstable();
            similar_asserts::assert_eq!(actual: found, expected: expected, "{written}");
        }
    }

    #[test]
    fn a_search_among_many_candidates_compares_few_characters() {
        let compared_characters = |candidate_count: usize| {
            let candidates: Vec<String> = (0..candidate_count)
                .map(|number| format!("candidate-{number}"))
                .collect();
            SpellingCandidates::new(candidates.iter().map(String::as_str))
                .read_close_candidates("another-9", |_, _| {})
        };
        similar_asserts::assert_eq!(
            actual: [100, 100_000].map(compared_characters),
            expected: [5, 5]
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
