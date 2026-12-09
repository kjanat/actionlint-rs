use actionlint_glob_matching::FilterPatternProblemKind;
use actionlint_workflow_lowering::{
    ExpectedShape, ExpressionUsage, FoundShape, GithubAcceptance, LoweringProblemKind, ValueDomain,
    recognised_keys,
};
use actionlint_workflow_model::{
    ActivityType, MappingPosition, ParsedFilterPattern, ScalarValue, Templated, Trigger,
    TriggerConfiguration, TriggerEvent, TriggerEventName, TriggerFilterKind, TriggerForm, Triggers,
    WorkflowCallInputType, WorkflowDispatchInput, WorkflowDispatchInputDefinition,
    WorkflowDispatchInputProperties, WorkflowDispatchInputType, WorkflowDispatchInputs,
};
use indoc::{formatdoc, indoc};

use crate::common::{
    Fixture, literal, problem_texts, single_expression, workflow_without_problems,
};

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

fn webhook(trigger: &Trigger) -> &actionlint_workflow_model::WebhookTriggerConfiguration {
    let TriggerConfiguration::Webhook(configuration) = &trigger.configuration else {
        panic!("{trigger:?}")
    };
    configuration
}

#[test]
fn triggers_are_read_from_a_string_a_sequence_and_a_mapping() {
    let single = triggers_of("on: push");
    assert_eq!(single.form, TriggerForm::SingleEvent);
    assert_eq!(events(&single), known(&[TriggerEvent::Push]));
    let sequence = triggers_of("on: [push, pull_request_target, workflow_dispatch]");
    assert_eq!(sequence.form, TriggerForm::EventSequence);
    assert_eq!(
        events(&sequence),
        known(&[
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
    assert_eq!(mapping.form, TriggerForm::EventMapping);
    assert_eq!(
        events(&mapping),
        known(&[
            TriggerEvent::Fork,
            TriggerEvent::Issues,
            TriggerEvent::Watch
        ])
    );
    assert_eq!(
        mapping.triggers[0].configuration,
        TriggerConfiguration::Unconfigured
    );
    assert_eq!(
        mapping.triggers[1].configuration,
        TriggerConfiguration::Unconfigured
    );
    assert_eq!(
        webhook(&mapping.triggers[2])
            .activity_types
            .as_ref()
            .unwrap()
            .types[0]
            .activity_type,
        Some(ActivityType::Started)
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
        assert_eq!(events(triggers), expected_events, "{text}");
        assert_eq!(
            problem_texts(&fixture, &lowered),
            expected_problems,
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
    assert_eq!(webhook(&triggers.triggers[0]).filters.len(), 1);
    let fixture = Fixture::new(indoc! {r#"
        on:
          Pull_Request:
            types: [opened]
        jobs: {}
    "#});
    let lowered = fixture.workflow();
    assert_eq!(problem_texts(&fixture, &lowered), []);
    let triggers = lowered.value.as_ref().unwrap().triggers.as_ref().unwrap();
    assert_eq!(
        events(triggers),
        [TriggerEventName::Known(TriggerEvent::PullRequest)]
    );
    assert_eq!(
        fixture.slice(triggers.triggers[0].event.span),
        "Pull_Request"
    );
    assert_eq!(
        webhook(&triggers.triggers[0])
            .activity_types
            .as_ref()
            .unwrap()
            .types
            .len(),
        1
    );
    let fixture = Fixture::new(indoc! {r#"
        on:
          push:
            typo: x
        jobs: {}
    "#});
    let lowered = fixture.workflow();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [(
            "typo",
            LoweringProblemKind::UnknownKey {
                key: "typo".to_owned(),
                position: MappingPosition::EventConfiguration,
                valid_keys: recognised_keys(MappingPosition::EventConfiguration),
                acceptance: GithubAcceptance::Ignored,
            }
        )]
    );
    let fixture = Fixture::new(indoc! {r#"
        on: [push, {a: b}]
        jobs: {}
    "#});
    let lowered = fixture.workflow();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [(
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
    assert_eq!(
        kinds,
        [
            TriggerFilterKind::Branches,
            TriggerFilterKind::BranchesIgnore,
            TriggerFilterKind::Tags,
            TriggerFilterKind::TagsIgnore,
            TriggerFilterKind::Paths,
            TriggerFilterKind::PathsIgnore,
        ]
    );
    assert_eq!(
        configuration.filters[0].patterns[1].text.value,
        "release/**"
    );
    assert!(
        configuration
            .filters
            .iter()
            .flat_map(|filter| &filter.patterns)
            .all(|pattern| matches!(pattern.pattern, ParsedFilterPattern::Parsed(_)))
    );
    assert_eq!(configuration.activity_types, None);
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
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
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
    assert_eq!(
        configuration.activity_types.as_ref().unwrap().types[0].activity_type,
        Some(ActivityType::Opened)
    );
    let merged = &configuration.activity_types.as_ref().unwrap().types[1];
    assert_eq!(merged.activity_type, None);
    assert_eq!(fixture.slice(merged.text.span), "merged");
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
    assert_eq!(
        problem_texts_of(0, 0),
        [(
            "a",
            FilterPatternProblemKind::ReversedRange {
                first: 'z',
                last: 'a'
            }
        )]
    );
    assert_eq!(
        problem_texts_of(0, 1),
        [(
            "'${{ ''x[]'' }}'",
            FilterPatternProblemKind::EmptyCharacterClass
        )]
    );
    assert_eq!(
        problem_texts_of(1, 0),
        [(
            "\\x41..\\t",
            FilterPatternProblemKind::LeadingOrTrailingSpace
        )]
    );
    assert_eq!(
        fixture.slice(configuration.filters[0].kind.span),
        "branches"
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
    assert_eq!(
        image_version.filters[0].kind.value,
        TriggerFilterKind::Names
    );
    assert_eq!(
        image_version.filters[1].patterns[0].pattern,
        ParsedFilterPattern::NotParsed
    );
    let workflow_run = webhook(&triggers.triggers[1]);
    assert_eq!(
        workflow_run.filters[0].kind.value,
        TriggerFilterKind::Workflows
    );
    assert!(matches!(
        workflow_run.filters[0].patterns[0].pattern,
        ParsedFilterPattern::Parsed(_)
    ));
    assert_eq!(
        workflow_run.activity_types.as_ref().unwrap().types[0].activity_type,
        Some(ActivityType::Completed)
    );
}

#[test]
fn every_event_keeps_the_configuration_it_was_given() {
    let triggers = triggers_of(indoc! {r#"
        on:
          create: {types: [x], tags: ['v*']}
          delete:"#});
    assert_eq!(
        events(&triggers),
        known(&[TriggerEvent::Create, TriggerEvent::Delete])
    );
    let create = webhook(&triggers.triggers[0]);
    assert_eq!(
        create.activity_types.as_ref().unwrap().types[0].text.value,
        "x"
    );
    assert_eq!(create.filters[0].kind.value, TriggerFilterKind::Tags);
    assert_eq!(
        triggers.triggers[1].configuration,
        TriggerConfiguration::Unconfigured
    );
    assert_eq!(
        actionlint_workflow_lowering::configuration_keys_of(TriggerEvent::Create),
        [] as [&str; 0]
    );
    assert_eq!(
        actionlint_workflow_lowering::configuration_keys_of(TriggerEvent::Push),
        [
            "branches",
            "branches-ignore",
            "tags",
            "tags-ignore",
            "paths",
            "paths-ignore"
        ]
    );
    assert_eq!(
        actionlint_workflow_lowering::activity_types_of(TriggerEvent::Watch),
        ["started"]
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
    let TriggerConfiguration::Schedule(entries) = &triggers.triggers[0].configuration else {
        panic!()
    };
    assert_eq!(entries[0].cron.as_ref().unwrap().value, "0 0 * * *");
    assert_eq!(
        entries[0].timezone.as_ref().unwrap().value,
        "Europe/Amsterdam"
    );
    assert_eq!(entries[1].timezone, None);
    let fixture = Fixture::new(indoc! {r#"
        on:
          schedule:
            cron: x
          push:
        jobs: {}
    "#});
    let lowered = fixture.workflow();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [(
            "cron: x",
            LoweringProblemKind::WrongValueShape {
                expected: &[ExpectedShape::Sequence],
                found: FoundShape::Mapping,
            }
        )]
    );
    assert_eq!(
        lowered.value.unwrap().triggers.unwrap().triggers[0].configuration,
        TriggerConfiguration::Unreadable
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
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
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
    assert_eq!(
        configurations,
        [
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
    assert_eq!(inputs[0].name.value, "name");
    assert_eq!(
        inputs[0].input_type.as_ref().unwrap().value,
        WorkflowCallInputType::String
    );
    assert!(inputs[0].required.as_ref().unwrap().value);
    assert_eq!(
        single_expression(inputs[0].default.as_ref().unwrap()).text,
        " github.actor "
    );
    assert_eq!(
        literal(inputs[1].default.as_ref().unwrap()),
        &ScalarValue::Number(3.0)
    );
    assert_eq!(
        inputs[1].input_type.as_ref().unwrap().value,
        WorkflowCallInputType::Number
    );
    assert_eq!(
        inputs[2].input_type.as_ref().unwrap().value,
        WorkflowCallInputType::Boolean
    );
    assert_eq!(
        literal(inputs[2].default.as_ref().unwrap()),
        &ScalarValue::String(String::new())
    );
    let secrets = &call.secrets.as_ref().unwrap().declarations;
    assert_eq!(secrets[0].name.value, "token");
    assert_eq!(secrets[0].description, None);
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
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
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
    dispatch: &actionlint_workflow_model::WorkflowDispatchConfiguration,
) -> &actionlint_workflow_model::DeclarationSection<WorkflowDispatchInput> {
    let Some(WorkflowDispatchInputs::Declared(inputs)) = &dispatch.inputs else {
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

fn dispatch_of(triggers: &Triggers) -> &actionlint_workflow_model::WorkflowDispatchConfiguration {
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
    let Some(WorkflowDispatchInputs::Null { span }) = dispatch_of(&triggers).inputs else {
        panic!("{triggers:?}")
    };
    assert_eq!(fixture.slice(span), "");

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
    assert_eq!(names, ["implicit", "explicit", "typed"]);
    assert_eq!(inputs[0].definition, WorkflowDispatchInputDefinition::Null);
    assert_eq!(inputs[1].definition, WorkflowDispatchInputDefinition::Null);
    assert_eq!(
        dispatch_input_properties(&inputs[2])
            .input_type
            .as_ref()
            .unwrap()
            .value,
        WorkflowDispatchInputType::Boolean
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
    assert_eq!(
        acceptances,
        [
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
    assert_eq!(
        level.input_type.as_ref().unwrap().value,
        WorkflowDispatchInputType::Choice
    );
    assert_eq!(level.options.as_ref().unwrap().value.len(), 3);
    assert_eq!(
        level.default.as_ref().unwrap().value,
        ScalarValue::String("info".to_owned())
    );
    assert_eq!(
        dispatch_input_properties(&inputs[1])
            .input_type
            .as_ref()
            .unwrap()
            .value,
        WorkflowDispatchInputType::Environment
    );
    let TriggerConfiguration::RepositoryDispatch(repository_dispatch) =
        &triggers.triggers[1].configuration
    else {
        panic!()
    };
    assert_eq!(
        repository_dispatch.types.as_ref().unwrap().value[0].value,
        "deploy"
    );
    assert_eq!(
        triggers.triggers[2].configuration,
        TriggerConfiguration::Unconfigured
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
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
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
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [(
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
    assert_eq!(inputs, [("empty_input", true)]);
}
