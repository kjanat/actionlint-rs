use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;

use crate::DistinctValues;
use crate::Location;
use crate::RuleId;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IncompleteRuleAnalysis {
    pub rule: RuleId,
    pub unchecked_location: Location,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnevaluatedPlace {
    pub rule: RuleId,
    pub explanation: String,
    pub document: String,
    pub location: Location,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnevaluatedReason<'completeness> {
    pub explanation: &'completeness str,
    pub document: &'completeness str,
}

impl fmt::Display for UnevaluatedReason<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} in {}", self.explanation, self.document)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UnevaluatedPlacesOfOneReason {
    rules: Vec<RuleId>,
    explanation: String,
    document: String,
    locations: Vec<Location>,
}

/// One group for each key, in the order in which the keys were first asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
struct GroupsByKey<Key: Eq + Hash, Group> {
    groups: Vec<Group>,
    positions: HashMap<Key, usize>,
}

impl<Key: Eq + Hash, Group> Default for GroupsByKey<Key, Group> {
    fn default() -> Self {
        Self {
            groups: Vec::new(),
            positions: HashMap::new(),
        }
    }
}

impl<Key: Eq + Hash, Group> GroupsByKey<Key, Group> {
    fn group_of(&mut self, key: Key, new_group: impl FnOnce(&Key) -> Group) -> &mut Group {
        let position = *self.positions.entry(key).or_insert_with_key(|key| {
            self.groups.push(new_group(key));
            self.groups.len() - 1
        });
        &mut self.groups[position]
    }

    fn retain_mut(&mut self, mut keeps: impl FnMut(&mut Group) -> bool) {
        let mut kept_count = 0;
        let mut positions_of_kept_groups = Vec::new();
        self.groups.retain_mut(|group| {
            let kept = keeps(group);
            positions_of_kept_groups.push(kept.then_some(kept_count));
            kept_count += usize::from(kept);
            kept
        });
        self.positions
            .retain(|_, position| match positions_of_kept_groups[*position] {
                Some(kept) => {
                    *position = kept;
                    true
                }
                None => false,
            });
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ExplanationInDocument {
    explanation: String,
    document: String,
}

type UnevaluatedPlacesByReason = GroupsByKey<ExplanationInDocument, UnevaluatedPlacesOfOneReason>;

impl UnevaluatedPlacesByReason {
    fn of(notes: &[UnevaluatedPlace]) -> Self {
        let mut grouped = Self::default();
        for note in notes {
            grouped.add(note);
        }
        grouped
    }

    fn add(&mut self, note: &UnevaluatedPlace) {
        let reason = ExplanationInDocument {
            explanation: note.explanation.clone(),
            document: note.document.clone(),
        };
        let skipped = self.group_of(reason, |reason| UnevaluatedPlacesOfOneReason {
            rules: Vec::new(),
            explanation: reason.explanation.clone(),
            document: reason.document.clone(),
            locations: Vec::new(),
        });
        if let Err(position) = skipped.rules.binary_search(&note.rule) {
            skipped.rules.insert(position, note.rule.clone());
        }
        if let Err(position) = skipped.locations.binary_search(&note.location) {
            skipped.locations.insert(position, note.location);
        }
    }
}

/// The rules whose findings a reason for incompleteness leaves out.
#[derive(Debug, Clone, PartialEq, Eq)]
enum AffectedRules {
    Every,
    Listed(Vec<RuleId>),
}

impl AffectedRules {
    fn joined_with(self, other: Self) -> Self {
        match (self, other) {
            (Self::Listed(mut rules), Self::Listed(others)) => {
                for rule in others {
                    if let Err(position) = rules.binary_search(&rule) {
                        rules.insert(position, rule);
                    }
                }
                Self::Listed(rules)
            }
            (Self::Every, _) | (_, Self::Every) => Self::Every,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LocatedReason {
    reason: String,
    locations: Vec<Location>,
    affected_rules: AffectedRules,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncompletenessNote<'completeness> {
    Reason {
        reason: &'completeness str,
        locations: &'completeness [Location],
    },
    Unevaluated {
        rules: &'completeness [RuleId],
        reason: UnevaluatedReason<'completeness>,
        locations: &'completeness [Location],
    },
}

impl fmt::Display for IncompletenessNote<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reason { reason, .. } => formatter.write_str(reason),
            Self::Unevaluated { rules, reason, .. } => match rules {
                [] => write!(formatter, "{reason}"),
                [rule] => write!(formatter, "rule {rule} {reason}"),
                [earlier @ .., last] => {
                    formatter.write_str("rules ")?;
                    for (index, rule) in earlier.iter().enumerate() {
                        if index > 0 {
                            formatter.write_str(", ")?;
                        }
                        write!(formatter, "{rule}")?;
                    }
                    write!(formatter, " and {last} {reason}")
                }
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Completeness {
    reasons_for_incompleteness: GroupsByKey<String, LocatedReason>,
    unevaluated_places: DistinctValues<UnevaluatedPlace>,
    unevaluated_places_by_reason: UnevaluatedPlacesByReason,
    incomplete_rule_analyses: DistinctValues<IncompleteRuleAnalysis>,
}

impl Completeness {
    pub fn complete() -> Self {
        Self::default()
    }

    pub fn incomplete(reason: impl Into<String>) -> Self {
        Self::complete().with_reason(reason.into(), &[], AffectedRules::Every)
    }

    pub fn incomplete_at(reason: impl Into<String>, location: Location) -> Self {
        Self::complete().with_reason(reason.into(), &[location], AffectedRules::Every)
    }

    /// A reason that leaves out only the findings of `rules`. It goes away when
    /// [`Completeness::retaining_rules`] keeps none of them.
    pub fn incomplete_for_rules_at(
        reason: impl Into<String>,
        rules: &[RuleId],
        location: Location,
    ) -> Self {
        let mut listed = rules.to_vec();
        listed.sort();
        listed.dedup();
        Self::complete().with_reason(reason.into(), &[location], AffectedRules::Listed(listed))
    }

    fn with_reason(
        mut self,
        reason: String,
        locations: &[Location],
        affected_rules: AffectedRules,
    ) -> Self {
        let located = self
            .reasons_for_incompleteness
            .group_of(reason, |reason| LocatedReason {
                reason: reason.clone(),
                locations: Vec::new(),
                affected_rules: AffectedRules::Listed(Vec::new()),
            });
        located.affected_rules =
            std::mem::replace(&mut located.affected_rules, AffectedRules::Every)
                .joined_with(affected_rules);
        for location in locations {
            if let Err(position) = located.locations.binary_search(location) {
                located.locations.insert(position, *location);
            }
        }
        self
    }

    pub fn with_unevaluated_place(mut self, note: UnevaluatedPlace) -> Self {
        if self.unevaluated_places.add(note.clone()) {
            self.unevaluated_places_by_reason.add(&note);
        }
        self
    }

    pub fn retaining_rules(mut self, keeps: impl Fn(&RuleId) -> bool) -> Self {
        self.reasons_for_incompleteness
            .retain_mut(|located| match &mut located.affected_rules {
                AffectedRules::Every => true,
                AffectedRules::Listed(rules) => {
                    rules.retain(|rule| keeps(rule));
                    !rules.is_empty()
                }
            });
        self.unevaluated_places.retain(|note| keeps(&note.rule));
        self.unevaluated_places_by_reason =
            UnevaluatedPlacesByReason::of(self.unevaluated_places.as_slice());
        self.incomplete_rule_analyses
            .retain(|analysis| keeps(&analysis.rule));
        self
    }

    /// Keeps the reasons that leave out a whole piece of the check, such as an action that could
    /// not be downloaded. A note on one value or one script goes away.
    pub fn without_notes_on_single_places(mut self) -> Self {
        self.reasons_for_incompleteness
            .retain_mut(|located| located.affected_rules == AffectedRules::Every);
        self.unevaluated_places = DistinctValues::default();
        self.unevaluated_places_by_reason = UnevaluatedPlacesByReason::default();
        self
    }

    pub fn with_incomplete_rule_analysis(mut self, analysis: IncompleteRuleAnalysis) -> Self {
        self.incomplete_rule_analyses.add(analysis);
        self
    }

    pub fn is_complete(&self) -> bool {
        self.reasons_for_incompleteness.groups.is_empty()
            && self.unevaluated_places.as_slice().is_empty()
            && self.incomplete_rule_analyses.as_slice().is_empty()
    }

    pub fn notes(&self) -> Vec<IncompletenessNote<'_>> {
        self.reasons_for_incompleteness
            .groups
            .iter()
            .map(|located| IncompletenessNote::Reason {
                reason: &located.reason,
                locations: &located.locations,
            })
            .chain(
                self.unevaluated_places_by_reason
                    .groups
                    .iter()
                    .map(|skipped| IncompletenessNote::Unevaluated {
                        rules: &skipped.rules,
                        reason: UnevaluatedReason {
                            explanation: &skipped.explanation,
                            document: &skipped.document,
                        },
                        locations: &skipped.locations,
                    }),
            )
            .collect()
    }

    pub fn reasons_for_incompleteness(&self) -> Vec<String> {
        self.notes().iter().map(ToString::to_string).collect()
    }

    pub fn incomplete_rule_analyses(&self) -> &[IncompleteRuleAnalysis] {
        self.incomplete_rule_analyses.as_slice()
    }

    pub fn combined_with(self, other: Self) -> Self {
        let with_reasons = other.reasons_for_incompleteness.groups.into_iter().fold(
            self,
            |completeness, located| {
                completeness.with_reason(located.reason, &located.locations, located.affected_rules)
            },
        );
        let combined = other
            .unevaluated_places
            .into_vec()
            .into_iter()
            .fold(with_reasons, Self::with_unevaluated_place);
        other
            .incomplete_rule_analyses
            .into_vec()
            .into_iter()
            .fold(combined, Self::with_incomplete_rule_analysis)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::hash::Hasher;

    use super::*;
    use crate::locations_and_edits_for_tests::location;

    struct CountedKey<'count> {
        number: usize,
        comparisons: &'count Cell<usize>,
    }

    impl PartialEq for CountedKey<'_> {
        fn eq(&self, other: &Self) -> bool {
            self.comparisons.set(self.comparisons.get() + 1);
            self.number == other.number
        }
    }

    impl Eq for CountedKey<'_> {}

    impl Hash for CountedKey<'_> {
        fn hash<H: Hasher>(&self, state: &mut H) {
            self.number.hash(state);
        }
    }

    #[test]
    fn a_key_is_compared_with_the_keys_of_few_groups() {
        const KEY_COUNT: usize = 1000;
        let comparisons = Cell::new(0);
        let mut groups = GroupsByKey::default();
        for number in 0..2 * KEY_COUNT {
            let key = CountedKey {
                number: number % KEY_COUNT,
                comparisons: &comparisons,
            };
            *groups.group_of(key, |_| 0) += 1;
        }
        similar_asserts::assert_eq!(actual: groups.groups, expected: vec![2; KEY_COUNT]);
        assert!(
            comparisons.get() < 10 * KEY_COUNT,
            "{} comparisons",
            comparisons.get()
        );
    }

    #[test]
    fn a_kept_group_is_found_again_after_others_went_away() {
        let mut groups: GroupsByKey<&str, Vec<u32>> = GroupsByKey::default();
        for (key, value) in [("a", 1), ("b", 2), ("a", 3), ("c", 4)] {
            groups.group_of(key, |_| Vec::new()).push(value);
        }
        groups.retain_mut(|group| group.len() == 1);
        for (key, value) in [("c", 5), ("a", 6), ("b", 7)] {
            groups.group_of(key, |_| Vec::new()).push(value);
        }
        similar_asserts::assert_eq!(
            actual: groups.groups,
            expected: [vec![2, 7], vec![4, 5], vec![6]]
        );
    }

    #[test]
    fn completeness_collects_reasons_when_combined() {
        assert!(Completeness::complete().is_complete());
        let combined = Completeness::incomplete("remote action unavailable")
            .combined_with(Completeness::complete())
            .combined_with(Completeness::incomplete("plugin timed out"));
        assert!(!combined.is_complete());
        similar_asserts::assert_eq!(
            actual: combined.reasons_for_incompleteness(),
            expected: ["remote action unavailable", "plugin timed out"]
        );
    }

    #[test]
    fn reasons_with_one_text_become_one_note_with_every_place_in_source_order() {
        let checkout = "\"actions/checkout@v4\" names no action or workflow file at its ref";
        let later_use = location(0, 40, 59);
        let earlier_use = location(0, 10, 29);
        let other_file = location(1, 5, 24);
        let completeness = Completeness::incomplete_at(checkout, later_use)
            .combined_with(Completeness::incomplete("plugin timed out"))
            .combined_with(Completeness::incomplete_at(checkout, other_file))
            .combined_with(Completeness::incomplete_at(checkout, earlier_use))
            .combined_with(Completeness::incomplete_at(checkout, later_use));
        similar_asserts::assert_eq!(
            actual: completeness.notes(),
            expected: [
                IncompletenessNote::Reason {
                    reason: checkout,
                    locations: &[earlier_use, later_use, other_file],
                },
                IncompletenessNote::Reason {
                    reason: "plugin timed out",
                    locations: &[],
                },
            ]
        );
        similar_asserts::assert_eq!(
            actual: completeness.reasons_for_incompleteness(),
            expected: [checkout, "plugin timed out"]
        );
    }

    #[test]
    fn unevaluated_places_with_one_reason_become_one_note_with_the_rules_and_every_place() {
        let note = |rule: &str, reason: UnevaluatedReason<'_>, place: Location| UnevaluatedPlace {
            rule: RuleId::new(rule).unwrap(),
            explanation: reason.explanation.to_owned(),
            document: reason.document.to_owned(),
            location: place,
        };
        let pwsh = UnevaluatedReason {
            explanation: "cannot check the run scripts under shell \"pwsh\"",
            document: "ci.yml",
        };
        let main_file = UnevaluatedReason {
            explanation: "cannot check runs.main",
            document: "a.yml",
        };
        let first_step = location(0, 10, 20);
        let second_step = location(0, 30, 40);
        let manifest = location(1, 5, 9);
        let completeness = Completeness::incomplete("plugin timed out")
            .with_unevaluated_place(note("shellcheck", pwsh, first_step))
            .combined_with(
                Completeness::complete()
                    .with_unevaluated_place(note("invalid-output-file", pwsh, first_step))
                    .with_unevaluated_place(note("shellcheck", pwsh, second_step))
                    .with_unevaluated_place(note("missing-file", main_file, manifest))
                    .with_unevaluated_place(note("errexit-status", pwsh, second_step)),
            );
        assert!(!completeness.is_complete());
        let rules = |names: &[&str]| -> Vec<RuleId> {
            names
                .iter()
                .map(|name| RuleId::new(name).unwrap())
                .collect()
        };
        let pwsh_rules = rules(&["errexit-status", "invalid-output-file", "shellcheck"]);
        let missing_file_rules = rules(&["missing-file"]);
        similar_asserts::assert_eq!(
            actual: completeness.notes(),
            expected: [
                IncompletenessNote::Reason {
                    reason: "plugin timed out",
                    locations: &[],
                },
                IncompletenessNote::Unevaluated {
                    rules: &pwsh_rules,
                    reason: pwsh,
                    locations: &[first_step, second_step],
                },
                IncompletenessNote::Unevaluated {
                    rules: &missing_file_rules,
                    reason: main_file,
                    locations: &[manifest],
                },
            ]
        );
        let only_invalid_output_file = completeness
            .retaining_rules(|rule| !["shellcheck", "errexit-status"].contains(&rule.as_str()));
        let invalid_output_file_rules = rules(&["invalid-output-file"]);
        similar_asserts::assert_eq!(
            actual: only_invalid_output_file.notes(),
            expected: [
                IncompletenessNote::Reason {
                    reason: "plugin timed out",
                    locations: &[],
                },
                IncompletenessNote::Unevaluated {
                    rules: &invalid_output_file_rules,
                    reason: pwsh,
                    locations: &[first_step],
                },
                IncompletenessNote::Unevaluated {
                    rules: &missing_file_rules,
                    reason: main_file,
                    locations: &[manifest],
                },
            ]
        );
        let only_notes = Completeness::complete()
            .with_unevaluated_place(note("shellcheck", pwsh, first_step))
            .retaining_rules(|rule| rule.as_str() != "shellcheck");
        assert!(only_notes.is_complete());
    }

    #[test]
    fn a_reason_for_listed_rules_goes_with_the_last_of_them() {
        let step = location(0, 3, 22);
        let script_rules = [
            RuleId::new("shellcheck").unwrap(),
            RuleId::new("errexit-status").unwrap(),
        ];
        let completeness = Completeness::incomplete_for_rules_at(
            "\"pwsh\": not checked (no plugin)",
            &script_rules,
            step,
        )
        .combined_with(Completeness::incomplete("plugin timed out"));
        let without_shellcheck = completeness
            .clone()
            .retaining_rules(|rule| rule.as_str() != "shellcheck");
        let without_either = completeness.retaining_rules(|_| false);
        similar_asserts::assert_eq!(
            actual: (
                without_shellcheck.reasons_for_incompleteness(),
                without_either.reasons_for_incompleteness(),
            ),
            expected: (
                vec![
                    "\"pwsh\": not checked (no plugin)".to_owned(),
                    "plugin timed out".to_owned(),
                ],
                vec!["plugin timed out".to_owned()],
            )
        );
    }

    #[test]
    fn completeness_keeps_each_incomplete_rule_analysis_once() {
        let unknown_input = IncompleteRuleAnalysis {
            rule: RuleId::new("unknown-input").unwrap(),
            unchecked_location: location(0, 3, 22),
        };
        let required_input = IncompleteRuleAnalysis {
            rule: RuleId::new("required-input").unwrap(),
            unchecked_location: location(0, 3, 22),
        };
        let first = Completeness::complete().with_incomplete_rule_analysis(unknown_input.clone());
        assert!(!first.is_complete());
        similar_asserts::assert_eq!(
            actual: first.reasons_for_incompleteness(),
            expected: [] as [String; 0]
        );
        let combined = first.combined_with(
            Completeness::complete()
                .with_incomplete_rule_analysis(unknown_input.clone())
                .with_incomplete_rule_analysis(required_input.clone()),
        );
        similar_asserts::assert_eq!(
            actual: combined.incomplete_rule_analyses(),
            expected: [unknown_input, required_input]
        );
    }

    #[test]
    fn each_note_shape_reads_as_one_sentence() {
        let rules = |names: &[&str]| -> Vec<RuleId> {
            names
                .iter()
                .map(|name| RuleId::new(name).unwrap())
                .collect()
        };
        let pwsh = UnevaluatedReason {
            explanation: "cannot check the run scripts under shell \"pwsh\"",
            document: "ci.yml",
        };
        let no_rule = rules(&[]);
        let one_rule = rules(&["shellcheck"]);
        let two_rules = rules(&["errexit-status", "shellcheck"]);
        let three_rules = rules(&["errexit-status", "invalid-output-file", "shellcheck"]);
        let skipped = |rules| IncompletenessNote::Unevaluated {
            rules,
            reason: pwsh,
            locations: &[],
        };
        let shapes = [
            (
                "reason",
                IncompletenessNote::Reason {
                    reason: "plugin timed out",
                    locations: &[],
                },
            ),
            ("no rule", skipped(&no_rule)),
            ("one rule", skipped(&one_rule)),
            ("two rules", skipped(&two_rules)),
            ("three rules", skipped(&three_rules)),
        ];
        let sentences: Vec<(&str, String)> = shapes
            .iter()
            .map(|(shape, note)| (*shape, note.to_string()))
            .collect();
        similar_asserts::assert_eq!(
            actual: sentences,
            expected: [
                ("reason", "plugin timed out".to_owned()),
                (
                    "no rule",
                    "cannot check the run scripts under shell \"pwsh\" in ci.yml".to_owned()
                ),
                (
                    "one rule",
                    "rule shellcheck cannot check the run scripts under shell \"pwsh\" in ci.yml"
                        .to_owned()
                ),
                (
                    "two rules",
                    "rules errexit-status and shellcheck cannot check the run scripts under shell \"pwsh\" in ci.yml"
                        .to_owned()
                ),
                (
                    "three rules",
                    "rules errexit-status, invalid-output-file and shellcheck cannot check the run scripts under shell \"pwsh\" in ci.yml"
                        .to_owned()
                ),
            ]
        );
    }
}
