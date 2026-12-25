use actionlint_workflow_documents::model::{RawValueKind, ScalarValue};
use actionlint_workflow_documents::model_queries::{
    MatrixDomains, MatrixKeyPresence, MatrixKeyValues, matrix_combinations_of, matrix_domains_of,
};
use indoc::{formatdoc, indoc};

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

#[test]
fn an_exclude_entry_takes_out_a_value_that_differs_in_the_case_of_a_text_or_a_key() {
    similar_asserts::assert_eq!(
        actual: combinations_of(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ${{ matrix.os }}
                strategy:
                  matrix:
                    os: [Ubuntu-Latest, macos-latest]
                    exclude:
                      - os: ubuntu-latest
                steps:
                  - run: a
        "#}),
        expected: Some(vec![combination(&[("os", "macos-latest")])]),
    );
    similar_asserts::assert_eq!(
        actual: combinations_of(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                strategy:
                  matrix:
                    target:
                      - { Name: linux, bits: 64 }
                      - plain
                    exclude:
                      - target: { name: linux }
                steps:
                  - run: a
        "#}),
        expected: Some(vec![combination(&[("target", "plain")])]),
    );
}

#[test]
fn a_matrix_with_an_expression_axis_has_no_known_combinations() {
    similar_asserts::assert_eq!(
        actual: combinations_of(include_str!("fixtures/expression-axis-matrix-workflow.yml")),
        expected: None,
    );
}
