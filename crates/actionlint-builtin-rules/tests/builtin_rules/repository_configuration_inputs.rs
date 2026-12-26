use actionlint_builtin_rules::BuiltinRuleInputs;
use actionlint_builtin_rules::JobTimeoutLimits;
use actionlint_builtin_rules::MacOsJobsPerMatrixLimit;
use actionlint_builtin_rules::PermissionRequirement;
use actionlint_builtin_rules::RepositoryNames;
use actionlint_builtin_rules::RepositoryRunnerLabels;
use actionlint_builtin_rules::TimeoutMinutes;
use actionlint_builtin_rules::builtin_rule_set_with_inputs;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::IncompletenessNote;
use actionlint_diagnostic::Severity;
use actionlint_glob_matching::parse_runner_label_pattern;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ReferenceUnavailability;
use actionlint_project_model::UnavailableReference;
use actionlint_project_model::UsesSiteId;
use actionlint_rule_analysis::analysis_report::AnalysisReport;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::formatdoc;
use indoc::indoc;

use crate::common::ProjectFixture;
use crate::common::applied_fix;
use crate::common::applied_fixes_of_rule_set;

#[derive(Debug, Clone, PartialEq, Eq)]
struct FindingOfAnyRule {
    rule: String,
    code: String,
    text: String,
    statement: String,
    help: Option<String>,
}

fn analysis_with_inputs(project: &Project, inputs: BuiltinRuleInputs) -> AnalysisReport {
    let report = analyze(project, &builtin_rule_set_with_inputs(inputs).unwrap());
    similar_asserts::assert_eq!(actual: report.rule_defects, expected: []);
    report
}

fn findings_with_inputs(project: &Project, inputs: BuiltinRuleInputs) -> Vec<FindingOfAnyRule> {
    analysis_with_inputs(project, inputs)
        .diagnostics
        .iter()
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            FindingOfAnyRule {
                rule: diagnostic.rule().to_string(),
                code: diagnostic.code().to_string(),
                text: source.slice(diagnostic.origin().span).unwrap().to_owned(),
                statement: diagnostic.message().to_owned(),
                help: diagnostic.help().map(str::to_owned),
            }
        })
        .collect()
}

fn workflow_findings_of_rule(
    workflow: &str,
    inputs: BuiltinRuleInputs,
    rule: &str,
) -> Vec<FindingOfAnyRule> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", workflow);
    findings_with_inputs(&fixture.build(), inputs)
        .into_iter()
        .filter(|finding| finding.rule == rule)
        .collect()
}

fn codes_and_texts(findings: &[FindingOfAnyRule]) -> Vec<(&str, &str)> {
    findings
        .iter()
        .map(|finding| (finding.code.as_str(), finding.text.as_str()))
        .collect()
}

fn wordings(findings: &[FindingOfAnyRule]) -> Vec<(&str, Option<&str>)> {
    findings
        .iter()
        .map(|finding| (finding.statement.as_str(), finding.help.as_deref()))
        .collect()
}

fn runners_declared_as(patterns: &[&str]) -> BuiltinRuleInputs {
    BuiltinRuleInputs {
        repository_runner_labels: RepositoryRunnerLabels::Declared(
            patterns
                .iter()
                .map(|pattern| parse_runner_label_pattern(pattern).unwrap())
                .collect(),
        ),
        ..BuiltinRuleInputs::default()
    }
}

fn names_declared_as(names: &[&str]) -> RepositoryNames {
    RepositoryNames::Declared(names.iter().map(|name| (*name).to_owned()).collect())
}

fn variables_and_secrets_declared_as(variables: &[&str], secrets: &[&str]) -> BuiltinRuleInputs {
    BuiltinRuleInputs {
        repository_variables: names_declared_as(variables),
        repository_secrets: names_declared_as(secrets),
        ..BuiltinRuleInputs::default()
    }
}

fn timeouts_limited_to(minimum: Option<f64>, maximum: Option<f64>) -> BuiltinRuleInputs {
    BuiltinRuleInputs {
        job_timeout_limits: JobTimeoutLimits::new(
            minimum.map(|minutes| TimeoutMinutes::new(minutes).unwrap()),
            maximum.map(|minutes| TimeoutMinutes::new(minutes).unwrap()),
        )
        .unwrap(),
        ..BuiltinRuleInputs::default()
    }
}

/// Ported from `TestUnavailableRunnerLabelsDoNotBecomeAnEmptyAllowlist` in the Go implementation.
///
/// - [`repository_facts_test.go`, line 139][go-test]
///
/// [go-test]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/repository_facts_test.go#L139
#[test]
fn repository_runners_declare_the_labels_beyond_the_hosted_ones() {
    let unknown_label = |label: &'static str| vec![("unknown-runner-label", label)];
    let cases = [
        (BuiltinRuleInputs::default(), "private-pool", vec![]),
        (
            runners_declared_as(&[]),
            "private-pool",
            unknown_label("private-pool"),
        ),
        (
            runners_declared_as(&["private-pool"]),
            "private-pool",
            vec![],
        ),
        (
            runners_declared_as(&[]),
            "[self-hosted, Linux, ARM64, ubuntu-latest]",
            vec![],
        ),
        (
            runners_declared_as(&["gpu-*"]),
            "[self-hosted, gpu-a100]",
            vec![],
        ),
        (
            runners_declared_as(&["gpu-*"]),
            "[self-hosted, cpu-a100]",
            unknown_label("cpu-a100"),
        ),
        (runners_declared_as(&[]), "${{ vars.RUNNER }}", vec![]),
        (
            runners_declared_as(&[]),
            "{group: runners, labels: [private-pool]}",
            unknown_label("private-pool"),
        ),
    ];
    for (inputs, runs_on, expected) in cases {
        let findings = workflow_findings_of_rule(
            &formatdoc! {r#"
                on: push
                permissions: {{}}
                jobs:
                  build:
                    runs-on: {runs_on}
                    steps:
                      - run: echo
            "#},
            inputs.clone(),
            "runner-label",
        );
        similar_asserts::assert_eq!(
            actual: codes_and_texts(&findings),
            expected: expected,
            "{inputs:?} {runs_on}"
        );
    }
    let findings = workflow_findings_of_rule(
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: private-pool
                steps:
                  - run: echo
        "#},
        runners_declared_as(&[]),
        "runner-label",
    );
    similar_asserts::assert_eq!(
        actual: wordings(&findings),
        expected: [(
            "GitHub has no runner with the label \"private-pool\", and it isn't in repository.runners",
            Some("add the label of a self-hosted runner to repository.runners")
        )]
    );
}

#[test]
fn the_go_fixtures_for_repository_variables_and_secrets_report_each_unlisted_name() {
    let cases = [
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/expression-reference/unknown-config-variable-empty-list.yml"
            ),
            BuiltinRuleInputs {
                repository_variables: names_declared_as(&[]),
                ..BuiltinRuleInputs::default()
            },
            ("unknown-configuration-variable", "FOO"),
        ),
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/expression-reference/unknown-config-variable-undefined.yml"
            ),
            BuiltinRuleInputs {
                repository_variables: names_declared_as(&["FOO"]),
                ..BuiltinRuleInputs::default()
            },
            ("unknown-configuration-variable", "BAR"),
        ),
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/expression-reference/unknown-secret-empty-list.yml"
            ),
            BuiltinRuleInputs {
                repository_secrets: names_declared_as(&[]),
                ..BuiltinRuleInputs::default()
            },
            ("unknown-secret", "FOO"),
        ),
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/expression-reference/unknown-secret-undefined.yml"
            ),
            BuiltinRuleInputs {
                repository_secrets: names_declared_as(&["FOO"]),
                ..BuiltinRuleInputs::default()
            },
            ("unknown-secret", "BAR"),
        ),
    ];
    for (workflow, inputs, expected) in cases {
        let findings = workflow_findings_of_rule(workflow, inputs, "expression-reference");
        similar_asserts::assert_eq!(
            actual: codes_and_texts(&findings),
            expected: [expected],
            "{workflow}"
        );
    }
}

const VARIABLE_AND_SECRET_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo
            env:
              A: ${{ vars.BAR }}
              B: ${{ secrets.BAR }}
"#};

#[test]
fn unlisted_variables_and_secrets_name_the_list_in_the_statement() {
    let findings = workflow_findings_of_rule(
        VARIABLE_AND_SECRET_WORKFLOW,
        variables_and_secrets_declared_as(&[], &[]),
        "expression-reference",
    );
    similar_asserts::assert_eq!(
        actual: wordings(&findings),
        expected: [
            (
                "configuration variable \"BAR\" is not in repository.variables, which lists no variable",
                Some("add BAR to repository.variables in the configuration file"),
            ),
            (
                "secret \"BAR\" is not in repository.secrets, which lists no secret",
                Some("add BAR to repository.secrets in the configuration file"),
            ),
        ]
    );
    let findings = workflow_findings_of_rule(
        VARIABLE_AND_SECRET_WORKFLOW,
        variables_and_secrets_declared_as(&["FOO", "BAZ"], &["FOO", "BAZ"]),
        "expression-reference",
    );
    similar_asserts::assert_eq!(
        actual: wordings(&findings),
        expected: [
            (
                "configuration variable \"BAR\" is not in repository.variables, which lists \"BAZ\", \"FOO\"",
                Some("fix the name, or add BAR to repository.variables in the configuration file"),
            ),
            (
                "secret \"BAR\" is not in repository.secrets, which lists \"BAZ\", \"FOO\"",
                Some("fix the name, or add BAR to repository.secrets in the configuration file"),
            ),
        ]
    );
}

#[test]
fn listed_builtin_declared_and_environment_names_are_not_reported() {
    let reported = |workflow: &str, inputs: BuiltinRuleInputs| -> Vec<(String, String)> {
        workflow_findings_of_rule(workflow, inputs, "expression-reference")
            .into_iter()
            .map(|finding| (finding.code, finding.text))
            .collect()
    };
    let unknown = |code: &str, text: &str| (code.to_owned(), text.to_owned());
    let empty_lists = || variables_and_secrets_declared_as(&[], &[]);
    similar_asserts::assert_eq!(
        actual: reported(VARIABLE_AND_SECRET_WORKFLOW, BuiltinRuleInputs::default()),
        expected: []
    );
    similar_asserts::assert_eq!(
        actual: reported(
            VARIABLE_AND_SECRET_WORKFLOW,
            variables_and_secrets_declared_as(&["bar"], &["bar"]),
        ),
        expected: []
    );
    similar_asserts::assert_eq!(
        actual: reported(
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
                        env:
                          A: ${{ vars['BAR'] }}
                          B: ${{ secrets['BAR'] }}
            "#},
            empty_lists(),
        ),
        expected: [
            unknown("unknown-configuration-variable", "'BAR'"),
            unknown("unknown-secret", "'BAR'"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: reported(
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
                        env:
                          A: ${{ vars[env.NAME] }}
                          B: ${{ vars.BAR + }}
            "#},
            empty_lists(),
        ),
        expected: []
    );
    similar_asserts::assert_eq!(
        actual: reported(
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  call:
                    uses: ./.github/workflows/callee.yml
                    secrets:
                      TOKEN: ${{ secrets.BAR }}
            "#},
            empty_lists(),
        ),
        expected: [unknown("unknown-secret", "BAR")]
    );
    similar_asserts::assert_eq!(
        actual: reported(
            indoc! {r#"
                on:
                  workflow_call:
                    secrets:
                      DEPLOY_KEY:
                        required: true
                permissions: {}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
                        env:
                          A: ${{ secrets.GITHUB_TOKEN }}
                          B: ${{ secrets.deploy_key }}
            "#},
            empty_lists(),
        ),
        expected: []
    );
    similar_asserts::assert_eq!(
        actual: reported(
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  deploy:
                    runs-on: ubuntu-latest
                    environment: production
                    steps:
                      - run: echo
                        env:
                          A: ${{ vars.BAR }}
                          B: ${{ secrets.BAR }}
            "#},
            empty_lists(),
        ),
        expected: []
    );
}

/// Ported from the `config_secrets` project of the Go fixture tests, which reports no
/// `secret-interpolation` for an unlisted secret.
///
/// - [`config_secrets.out`, lines 9 to 13][go-fixture]
///
/// [go-fixture]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/integration/workflow/testdata/projects/config_secrets.out#L9-L13
#[test]
fn an_unlisted_secret_in_a_script_is_reported_only_as_an_unknown_secret() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo '${{ secrets.LISTED }}'
                  - run: echo '${{ secrets.UNLISTED }}'
        "#},
    );
    let findings = findings_with_inputs(
        &fixture.build(),
        variables_and_secrets_declared_as(&[], &["LISTED"]),
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .filter(|finding| matches!(finding.rule.as_str(), "expression-reference" | "script-injection"))
            .map(|finding| (finding.code.as_str(), finding.text.as_str()))
            .collect::<Vec<_>>(),
        expected: [
            ("secret-interpolation", "secrets.LISTED"),
            ("unknown-secret", "UNLISTED"),
        ]
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum NoteOfTheAnalysis {
    Reason {
        reason: String,
        texts: Vec<String>,
    },
    Unevaluated {
        rules: Vec<String>,
        explanation: String,
        document: String,
        texts: Vec<String>,
    },
}

fn notes_with_inputs(project: &Project, inputs: BuiltinRuleInputs) -> Vec<NoteOfTheAnalysis> {
    let texts_at = |locations: &[actionlint_diagnostic::Location]| -> Vec<String> {
        locations
            .iter()
            .map(|location| {
                project
                    .source(location.source)
                    .unwrap()
                    .slice(location.span)
                    .unwrap()
                    .to_owned()
            })
            .collect()
    };
    analysis_with_inputs(project, inputs)
        .completeness
        .notes()
        .into_iter()
        .map(|note| match note {
            IncompletenessNote::Reason { reason, locations } => NoteOfTheAnalysis::Reason {
                reason: reason.to_owned(),
                texts: texts_at(locations),
            },
            IncompletenessNote::Unevaluated {
                rules,
                reason,
                locations,
            } => NoteOfTheAnalysis::Unevaluated {
                rules: rules.iter().map(ToString::to_string).collect(),
                explanation: reason.explanation.to_owned(),
                document: reason.document.to_owned(),
                texts: texts_at(locations),
            },
        })
        .collect()
}

#[test]
fn unlisted_names_in_a_deployment_environment_job_leave_a_note() {
    let notes = |inputs: BuiltinRuleInputs| {
        let mut fixture = ProjectFixture::new();
        fixture.workflow(
            "workflow.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  deploy:
                    runs-on: ubuntu-latest
                    environment: production
                    steps:
                      - run: echo
                        env:
                          A: ${{ vars.BAR }}
            "#},
        );
        notes_with_inputs(&fixture.build(), inputs)
    };
    similar_asserts::assert_eq!(
        actual: notes(BuiltinRuleInputs {
            repository_variables: names_declared_as(&[]),
            ..BuiltinRuleInputs::default()
        }),
        expected: [NoteOfTheAnalysis::Unevaluated {
            rules: vec!["expression-reference".to_owned()],
            explanation: "cannot check the vars and secrets names of a job with a deployment environment, whose own variables and secrets the configuration does not list".to_owned(),
            document: "workflow.yml".to_owned(),
            texts: vec!["${{ vars.BAR }}".to_owned()],
        }]
    );
    similar_asserts::assert_eq!(
        actual: notes(BuiltinRuleInputs {
            repository_variables: names_declared_as(&["BAR"]),
            ..BuiltinRuleInputs::default()
        }),
        expected: []
    );
}

#[test]
fn a_composite_action_reports_only_that_its_variables_are_unavailable() {
    let mut fixture = ProjectFixture::new();
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: echo
                  shell: bash
                  env:
                    A: ${{ vars.BAR }}
        "#},
    );
    let findings = findings_with_inputs(
        &fixture.build(),
        BuiltinRuleInputs {
            repository_variables: names_declared_as(&["FOO"]),
            ..BuiltinRuleInputs::default()
        },
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (
                finding.rule.as_str(),
                finding.code.as_str(),
                finding.text.as_str()
            ))
            .collect::<Vec<_>>(),
        expected: [("context-availability", "unavailable-context", "vars")]
    );
}

#[test]
fn the_go_fixtures_for_job_timeout_bounds_report_the_timeout_outside_them() {
    let cases = [
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/job-timeout/timeout-above-maximum.yml"
            ),
            timeouts_limited_to(None, Some(60.0)),
            ("timeout-above-configured-maximum", "120"),
        ),
        (
            include_str!(
                "../../../../tests/fixtures/go-codes/job-timeout/timeout-below-minimum.yml"
            ),
            timeouts_limited_to(Some(5.0), None),
            ("timeout-below-configured-minimum", "1"),
        ),
    ];
    for (workflow, inputs, expected) in cases {
        let findings = workflow_findings_of_rule(workflow, inputs, "job-timeout");
        similar_asserts::assert_eq!(
            actual: codes_and_texts(&findings),
            expected: [expected],
            "{workflow}"
        );
    }
}

#[test]
fn job_timeout_bounds_report_literal_timeouts_outside_them() {
    let findings = workflow_findings_of_rule(
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              short:
                runs-on: ubuntu-latest
                timeout-minutes: 1
                steps:
                  - run: echo
              long:
                runs-on: ubuntu-latest
                timeout-minutes: 120
                steps:
                  - run: echo
              inside:
                runs-on: ubuntu-latest
                timeout-minutes: 30
                steps:
                  - run: echo
              computed:
                runs-on: ubuntu-latest
                timeout-minutes: ${{ fromJSON(vars.TIMEOUT) }}
                steps:
                  - run: echo
        "#},
        timeouts_limited_to(Some(5.0), Some(60.0)),
        "job-timeout",
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (
                finding.code.as_str(),
                finding.text.as_str(),
                finding.statement.as_str(),
                finding.help.as_deref()
            ))
            .collect::<Vec<_>>(),
        expected: [
            (
                "timeout-below-configured-minimum",
                "1",
                "job \"short\" has timeout-minutes 1, your minimum is 5",
                None,
            ),
            (
                "timeout-above-configured-maximum",
                "120",
                "job \"long\" has timeout-minutes 120, your maximum is 60",
                None,
            ),
        ]
    );
}

fn workflow_with_timeout(minutes: &str) -> String {
    formatdoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            timeout-minutes: {minutes}
            steps:
              - run: echo
    "#}
}

#[test]
fn a_timeout_outside_the_configured_bounds_is_set_to_the_nearer_bound_after_review() {
    let applied = |minutes: &str| {
        applied_fixes_of_rule_set(
            "workflow.yml",
            &workflow_with_timeout(minutes),
            |text| {
                let mut fixture = ProjectFixture::new();
                fixture.workflow("workflow.yml", text);
                fixture.build()
            },
            &builtin_rule_set_with_inputs(timeouts_limited_to(Some(5.0), Some(60.5))).unwrap(),
            "job-timeout",
        )
    };
    similar_asserts::assert_eq!(
        actual: applied("1"),
        expected: [applied_fix(
            r#"Replace "1" with "5""#,
            FixApplicability::NeedsReview,
            &workflow_with_timeout("5"),
            &[]
        )]
    );
    similar_asserts::assert_eq!(
        actual: applied("120"),
        expected: [applied_fix(
            r#"Replace "120" with "60.5""#,
            FixApplicability::NeedsReview,
            &workflow_with_timeout("60.5"),
            &[]
        )]
    );
}

/// The mapping form follows the local action source mappings of the Go implementation.
///
/// - [`config.md`, lines 559 to 566][local-actions]
///
/// [local-actions]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L559-L566
#[test]
fn a_missing_local_action_with_a_mapped_source_directory_names_the_mapping() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "workflow.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v6
                      - uses: ./unmapped-missing
                      - uses: ./mapped-missing
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    builder.record_local_action_source("mapped-missing", "nowhere");
    let missing: Vec<(UsesSiteId, String)> = builder
        .uses_sites()
        .into_iter()
        .map(|site| (site.id, site.specification.text.value.clone()))
        .filter(|(_, uses)| uses.starts_with("./"))
        .collect();
    for (site, reference) in missing {
        builder
            .record_unavailable_reference(UnavailableReference {
                site,
                reference,
                reason: ReferenceUnavailability::NothingFoundAtReference,
            })
            .unwrap();
    }
    let findings: Vec<FindingOfAnyRule> =
        findings_with_inputs(&builder.build(), BuiltinRuleInputs::default())
            .into_iter()
            .filter(|finding| finding.rule == "missing-local-action")
            .collect();
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (
                finding.code.as_str(),
                finding.text.as_str(),
                finding.statement.as_str(),
                finding.help.as_deref()
            ))
            .collect::<Vec<_>>(),
        expected: [
            (
                "local-action-not-found",
                "./unmapped-missing",
                "\"./unmapped-missing\" has no action.yml or Dockerfile in directory \"unmapped-missing\"",
                None,
            ),
            (
                "local-action-not-found",
                "./mapped-missing",
                "local-actions maps \"./mapped-missing\" to \"nowhere\", which has no action.yml or Dockerfile",
                None,
            ),
        ]
    );
}

#[test]
fn the_macos_job_limit_of_a_matrix_comes_from_the_configuration() {
    let workflow = include_str!(
        "../../../../tests/fixtures/go-codes/excessive-macos-runner-usage/matrix-above-macos-job-limit.yml"
    );
    let reported_at_limit = |jobs: usize| {
        let findings = workflow_findings_of_rule(
            workflow,
            BuiltinRuleInputs {
                mac_os_jobs_per_matrix_limit: MacOsJobsPerMatrixLimit::new(jobs).unwrap(),
                ..BuiltinRuleInputs::default()
            },
            "excessive-macos-runner-usage",
        );
        codes_and_texts(&findings)
            .into_iter()
            .map(|(code, text)| (code.to_owned(), text.to_owned()))
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: reported_at_limit(5),
        expected: [(
            "matrix-above-macos-job-limit".to_owned(),
            "matrix".to_owned()
        )]
    );
    similar_asserts::assert_eq!(actual: reported_at_limit(6), expected: []);
    similar_asserts::assert_eq!(actual: MacOsJobsPerMatrixLimit::new(0), expected: None);
}

fn permissions_required_at(requirement: PermissionRequirement) -> BuiltinRuleInputs {
    BuiltinRuleInputs {
        permission_requirement: requirement,
        ..BuiltinRuleInputs::default()
    }
}

/// Ported from `MissingPermissions` of the Go implementation and its `require-at` locations.
///
/// - [`missing-permissions.go`, lines 40 to 76][go-rule]
///
/// [go-rule]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/checking/rules/security/missing-permissions.go#L40-L76
#[test]
fn missing_permissions_reports_each_location_that_require_at_lists() {
    let workflow_without_permissions = include_str!(
        "../../../../tests/fixtures/go-codes/missing-permissions/workflow-without-permissions.yml"
    );
    let with_workflow_permissions = indoc! {r#"
        on: workflow_call
        permissions: {}
        jobs:
          covered:
            permissions: {}
            runs-on: ubuntu-latest
            steps:
              - run: echo
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#};
    let cases = [
        (
            workflow_without_permissions,
            PermissionRequirement::Workflow,
            vec![(
                "workflow-without-permissions",
                workflow_without_permissions.trim_end(),
            )],
        ),
        (
            with_workflow_permissions,
            PermissionRequirement::Workflow,
            vec![],
        ),
        (
            with_workflow_permissions,
            PermissionRequirement::EveryJob,
            vec![("job-without-permissions", "build")],
        ),
        (
            with_workflow_permissions,
            PermissionRequirement::WorkflowOrEveryJob,
            vec![],
        ),
        (
            workflow_without_permissions,
            PermissionRequirement::EveryJob,
            vec![],
        ),
        (
            workflow_without_permissions,
            PermissionRequirement::WorkflowAndEveryJob,
            vec![(
                "workflow-without-permissions",
                workflow_without_permissions.trim_end(),
            )],
        ),
    ];
    for (workflow, requirement, expected) in cases {
        let findings = workflow_findings_of_rule(
            workflow,
            permissions_required_at(requirement),
            "missing-permissions",
        );
        similar_asserts::assert_eq!(
            actual: codes_and_texts(&findings),
            expected: expected,
            "{requirement:?} {workflow}"
        );
    }
}

#[test]
fn a_job_without_the_permissions_that_the_configuration_requires_is_an_error() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    let rules =
        builtin_rule_set_with_inputs(permissions_required_at(PermissionRequirement::EveryJob))
            .unwrap();
    similar_asserts::assert_eq!(
        actual: analyze(&fixture.build(), &rules)
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.rule().as_str() == "missing-permissions")
            .map(|diagnostic| (diagnostic.code().to_string(), diagnostic.severity()))
            .collect::<Vec<_>>(),
        expected: [("job-without-permissions".to_owned(), Severity::Error)]
    );
}

#[test]
fn missing_permissions_names_the_location_the_configuration_requires() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#};
    let findings = workflow_findings_of_rule(
        workflow,
        permissions_required_at(PermissionRequirement::WorkflowAndEveryJob),
        "missing-permissions",
    );
    similar_asserts::assert_eq!(
        actual: wordings(&findings),
        expected: [
            (
                "the workflow has no top-level permissions, your configuration asks for them",
                Some("add permissions at the top level of the workflow, or use permissions: {} to grant none"),
            ),
            (
                "job \"build\" has no permissions key, your configuration asks for one",
                Some("add permissions to this job for what its scripts may need"),
            ),
        ]
    );
}
