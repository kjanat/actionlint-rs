use actionlint_workflow_lowering::{
    ExpectedShape, ExpressionUsage, FoundShape, LoweringProblemKind, recognised_keys,
};
use actionlint_workflow_model::MappingPosition;

use crate::common::{Fixture, problem_texts};

fn wrong(expected: &'static [ExpectedShape], found: FoundShape) -> LoweringProblemKind {
    LoweringProblemKind::WrongValueShape { expected, found }
}

const MAPPING: &[ExpectedShape] = &[ExpectedShape::Mapping];

fn workflow_problems(text: &str) -> Vec<(String, LoweringProblemKind)> {
    let fixture = Fixture::new(text);
    let lowered = fixture.workflow();
    problem_texts(&fixture, &lowered)
        .into_iter()
        .map(|(slice, kind)| (slice.to_owned(), kind))
        .collect()
}

#[test]
fn workflow_values_of_the_wrong_shape_are_reported_where_they_occur() {
    let job = "on: push\njobs:\n  a:\n    runs-on: x\n";
    let cases: Vec<(String, &str, LoweringProblemKind)> = vec![
        (
            format!("{job}    strategy: x\n"),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            "on: push\njobs:\n  call:\n    uses: o/r/.github/workflows/w.yml@v1\n    with: x\n"
                .to_owned(),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            format!("{job}    strategy:\n      matrix: x\n"),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            format!("{job}    defaults:\n      run: x\n"),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            format!("{job}    concurrency:\n      group: g\n      queue: [x]\n"),
            "[x]",
            wrong(&[ExpectedShape::String], FoundShape::Sequence),
        ),
        (
            format!("{job}    timeout-minutes: [1]\n"),
            "[1]",
            wrong(&[ExpectedShape::Number], FoundShape::Sequence),
        ),
        (
            "on: ${{ github.event_name }}\njobs: {}\n".to_owned(),
            "${{ github.event_name }}",
            LoweringProblemKind::ExpressionNotAllowed {
                usage: ExpressionUsage::Value,
            },
        ),
        (
            "on:\n  push: x\njobs: {}\n".to_owned(),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            "on:\n  schedule: [x]\njobs: {}\n".to_owned(),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            "on:\n  issues:\n    types: {a: b}\njobs: {}\n".to_owned(),
            "{a: b}",
            wrong(
                &[ExpectedShape::String, ExpectedShape::Sequence],
                FoundShape::Mapping,
            ),
        ),
        (
            "on:\n  workflow_call: x\njobs: {}\n".to_owned(),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            "on:\n  workflow_call:\n    inputs: x\njobs: {}\n".to_owned(),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            "on:\n  workflow_dispatch: x\njobs: {}\n".to_owned(),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            "on:\n  repository_dispatch: x\njobs: {}\n".to_owned(),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            "on:\n  workflow_dispatch:\n    inputs:\n      a: {type: [x]}\njobs: {}\n".to_owned(),
            "[x]",
            wrong(&[ExpectedShape::String], FoundShape::Sequence),
        ),
        (
            "prefix-${{ github.sha }}: x\non: push\njobs: {}\n".to_owned(),
            "prefix-${{ github.sha }}",
            LoweringProblemKind::ExpressionNotAllowed {
                usage: ExpressionUsage::MappingKey,
            },
        ),
    ];
    for (text, slice, kind) in cases {
        assert_eq!(
            workflow_problems(&text),
            [(slice.to_owned(), kind)],
            "{text}"
        );
    }
}

#[test]
fn manifest_values_of_the_wrong_shape_are_reported_where_they_occur() {
    let fixture = Fixture::new("runs:\n  using: node20\n  main: a.js\nbranding: blue\n");
    let lowered = fixture.manifest();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [("blue", wrong(MAPPING, FoundShape::String))]
    );
}

#[test]
fn expression_string_literals_read_as_literal_keys_and_values() {
    let fixture = Fixture::new(
        "on: push
env:
  ${{ 'NAME' }}: value
jobs:
  a:
    runs-on: x
    strategy:
      matrix:
        os: [\"${{ 'linux' }}\"]
        include:
          - nested:
              ${{ inputs.key }}: value
",
    );
    let lowered = fixture.workflow();
    assert!(lowered.problems.is_empty(), "{:?}", lowered.problems);
    let debug = format!("{:?}", lowered.value);
    assert!(
        debug.contains("Named { name: Spanned { value: \"NAME\""),
        "{debug}"
    );
    assert!(debug.contains("Scalar(String(\"linux\"))"), "{debug}");
    assert!(debug.contains("key: Computed(SingleExpression"), "{debug}");
}

#[test]
fn event_configurations_recognise_every_filter_key() {
    assert_eq!(
        recognised_keys(MappingPosition::EventConfiguration),
        [
            "types",
            "branches",
            "branches-ignore",
            "tags",
            "tags-ignore",
            "paths",
            "paths-ignore",
            "names",
            "versions",
            "workflows",
        ]
    );
}
