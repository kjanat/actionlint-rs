use std::sync::Arc;

use crate::lowering::ExpectedShape;
use crate::lowering::ExpressionUsage;
use crate::lowering::FoundShape;
use crate::lowering::GithubAcceptance;
use crate::lowering::LoweringProblemKind;
use crate::lowering::ValueDomain;
use crate::model::ActivityType;
use crate::model::MappingPosition;
use crate::model::ParsedFilterPattern;
use crate::model::ScalarValue;
use crate::model::Templated;
use crate::model::Trigger;
use crate::model::TriggerConfiguration;
use crate::model::TriggerEvent;
use crate::model::TriggerEventName;
use crate::model::TriggerFilterKind;
use crate::model::TriggerForm;
use crate::model::Triggers;
use crate::model::WorkflowCallInputType;
use crate::model::WorkflowDispatchInput;
use crate::model::WorkflowDispatchInputDefinition;
use crate::model::WorkflowDispatchInputProperties;
use crate::model::WorkflowDispatchInputType;
use crate::model::WorkflowDispatchInputs;
use crate::model::activity_types_of;
use crate::model::configuration_keys_of;
use crate::model::recognised_keys;
use actionlint_glob_matching::FilterPatternProblemKind;
use indoc::formatdoc;
use indoc::indoc;

use crate::lowering::tests::common::Fixture;
use crate::lowering::tests::common::literal;
use crate::lowering::tests::common::problem_texts;
use crate::lowering::tests::common::single_expression;
use crate::lowering::tests::common::workflow_without_problems;

fn triggers_of(text: &str) -> Triggers {
    workflow_without_problems(&formatdoc!(
        r#"
        {text}
        jobs: {{}}
    "#
    ))
    .1
    .triggers
    .unwrap()
}

fn events(triggers: &Triggers) -> Vec<TriggerEventName> {
    triggers
        .triggers
        .iter()
        .map(|trigger| trigger.event.value.clone())
        .collect()
}

fn known(events: &[TriggerEvent]) -> Vec<TriggerEventName> {
    events
        .iter()
        .copied()
        .map(TriggerEventName::Known)
        .collect()
}

fn webhook(trigger: &Trigger) -> &crate::model::WebhookTriggerConfiguration {
    let TriggerConfiguration::Webhook(configuration) = &trigger.configuration else {
        panic!("{trigger:?}")
    };
    configuration
}

#[test]
fn triggers_are_read_from_a_string_a_sequence_and_a_mapping() {
    let single = triggers_of("on: push");
    similar_asserts::assert_eq!(actual: single.form, expected: TriggerForm::SingleEvent);
    similar_asserts::assert_eq!(actual: events(&single), expected: known(&[TriggerEvent::Push]));
    let sequence = triggers_of("on: [push, pull_request_target, workflow_dispatch]");
    similar_asserts::assert_eq!(actual: sequence.form, expected: TriggerForm::EventSequence);
    similar_asserts::assert_eq!(
        actual: events(&sequence),
        expected: known(&[
            TriggerEvent::Push,
            TriggerEvent::PullRequestTarget,
            TriggerEvent::WorkflowDispatch
        ])
    );
    let mapping = triggers_of(indoc! {r#"
        on:
          fork:
          issues:
          watch: {types: started}
    "#});
    similar_asserts::assert_eq!(actual: mapping.form, expected: TriggerForm::EventMapping);
    similar_asserts::assert_eq!(
        actual: events(&mapping),
        expected: known(&[
            TriggerEvent::Fork,
            TriggerEvent::Issues,
            TriggerEvent::Watch
        ])
    );
    similar_asserts::assert_eq!(
        actual: mapping.triggers[0].configuration,
        expected: TriggerConfiguration::Unconfigured
    );
    similar_asserts::assert_eq!(
        actual: mapping.triggers[1].configuration,
        expected: TriggerConfiguration::Unconfigured
    );
    similar_asserts::assert_eq!(
        actual: webhook(&mapping.triggers[2])
            .activity_types
            .as_ref()
            .unwrap()
            .types[0]
            .activity_type,
        expected: Some(ActivityType::Started)
    );
}

#[test]
fn event_names_match_without_case_and_unknown_ones_are_reported_in_every_form() {
    let unknown = |name: &str| LoweringProblemKind::UnknownEvent {
        name: name.to_owned(),
    };
    let cases = [
        (
            indoc! {r#"
                on: [push, pull, 42]
                jobs: {}
            "#},
            vec![
                TriggerEventName::Known(TriggerEvent::Push),
                TriggerEventName::Unrecognized("pull".to_owned()),
                TriggerEventName::Unrecognized("42".to_owned()),
            ],
            vec![("pull", unknown("pull")), ("42", unknown("42"))],
        ),
        (
            indoc! {r#"
                on:
                  push:
                  pushh:
                    branches: [main]
                jobs: {}
            "#},
            vec![
                TriggerEventName::Known(TriggerEvent::Push),
                TriggerEventName::Unrecognized("pushh".to_owned()),
            ],
            vec![("pushh", unknown("pushh"))],
        ),
        (
            indoc! {r#"
                on: Pushh
                jobs: {}
            "#},
            vec![TriggerEventName::Unrecognized("Pushh".to_owned())],
            vec![("Pushh", unknown("Pushh"))],
        ),
        (
            indoc! {r#"
                on: [push, PULL_REQUEST]
                jobs: {}
            "#},
            vec![
                TriggerEventName::Known(TriggerEvent::Push),
                TriggerEventName::Known(TriggerEvent::PullRequest),
            ],
            Vec::new(),
        ),
    ];
    for (text, expected_events, expected_problems) in cases {
        let fixture = Fixture::new(text);
        let lowered = fixture.workflow();
        let triggers = lowered.value.as_ref().unwrap().triggers.as_ref().unwrap();
        similar_asserts::assert_eq!(actual: events(triggers), expected: expected_events, "{text}");
        similar_asserts::assert_eq!(
            actual: problem_texts(&fixture, &lowered),
            expected: expected_problems,
            "{text}"
        );
    }
    let fixture = Fixture::new(indoc! {r#"
        on:
          pushh:
            branches: [main]
        jobs: {}
    "#});
    let lowered = fixture.workflow();
    let triggers = lowered.value.as_ref().unwrap().triggers.as_ref().unwrap();
    similar_asserts::assert_eq!(actual: webhook(&triggers.triggers[0]).filters.len(), expected: 1);
    let fixture = Fixture::new(indoc! {r#"
        on:
          Pull_Request:
            types: [opened]
        jobs: {}
    "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(actual: problem_texts(&fixture, &lowered), expected: []);
    let triggers = lowered.value.as_ref().unwrap().triggers.as_ref().unwrap();
    similar_asserts::assert_eq!(
        actual: events(triggers),
        expected: [TriggerEventName::Known(TriggerEvent::PullRequest)]
    );
    similar_asserts::assert_eq!(
        actual: fixture.slice(triggers.triggers[0].event.span),
        expected: "Pull_Request"
    );
    similar_asserts::assert_eq!(
        actual: webhook(&triggers.triggers[0])
            .activity_types
            .as_ref()
            .unwrap()
            .types
            .len(),
        expected: 1
    );
    let fixture = Fixture::new(indoc! {r#"
        on:
          push:
            typo: x
        jobs: {}
    "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "typo",
            LoweringProblemKind::UnknownKey {
                key: "typo".to_owned(),
                position: MappingPosition::EventConfiguration,
                valid_keys: recognised_keys(MappingPosition::EventConfiguration),
                valid_keys_in_the_mapping: Vec::new(),
                unknown_keys_in_the_mapping: Arc::from(["typo".to_owned()]),
                acceptance: GithubAcceptance::Ignored,
            }
        )]
    );
    let fixture = Fixture::new(indoc! {r#"
        on: [push, {a: b}]
        jobs: {}
    "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "{a: b}",
            LoweringProblemKind::WrongValueShape {
                expected: &[ExpectedShape::String],
                found: FoundShape::Mapping,
            }
        )]
    );
}

#[test]
fn push_filters_parse_their_patterns() {
    let triggers = triggers_of(indoc! {r#"
            on:
              push:
                branches: [main, 'release/**']
                branches-ignore: wip
                tags: ['v*']
                tags-ignore: ['v0*']
                paths: ['src/**']
                paths-ignore: ['!docs/**']"#});
    let configuration = webhook(&triggers.triggers[0]);
    let kinds: Vec<_> = configuration
        .filters
        .iter()
        .map(|filter| filter.kind.value)
        .collect();
    similar_asserts::assert_eq!(
        actual: kinds,
        expected: [
            TriggerFilterKind::Branches,
            TriggerFilterKind::BranchesIgnore,
            TriggerFilterKind::Tags,
            TriggerFilterKind::TagsIgnore,
            TriggerFilterKind::Paths,
            TriggerFilterKind::PathsIgnore,
        ]
    );
    similar_asserts::assert_eq!(
        actual: configuration.filters[0].patterns[1].text.value,
        expected: "release/**"
    );
    assert!(
        configuration
            .filters
            .iter()
            .flat_map(|filter| &filter.patterns)
            .all(|pattern| matches!(pattern.pattern, ParsedFilterPattern::Parsed(_)))
    );
    similar_asserts::assert_eq!(actual: configuration.activity_types, expected: None);
}

#[test]
fn invalid_filter_patterns_point_into_the_source() {
    let fixture = Fixture::new(indoc! {r#"
            on:
              pull_request:
                types: [opened, merged]
                branches: ["feature/[z-a]", '${{ ''x[]'' }}', "${{ github.ref }}", {a: b}]
                paths: "\x41..\t"
            jobs: {}
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "\"${{ github.ref }}\"",
                LoweringProblemKind::ExpressionNotAllowed {
                    usage: ExpressionUsage::Value
                }
            ),
            (
                "{a: b}",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::String, ExpectedShape::Sequence],
                    found: FoundShape::Mapping,
                }
            ),
        ]
    );
    let workflow = lowered.value.unwrap();
    let configuration = webhook(&workflow.triggers.as_ref().unwrap().triggers[0]);
    similar_asserts::assert_eq!(
        actual: configuration.activity_types.as_ref().unwrap().types[0].activity_type,
        expected: Some(ActivityType::Opened)
    );
    let merged = &configuration.activity_types.as_ref().unwrap().types[1];
    similar_asserts::assert_eq!(actual: merged.activity_type, expected: None);
    similar_asserts::assert_eq!(actual: fixture.slice(merged.text.span), expected: "merged");
    let problem_texts_of =
        |filter: usize, pattern: usize| -> Vec<(&str, FilterPatternProblemKind)> {
            match &configuration.filters[filter].patterns[pattern].pattern {
                ParsedFilterPattern::Invalid { problems } => problems
                    .iter()
                    .map(|problem| (fixture.slice(problem.span), problem.value))
                    .collect(),
                ParsedFilterPattern::Parsed(_) | ParsedFilterPattern::NotParsed => Vec::new(),
            }
        };
    similar_asserts::assert_eq!(
        actual: problem_texts_of(0, 0),
        expected: [(
            "a",
            FilterPatternProblemKind::ReversedRange {
                first: 'z',
                last: 'a'
            }
        )]
    );
    similar_asserts::assert_eq!(
        actual: problem_texts_of(0, 1),
        expected: [(
            "'${{ ''x[]'' }}'",
            FilterPatternProblemKind::EmptyCharacterClass
        )]
    );
    similar_asserts::assert_eq!(
        actual: problem_texts_of(1, 0),
        expected: [(
            "\\x41..\\t",
            FilterPatternProblemKind::LeadingOrTrailingSpace
        )]
    );
    similar_asserts::assert_eq!(
        actual: fixture.slice(configuration.filters[0].kind.span),
        expected: "branches"
    );
}

#[test]
fn image_version_and_workflow_run_filters() {
    let triggers = triggers_of(indoc! {r#"
            on:
              image_version:
                types: [ready]
                names: ['ubuntu-*']
                versions: '24.*'
              workflow_run:
                workflows: [CI]
                types: completed"#});
    let image_version = webhook(&triggers.triggers[0]);
    similar_asserts::assert_eq!(
        actual: image_version.filters[0].kind.value,
        expected: TriggerFilterKind::Names
    );
    similar_asserts::assert_eq!(
        actual: image_version.filters[1].patterns[0].pattern,
        expected: ParsedFilterPattern::NotParsed
    );
    let workflow_run = webhook(&triggers.triggers[1]);
    similar_asserts::assert_eq!(
        actual: workflow_run.filters[0].kind.value,
        expected: TriggerFilterKind::Workflows
    );
    assert!(matches!(
        workflow_run.filters[0].patterns[0].pattern,
        ParsedFilterPattern::Parsed(_)
    ));
    similar_asserts::assert_eq!(
        actual: workflow_run.activity_types.as_ref().unwrap().types[0].activity_type,
        expected: Some(ActivityType::Completed)
    );
}

#[test]
fn every_event_keeps_the_configuration_it_was_given() {
    let triggers = triggers_of(indoc! {r#"
        on:
          create: {types: [x], tags: ['v*']}
          delete:"#});
    similar_asserts::assert_eq!(
        actual: events(&triggers),
        expected: known(&[TriggerEvent::Create, TriggerEvent::Delete])
    );
    let create = webhook(&triggers.triggers[0]);
    similar_asserts::assert_eq!(
        actual: create.activity_types.as_ref().unwrap().types[0].text.value,
        expected: "x"
    );
    similar_asserts::assert_eq!(actual: create.filters[0].kind.value, expected: TriggerFilterKind::Tags);
    similar_asserts::assert_eq!(
        actual: triggers.triggers[1].configuration,
        expected: TriggerConfiguration::Unconfigured
    );
    similar_asserts::assert_eq!(
        actual: configuration_keys_of(TriggerEvent::Create),
        expected: [] as [&str; 0]
    );
    similar_asserts::assert_eq!(
        actual: configuration_keys_of(TriggerEvent::Push),
        expected: [
            "branches",
            "branches-ignore",
            "tags",
            "tags-ignore",
            "paths",
            "paths-ignore"
        ]
    );
    similar_asserts::assert_eq!(
        actual: activity_types_of(TriggerEvent::Watch),
        expected: ["started"]
    );
}

#[test]
fn schedule_entries_are_lowered() {
    let triggers = triggers_of(indoc! {r#"
            on:
              schedule:
                - cron: '0 0 * * *'
                  timezone: Europe/Amsterdam
                - cron: '*/5 * * * *'"#});
    let TriggerConfiguration::Schedule(schedule) = &triggers.triggers[0].configuration else {
        panic!()
    };
    let entries = &schedule.entries;
    similar_asserts::assert_eq!(actual: entries[0].cron.as_ref().unwrap().value, expected: "0 0 * * *");
    similar_asserts::assert_eq!(
        actual: entries[0].timezone.as_ref().unwrap().value,
        expected: "Europe/Amsterdam"
    );
    similar_asserts::assert_eq!(actual: entries[1].timezone, expected: None);
    let fixture = Fixture::new(indoc! {r#"
        on:
          schedule:
            cron: x
          push:
        jobs: {}
    "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "cron: x",
            LoweringProblemKind::WrongValueShape {
                expected: &[ExpectedShape::Sequence],
                found: FoundShape::Mapping,
            }
        )]
    );
    similar_asserts::assert_eq!(
        actual: lowered.value.unwrap().triggers.unwrap().triggers[0].configuration,
        expected: TriggerConfiguration::Unreadable
    );
}

#[test]
fn an_empty_event_name_is_one_empty_string_problem_and_names_no_trigger() {
    let fixture = Fixture::new(indoc! {r#"
        on:
        jobs: {}
    "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [("", LoweringProblemKind::EmptyString)]
    );
    similar_asserts::assert_eq!(actual: lowered.value.unwrap().triggers, expected: None);
    let fixture = Fixture::new(indoc! {r#"
        on: ['', push]
        jobs: {}
    "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [("''", LoweringProblemKind::EmptyString)]
    );
    similar_asserts::assert_eq!(
        actual: events(lowered.value.unwrap().triggers.as_ref().unwrap()),
        expected: known(&[TriggerEvent::Push])
    );
}

/// GitHub run 49587897310 ran a workflow with `SCHEDULE:` and a null value. Run 49587893730
/// rejected `SCHEDULE:` with a sequence of cron entries at load: "A sequence was not expected".
#[test]
fn a_schedule_key_in_another_case_takes_the_configuration_of_other_events() {
    let fixture = Fixture::new(indoc! {r#"
        on:
          SCHEDULE:
        jobs: {}
    "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(actual: problem_texts(&fixture, &lowered), expected: []);
    let triggers = lowered.value.unwrap().triggers.unwrap();
    similar_asserts::assert_eq!(
        actual: (events(&triggers), triggers.triggers[0].configuration.clone()),
        expected: (
            known(&[TriggerEvent::Schedule]),
            TriggerConfiguration::Unconfigured
        )
    );
    let fixture = Fixture::new(indoc! {r#"
        on:
          SCHEDULE:
            - cron: '0 0 1 1 *'
        jobs: {}
    "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "- cron: '0 0 1 1 *'",
            LoweringProblemKind::WrongValueShape {
                expected: &[ExpectedShape::Mapping],
                found: FoundShape::Sequence,
            }
        )]
    );
}

#[test]
fn an_absent_configuration_is_unconfigured_and_a_failed_one_is_unreadable() {
    let fixture = Fixture::new(indoc! {r#"
        on:
          push:
          workflow_run: probe
          pull_request: ${{ fromJSON('{}') }}
        jobs: {}
    "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "probe",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::Mapping],
                    found: FoundShape::String,
                }
            ),
            (
                "${{ fromJSON('{}') }}",
                LoweringProblemKind::ExpressionNotAllowed {
                    usage: ExpressionUsage::Value,
                }
            ),
        ]
    );
    let configurations: Vec<TriggerConfiguration> = lowered
        .value
        .unwrap()
        .triggers
        .unwrap()
        .triggers
        .into_iter()
        .map(|trigger| trigger.configuration)
        .collect();
    similar_asserts::assert_eq!(
        actual: configurations,
        expected: [
            TriggerConfiguration::Unconfigured,
            TriggerConfiguration::Unreadable,
            TriggerConfiguration::Unreadable,
        ]
    );
}

#[test]
fn workflow_call_declares_inputs_secrets_and_outputs() {
    let triggers = triggers_of(indoc! {r#"
            on:
              workflow_call:
                inputs:
                  name:
                    description: who
                    type: string
                    required: true
                    default: ${{ github.actor }}
                  count:
                    type: number
                    default: 3
                  verbose:
                    type: boolean
                    default: ~
                secrets:
                  token:
                  key:
                    description: signing
                    required: false
                outputs:
                  result:
                    description: the result
                    value: ${{ jobs.build.outputs.result }}"#});
    let TriggerConfiguration::WorkflowCall(call) = &triggers.triggers[0].configuration else {
        panic!()
    };
    let inputs = &call.inputs.as_ref().unwrap().declarations;
    similar_asserts::assert_eq!(actual: inputs[0].name.value, expected: "name");
    similar_asserts::assert_eq!(
        actual: inputs[0].input_type.as_ref().unwrap().value,
        expected: WorkflowCallInputType::String
    );
    assert!(inputs[0].required.as_ref().unwrap().value);
    similar_asserts::assert_eq!(
        actual: single_expression(inputs[0].default.as_ref().unwrap()).text,
        expected: " github.actor "
    );
    similar_asserts::assert_eq!(
        actual: literal(inputs[1].default.as_ref().unwrap()),
        expected: &ScalarValue::Number(3.0)
    );
    similar_asserts::assert_eq!(
        actual: inputs[1].input_type.as_ref().unwrap().value,
        expected: WorkflowCallInputType::Number
    );
    similar_asserts::assert_eq!(
        actual: inputs[2].input_type.as_ref().unwrap().value,
        expected: WorkflowCallInputType::Boolean
    );
    similar_asserts::assert_eq!(
        actual: literal(inputs[2].default.as_ref().unwrap()),
        expected: &ScalarValue::String(String::new())
    );
    let secrets = &call.secrets.as_ref().unwrap().declarations;
    similar_asserts::assert_eq!(actual: secrets[0].name.value, expected: "token");
    similar_asserts::assert_eq!(actual: secrets[0].description, expected: None);
    assert!(!secrets[1].required.as_ref().unwrap().value);
    let outputs = &call.outputs.as_ref().unwrap().declarations;
    assert!(matches!(
        outputs[0].value,
        Some(Templated::SingleExpression(_))
    ));
}

#[test]
fn workflow_call_problems() {
    let fixture = Fixture::new(indoc! {r#"
            on:
              workflow_call:
                inputs:
                  '': {type: string}
                  bad: {type: choice, default: [1]}
                  none: {}
                outputs:
                  result: {description: x}
            jobs: {}
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            ("''", LoweringProblemKind::EmptyString),
            (
                "choice",
                LoweringProblemKind::DisallowedValue {
                    domain: ValueDomain::WorkflowCallInputType,
                    found: "choice".to_owned(),
                    allowed: &["string", "boolean", "number"],
                }
            ),
            (
                "[1]",
                LoweringProblemKind::WrongValueShape {
                    expected: &[
                        ExpectedShape::String,
                        ExpectedShape::Boolean,
                        ExpectedShape::Number
                    ],
                    found: FoundShape::Sequence,
                }
            ),
            (
                "{}",
                LoweringProblemKind::MissingRequiredKey {
                    key: "type",
                    position: MappingPosition::WorkflowCallInput,
                }
            ),
            (
                "{description: x}",
                LoweringProblemKind::MissingRequiredKey {
                    key: "value",
                    position: MappingPosition::WorkflowCallOutput,
                }
            ),
        ]
    );
}

fn declared_dispatch_inputs(
    dispatch: &crate::model::WorkflowDispatchConfiguration,
) -> &crate::model::DeclarationSection<WorkflowDispatchInput> {
    let Some(WorkflowDispatchInputs::Declared(inputs)) =
        dispatch.inputs.as_ref().map(|entry| &entry.inputs)
    else {
        panic!("{dispatch:?}")
    };
    inputs
}

fn dispatch_input_properties(input: &WorkflowDispatchInput) -> &WorkflowDispatchInputProperties {
    let WorkflowDispatchInputDefinition::Mapping(properties) = &input.definition else {
        panic!("{input:?}")
    };
    properties
}

fn dispatch_of(triggers: &Triggers) -> &crate::model::WorkflowDispatchConfiguration {
    let TriggerConfiguration::WorkflowDispatch(dispatch) = &triggers.triggers[0].configuration
    else {
        panic!("{triggers:?}")
    };
    dispatch
}

#[test]
fn null_workflow_dispatch_inputs_and_null_input_definitions_are_accepted() {
    let fixture = Fixture::new(indoc! {r#"
        on:
          workflow_dispatch:
            inputs:
        jobs: {}
    "#});
    let lowered = fixture.workflow();
    assert!(lowered.problems.is_empty(), "{:?}", lowered.problems);
    let triggers = lowered.value.unwrap().triggers.unwrap();
    let Some(entry) = &dispatch_of(&triggers).inputs else {
        panic!("{triggers:?}")
    };
    let WorkflowDispatchInputs::Null { span } = entry.inputs else {
        panic!("{triggers:?}")
    };
    similar_asserts::assert_eq!(
        actual: (fixture.slice(entry.key_span), fixture.slice(span)),
        expected: ("inputs", "")
    );

    let triggers = triggers_of(indoc! {r#"
            on:
              workflow_dispatch:
                inputs:
                  implicit:
                  explicit: ~
                  typed:
                    type: boolean"#});
    let inputs = &declared_dispatch_inputs(dispatch_of(&triggers)).declarations;
    let names: Vec<&str> = inputs
        .iter()
        .map(|input| input.name.value.as_str())
        .collect();
    similar_asserts::assert_eq!(actual: names, expected: ["implicit", "explicit", "typed"]);
    similar_asserts::assert_eq!(actual: inputs[0].definition, expected: WorkflowDispatchInputDefinition::Null);
    similar_asserts::assert_eq!(actual: inputs[1].definition, expected: WorkflowDispatchInputDefinition::Null);
    similar_asserts::assert_eq!(
        actual: dispatch_input_properties(&inputs[2])
            .input_type
            .as_ref()
            .unwrap()
            .value,
        expected: WorkflowDispatchInputType::Boolean
    );
}

#[test]
fn unknown_keys_under_events_other_than_workflow_call_are_ignored_by_github() {
    let fixture = Fixture::new(indoc! {r#"
            on:
              workflow_dispatch:
                unknown-key: asdf
                inputs:
                  a: {extra: x}
              repository_dispatch:
                branches: [main]
              schedule:
                - cron: '0 0 * * *'
                  zone: x
              push:
                typo: x
              workflow_call:
                extra: x
            jobs: {}
        "#});
    let lowered = fixture.workflow();
    let acceptances: Vec<(&str, MappingPosition, GithubAcceptance)> =
        problem_texts(&fixture, &lowered)
            .into_iter()
            .map(|(slice, kind)| {
                let LoweringProblemKind::UnknownKey {
                    position,
                    acceptance,
                    ..
                } = kind
                else {
                    panic!("{kind:?}")
                };
                (slice, position, acceptance)
            })
            .collect();
    similar_asserts::assert_eq!(
        actual: acceptances,
        expected: [
            (
                "unknown-key",
                MappingPosition::WorkflowDispatchTrigger,
                GithubAcceptance::Ignored
            ),
            (
                "extra",
                MappingPosition::WorkflowDispatchInput,
                GithubAcceptance::Ignored
            ),
            (
                "branches",
                MappingPosition::RepositoryDispatchTrigger,
                GithubAcceptance::Ignored
            ),
            (
                "zone",
                MappingPosition::ScheduleEntry,
                GithubAcceptance::Ignored
            ),
            (
                "typo",
                MappingPosition::EventConfiguration,
                GithubAcceptance::Ignored
            ),
            (
                "extra",
                MappingPosition::WorkflowCallTrigger,
                GithubAcceptance::Rejected
            ),
        ]
    );
}

#[test]
fn workflow_dispatch_and_repository_dispatch() {
    let triggers = triggers_of(indoc! {r#"
            on:
              workflow_dispatch:
                inputs:
                  level:
                    type: choice
                    options: [debug, info, '']
                    default: info
                    required: true
                  target:
                    type: environment
              repository_dispatch:
                types: [deploy]
              workflow_call:"#});
    let TriggerConfiguration::WorkflowDispatch(dispatch) = &triggers.triggers[0].configuration
    else {
        panic!()
    };
    let inputs = &declared_dispatch_inputs(dispatch).declarations;
    let level = dispatch_input_properties(&inputs[0]);
    similar_asserts::assert_eq!(
        actual: level.input_type.as_ref().unwrap().value,
        expected: WorkflowDispatchInputType::Choice
    );
    similar_asserts::assert_eq!(actual: level.options.as_ref().unwrap().value.len(), expected: 3);
    similar_asserts::assert_eq!(
        actual: level.default.as_ref().unwrap().value,
        expected: ScalarValue::String("info".to_owned())
    );
    similar_asserts::assert_eq!(
        actual: dispatch_input_properties(&inputs[1])
            .input_type
            .as_ref()
            .unwrap()
            .value,
        expected: WorkflowDispatchInputType::Environment
    );
    let TriggerConfiguration::RepositoryDispatch(repository_dispatch) =
        &triggers.triggers[1].configuration
    else {
        panic!()
    };
    similar_asserts::assert_eq!(
        actual: repository_dispatch.types.as_ref().unwrap().value[0].value,
        expected: "deploy"
    );
    similar_asserts::assert_eq!(
        actual: triggers.triggers[2].configuration,
        expected: TriggerConfiguration::Unconfigured
    );
    let fixture = Fixture::new(indoc! {r#"
            on:
              workflow_dispatch:
                inputs:
                  x: {type: text}
              repository_dispatch:
                types: deploy
            jobs: {}
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "text",
                LoweringProblemKind::DisallowedValue {
                    domain: ValueDomain::WorkflowDispatchInputType,
                    found: "text".to_owned(),
                    allowed: &["string", "boolean", "number", "environment", "choice"],
                }
            ),
            (
                "deploy",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::Sequence],
                    found: FoundShape::String,
                }
            ),
        ]
    );
}

#[test]
fn a_workflow_call_input_with_a_null_value_is_a_wrong_shape_and_stays_declared() {
    let fixture = Fixture::new(indoc! {r#"
            on:
              workflow_call:
                inputs:
                  empty_input:
            jobs: {}
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "",
            LoweringProblemKind::WrongValueShape {
                expected: &[ExpectedShape::Mapping],
                found: FoundShape::Null,
            }
        )]
    );
    let triggers = lowered.value.unwrap().triggers.unwrap();
    let TriggerConfiguration::WorkflowCall(configuration) = &triggers.triggers[0].configuration
    else {
        panic!("{triggers:?}");
    };
    let inputs: Vec<(&str, bool)> = configuration
        .inputs
        .iter()
        .flat_map(|section| &section.declarations)
        .map(|input| (input.name.value.as_str(), input.input_type.is_none()))
        .collect();
    similar_asserts::assert_eq!(actual: inputs, expected: [("empty_input", true)]);
}

/// GitHub run 49687104971 rejected `on: {push: {}, pull_request:}` at `pull_request:`, and run
/// 49687108743 rejected `on: {workflow_dispatch:, push: {}}` at `workflow_dispatch:`.
#[test]
fn a_plain_flow_event_key_before_a_bare_colon_names_an_event_that_ends_in_the_colon() {
    let fixture = Fixture::new(include_str!("fixtures/flow-event-keys-ending-in-colon.yml"));
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "workflow_dispatch:",
                LoweringProblemKind::UnknownEvent {
                    name: "workflow_dispatch:".to_owned()
                }
            ),
            (
                "pull_request:",
                LoweringProblemKind::UnknownEvent {
                    name: "pull_request:".to_owned()
                }
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: [
            events(&triggers_of("on: {push: {}, pull_request: }")),
            events(&triggers_of("on: {push: {}, \"pull_request\":}")),
            events(&triggers_of(indoc! {r#"
                on:
                  push: {}
                  pull_request:
            "#})),
        ],
        expected: [
            known(&[TriggerEvent::Push, TriggerEvent::PullRequest]),
            known(&[TriggerEvent::Push, TriggerEvent::PullRequest]),
            known(&[TriggerEvent::Push, TriggerEvent::PullRequest]),
        ]
    );
}

fn event_key_problems(on: &str) -> Vec<(String, String)> {
    let fixture = Fixture::new(&formatdoc!(
        r#"
        on: {on}
        jobs: {{}}
    "#
    ));
    let lowered = fixture.workflow();
    lowered
        .problems
        .iter()
        .map(|problem| {
            let text = fixture.slice(problem.span).to_owned();
            let description = if let LoweringProblemKind::DuplicateKey {
                key,
                first_occurrence,
            } = &problem.kind
            {
                format!(
                    "duplicate key {key} of {}",
                    fixture.slice(*first_occurrence)
                )
            } else {
                format!("{:?}", problem.kind)
            };
            (text, description)
        })
        .collect()
}

/// GitHub compares a plain flow event key with its colon. Run 49801510444 rejected
/// `{push: {}, push:}` only for the unknown event `push:`, run 49801504373 rejected
/// `{push:, push: {}}`, and run 49801507783 rejected `{"push:": {}, push:}` for the unknown
/// event and for the second `push:`, which repeats the first.
#[test]
fn a_plain_flow_event_key_before_a_bare_colon_repeats_only_a_key_with_the_same_colon() {
    similar_asserts::assert_eq!(
        actual: [
            event_key_problems("{push: {}, push:}"),
            event_key_problems("{push:, push: {}}"),
            event_key_problems("{\"push:\": {}, push:}"),
        ],
        expected: [
            vec![("push:".to_owned(), "UnknownEvent { name: \"push:\" }".to_owned())],
            vec![("push:".to_owned(), "UnknownEvent { name: \"push:\" }".to_owned())],
            vec![
                ("\"push:\"".to_owned(), "UnknownEvent { name: \"push:\" }".to_owned()),
                ("push".to_owned(), "duplicate key push: of \"push:\"".to_owned()),
            ],
        ]
    );
}

/// GitHub run 49687092990 ran a workflow with `Workflow_Call` and an input of `type: notatype`,
/// and run 49687101441 rejected the same input under `workflow_call` at `notatype`.
#[test]
fn a_special_event_key_in_another_case_takes_the_configuration_of_other_events() {
    let fixture = Fixture::new(include_str!("fixtures/mixed-case-special-event-keys.yml"));
    let lowered = fixture.workflow();
    let triggers = lowered.value.unwrap().triggers.unwrap();
    similar_asserts::assert_eq!(
        actual: (
            events(&triggers),
            triggers
                .triggers
                .iter()
                .map(|trigger| matches!(trigger.configuration, TriggerConfiguration::Webhook(_)))
                .collect::<Vec<_>>(),
        ),
        expected: (
            known(&[TriggerEvent::WorkflowCall, TriggerEvent::WorkflowDispatch]),
            vec![true, true],
        )
    );
}
