use actionlint_workflow_documents::model::RawValue;
use actionlint_workflow_documents::model::RawValueKind;
use actionlint_workflow_documents::model::ScalarValue;
use actionlint_workflow_documents::model_queries::MatrixDomains;
use actionlint_workflow_documents::model_queries::MatrixKeyPresence;
use actionlint_workflow_documents::model_queries::MatrixKeyValues;
use actionlint_workflow_documents::model_queries::matrix_combinations_of;
use actionlint_workflow_documents::model_queries::matrix_domains_of;
use indoc::formatdoc;

use crate::lowered_workflow;

fn domains_of(strategy: &str) -> Vec<(String, Option<Vec<String>>, MatrixKeyPresence)> {
    let workflow = lowered_workflow(&formatdoc!(
        r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
            {strategy}    steps:
                  - run: a
        "#
    ));
    let job = &workflow.jobs.as_ref().unwrap().jobs[0];
    match matrix_domains_of(job) {
        MatrixDomains::Keys(keys) => keys
            .into_iter()
            .map(|key| {
                let values = match key.values {
                    MatrixKeyValues::Enumerated(values) => Some(
                        values
                            .iter()
                            .map(|value| match &value.kind {
                                RawValueKind::Scalar(ScalarValue::String(text)) => text.clone(),
                                RawValueKind::SingleExpression(_)
                                | RawValueKind::Interpolated(_) => "expression".to_owned(),
                                other @ RawValueKind::Scalar(_)
                                | other @ RawValueKind::Sequence(_)
                                | other @ RawValueKind::Mapping(_)
                                | other @ RawValueKind::Unavailable => format!("{other:?}"),
                            })
                            .collect(),
                    ),
                    MatrixKeyValues::Undetermined => None,
                };
                (key.name, values, key.presence)
            })
            .collect(),
        MatrixDomains::NoMatrix => vec![(
            "no matrix".to_owned(),
            None,
            MatrixKeyPresence::MayBeMissing,
        )],
        MatrixDomains::Undetermined => {
            vec![(
                "undetermined".to_owned(),
                None,
                MatrixKeyPresence::MayBeMissing,
            )]
        }
    }
}

fn texts(values: &[&str]) -> Option<Vec<String>> {
    Some(values.iter().map(|value| (*value).to_owned()).collect())
}

#[test]
fn axes_and_merged_includes_are_present_in_every_combination() {
    similar_asserts::assert_eq!(
        actual: domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        OS: [linux, macos]\n",
            "        include:\n",
            "          - os: linux\n",
            "            extra: x\n",
            "          - os: macos\n",
            "            extra: y\n",
        )),
        expected: [
            (
                "extra".to_owned(),
                texts(&["x", "y"]),
                MatrixKeyPresence::MayBeMissing
            ),
            (
                "os".to_owned(),
                texts(&["linux", "macos"]),
                MatrixKeyPresence::InEveryCombination
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux]\n",
            "        include:\n",
            "          - extra: x\n",
        )),
        expected: [
            (
                "extra".to_owned(),
                texts(&["x"]),
                MatrixKeyPresence::InEveryCombination
            ),
            (
                "os".to_owned(),
                texts(&["linux"]),
                MatrixKeyPresence::InEveryCombination
            ),
        ]
    );
}

#[test]
fn added_combinations_and_partial_includes_may_miss_a_key() {
    similar_asserts::assert_eq!(
        actual: domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux]\n",
            "        include:\n",
            "          - os: windows\n",
            "          - extra: x\n",
        )),
        expected: [
            (
                "extra".to_owned(),
                texts(&["x"]),
                MatrixKeyPresence::MayBeMissing
            ),
            (
                "os".to_owned(),
                texts(&["linux", "windows"]),
                MatrixKeyPresence::InEveryCombination
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux, macos]\n",
            "        exclude:\n",
            "          - os: linux\n",
            "        include:\n",
            "          - os: linux\n",
            "            extra: x\n",
            "          - other: y\n",
        )),
        expected: [
            (
                "extra".to_owned(),
                texts(&["x"]),
                MatrixKeyPresence::MayBeMissing
            ),
            (
                "os".to_owned(),
                texts(&["linux", "macos"]),
                MatrixKeyPresence::InEveryCombination
            ),
            (
                "other".to_owned(),
                texts(&["y"]),
                MatrixKeyPresence::MayBeMissing
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux]\n",
            "        arch: [x64]\n",
            "        include:\n",
            "          - os: macos\n",
        )),
        expected: [
            (
                "arch".to_owned(),
                texts(&["x64"]),
                MatrixKeyPresence::MayBeMissing
            ),
            (
                "os".to_owned(),
                texts(&["linux", "macos"]),
                MatrixKeyPresence::InEveryCombination
            ),
        ]
    );
}

#[test]
fn a_value_that_every_exclusion_removes_leaves_the_domain() {
    similar_asserts::assert_eq!(
        actual: domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux, macos, windows]\n",
            "        arch: [x64, arm64]\n",
            "        exclude:\n",
            "          - os: windows\n",
            "          - os: macos\n",
            "            arch: x64\n",
        )),
        expected: [
            (
                "arch".to_owned(),
                texts(&["x64", "arm64"]),
                MatrixKeyPresence::InEveryCombination
            ),
            (
                "os".to_owned(),
                texts(&["linux", "macos"]),
                MatrixKeyPresence::InEveryCombination
            ),
        ]
    );
}

#[test]
fn computed_matrices_and_invalid_exclusions_are_undetermined() {
    let undetermined = vec![(
        "undetermined".to_owned(),
        None,
        MatrixKeyPresence::MayBeMissing,
    )];
    for strategy in [
        concat!(
            "    strategy:\n",
            "      matrix: ${{ fromJSON(inputs.matrix) }}\n",
        ),
        "    strategy: ${{ fromJSON(inputs.strategy) }}\n",
        concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux]\n",
            "        exclude:\n",
            "          - arch: x64\n",
        ),
        concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux]\n",
            "        exclude:\n",
            "          - {}\n",
        ),
        concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux]\n",
            "        include: ${{ fromJSON(inputs.include) }}\n",
        ),
    ] {
        similar_asserts::assert_eq!(actual: domains_of(strategy), expected: undetermined, "{strategy}");
    }
    similar_asserts::assert_eq!(
        actual: domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: ${{ fromJSON(inputs.os) }}\n",
        )),
        expected: [("os".to_owned(), None, MatrixKeyPresence::InEveryCombination)]
    );
    similar_asserts::assert_eq!(
        actual: domains_of(concat!("    strategy:\n", "      fail-fast: false\n",)),
        expected: [(
            "no matrix".to_owned(),
            None,
            MatrixKeyPresence::MayBeMissing
        )]
    );
    similar_asserts::assert_eq!(
        actual: domains_of(""),
        expected: [(
            "no matrix".to_owned(),
            None,
            MatrixKeyPresence::MayBeMissing
        )]
    );
}

#[test]
fn dynamic_axis_values_leave_includes_unmerged() {
    similar_asserts::assert_eq!(
        actual: domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux, '${{ inputs.os }}']\n",
            "        include:\n",
            "          - os: linux\n",
            "            extra: x\n",
        )),
        expected: [
            (
                "extra".to_owned(),
                texts(&["x"]),
                MatrixKeyPresence::MayBeMissing
            ),
            (
                "os".to_owned(),
                texts(&["linux", "expression"]),
                MatrixKeyPresence::InEveryCombination
            ),
        ]
    );
}

fn combinations_of(workflow: &str) -> Option<Vec<Vec<(String, String)>>> {
    let workflow = lowered_workflow(workflow);
    let job = &workflow.jobs.as_ref().unwrap().jobs[0];
    matrix_combinations_of(job).map(|combinations| {
        combinations
            .into_iter()
            .map(|combination| {
                combination
                    .into_iter()
                    .map(|(name, value)| match &value.kind {
                        RawValueKind::Scalar(ScalarValue::String(text)) => (name, text.clone()),
                        other @ (RawValueKind::Scalar(_)
                        | RawValueKind::SingleExpression(_)
                        | RawValueKind::Interpolated(_)
                        | RawValueKind::Sequence(_)
                        | RawValueKind::Mapping(_)
                        | RawValueKind::Unavailable) => (name, format!("{other:?}")),
                    })
                    .collect()
            })
            .collect()
    })
}

fn combination(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

#[test]
fn include_entries_without_axes_are_combinations_of_their_own() {
    similar_asserts::assert_eq!(
        actual: combinations_of(include_str!("fixtures/include-entries-without-axes-workflow.yml")),
        expected: Some(vec![
            combination(&[("program", "nix-shell"), ("flags", "--pure")]),
            combination(&[("program", "nix"), ("flags", "develop")]),
        ]),
    );
}

#[test]
fn an_include_joins_the_originals_it_keeps_and_stands_alone_when_it_joins_none() {
    similar_asserts::assert_eq!(
        actual: combinations_of(include_str!("fixtures/include-joining-originals-workflow.yml")),
        expected: Some(vec![
            combination(&[("os", "linux"), ("extra", "y")]),
            combination(&[("os", "macos"), ("extra", "y")]),
            combination(&[("os", "windows")]),
        ]),
    );
}

macro_rules! matrix_exclude_probe {
    ($file:literal) => {
        (
            $file,
            include_str!(concat!(
                "../../../../tests/actionlint-conformance/probes/github/",
                "2026-12-25-matrix-exclude-matching/",
                $file
            )),
        )
    };
}

/// The scalars of a value in order, as GitHub puts them in the name of a matrix job.
fn scalars_in_a_job_name(value: &RawValue) -> Vec<String> {
    match &value.kind {
        RawValueKind::Scalar(ScalarValue::String(text)) => vec![text.clone()],
        RawValueKind::Scalar(ScalarValue::Number(number)) => vec![number.to_string()],
        RawValueKind::Scalar(ScalarValue::Boolean(boolean)) => vec![boolean.to_string()],
        RawValueKind::Sequence(items) => items.iter().flat_map(scalars_in_a_job_name).collect(),
        RawValueKind::Mapping(entries) => entries
            .iter()
            .flat_map(|entry| scalars_in_a_job_name(&entry.value))
            .collect(),
        RawValueKind::Scalar(ScalarValue::Null)
        | RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => Vec::new(),
    }
}

/// Each row holds the jobs that GitHub started for a probe. `MATRIX_EXCLUDE_MATCHING` in
/// `pipeline_against_github_probes.rs` names the runs.
#[test]
fn an_exclude_entry_takes_out_the_jobs_github_took_out() {
    let started_by_github: [((&str, &str), &[&str]); 15] = [
        (
            matrix_exclude_probe!("probe-control-exclude-text-with-the-same-spelling.yml"),
            &["two"],
        ),
        (
            matrix_exclude_probe!("probe-control-exclude-text-the-vector-lacks.yml"),
            &["one", "two"],
        ),
        (
            matrix_exclude_probe!("probe-exclude-text-in-other-case.yml"),
            &["two"],
        ),
        (
            matrix_exclude_probe!("probe-exclude-vector-name-in-other-case.yml"),
            &["two"],
        ),
        (
            matrix_exclude_probe!("probe-exclude-string-for-a-number.yml"),
            &["2"],
        ),
        (
            matrix_exclude_probe!("probe-exclude-empty-string-for-zero.yml"),
            &["1"],
        ),
        (
            matrix_exclude_probe!("probe-exclude-number-for-a-boolean.yml"),
            &["false"],
        ),
        (
            matrix_exclude_probe!("probe-exclude-mapping-key-in-other-case.yml"),
            &["two"],
        ),
        (
            matrix_exclude_probe!("probe-exclude-null-for-an-absent-mapping-key.yml"),
            &["two, 3"],
        ),
        (
            matrix_exclude_probe!("probe-exclude-start-of-a-sequence.yml"),
            &["three, four"],
        ),
        (
            matrix_exclude_probe!("probe-exclude-sequence-item-by-its-index-as-a-key.yml"),
            &["three, four"],
        ),
        (
            matrix_exclude_probe!("probe-exclude-mapping-with-index-keys-by-a-sequence.yml"),
            &["two"],
        ),
        (
            matrix_exclude_probe!("probe-exclude-text-for-a-mapping.yml"),
            &["one", "two"],
        ),
        (
            matrix_exclude_probe!("probe-exclude-empty-mapping.yml"),
            &["one, right", "two, right", "three, right"],
        ),
        (
            matrix_exclude_probe!("probe-exclude-empty-sequence.yml"),
            &["one, right", "two, right", "three, right"],
        ),
    ];
    let actual: Vec<(&str, Vec<String>)> = started_by_github
        .iter()
        .map(|((file, text), _)| {
            let workflow = lowered_workflow(text);
            let job = &workflow.jobs.as_ref().unwrap().jobs[0];
            let names = matrix_combinations_of(job)
                .unwrap()
                .iter()
                .map(|combination| {
                    combination
                        .iter()
                        .flat_map(|(_, value)| scalars_in_a_job_name(value))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .collect();
            (*file, names)
        })
        .collect();
    let expected: Vec<(&str, Vec<String>)> = started_by_github
        .iter()
        .map(|((file, _), jobs)| (*file, jobs.iter().map(|job| (*job).to_owned()).collect()))
        .collect();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

macro_rules! matrix_include_probe {
    ($file:literal) => {
        (
            $file,
            include_str!(concat!(
                "../../../../tests/actionlint-conformance/probes/github/",
                "2026-12-25-matrix-include-matching/",
                $file
            )),
        )
    };
}

/// A value as `toJSON` of GitHub prints it, without spaces and line breaks.
fn json_text(value: &RawValue) -> String {
    match &value.kind {
        RawValueKind::Scalar(ScalarValue::Null) => "null".to_owned(),
        RawValueKind::Scalar(ScalarValue::Boolean(boolean)) => boolean.to_string(),
        RawValueKind::Scalar(ScalarValue::Number(number)) => number.to_string(),
        RawValueKind::Scalar(ScalarValue::String(text)) => format!("{text:?}"),
        RawValueKind::Sequence(items) => {
            format!(
                "[{}]",
                items.iter().map(json_text).collect::<Vec<_>>().join(",")
            )
        }
        RawValueKind::Mapping(entries) => json_object_text(
            entries
                .iter()
                .map(|entry| (entry.literal_key().unwrap(), &entry.value)),
        ),
        RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => panic!("{value:?}"),
    }
}

fn json_object_text<'value>(
    entries: impl Iterator<Item = (&'value str, &'value RawValue)>,
) -> String {
    format!(
        "{{{}}}",
        entries
            .map(|(name, value)| format!("{name:?}:{}", json_text(value)))
            .collect::<Vec<_>>()
            .join(",")
    )
}

/// Each row holds the `matrix` context of every job that GitHub started for a probe.
/// `MATRIX_INCLUDE_MATCHING` in `pipeline_against_github_probes.rs` names the runs.
#[test]
fn an_include_entry_extends_and_adds_the_jobs_github_did() {
    let started_by_github: [((&str, &str), &[&str]); 16] = [
        (
            matrix_include_probe!("probe-control-include-text-with-the-same-spelling.yml"),
            &[r#"{"value":"one","extra":"added"}"#, r#"{"value":"two"}"#],
        ),
        (
            matrix_include_probe!("probe-control-include-text-the-vector-lacks.yml"),
            &[
                r#"{"value":"one"}"#,
                r#"{"value":"two"}"#,
                r#"{"value":"three","extra":"added"}"#,
            ],
        ),
        (
            matrix_include_probe!("probe-include-text-in-other-case.yml"),
            &[r#"{"value":"One","extra":"added"}"#, r#"{"value":"two"}"#],
        ),
        (
            matrix_include_probe!("probe-include-vector-name-in-other-case.yml"),
            &[r#"{"value":"one","extra":"added"}"#, r#"{"value":"two"}"#],
        ),
        (
            matrix_include_probe!("probe-include-string-for-a-number.yml"),
            &[r#"{"value":1,"extra":"added"}"#, r#"{"value":2}"#],
        ),
        (
            matrix_include_probe!("probe-include-null-for-zero.yml"),
            &[r#"{"value":0,"extra":"added"}"#, r#"{"value":1}"#],
        ),
        (
            matrix_include_probe!("probe-include-mapping-key-in-other-case.yml"),
            &[
                r#"{"value":{"Name":"one"},"extra":"added"}"#,
                r#"{"value":"two"}"#,
            ],
        ),
        (
            matrix_include_probe!("probe-include-part-of-a-mapping.yml"),
            &[
                r#"{"value":{"name":"one","version":3},"extra":"added"}"#,
                r#"{"value":"two"}"#,
            ],
        ),
        (
            matrix_include_probe!("probe-include-empty-mapping.yml"),
            &[
                r#"{"value":{"name":"one"},"extra":"added"}"#,
                r#"{"value":["two"],"extra":"added"}"#,
                r#"{"value":"three","extra":"added"}"#,
            ],
        ),
        (
            matrix_include_probe!("probe-include-null-for-an-absent-mapping-key.yml"),
            &[
                r#"{"value":{"name":"one"},"extra":"added"}"#,
                r#"{"value":{"name":"two","version":3}}"#,
            ],
        ),
        (
            matrix_include_probe!("probe-include-start-of-a-sequence.yml"),
            &[
                r#"{"value":["one","two"],"extra":"added"}"#,
                r#"{"value":["three","four"]}"#,
            ],
        ),
        (
            matrix_include_probe!("probe-include-text-for-a-mapping.yml"),
            &[
                r#"{"value":{"name":"one"}}"#,
                r#"{"value":"two"}"#,
                r#"{"value":"one","extra":"added"}"#,
            ],
        ),
        (
            matrix_include_probe!("probe-include-only-an-extra-key.yml"),
            &[
                r#"{"value":"one","extra":"added"}"#,
                r#"{"value":"two","extra":"added"}"#,
            ],
        ),
        (
            matrix_include_probe!("probe-include-value-that-would-overwrite-an-original-value.yml"),
            &[
                r#"{"value":"one","side":"left"}"#,
                r#"{"value":"one","side":"right"}"#,
                r#"{"value":"two","side":"left"}"#,
                r#"{"value":"two","side":"right"}"#,
                r#"{"value":"one","side":"up","extra":"added"}"#,
            ],
        ),
        (
            matrix_include_probe!("probe-two-includes-that-match-the-same-combination.yml"),
            &[
                r#"{"value":"one","extra":"second","kept":"first"}"#,
                r#"{"value":"two"}"#,
            ],
        ),
        (
            matrix_include_probe!("probe-second-include-that-matches-an-added-combination.yml"),
            &[
                r#"{"value":"one"}"#,
                r#"{"value":"two"}"#,
                r#"{"value":"three","extra":"first"}"#,
                r#"{"value":"three","other":"second"}"#,
            ],
        ),
    ];
    let actual: Vec<(&str, Vec<String>)> = started_by_github
        .iter()
        .map(|((file, text), _)| {
            let workflow = lowered_workflow(text);
            let job = &workflow.jobs.as_ref().unwrap().jobs[0];
            let matrices = matrix_combinations_of(job)
                .unwrap()
                .iter()
                .map(|combination| {
                    json_object_text(
                        combination
                            .iter()
                            .map(|(name, value)| (name.as_str(), *value)),
                    )
                })
                .collect();
            (*file, matrices)
        })
        .collect();
    let expected: Vec<(&str, Vec<String>)> = started_by_github
        .iter()
        .map(|((file, _), jobs)| (*file, jobs.iter().map(|job| (*job).to_owned()).collect()))
        .collect();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

/// GitHub started one job with `value: One` and none with `value: one` in run 51800636628.
#[test]
fn an_include_that_extends_an_original_adds_no_value_to_the_matrix_key() {
    similar_asserts::assert_eq!(
        actual: domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux]\n",
            "        value: [One, two]\n",
            "        include:\n",
            "          - value: one\n",
            "            extra: added\n",
        )),
        expected: [
            (
                "extra".to_owned(),
                texts(&["added"]),
                MatrixKeyPresence::MayBeMissing
            ),
            (
                "os".to_owned(),
                texts(&["linux"]),
                MatrixKeyPresence::InEveryCombination
            ),
            (
                "value".to_owned(),
                texts(&["One", "two"]),
                MatrixKeyPresence::InEveryCombination
            ),
        ]
    );
}

/// GitHub started one job with `extra: second` and `kept: first` in run 51800636565, and none with
/// `extra: first`.
#[test]
fn an_extra_value_that_a_later_include_overwrites_in_every_combination_leaves_the_domain() {
    similar_asserts::assert_eq!(
        actual: domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        value: [one, two]\n",
            "        include:\n",
            "          - value: one\n",
            "            extra: first\n",
            "            kept: first\n",
            "          - value: one\n",
            "            extra: second\n",
        )),
        expected: [
            (
                "extra".to_owned(),
                texts(&["second"]),
                MatrixKeyPresence::MayBeMissing
            ),
            (
                "kept".to_owned(),
                texts(&["first"]),
                MatrixKeyPresence::MayBeMissing
            ),
            (
                "value".to_owned(),
                texts(&["one", "two"]),
                MatrixKeyPresence::InEveryCombination
            ),
        ]
    );
}

#[test]
fn an_extra_value_stays_in_the_domain_while_a_combination_can_hold_it() {
    let domain_of_extra = |strategy: &str| {
        domains_of(strategy)
            .into_iter()
            .find(|(name, _, _)| name == "extra")
            .map(|(_, values, _)| values)
    };
    similar_asserts::assert_eq!(
        actual: domain_of_extra(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        value: [one, two]\n",
            "        include:\n",
            "          - extra: first\n",
            "          - value: one\n",
            "            extra: second\n",
        )),
        expected: Some(texts(&["first", "second"]))
    );
    similar_asserts::assert_eq!(
        actual: domain_of_extra(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        value: [one, '${{ inputs.value }}']\n",
            "        include:\n",
            "          - extra: first\n",
            "          - extra: second\n",
        )),
        expected: Some(texts(&["first", "second"]))
    );
}

#[test]
fn an_include_with_an_expression_for_a_matrix_key_stays_a_combination_of_its_own() {
    similar_asserts::assert_eq!(
        actual: domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux]\n",
            "        value: [one]\n",
            "        include:\n",
            "          - value: ${{ inputs.value }}\n",
        )),
        expected: [
            (
                "os".to_owned(),
                texts(&["linux"]),
                MatrixKeyPresence::MayBeMissing
            ),
            (
                "value".to_owned(),
                texts(&["one", "expression"]),
                MatrixKeyPresence::InEveryCombination
            ),
        ]
    );
}

#[test]
fn a_matrix_with_an_expression_axis_has_no_known_combinations() {
    similar_asserts::assert_eq!(
        actual: combinations_of(include_str!("fixtures/expression-axis-matrix-workflow.yml")),
        expected: None,
    );
}
