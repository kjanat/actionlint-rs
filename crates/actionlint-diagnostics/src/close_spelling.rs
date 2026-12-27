use crate::FixApplicability;

pub const MOST_EDITS_TO_CLOSE_SPELLING: usize = 2;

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

const FEWEST_CHARACTERS_OF_SHORTENED_NAME: usize = 4;

fn without_case_and_separators(character: char) -> char {
    match character {
        '_' => '-',
        other => other.to_ascii_lowercase(),
    }
}

fn spelling_without_case_and_separators(text: &str) -> Vec<char> {
    text.chars().map(without_case_and_separators).collect()
}

fn first_characters(text: &str, character_count: usize) -> &str {
    text.char_indices()
        .nth(character_count)
        .map_or(text, |(end, _)| &text[..end])
}

/// Distinct names in an order that puts the names with the same first characters next to each
/// other, such as the alphabetical one.
pub trait NamesGroupedByStart: Iterator<Item: AsRef<str> + Copy> {
    /// Skips the names that come next and have the same first `character_count` characters as the
    /// name before them. It may skip those that have them in another ASCII case too.
    fn skip_names_with_same_prefix(&mut self, character_count: usize);
}

/// Candidates in alphabetical order, for a search that reads only those whose first characters are
/// close to the written text.
///
/// A candidate is a close spelling when it equals the written text apart from ASCII case and the
/// choice between `-` and `_`, or when at most [`MOST_EDITS_TO_CLOSE_SPELLING`] edits, and at
/// most one edit per three characters of the written text, turn one into the other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellingCandidates<Candidate> {
    in_alphabetical_order: Vec<Candidate>,
}

impl<Candidate> Default for SpellingCandidates<Candidate> {
    fn default() -> Self {
        Self {
            in_alphabetical_order: Vec::new(),
        }
    }
}

struct UnreadCandidates<'candidates, Candidate> {
    last: Option<&'candidates Candidate>,
    unread: &'candidates [Candidate],
}

impl<'candidates, Candidate> Iterator for UnreadCandidates<'candidates, Candidate> {
    type Item = &'candidates Candidate;

    fn next(&mut self) -> Option<Self::Item> {
        let (next, after) = self.unread.split_first()?;
        self.last = Some(next);
        self.unread = after;
        Some(next)
    }
}

impl<Candidate: AsRef<str>> NamesGroupedByStart for UnreadCandidates<'_, Candidate> {
    fn skip_names_with_same_prefix(&mut self, character_count: usize) {
        let Some(last) = self.last else {
            return;
        };
        let start = first_characters(last.as_ref(), character_count);
        let skipped = self
            .unread
            .partition_point(|candidate| candidate.as_ref().starts_with(start));
        self.unread = &self.unread[skipped..];
    }
}

const COUNTS_PER_ROW: usize = 2 * MOST_EDITS_TO_CLOSE_SPELLING + 1;

/// More edits than any search allows.
const TOO_MANY_EDITS: usize = MOST_EDITS_TO_CLOSE_SPELLING + 1;

/// The number of edits between the wanted spelling and each start of a candidate.
///
/// Row `length` holds the Levenshtein distances between the first `length` characters of the
/// candidate and the starts of the wanted spelling that are at most
/// [`MOST_EDITS_TO_CLOSE_SPELLING`] characters shorter or longer. Every other start needs more
/// edits than a search allows.
///
/// Characters that no name has stand around the wanted spelling, so that each row is full. The
/// counts that include them are no lower than the lowest count without them.
struct EditCounts {
    wanted_between_padding: Vec<Option<char>>,
    wanted_length: usize,
    /// The characters of the candidate that have a row, without case and separators.
    counted: Vec<char>,
    rows: Vec<[usize; COUNTS_PER_ROW]>,
}

impl EditCounts {
    fn new(wanted: &[char]) -> Self {
        let padding = [None; COUNTS_PER_ROW];
        Self {
            wanted_between_padding: padding
                .into_iter()
                .chain(wanted.iter().copied().map(Some))
                .chain(padding)
                .collect(),
            wanted_length: wanted.len(),
            counted: Vec::new(),
            rows: vec![std::array::from_fn(|column| {
                column.abs_diff(MOST_EDITS_TO_CLOSE_SPELLING)
            })],
        }
    }

    fn keep_first_characters(&mut self, length: usize) {
        self.counted.truncate(length);
        self.rows.truncate(length + 1);
    }

    /// Adds the row of one more character of the candidate and gives its lowest count.
    fn add_character(&mut self, character: char) -> usize {
        let previous = self.rows[self.counted.len()];
        let first_wanted = self.rows.len() + COUNTS_PER_ROW - MOST_EDITS_TO_CLOSE_SPELLING - 1;
        let wanted = self
            .wanted_between_padding
            .get(first_wanted..first_wanted + COUNTS_PER_ROW)
            .unwrap_or(&[None; COUNTS_PER_ROW]);
        let mut row = [TOO_MANY_EDITS; COUNTS_PER_ROW];
        let mut added = TOO_MANY_EDITS;
        for column in 0..COUNTS_PER_ROW {
            let replaced = previous[column] + usize::from(wanted[column] != Some(character));
            let removed = previous
                .get(column + 1)
                .map_or(TOO_MANY_EDITS, |edits| edits + 1);
            row[column] = replaced.min(removed).min(added);
            added = row[column] + 1;
        }
        self.counted.push(character);
        self.rows.push(row);
        row.into_iter().min().unwrap_or(TOO_MANY_EDITS)
    }

    fn between_whole_spellings(&self) -> usize {
        (self.wanted_length + MOST_EDITS_TO_CLOSE_SPELLING)
            .checked_sub(self.counted.len())
            .and_then(|column| self.rows.last()?.get(column).copied())
            .unwrap_or(TOO_MANY_EDITS)
    }
}

impl<Candidate: AsRef<str>> SpellingCandidates<Candidate> {
    pub fn new(candidates: impl IntoIterator<Item = Candidate>) -> Self {
        let mut in_alphabetical_order: Vec<Candidate> = candidates.into_iter().collect();
        in_alphabetical_order.sort_unstable_by(|left, right| left.as_ref().cmp(right.as_ref()));
        in_alphabetical_order.dedup_by(|later, earlier| (*later).as_ref() == (*earlier).as_ref());
        Self {
            in_alphabetical_order,
        }
    }

    /// The one candidate that is a close spelling of the written text.
    ///
    /// A candidate that differs only in case or separators wins over a candidate that needs edits.
    /// When two distinct candidates are equally close, no candidate is the one, and the result is
    /// `None`.
    pub fn single_close_spelling(&self, written: &str) -> Option<CloseSpelling<'_>> {
        self.single_close_spelling_among(written, |_| true)
    }

    /// The one candidate that `written` shortens, such as `working-directory` for `working-dir`.
    ///
    /// The result is `None` for fewer than `FEWEST_CHARACTERS_OF_SHORTENED_NAME` characters.
    pub fn single_name_shortened_to(&self, written: &str) -> Option<CloseSpelling<'_>> {
        let wanted = spelling_without_case_and_separators(written);
        if wanted.len() < FEWEST_CHARACTERS_OF_SHORTENED_NAME {
            return None;
        }
        let mut longer_names = self
            .in_alphabetical_order
            .iter()
            .map(AsRef::as_ref)
            .filter(|name| spelling_without_case_and_separators(name).starts_with(&wanted));
        let candidate = longer_names.next()?;
        longer_names.next().is_none().then_some(CloseSpelling {
            candidate,
            difference: SpellingDifference::FewEdits,
        })
    }

    /// [`Self::single_close_spelling`] of the candidates for which `counts` is true.
    pub fn single_close_spelling_among(
        &self,
        written: &str,
        counts: impl Fn(&str) -> bool,
    ) -> Option<CloseSpelling<'_>> {
        let (candidate, difference) = single_close_name(written, self.unread(), counts)?;
        Some(CloseSpelling {
            candidate: candidate.as_ref(),
            difference,
        })
    }

    fn unread(&self) -> UnreadCandidates<'_, Candidate> {
        UnreadCandidates {
            last: None,
            unread: &self.in_alphabetical_order,
        }
    }
}

fn single_close_name<Names: NamesGroupedByStart>(
    written: &str,
    names: Names,
    counts: impl Fn(&str) -> bool,
) -> Option<(Names::Item, SpellingDifference)> {
    let wanted = spelling_without_case_and_separators(written);
    let most_edits = MOST_EDITS_TO_CLOSE_SPELLING.min(wanted.len() / 3);
    let mut closest: Option<(Names::Item, usize)> = None;
    let mut is_the_only_one = true;
    read_names_within(&wanted, most_edits, names, |name, edits| {
        if !counts(name.as_ref()) {
            return SearchAfterCloseName::GoesOnWithSameEdits;
        }
        is_the_only_one = closest.is_none_or(|(_, fewest_edits)| edits < fewest_edits);
        closest = Some((name, edits));
        if is_the_only_one {
            return SearchAfterCloseName::GoesOnWithAtMost(edits);
        }
        match edits.checked_sub(1) {
            Some(fewer) => SearchAfterCloseName::GoesOnWithAtMost(fewer),
            None => SearchAfterCloseName::Ends,
        }
    });
    let (name, edits) = closest?;
    let difference = if edits == 0 {
        SpellingDifference::CaseOrSeparatorsOnly
    } else {
        SpellingDifference::FewEdits
    };
    (is_the_only_one && name.as_ref() != written).then_some((name, difference))
}

enum SearchAfterCloseName {
    GoesOnWithSameEdits,
    GoesOnWithAtMost(usize),
    Ends,
}

/// Gives each name that at most `most_edits` edits turn into the wanted spelling, in order and with
/// the number of those edits. The result is the number of characters that it compared with the
/// wanted spelling.
///
/// Neighbours share their first characters, so the edit counts of those are kept. Where the first
/// characters already need too many edits, every name that starts with them is skipped.
fn read_names_within<Names: NamesGroupedByStart>(
    wanted: &[char],
    mut most_edits: usize,
    mut unread: Names,
    mut close: impl FnMut(Names::Item, usize) -> SearchAfterCloseName,
) -> usize {
    let mut counts = EditCounts::new(wanted);
    let mut compared_characters = 0;
    while let Some(name) = unread.next() {
        let mut length = 0;
        let mut is_too_far = false;
        for character in name.as_ref().chars().map(without_case_and_separators) {
            if counts.counted.get(length) != Some(&character) {
                counts.keep_first_characters(length);
                compared_characters += 1;
                is_too_far = counts.add_character(character) > most_edits;
            }
            length += 1;
            if is_too_far {
                break;
            }
        }
        if is_too_far {
            unread.skip_names_with_same_prefix(length);
            continue;
        }
        counts.keep_first_characters(length);
        let edits = counts.between_whole_spellings();
        if edits > most_edits {
            continue;
        }
        match close(name, edits) {
            SearchAfterCloseName::GoesOnWithSameEdits => {}
            SearchAfterCloseName::GoesOnWithAtMost(fewer) => most_edits = fewer,
            SearchAfterCloseName::Ends => break,
        }
    }
    compared_characters
}

/// [`SpellingCandidates::single_close_spelling`] for one written text.
pub fn single_close_spelling<'candidate>(
    written: &str,
    candidates: impl IntoIterator<Item = &'candidate str>,
) -> Option<CloseSpelling<'candidate>> {
    let candidates = SpellingCandidates::new(candidates);
    single_close_name(written, candidates.unread(), |_| true).map(|(candidate, difference)| {
        CloseSpelling {
            candidate,
            difference,
        }
    })
}

/// [`SpellingCandidates::single_close_spelling_among`] of names that the caller holds in an order.
pub fn single_close_spelling_of_grouped_names<'name>(
    written: &str,
    names: impl NamesGroupedByStart<Item = &'name str>,
    counts: impl Fn(&str) -> bool,
) -> Option<CloseSpelling<'name>> {
    single_close_name(written, names, counts).map(|(candidate, difference)| CloseSpelling {
        candidate,
        difference,
    })
}

/// The candidate that the fewest edits turn into the written text, when at most
/// [`MOST_EDITS_TO_CLOSE_SPELLING`] edits do.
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
        .filter(|(edits, _)| *edits <= MOST_EDITS_TO_CLOSE_SPELLING)
        .min()
        .map(|(_, candidate)| candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortened_name_has_one_longer_match() {
        let keys = SpellingCandidates::new([
            "working-directory",
            "timeout-minutes",
            "branches",
            "branches-ignore",
        ]);
        let shortened = |written| {
            keys.single_name_shortened_to(written)
                .map(|close| (close.candidate, close.difference))
        };
        similar_asserts::assert_eq!(
            actual: [shortened("working-dir"), shortened("Timeout"), shortened("bran"), shortened("tim")],
            expected: [
                Some(("working-directory", SpellingDifference::FewEdits)),
                Some(("timeout-minutes", SpellingDifference::FewEdits)),
                None,
                None,
            ]
        );
    }

    #[test]
    fn case_or_separator_difference_is_safe_rename() {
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
    fn single_candidate_within_allowed_edits_needs_review() {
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

    /// Each close candidate after the number of its edits, by a comparison with every candidate.
    fn close_candidates_by_comparing_each<'candidate>(
        written: &str,
        candidates: &'candidate [String],
    ) -> Vec<(usize, &'candidate str)> {
        let text = |text: &str| -> String {
            spelling_without_case_and_separators(text)
                .into_iter()
                .collect()
        };
        let most_edits = MOST_EDITS_TO_CLOSE_SPELLING.min(written.chars().count() / 3);
        let mut close: Vec<(usize, &str)> = candidates
            .iter()
            .map(|candidate| {
                (
                    strsim::levenshtein(&text(written), &text(candidate)),
                    candidate.as_str(),
                )
            })
            .filter(|(edits, _)| *edits <= most_edits)
            .collect();
        close.sort_unstable();
        close
    }

    #[test]
    fn ordered_search_matches_pairwise_comparison() {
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
            "DEPLOY-SITES",
            "Deploy_site-2",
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
            "deploy-site2",
            "Deploy-Sites",
            "depot",
            "tesst",
            "unit_tst",
            "something-else",
        ] {
            let wanted = spelling_without_case_and_separators(written);
            let most_edits = MOST_EDITS_TO_CLOSE_SPELLING.min(wanted.len() / 3);
            let mut found: Vec<(usize, &str)> = Vec::new();
            read_names_within(&wanted, most_edits, search.unread(), |candidate, edits| {
                found.push((edits, *candidate));
                SearchAfterCloseName::GoesOnWithSameEdits
            });
            found.sort_unstable();
            let expected = close_candidates_by_comparing_each(written, &candidates);
            similar_asserts::assert_eq!(actual: found, expected: expected, "{written}");
            let the_one = match expected.as_slice() {
                [(_, first), ..] if *first == written => None,
                [(fewest, _), (edits, _), ..] if fewest == edits => None,
                [(_, first), ..] => Some(*first),
                [] => None,
            };
            similar_asserts::assert_eq!(
                actual: search.single_close_spelling(written).map(|close| close.candidate),
                expected: the_one,
                "{written}"
            );
        }
    }

    fn compared_characters(names: &[String], written: &str, most_edits: usize) -> usize {
        let candidates = SpellingCandidates::new(names.iter().map(String::as_str));
        read_names_within(
            &spelling_without_case_and_separators(written),
            most_edits,
            candidates.unread(),
            |_, _| SearchAfterCloseName::GoesOnWithSameEdits,
        )
    }

    fn numbered_names(start: &str, count: usize) -> Vec<String> {
        (0..count)
            .map(|number| format!("{start}{number}"))
            .collect()
    }

    /// Ten thousand of these names already have every start that is close to the written one.
    #[test]
    fn tenfold_similar_names_cost_no_more_comparisons() {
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
    fn search_asks_about_two_equally_close_candidates() {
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
    fn search_honours_caller_exclusions() {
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
    fn closest_spelling_counts_case_and_separators_and_takes_first_tie() {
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
