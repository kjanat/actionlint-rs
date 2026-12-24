use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_documents::lowering::{
    ExpectedShape, ExpressionUsage, FoundShape, InsertedCollection, LooseMappingDefinition,
    LoweringProblemKind,
};
use actionlint_workflow_documents::model::{
    ComputedKey, Condition, DocumentKind, ExpressionDelimiters, InterpolatedSegment, MappingKey,
    RawValueKind, StepExecution, Templated, TemplatedMappingEntry,
};
use indoc::indoc;

use crate::common::{
    Fixture, implicit_condition, literal, problem_texts, single_expression, steps,
    workflow_without_problems,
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
        expected: actionlint_workflow_documents::model::MappingPosition::JobContainer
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

fn first_run_script_segments(
    workflow: &actionlint_workflow_documents::model::Workflow,
) -> &[InterpolatedSegment] {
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
                  - run: e
                    if: ${{ 'literal' }}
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
    assert!(matches!(
        conditions[3],
        Condition::Templated(Templated::SingleExpression(_))
    ));
    let Condition::Templated(literal_condition) = conditions[4] else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: literal(literal_condition), expected: "literal");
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
