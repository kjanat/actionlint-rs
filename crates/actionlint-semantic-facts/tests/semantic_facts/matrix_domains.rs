use actionlint_semantic_facts::{
    MatrixDomains, MatrixKeyPresence, MatrixKeyValues, matrix_domains_of,
};
use actionlint_workflow_model::{RawValueKind, ScalarValue};
use indoc::formatdoc;

use crate::workflow_project;

fn domains_of(strategy: &str) -> Vec<(String, Option<Vec<String>>, MatrixKeyPresence)> {
    let project = workflow_project(&formatdoc!(
        r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
            {strategy}    steps:
                  - run: a
        "#
    ));
    let workflow = project.documents()[0].workflow().unwrap();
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
    assert_eq!(
        domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        OS: [linux, macos]\n",
            "        include:\n",
            "          - os: linux\n",
            "            extra: x\n",
            "          - os: macos\n",
            "            extra: y\n",
        )),
        [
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
    assert_eq!(
        domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux]\n",
            "        include:\n",
            "          - extra: x\n",
        )),
        [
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
    assert_eq!(
        domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux]\n",
            "        include:\n",
            "          - os: windows\n",
            "          - extra: x\n",
        )),
        [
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
    assert_eq!(
        domains_of(concat!(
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
        [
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
    assert_eq!(
        domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux]\n",
            "        arch: [x64]\n",
            "        include:\n",
            "          - os: macos\n",
        )),
        [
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
    assert_eq!(
        domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux, macos, windows]\n",
            "        arch: [x64, arm64]\n",
            "        exclude:\n",
            "          - os: windows\n",
            "          - os: macos\n",
            "            arch: x64\n",
        )),
        [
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
        assert_eq!(domains_of(strategy), undetermined, "{strategy}");
    }
    assert_eq!(
        domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: ${{ fromJSON(inputs.os) }}\n",
        )),
        [("os".to_owned(), None, MatrixKeyPresence::InEveryCombination)]
    );
    assert_eq!(
        domains_of(concat!("    strategy:\n", "      fail-fast: false\n",)),
        [(
            "no matrix".to_owned(),
            None,
            MatrixKeyPresence::MayBeMissing
        )]
    );
    assert_eq!(
        domains_of(""),
        [(
            "no matrix".to_owned(),
            None,
            MatrixKeyPresence::MayBeMissing
        )]
    );
}

#[test]
fn dynamic_axis_values_leave_includes_unmerged() {
    assert_eq!(
        domains_of(concat!(
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux, '${{ inputs.os }}']\n",
            "        include:\n",
            "          - os: linux\n",
            "            extra: x\n",
        )),
        [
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
