use std::sync::Arc;

use crate::lowering::ExpectedShape;
use crate::lowering::ExpressionUsage;
use crate::lowering::FoundShape;
use crate::lowering::GithubAcceptance;
use crate::lowering::LoweringProblem;
use crate::lowering::LoweringProblemKind;
use crate::model::ComputedKey;
use crate::model::MappingKey;
use crate::model::MappingPosition;
use crate::model::RawValueKind;
use crate::model::ScalarValue;
use crate::model::TemplatedMappingEntry;
use crate::model::recognised_keys;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;
use indoc::formatdoc;
use indoc::indoc;

use crate::lowering::tests::common::Fixture;
use crate::lowering::tests::common::first_job;
use crate::lowering::tests::common::literal;
use crate::lowering::tests::common::problem_texts;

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
        similar_asserts::assert_eq!(
            actual: workflow_problems(&text),
            expected: [(slice.to_owned(), kind)],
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
        similar_asserts::assert_eq!(actual: expression_problems, expected: [&not_allowed], "{text}");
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
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [("blue", wrong(MAPPING, FoundShape::String))]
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
    similar_asserts::assert_eq!(actual: problem_texts(&fixture, &lowered), expected: []);
    let workflow = lowered.value.unwrap();
    let environment = literal(workflow.environment_variables.as_ref().unwrap());
    let TemplatedMappingEntry::Named { name, .. } = &environment.entries[0] else {
        panic!("{:?}", environment.entries[0])
    };
    similar_asserts::assert_eq!(
        actual: (fixture.slice(name.span), name.value.as_str()),
        expected: ("${{ 'NAME' }}", "NAME")
    );
    let strategy = literal(first_job(&workflow).strategy.as_ref().unwrap());
    let matrix = literal(strategy.matrix.as_ref().unwrap());
    let TemplatedMappingEntry::Named { value: axis, .. } = &matrix.axes[0] else {
        panic!("{:?}", matrix.axes[0])
    };
    similar_asserts::assert_eq!(
        actual: &literal(axis)[0].kind,
        expected: &RawValueKind::Scalar(ScalarValue::String("linux".to_owned()))
    );
    let combination = literal(&literal(matrix.include.as_ref().unwrap())[0]);
    let TemplatedMappingEntry::Named { value: nested, .. } = &combination[0] else {
        panic!("{:?}", combination[0])
    };
    let RawValueKind::Mapping(nested_entries) = &nested.kind else {
        panic!("{:?}", nested.kind)
    };
    let MappingKey::Computed(ComputedKey::SingleExpression(key)) = &nested_entries[0].key else {
        panic!("{:?}", nested_entries[0].key)
    };
    similar_asserts::assert_eq!(
        actual: fixture.slice(key.delimited_span),
        expected: "${{ inputs.key }}"
    );
}

#[test]
fn an_unavailable_node_lowers_to_no_value_and_no_shape_problem() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                strategy:
                  matrix:
                    os: &axis [linux, *axis]
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(actual: problem_texts(&fixture, &lowered), expected: []);
    let workflow = lowered.value.unwrap();
    let strategy = literal(first_job(&workflow).strategy.as_ref().unwrap());
    let matrix = literal(strategy.matrix.as_ref().unwrap());
    let TemplatedMappingEntry::Named { value: axis, .. } = &matrix.axes[0] else {
        panic!("{:?}", matrix.axes[0])
    };
    let values: Vec<(&str, &RawValueKind)> = literal(axis)
        .iter()
        .map(|value| (fixture.slice(value.span), &value.kind))
        .collect();
    similar_asserts::assert_eq!(
        actual: values,
        expected: [
            (
                "linux",
                &RawValueKind::Scalar(ScalarValue::String("linux".to_owned()))
            ),
            ("*axis", &RawValueKind::Unavailable),
        ]
    );
}

#[test]
fn a_file_with_a_yaml_syntax_problem_still_lowers_the_parts_the_parser_kept() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                timeout-minutes: soon
                if: ${{ a == 'b: c' }}
        "#});
    let syntax_problems: Vec<(&str, &YamlSyntaxProblemKind)> = fixture
        .stream
        .syntax_problems
        .iter()
        .map(|problem| (fixture.slice(problem.span), &problem.kind))
        .collect();
    similar_asserts::assert_eq!(
        actual: syntax_problems,
        expected: [(":", &YamlSyntaxProblemKind::MappingValueNotAllowed)]
    );
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [("soon", wrong(&[ExpectedShape::Number], FoundShape::String))]
    );
}

#[test]
fn an_explicit_empty_key_of_a_job_is_an_unknown_key() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                ?
                : y
        "#});
    similar_asserts::assert_eq!(
        actual: fixture.stream.syntax_problems,
        expected: []
    );
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "",
            LoweringProblemKind::UnknownKey {
                key: String::new(),
                position: MappingPosition::StepRunningJob,
                valid_keys: recognised_keys(MappingPosition::StepRunningJob),
                valid_keys_in_the_mapping: vec!["runs-on"],
                unknown_keys_in_the_mapping: Arc::from([String::new()]),
                acceptance: GithubAcceptance::Rejected,
            }
        )]
    );
}

#[test]
fn a_value_indicator_without_a_key_in_a_job_is_a_yaml_problem_and_no_unknown_key() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                : y
        "#});
    let syntax_problems: Vec<(&str, &YamlSyntaxProblemKind)> = fixture
        .stream
        .syntax_problems
        .iter()
        .map(|problem| (fixture.slice(problem.span), &problem.kind))
        .collect();
    similar_asserts::assert_eq!(
        actual: syntax_problems,
        expected: [(":", &YamlSyntaxProblemKind::ValueIndicatorWithoutKey)]
    );
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: []
    );
}

#[test]
fn a_quoted_empty_key_of_a_job_is_an_unknown_key() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                '': y
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "''",
            LoweringProblemKind::UnknownKey {
                key: String::new(),
                position: MappingPosition::StepRunningJob,
                valid_keys: recognised_keys(MappingPosition::StepRunningJob),
                valid_keys_in_the_mapping: vec!["runs-on"],
                unknown_keys_in_the_mapping: Arc::from([String::new()]),
                acceptance: GithubAcceptance::Rejected,
            }
        )]
    );
}

#[test]
fn event_configurations_recognise_every_filter_key() {
    similar_asserts::assert_eq!(
        actual: recognised_keys(MappingPosition::EventConfiguration),
        expected: [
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

#[test]
fn a_source_without_a_yaml_document_is_one_empty_problem_at_the_start() {
    similar_asserts::assert_eq!(
        actual: LoweringProblem::source_without_yaml_document(),
        expected: LoweringProblem {
            span: actionlint_diagnostics::source_text::Span::empty_at(actionlint_diagnostics::source_text::ByteOffset::ZERO),
            kind: LoweringProblemKind::NoYamlDocument,
        }
    );
}

#[test]
fn the_unknown_keys_of_one_mapping_share_the_list_of_all_of_them() {
    let fixture = Fixture::new(include_str!(
        "fixtures/unknown-keys-at-the-root-and-in-a-job-workflow.yml"
    ));
    let lowered = fixture.workflow();
    let lists: Vec<(&str, &Arc<[String]>)> = lowered
        .problems
        .iter()
        .filter_map(|problem| {
            let LoweringProblemKind::UnknownKey {
                key,
                unknown_keys_in_the_mapping,
                ..
            } = &problem.kind
            else {
                return None;
            };
            Some((key.as_str(), unknown_keys_in_the_mapping))
        })
        .collect();
    let keys_that_share_the_list_of = |wanted: &str| -> Vec<&str> {
        let (_, list) = lists.iter().find(|(key, _)| *key == wanted).unwrap();
        lists
            .iter()
            .filter(|(_, other)| Arc::ptr_eq(list, other))
            .map(|(key, _)| *key)
            .collect()
    };
    similar_asserts::assert_eq!(
        actual: ["second", "third"].map(keys_that_share_the_list_of),
        expected: [vec!["first", "second", "fourth"], vec!["third"]]
    );
}
