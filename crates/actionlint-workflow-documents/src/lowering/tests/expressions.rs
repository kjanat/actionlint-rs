use crate::lowering::{
    ExpectedShape, ExpressionUsage, FoundShape, InsertedCollection, LooseMappingDefinition,
    LoweringProblemKind,
};
use crate::model::{
    ActionExecution, ComputedKey, Condition, DocumentKind, ExpressionDelimiters,
    InterpolatedSegment, MappingKey, RawValueKind, Snapshot, Step, StepExecution, Templated,
    TemplatedMappingEntry,
};
use actionlint_source_text::{ByteOffset, Span};
use indoc::indoc;

use crate::lowering::tests::common::{
    Fixture, first_job, implicit_condition, literal, manifest_without_problems, problem_texts,
    single_expression, step_running, steps, workflow_without_problems,
};

fn span_in(text: &str, part: &str) -> Span {
    let start = text.find(part).unwrap();
    Span::new(
        ByteOffset::from_usize(start).unwrap(),
        ByteOffset::from_usize(start + part.len()).unwrap(),
    )
    .unwrap()
}

#[test]
fn insert_directives_and_expression_keys_stay_in_environment_mappings() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            env:
              ${{ insert }}: ${{ fromJSON(inputs.first) }}
              ${{ insert }}:
                LITERAL: mapping
              prefix-${{ inputs.name }}: computed
              ${{ inputs.key }}: single
              PLAIN: value
            jobs: {}
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "LITERAL: mapping",
            LoweringProblemKind::InsertedCollectionNotExpected {
                collection: InsertedCollection::Mapping,
                definition: LooseMappingDefinition::WorkflowEnv,
                document: DocumentKind::Workflow,
            }
        )]
    );
    let workflow = lowered.value.unwrap();
    let environment = literal(workflow.environment_variables.as_ref().unwrap());
    let TemplatedMappingEntry::Inserted {
        directive_span,
        value,
    } = &environment.entries[0]
    else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: fixture.slice(*directive_span), expected: "${{ insert }}");
    assert!(matches!(value.kind, RawValueKind::SingleExpression(_)));
    let TemplatedMappingEntry::Inserted { value, .. } = &environment.entries[1] else {
        panic!()
    };
    let RawValueKind::Mapping(entries) = &value.kind else {
        panic!()
    };
    assert!(matches!(&entries[0].key, MappingKey::Literal(key) if key.value == "LITERAL"));
    assert!(matches!(
        &environment.entries[2],
        TemplatedMappingEntry::ComputedName {
            name: ComputedKey::Interpolated(_),
            ..
        }
    ));
    assert!(matches!(
        &environment.entries[3],
        TemplatedMappingEntry::ComputedName {
            name: ComputedKey::SingleExpression(_),
            ..
        }
    ));
    assert!(matches!(
        &environment.entries[4],
        TemplatedMappingEntry::Named { .. }
    ));
}

#[test]
fn insert_directives_in_step_inputs_and_raw_values() {
    let (_, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                strategy:
                  matrix:
                    include:
                      - ${{ insert }}: ${{ fromJSON(inputs.extra) }}
                        ${{ inputs.key }}: [1, '${{ inputs.value }}', 'prefix-${{ inputs.v }}']
                        nested:
                          ${{ insert }}: {}
                steps:
                  - uses: actions/setup-node@v6
                    with:
                      ${{ insert }}: ${{ fromJSON(inputs.with) }}
                      node-version: 24
        "#});
    let StepExecution::UsesAction(uses) = &steps(&workflow)[0].execution else {
        panic!()
    };
    let inputs = literal(uses.inputs.as_ref().unwrap());
    assert!(matches!(
        &inputs.entries[0],
        TemplatedMappingEntry::Inserted { .. }
    ));
    let TemplatedMappingEntry::Named { value, .. } = &inputs.entries[1] else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: literal(value), expected: "24");
    let strategy = literal(
        workflow.jobs.as_ref().unwrap().jobs[0]
            .strategy
            .as_ref()
            .unwrap(),
    );
    let matrix = literal(strategy.matrix.as_ref().unwrap());
    let combination = literal(&literal(matrix.include.as_ref().unwrap())[0]);
    assert!(matches!(
        combination[0],
        TemplatedMappingEntry::Inserted { .. }
    ));
    let TemplatedMappingEntry::ComputedName { value, .. } = &combination[1] else {
        panic!()
    };
    let RawValueKind::Sequence(items) = &value.kind else {
        panic!()
    };
    assert!(matches!(items[1].kind, RawValueKind::SingleExpression(_)));
    assert!(matches!(items[2].kind, RawValueKind::Interpolated(_)));
    let TemplatedMappingEntry::Named { value, .. } = &combination[2] else {
        panic!()
    };
    let RawValueKind::Mapping(nested) = &value.kind else {
        panic!()
    };
    assert!(matches!(nested[0].key, MappingKey::InsertDirective { .. }));
}

#[test]
fn computed_keys_are_rejected_where_github_allows_no_expressions() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                outputs:
                  ${{ inputs.name }}: value
                steps:
                  - run: echo
                    ${{ insert }}: {}
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "${{ inputs.name }}",
                LoweringProblemKind::ExpressionNotAllowed {
                    usage: ExpressionUsage::MappingKey
                }
            ),
            (
                "${{ insert }}",
                LoweringProblemKind::ExpressionNotAllowed {
                    usage: ExpressionUsage::InsertDirective
                }
            ),
        ]
    );
}

#[test]
fn computed_keys_in_fixed_mappings_suppress_required_keys() {
    let (_, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                container:
                  ${{ insert }}: ${{ fromJSON(inputs.container) }}
                environment:
                  ${{ inputs.key }}: production
        "#});
    let computed = &workflow.unrecognized.computed_keys;
    similar_asserts::assert_eq!(actual: computed.len(), expected: 2);
    similar_asserts::assert_eq!(
        actual: computed[0].position,
        expected: crate::model::MappingPosition::JobContainer
    );
    assert!(matches!(computed[1].key, MappingKey::Computed(_)));
}

#[test]
fn expression_spans_map_back_through_escapes() {
    let (fixture, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                steps:
                  - run: "echo \u0041 ${{ github.sha }} done"
                  - run: ${{ format('{0}', github.ref) }}
        "#});
    let steps = steps(&workflow);
    let StepExecution::RunScript(first) = &steps[0].execution else {
        panic!()
    };
    let Some(Templated::Interpolated(interpolated)) = &first.script else {
        panic!()
    };
    let InterpolatedSegment::Text(leading) = &interpolated.segments[0] else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: leading.value, expected: "echo A ");
    similar_asserts::assert_eq!(actual: fixture.slice(leading.span), expected: "echo \\u0041 ");
    let InterpolatedSegment::Expression(expression) = &interpolated.segments[1] else {
        panic!()
    };
    similar_asserts::assert_eq!(
        actual: expression.delimiters,
        expected: ExpressionDelimiters::DollarDoubleBraces
    );
    similar_asserts::assert_eq!(
        actual: fixture.slice(expression.delimited_span),
        expected: "${{ github.sha }}"
    );
    let sha = expression
        .source_span_of(span_in(&expression.text, "sha"))
        .unwrap();
    similar_asserts::assert_eq!(actual: fixture.slice(sha), expected: "sha");
    let StepExecution::RunScript(second) = &steps[1].execution else {
        panic!()
    };
    let expression = single_expression(second.script.as_ref().unwrap());
    let reference = expression
        .source_span_of(span_in(&expression.text, "github.ref"))
        .unwrap();
    similar_asserts::assert_eq!(actual: fixture.slice(reference), expected: "github.ref");
    assert!(expression.syntax_errors.is_empty());
}

fn first_run_script_segments(workflow: &crate::model::Workflow) -> &[InterpolatedSegment] {
    let StepExecution::RunScript(run) = &steps(workflow)[0].execution else {
        panic!()
    };
    let Some(Templated::Interpolated(interpolated)) = &run.script else {
        panic!("{:?}", run.script)
    };
    &interpolated.segments
}

#[test]
fn expression_spans_in_a_folded_block_scalar_map_to_the_source() {
    let (fixture, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                steps:
                  - run: >
                      echo one
                      ${{ github.sha }} two
        "#});
    let [
        InterpolatedSegment::Text(leading),
        InterpolatedSegment::Expression(expression),
        InterpolatedSegment::Text(trailing),
    ] = first_run_script_segments(&workflow)
    else {
        panic!("{:?}", first_run_script_segments(&workflow))
    };
    similar_asserts::assert_eq!(
        actual: (leading.value.as_str(), fixture.slice(leading.span)),
        expected: ("echo one ", "echo one\n          ")
    );
    similar_asserts::assert_eq!(
        actual: fixture.slice(expression.delimited_span),
        expected: "${{ github.sha }}"
    );
    let sha = expression
        .source_span_of(span_in(&expression.text, "sha"))
        .unwrap();
    similar_asserts::assert_eq!(actual: fixture.slice(sha), expected: "sha");
    similar_asserts::assert_eq!(
        actual: (trailing.value.as_str(), fixture.slice(trailing.span)),
        expected: (" two\n", " two\n")
    );
}

#[test]
fn expression_spans_after_a_multi_byte_character_slice_to_the_expression() {
    let (fixture, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                steps:
                  - run: "é😀 ${{ github.sha }} ü"
        "#});
    let [
        InterpolatedSegment::Text(leading),
        InterpolatedSegment::Expression(expression),
        InterpolatedSegment::Text(trailing),
    ] = first_run_script_segments(&workflow)
    else {
        panic!("{:?}", first_run_script_segments(&workflow))
    };
    similar_asserts::assert_eq!(
        actual: (leading.value.as_str(), fixture.slice(leading.span)),
        expected: ("é😀 ", "é😀 ")
    );
    similar_asserts::assert_eq!(
        actual: fixture.slice(expression.delimited_span),
        expected: "${{ github.sha }}"
    );
    let sha = expression
        .source_span_of(span_in(&expression.text, "sha"))
        .unwrap();
    similar_asserts::assert_eq!(actual: fixture.slice(sha), expected: "sha");
    similar_asserts::assert_eq!(
        actual: (trailing.value.as_str(), fixture.slice(trailing.span)),
        expected: (" ü", " ü")
    );
}

#[test]
fn conditions_are_implicit_expressions_or_templates() {
    let (fixture, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                steps:
                  - run: a
                    if: "github.event_name == \x27push\x27"
                  - run: b
                    if: True
                  - run: c
                    if: ''
                  - run: d
                    if: ${{ always() }}
        "#});
    let conditions: Vec<&Condition> = steps(&workflow)
        .iter()
        .map(|step| match &step.execution {
            StepExecution::RunScript(run) => run.condition.as_ref().unwrap(),
            other @ StepExecution::UsesAction(_)
            | other @ StepExecution::WaitForBackgroundSteps(_)
            | other @ StepExecution::WaitForAllBackgroundSteps(_)
            | other @ StepExecution::CancelBackgroundStep(_)
            | other @ StepExecution::Ambiguous(_)
            | other @ StepExecution::Undetermined => panic!("{other:?}"),
        })
        .collect();
    let implicit = implicit_condition(conditions[0]);
    similar_asserts::assert_eq!(actual: implicit.delimiters, expected: ExpressionDelimiters::Implicit);
    similar_asserts::assert_eq!(actual: implicit.text, expected: "github.event_name == 'push'");
    let quoted = implicit
        .source_span_of(span_in(&implicit.text, "'push'"))
        .unwrap();
    similar_asserts::assert_eq!(actual: fixture.slice(quoted), expected: "\\x27push\\x27");
    similar_asserts::assert_eq!(actual: implicit_condition(conditions[1]).text, expected: "true");
    assert!(matches!(conditions[2], Condition::Empty { .. }));
    assert!(matches!(conditions[3], Condition::SingleExpression(_)));
}

#[derive(Debug, PartialEq, Eq)]
enum LoweredCondition<'source> {
    Implicit {
        text: &'source str,
        source: &'source str,
    },
    SingleExpression {
        source: &'source str,
    },
    Interpolated {
        source: &'source str,
        segments: usize,
    },
    Empty {
        source: &'source str,
    },
}

fn lowered_condition<'source>(
    fixture: &'source Fixture,
    condition: &'source Condition,
) -> LoweredCondition<'source> {
    let source = fixture.slice(condition.span());
    match condition {
        Condition::Implicit(expression) => LoweredCondition::Implicit {
            text: &expression.text,
            source,
        },
        Condition::SingleExpression(_) => LoweredCondition::SingleExpression { source },
        Condition::Interpolated(text) => LoweredCondition::Interpolated {
            source,
            segments: text.segments.len(),
        },
        Condition::Empty { .. } => LoweredCondition::Empty { source },
    }
}

fn condition_of_step(step: &Step) -> &Condition {
    match &step.execution {
        StepExecution::RunScript(run) => run.condition.as_ref().unwrap(),
        other @ StepExecution::UsesAction(_)
        | other @ StepExecution::WaitForBackgroundSteps(_)
        | other @ StepExecution::WaitForAllBackgroundSteps(_)
        | other @ StepExecution::CancelBackgroundStep(_)
        | other @ StepExecution::Ambiguous(_)
        | other @ StepExecution::Undetermined => panic!("{other:?}"),
    }
}

/// GitHub reads the text of the literal as the condition. Runs 51732406224 and 51732406146 skipped
/// a job and a composite step under `${{ 'false' }}`, and runs 51732406270 and 51735184886 ran a
/// job under `${{ '' }}` and a step under `${{ ' ' }}`.
#[test]
fn a_condition_in_one_string_literal_is_the_text_of_the_literal() {
    let (fixture, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                if: ${{ 'false' }}
                steps:
                  - run: a
                    if: ${{ 'always()' }}
                  - run: b
                    if: "${{ '' }}"
                  - run: c
                    if: ${{ ' ' }}
        "#});
    let job_condition = workflow.jobs.as_ref().unwrap().jobs[0].condition.as_ref();
    similar_asserts::assert_eq!(
        actual: job_condition
            .into_iter()
            .chain(steps(&workflow).into_iter().map(condition_of_step))
            .map(|condition| lowered_condition(&fixture, condition))
            .collect::<Vec<_>>(),
        expected: [
            LoweredCondition::Implicit { text: "false", source: "${{ 'false' }}" },
            LoweredCondition::Implicit { text: "always()", source: "${{ 'always()' }}" },
            LoweredCondition::Empty { source: "${{ '' }}" },
            LoweredCondition::Empty { source: "${{ ' ' }}" },
        ]
    );
}

#[test]
fn a_span_in_a_condition_from_a_string_literal_maps_through_doubled_quotes_and_yaml_escapes() {
    let (fixture, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                steps:
                  - run: a
                    if: ${{ 'github.ref == ''main'' && env.A' }}
                  - run: b
                    if: '${{ ''github.ref == ''''main'''' && env.A'' }}'
                  - run: c
                    if: "${{ 'github\x2eref == ''main'' && env.A' }}"
        "#});
    let source_texts: Vec<Vec<&str>> = steps(&workflow)
        .into_iter()
        .map(|step| {
            let expression = implicit_condition(condition_of_step(step));
            similar_asserts::assert_eq!(
                actual: expression.text,
                expected: "github.ref == 'main' && env.A"
            );
            ["github.ref", "'main'", "main", "env.A", &expression.text]
                .into_iter()
                .map(|part| {
                    let span = expression
                        .source_span_of(span_in(&expression.text, part))
                        .unwrap();
                    fixture.slice(span)
                })
                .chain([fixture.slice(expression.inner_span)])
                .collect()
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: source_texts,
        expected: [
            [
                "github.ref",
                "''main''",
                "main",
                "env.A",
                "github.ref == ''main'' && env.A",
                "github.ref == ''main'' && env.A",
            ],
            [
                "github.ref",
                "''''main''''",
                "main",
                "env.A",
                "github.ref == ''''main'''' && env.A",
                "github.ref == ''''main'''' && env.A",
            ],
            [
                r"github\x2eref",
                "''main''",
                "main",
                "env.A",
                r"github\x2eref == ''main'' && env.A",
                r"github\x2eref == ''main'' && env.A",
            ],
        ]
    );
}

/// Runs 51732406199, 51735185057, 51735185138 and 51735184960 skipped a step or job under
/// `${{ false }}` with whitespace at an end, and run 51735185095 ran a step under two of them with
/// a space between.
///
/// No run measured two spaces, a tab, whitespace around a string literal or whitespace around two
/// expressions. The language service says that GitHub trims `if`, and the template reader of the
/// runner reads `" ${{ 'false' }} "` as a true string.
#[test]
fn a_workflow_condition_loses_whitespace_at_its_ends_and_keeps_every_other_text() {
    let (fixture, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                if: "${{ false }} "
                steps:
                  - run: a
                    if: " ${{ false }}"
                  - run: b
                    if: |
                      ${{ false }}
                  - run: c
                    if: "  ${{ false }}\t"
                  - run: d
                    if: " ${{ 'false' }} "
                  - run: e
                    if: "${{ false }} ${{ false }}"
                  - run: f
                    if: " ${{ false }} ${{ false }} "
                  - run: g
                    if: x ${{ false }}
        "#});
    let job_condition = workflow.jobs.as_ref().unwrap().jobs[0].condition.as_ref();
    similar_asserts::assert_eq!(
        actual: job_condition
            .into_iter()
            .chain(steps(&workflow).into_iter().map(condition_of_step))
            .map(|condition| lowered_condition(&fixture, condition))
            .collect::<Vec<_>>(),
        expected: [
            LoweredCondition::SingleExpression { source: "${{ false }}" },
            LoweredCondition::SingleExpression { source: "${{ false }}" },
            LoweredCondition::SingleExpression { source: "${{ false }}" },
            LoweredCondition::SingleExpression { source: "${{ false }}" },
            LoweredCondition::Implicit { text: "false", source: "${{ 'false' }}" },
            LoweredCondition::Interpolated {
                source: r#""${{ false }} ${{ false }}""#,
                segments: 3
            },
            LoweredCondition::Interpolated {
                source: r#"" ${{ false }} ${{ false }} ""#,
                segments: 3
            },
            LoweredCondition::Interpolated { source: "x ${{ false }}", segments: 2 },
        ]
    );
}

/// Run 51735185167 ran a composite step under `"${{ false }} "`. No run measured the `if` of a
/// snapshot.
#[test]
fn a_composite_step_and_a_snapshot_keep_whitespace_at_the_ends_of_their_condition() {
    let (manifest_fixture, manifest) = manifest_without_problems(indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: a
                  shell: bash
                  if: "${{ false }} "
        "#});
    let ActionExecution::Composite(composite) = &manifest.runs.as_ref().unwrap().execution else {
        panic!("{:?}", manifest.runs)
    };
    let composite_step = &composite.steps.as_ref().unwrap().value[0];
    similar_asserts::assert_eq!(
        actual: lowered_condition(&manifest_fixture, condition_of_step(composite_step)),
        expected: LoweredCondition::Interpolated {
            source: r#""${{ false }} ""#,
            segments: 2
        }
    );
    let (workflow_fixture, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                snapshot:
                  image-name: i
                  if: "${{ false }} "
                steps:
                  - run: a
        "#});
    let Some(Snapshot::Configured { condition, .. }) = &step_running(first_job(&workflow)).snapshot
    else {
        panic!("{workflow:?}")
    };
    similar_asserts::assert_eq!(
        actual: lowered_condition(&workflow_fixture, condition.as_ref().unwrap()),
        expected: LoweredCondition::Interpolated {
            source: r#""${{ false }} ""#,
            segments: 2
        }
    );
}

#[test]
fn pre_if_and_post_if_keep_whitespace_at_the_ends_of_their_condition() {
    let fixture = Fixture::new(indoc! {r#"
            name: n
            description: d
            runs:
              using: node24
              main: main.js
              pre: pre.js
              pre-if: "${{ false }} "
              post: post.js
              post-if: " ${{ false }}"
        "#});
    let manifest = fixture.manifest().value.unwrap();
    let ActionExecution::JavaScript(javascript) = &manifest.runs.as_ref().unwrap().execution else {
        panic!("{:?}", manifest.runs)
    };
    similar_asserts::assert_eq!(
        actual: [&javascript.pre_condition, &javascript.post_condition]
            .map(|condition| lowered_condition(&fixture, condition.as_ref().unwrap())),
        expected: [
            LoweredCondition::Interpolated {
                source: r#""${{ false }} ""#,
                segments: 2
            },
            LoweredCondition::Interpolated {
                source: r#"" ${{ false }}""#,
                segments: 2
            },
        ]
    );
}

#[test]
fn scalar_shapes_are_checked_for_typed_fields() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                timeout-minutes: soon
                continue-on-error: 1
                if: [x]
                steps:
                  - run: [echo]
                    background: ${{ true }}
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "soon",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::Number],
                    found: FoundShape::String,
                }
            ),
            (
                "1",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::Boolean],
                    found: FoundShape::Number,
                }
            ),
            (
                "[x]",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::String],
                    found: FoundShape::Sequence,
                }
            ),
            (
                "[echo]",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::String],
                    found: FoundShape::Sequence,
                }
            ),
            (
                "${{ true }}",
                LoweringProblemKind::ExpressionNotAllowed {
                    usage: ExpressionUsage::Value
                }
            ),
        ]
    );
}
