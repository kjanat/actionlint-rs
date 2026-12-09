use actionlint_workflow_lowering::{
    ExpectedShape, ExpressionUsage, FoundShape, LoweringProblemKind, recognised_keys,
};
use actionlint_workflow_model::MappingPosition;
use indoc::{formatdoc, indoc};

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
    let job = indoc! {r#"
        on: push
        jobs:
          a:
            runs-on: x
    "#};
    let cases: Vec<(String, &str, LoweringProblemKind)> = vec![
        (
            format!("{job}    strategy: x\n"),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            indoc! {r#"
                on: push
                jobs:
                  call:
                    uses: o/r/.github/workflows/w.yml@v1
                    with: x
            "#}
            .to_owned(),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            formatdoc!(
                r#"
                {job}    strategy:
                      matrix: x
            "#
            ),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            formatdoc!(
                r#"
                {job}    defaults:
                      run: x
            "#
            ),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            formatdoc!(
                r#"
                {job}    concurrency:
                      group: g
                      queue: [x]
            "#
            ),
            "[x]",
            wrong(&[ExpectedShape::String], FoundShape::Sequence),
        ),
        (
            format!("{job}    timeout-minutes: [1]\n"),
            "[1]",
            wrong(&[ExpectedShape::Number], FoundShape::Sequence),
        ),
        (
            indoc! {r#"
                on: ${{ github.event_name }}
                jobs: {}
            "#}
            .to_owned(),
            "${{ github.event_name }}",
            LoweringProblemKind::ExpressionNotAllowed {
                usage: ExpressionUsage::Value,
            },
        ),
        (
            indoc! {r#"
                on:
                  push: x
                jobs: {}
            "#}
            .to_owned(),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            indoc! {r#"
                on:
                  schedule: [x]
                jobs: {}
            "#}
            .to_owned(),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            indoc! {r#"
                on:
                  issues:
                    types: {a: b}
                jobs: {}
            "#}
            .to_owned(),
            "{a: b}",
            wrong(
                &[ExpectedShape::String, ExpectedShape::Sequence],
                FoundShape::Mapping,
            ),
        ),
        (
            indoc! {r#"
                on:
                  workflow_call: x
                jobs: {}
            "#}
            .to_owned(),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            indoc! {r#"
                on:
                  workflow_call:
                    inputs: x
                jobs: {}
            "#}
            .to_owned(),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            indoc! {r#"
                on:
                  workflow_dispatch: x
                jobs: {}
            "#}
            .to_owned(),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            indoc! {r#"
                on:
                  repository_dispatch: x
                jobs: {}
            "#}
            .to_owned(),
            "x",
            wrong(MAPPING, FoundShape::String),
        ),
        (
            indoc! {r#"
                on:
                  workflow_dispatch:
                    inputs:
                      a: {type: [x]}
                jobs: {}
            "#}
            .to_owned(),
            "[x]",
            wrong(&[ExpectedShape::String], FoundShape::Sequence),
        ),
        (
            indoc! {r#"
                prefix-${{ github.sha }}: x
                on: push
                jobs: {}
            "#}
            .to_owned(),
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
fn an_expression_where_the_schema_allows_none_is_reported_and_dropped() {
    let not_allowed = LoweringProblemKind::ExpressionNotAllowed {
        usage: ExpressionUsage::Value,
    };
    let cases = [
        indoc! {r#"
            on: push
            jobs: ${{ fromJSON(vars.JOBS) }}
        "#},
        indoc! {r#"
            on: push
            jobs:
              build: ${{ fromJSON(vars.JOB) }}
        "#},
        indoc! {r#"
            on:
              push: ${{ fromJSON(vars.PUSH) }}
            jobs: {}
        "#},
        indoc! {r#"
            on:
              schedule: ${{ fromJSON(vars.SCHEDULE) }}
            jobs: {}
        "#},
        indoc! {r#"
            on:
              schedule:
                - ${{ fromJSON(vars.SCHEDULE) }}
            jobs: {}
        "#},
        indoc! {r#"
            on:
              workflow_dispatch:
                inputs:
                  name: ${{ fromJSON(vars.INPUT) }}
            jobs: {}
        "#},
        indoc! {r#"
            on: push
            defaults: ${{ fromJSON(vars.DEFAULTS) }}
            jobs: {}
        "#},
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - ${{ fromJSON(vars.STEP) }}
        "#},
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                outputs: x-${{ vars.OUTPUTS }}
                steps:
                  - run: echo
        "#},
    ];
    for text in cases {
        let problems = workflow_problems(text);
        let expression_problems: Vec<&LoweringProblemKind> = problems
            .iter()
            .filter(|(slice, _)| slice.contains("${{"))
            .map(|(_, kind)| kind)
            .collect();
        assert_eq!(expression_problems, [&not_allowed], "{text}");
    }
    let fixture = Fixture::new(indoc! {r#"
        name: n
        description: d
        inputs:
          version: ${{ fromJSON(vars.INPUT) }}
        runs:
          using: composite
          steps:
            - ${{ fromJSON(vars.STEP) }}
        branding: ${{ fromJSON(vars.BRANDING) }}
    "#});
    let lowered = fixture.manifest();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
            ("${{ fromJSON(vars.INPUT) }}", not_allowed.clone()),
            ("${{ fromJSON(vars.STEP) }}", not_allowed.clone()),
            ("${{ fromJSON(vars.BRANDING) }}", not_allowed),
        ]
    );
}

#[test]
fn manifest_values_of_the_wrong_shape_are_reported_where_they_occur() {
    let fixture = Fixture::new(indoc! {r#"
        runs:
          using: node20
          main: a.js
        branding: blue
    "#});
    let lowered = fixture.manifest();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [("blue", wrong(MAPPING, FoundShape::String))]
    );
}

#[test]
fn expression_string_literals_read_as_literal_keys_and_values() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            env:
              ${{ 'NAME' }}: value
            jobs:
              a:
                runs-on: x
                strategy:
                  matrix:
                    os: ["${{ 'linux' }}"]
                    include:
                      - nested:
                          ${{ inputs.key }}: value
        "#});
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
