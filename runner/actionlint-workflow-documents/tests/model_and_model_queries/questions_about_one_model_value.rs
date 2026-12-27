use actionlint_workflow_documents::model::Document;
use actionlint_workflow_documents::model::RawValue;
use actionlint_workflow_documents::model::StepSequenceItems;
use actionlint_workflow_documents::model::TRIGGER_EVENT_NAMES;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model::is_full_commit_object_id;
use actionlint_workflow_documents::model::step_sequences_of;
use actionlint_workflow_documents::model::steps_in_sequence;
use indoc::formatdoc;
use indoc::indoc;

use crate::lowered_workflow;

#[test]
fn every_trigger_event_has_its_name_from_the_table() {
    let actual: Vec<&str> = TRIGGER_EVENT_NAMES
        .iter()
        .map(|(event, _)| event.name())
        .collect();
    let expected: Vec<&str> = TRIGGER_EVENT_NAMES.iter().map(|(_, name)| *name).collect();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

#[test]
fn a_run_step_and_a_uses_step_have_environment_variables_and_a_wait_step_has_none() {
    let document = Document::WorkflowFile(lowered_workflow(indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
                env:
                  OF_THE_RUN_STEP: a
              - uses: actions/checkout@v4
                env:
                  OF_THE_USES_STEP: b
              - run: echo
              - wait: earlier
    "#}));
    let items: Vec<StepSequenceItems<'_>> = step_sequences_of(&document)
        .into_iter()
        .map(|sequence| sequence.items)
        .collect();
    let actual: Vec<Option<Vec<&str>>> = items
        .into_iter()
        .flat_map(steps_in_sequence)
        .map(|step| {
            let variables = step.environment_variables()?.literal()?;
            Some(
                variables
                    .entries
                    .iter()
                    .filter_map(|entry| match entry {
                        TemplatedMappingEntry::Named { name, .. } => Some(name.value.as_str()),
                        TemplatedMappingEntry::ComputedName { .. }
                        | TemplatedMappingEntry::Inserted { .. } => None,
                    })
                    .collect(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: actual,
        expected: [
            Some(vec!["OF_THE_RUN_STEP"]),
            Some(vec!["OF_THE_USES_STEP"]),
            None,
            None,
        ]
    );
}

#[test]
fn a_workflow_starts_from_another_event_when_one_trigger_is_not_workflow_call() {
    let cases = [
        ("on: workflow_call", false),
        ("on: [workflow_call, push]", true),
        ("on: workflow_dispatch", true),
        ("on: no_such_event", true),
        ("name: without triggers", false),
    ];
    let actual = cases.map(|(first_line, _)| {
        let workflow = lowered_workflow(&formatdoc!(
            r#"
                {first_line}
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#
        ));
        (
            first_line,
            workflow.starts_from_an_event_other_than_workflow_call(),
        )
    });
    similar_asserts::assert_eq!(actual: actual, expected: cases);
}

#[test]
fn a_raw_value_holds_only_literal_values_when_no_part_of_it_is_an_expression() {
    let cases = [
        ("text", true),
        ("[1, [true, null]]", true),
        ("{ key: { nested: text } }", true),
        ("${{ github.sha }}", false),
        ("before-${{ github.sha }}", false),
        ("[text, ['${{ github.sha }}']]", false),
        ("{ key: { nested: '${{ github.sha }}' } }", false),
        ("{ '${{ github.sha }}': text }", false),
    ];
    let actual = cases.map(|(value, _)| {
        let workflow = lowered_workflow(&formatdoc!(
            r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    strategy:
                      matrix:
                        axis:
                          - {value}
                    steps:
                      - run: echo
            "#
        ));
        let job = &workflow.jobs.as_ref().unwrap().jobs[0];
        let strategy = job.strategy.as_ref().and_then(Templated::literal).unwrap();
        let matrix = strategy
            .matrix
            .as_ref()
            .and_then(Templated::literal)
            .unwrap();
        let values: Vec<bool> = matrix
            .axes
            .iter()
            .filter_map(|axis| match axis {
                TemplatedMappingEntry::Named { value, .. } => value.literal(),
                TemplatedMappingEntry::ComputedName { .. }
                | TemplatedMappingEntry::Inserted { .. } => None,
            })
            .flatten()
            .map(RawValue::holds_only_literal_values)
            .collect();
        (value, values)
    });
    similar_asserts::assert_eq!(
        actual: actual,
        expected: cases.map(|(value, only_literals)| (value, vec![only_literals]))
    );
}

#[test]
fn a_full_commit_object_id_is_40_or_64_hexadecimal_digits_of_either_case() {
    let cases = [
        ("a".repeat(40), true),
        ("A".repeat(40), true),
        ("0".repeat(64), true),
        ("a".repeat(39), false),
        ("a".repeat(41), false),
        ("g".repeat(40), false),
        ("v4".to_owned(), false),
        (String::new(), false),
    ];
    let actual = cases
        .clone()
        .map(|(git_ref, _)| (git_ref.clone(), is_full_commit_object_id(&git_ref)));
    similar_asserts::assert_eq!(actual: actual, expected: cases);
}
