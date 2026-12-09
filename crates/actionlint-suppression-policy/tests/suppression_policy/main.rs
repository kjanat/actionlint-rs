use indoc::{formatdoc, indoc};
mod remote_call_chains;

use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::{builtin_rule_enablement, builtin_rule_set};
use actionlint_diagnostic::{DiagnosticCode, Location, RuleId, Severity};
use actionlint_project_model::{
    DocumentKind, DocumentRole, Project, ProjectBuilder, ReferenceUnavailability,
    UnavailableReference,
};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_suppression_policy::{
    ConfiguredIgnore, ForbiddenRules, ForbiddenSuppressionReporting, GO_RULE_CORRESPONDENCES,
    IgnoreLocation, IgnoreLocationDefect, PolicyOutcome, RepositoryRootInSourceNames, RuleCheck,
    RuleEnablement, RuleState, SuppressionPermission, SuppressionPolicy, SuppressionSelector,
    SuppressionSource, UnusedConfiguredIgnoreReporting, apply_policy, go_rule_correspondence,
    go_rule_ids_selecting, go_rule_selector,
};

const CLEAN_JOB: &str = concat!(
    "    runs-on: ubuntu-latest\n",
    "    steps:\n",
    "      - run: echo\n",
);

fn workflow_project(text: &str) -> Project {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            formatdoc!(
                r#"
                {}
                permissions: {{}}
            "#,
                text.trim_end_matches('\n')
            ),
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    builder.build()
}

fn manifest_project(text: &str) -> Project {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "action.yml",
            text,
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    builder.build()
}

fn outcome(project: &Project, policy: &SuppressionPolicy) -> PolicyOutcome {
    let rules = builtin_rule_set().unwrap();
    let analysis = analyze(project, &rules);
    let diagnostics = analysis
        .diagnostics
        .into_iter()
        .filter(|diagnostic| diagnostic.rule().as_str() != "job-timeout")
        .collect();
    apply_policy(
        project,
        &rules.declarations(),
        diagnostics,
        &analysis.completeness,
        policy,
    )
    .unwrap()
}

fn reported(project: &Project, outcome: &PolicyOutcome) -> Vec<(String, String, String)> {
    outcome
        .diagnostics
        .iter()
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            (
                diagnostic.rule().to_string(),
                diagnostic.code().to_string(),
                source.slice(diagnostic.origin().span).unwrap().to_owned(),
            )
        })
        .collect()
}

fn triple(rule: &str, code: &str, text: &str) -> (String, String, String) {
    (rule.to_owned(), code.to_owned(), text.to_owned())
}

fn messages(outcome: &PolicyOutcome) -> Vec<(&str, Option<&str>)> {
    outcome
        .diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.message(), diagnostic.help()))
        .collect()
}

#[test]
fn every_directive_form_suppresses_in_a_workflow() {
    let project = workflow_project(&formatdoc!(
        r#"
            on: push
            jobs:
              my.job: # actionlint:ignore job-id
            {CLEAN_JOB}  0job: # actionlint-ignore job-id -- generated name
            {CLEAN_JOB}  # ignore-next-line job-id
              -job:
            {CLEAN_JOB}  __job: # ignore[job-id/reserved-job-id-prefix, step-id]
            {CLEAN_JOB}  .job: # ignore job-id
            {CLEAN_JOB}"#
    ));
    let outcome = outcome(&project, &SuppressionPolicy::default());
    assert_eq!(
        reported(&project, &outcome),
        [triple(
            "unused-suppression",
            "unused-suppression-selector",
            "# ignore[job-id/reserved-job-id-prefix, step-id]"
        )]
    );
    assert_eq!(outcome.suppressed.len(), 5);
    assert!(matches!(
        outcome.suppressed[0].suppression,
        SuppressionSource::InlineDirective { .. }
    ));
    assert_eq!(
        messages(&outcome),
        [(
            "suppression of step-id matches no diagnostic on this line",
            Some("remove it")
        )]
    );
}

#[test]
fn a_directive_on_a_block_scalar_header_covers_its_body() {
    let project = workflow_project(indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: | # ignore[deprecated-commands]
                      echo ok
                      echo "::set-output name=a::b"
                  - run: |
                      echo "::set-output name=a::b"
        "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    assert_eq!(
        reported(&project, &outcome),
        [triple(
            "deprecated-commands",
            "deprecated-workflow-command",
            "set-output"
        )]
    );
    assert_eq!(outcome.suppressed.len(), 1);
}

#[test]
fn directives_suppress_in_an_action_manifest() {
    let project = manifest_project(indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - id: 1st # actionlint:ignore step-id -- kept for callers
                  run: echo
                  shell: bash
                # actionlint:ignore-next-line step-id
                - id: 2nd
                  run: echo
                  shell: bash
                - id: 3rd
                  run: echo
                  shell: bash
        "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    assert_eq!(
        reported(&project, &outcome),
        [triple("step-id", "invalid-step-id", "3rd")]
    );
    assert_eq!(outcome.suppressed.len(), 2);
}

#[test]
fn unused_directives_are_reported_in_a_manifest() {
    let project = manifest_project(indoc! {r#"
            name: n # ignore[action-branding]
            description: d
            runs:
              using: composite
              steps:
                - run: echo
                  shell: bash
        "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    assert_eq!(
        reported(&project, &outcome),
        [triple(
            "unused-suppression",
            "unused-suppression-selector",
            "# ignore[action-branding]"
        )]
    );
}

#[test]
fn invalid_directives_are_reported() {
    let project = workflow_project(&formatdoc!(
        r#"
            on: push # actionlint:ignore step-idd
            jobs:
              a: # actionlint:ignore job-id --
            {CLEAN_JOB}  # actionlint:ignore job-id
              b:
            {CLEAN_JOB}  # ignore-next-line job-id

              c:
            {CLEAN_JOB}  d: # ignore-next-line job-id
            {CLEAN_JOB}  e: # ignore[job-id
            {CLEAN_JOB}  f: # ignore[job-id] because
            {CLEAN_JOB}  g: # actionlint:ignore job-id/no-such-code
            {CLEAN_JOB}  h: # actionlint:suppress job-id
            {CLEAN_JOB}  i: # actionlint:ignore
            {CLEAN_JOB}  j: # ignore unknown files
            {CLEAN_JOB}  k: # ignore
            {CLEAN_JOB}  l: # ignore[job-id[x]]
            {CLEAN_JOB}"#
    ));
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let expected = [
        (
            "suppression names the unknown rule \"step-idd\"",
            Some("write \"step-id\" instead"),
        ),
        (
            "suppression has \" -- \" and no reason after it",
            Some("write the reason or remove \" --\""),
        ),
        (
            "\"actionlint:ignore\" suppresses diagnostics on its own line, and this comment is alone on its line",
            Some("use actionlint:ignore-next-line before the declaration"),
        ),
        (
            "\"ignore-next-line\" is followed by a blank line or a comment, so it suppresses nothing",
            Some("put it directly before the declaration"),
        ),
        (
            "\"ignore-next-line\" suppresses the next line, so it must be alone on the line before the declaration",
            None,
        ),
        (
            "suppression \"ignore[\" has no closing \"]\"",
            Some("write ignore[RULE ...]"),
        ),
        (
            "suppression has \"because\" after \"]\"",
            Some("put a reason after \" -- \""),
        ),
        (
            "rule \"job-id\" has no diagnostic code \"no-such-code\"",
            None,
        ),
        (
            "\"actionlint:suppress\" is not a suppression directive",
            Some("write ignore RULE, ignore[RULE ...] or ignore-next-line RULE"),
        ),
        (
            "suppression names no rule",
            Some("name at least one rule, separated by commas or spaces"),
        ),
        (
            "suppression \"ignore[\" has no closing \"]\"",
            Some("write ignore[RULE ...]"),
        ),
    ];
    assert_eq!(messages(&outcome), expected);
    assert!(
        outcome
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.rule().as_str() == "inline-suppression")
    );
}

fn forbidding(reporting: ForbiddenSuppressionReporting) -> SuppressionPolicy {
    SuppressionPolicy {
        permission: SuppressionPermission::Forbidden {
            rules: ForbiddenRules::ListedRules(vec![RuleId::new("job-id").unwrap()]),
            reporting,
        },
        ..SuppressionPolicy::default()
    }
}

#[test]
fn forbidden_suppressions_follow_the_reporting_mode() {
    let project = workflow_project(&formatdoc!(
        r#"
            on: push
            jobs:
              my.job: # ignore[job-id, step-id]
            {CLEAN_JOB}"#
    ));
    let both = outcome(
        &project,
        &forbidding(ForbiddenSuppressionReporting::ReportSuppressionAndKeepFinding),
    );
    assert_eq!(
        reported(&project, &both),
        [
            triple("job-id", "invalid-job-id", "my.job"),
            triple(
                "forbidden-suppression",
                "forbidden-suppression",
                "# ignore[job-id, step-id]"
            ),
            triple(
                "unused-suppression",
                "unused-suppression-selector",
                "# ignore[job-id, step-id]"
            ),
        ]
    );
    assert_eq!(
        both.diagnostics[1].message(),
        "the suppression policy forbids suppressing job-id"
    );
    assert_eq!(both.diagnostics[1].help(), Some("fix the finding instead"));
    let suppressed = outcome(
        &project,
        &forbidding(ForbiddenSuppressionReporting::ReportSuppressionAndSuppressFinding),
    );
    assert_eq!(suppressed.suppressed.len(), 1);
    assert_eq!(
        suppressed.diagnostics[0].rule().as_str(),
        "forbidden-suppression"
    );
    let quiet = outcome(
        &project,
        &forbidding(ForbiddenSuppressionReporting::KeepFindingWithoutReport),
    );
    assert_eq!(
        reported(&project, &quiet)
            .into_iter()
            .map(|(rule, _, _)| rule)
            .collect::<Vec<_>>(),
        ["job-id", "unused-suppression"]
    );
    let everything = outcome(
        &project,
        &SuppressionPolicy {
            permission: SuppressionPermission::Forbidden {
                rules: ForbiddenRules::EveryRule,
                reporting: ForbiddenSuppressionReporting::ReportSuppressionAndKeepFinding,
            },
            ..SuppressionPolicy::default()
        },
    );
    assert_eq!(
        everything.diagnostics[1].message(),
        "the suppression policy forbids suppressing job-id, step-id"
    );
    assert_eq!(
        everything.diagnostics[1].help(),
        Some("fix the finding instead")
    );
}

fn declared_at() -> Location {
    Location {
        source: actionlint_source_text::SourceId::new(0),
        span: Span::new(ByteOffset::new(0), ByteOffset::new(2)).unwrap(),
    }
}

fn ignore(selector: SuppressionSelector, location: IgnoreLocation) -> ConfiguredIgnore {
    ConfiguredIgnore {
        declared_at: declared_at(),
        selector,
        location,
    }
}

fn whole(rule: &str) -> SuppressionSelector {
    SuppressionSelector::WholeRule {
        rule: RuleId::new(rule).unwrap(),
    }
}

#[test]
fn configured_ignores_select_by_file_job_step_and_uses() {
    let project = workflow_project(indoc! {r#"
            on: push
            jobs:
              my.job:
                runs-on: ubuntu-latest
                steps:
                  - id: 1st
                    name: First step
                    run: echo
                  - id: 2nd
                    uses: actions/checkout@v4
                  - id: 3rd
                    run: echo
        "#});
    let policy = SuppressionPolicy {
        configured_ignores: vec![
            ignore(
                whole("job-id"),
                IgnoreLocation::new(Some(".github/workflows/*.yml"), None, None, None).unwrap(),
            ),
            ignore(
                SuppressionSelector::OneCode {
                    rule: RuleId::new("step-id").unwrap(),
                    code: DiagnosticCode::new("invalid-step-id").unwrap(),
                },
                IgnoreLocation::new(None, Some("my.job"), Some("First step"), None).unwrap(),
            ),
            ignore(
                whole("step-id"),
                IgnoreLocation::new(None, None, None, Some("actions/checkout@v4")).unwrap(),
            ),
            ignore(
                whole("step-id"),
                IgnoreLocation::new(Some("other/**"), None, None, None).unwrap(),
            ),
        ],
        enablement: builtin_rule_enablement().unwrap(),
        ..SuppressionPolicy::default()
    };
    let outcome = outcome(&project, &policy);
    assert_eq!(outcome.suppressed.len(), 3);
    assert!(matches!(
        outcome.suppressed[0].suppression,
        SuppressionSource::ConfiguredIgnore { .. }
    ));
    assert_eq!(
        reported(&project, &outcome),
        [
            triple("unused-suppression", "unused-configured-ignore", "on"),
            triple("step-id", "invalid-step-id", "3rd"),
        ]
    );
    assert_eq!(
        outcome.diagnostics[0].message(),
        "ignore of step-id for file \"other/**\" matches no diagnostic"
    );
    assert_eq!(outcome.diagnostics[0].help(), Some("remove it"));
    assert_eq!(
        IgnoreLocation::new(None, None, None, None),
        Err(IgnoreLocationDefect::NoSelector)
    );
    assert!(matches!(
        IgnoreLocation::new(Some("/absolute"), None, None, None),
        Err(IgnoreLocationDefect::InvalidFilePattern(_))
    ));
}

#[test]
fn disabled_rules_drop_their_diagnostics_and_their_selectors_stay_quiet() {
    let project = workflow_project(&formatdoc!(
        r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v4 # ignore[unpinned-reference]
              my.job:
            {CLEAN_JOB}"#
    ));
    let defaults = SuppressionPolicy {
        enablement: builtin_rule_enablement().unwrap(),
        ..SuppressionPolicy::default()
    };
    assert_eq!(
        reported(&project, &outcome(&project, &defaults)),
        [triple("job-id", "invalid-job-id", "my.job")]
    );
    let disabled_job_id = SuppressionPolicy {
        enablement: RuleEnablement::every_rule_enabled()
            .with_state(RuleId::new("job-id").unwrap(), RuleState::Disabled),
        ..SuppressionPolicy::default()
    };
    let enabled = outcome(&project, &disabled_job_id);
    assert_eq!(reported(&project, &enabled), []);
    assert_eq!(enabled.suppressed.len(), 1);
}

#[test]
fn suppression_of_an_aliased_script_is_evaluated_at_its_anchor() {
    let at_alias = workflow_project(indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: &script echo "::set-output name=a::b"
                  - run: *script # ignore[deprecated-commands]
        "#});
    let outcome_at_alias = outcome(&at_alias, &SuppressionPolicy::default());
    assert_eq!(
        reported(&at_alias, &outcome_at_alias),
        [
            triple(
                "deprecated-commands",
                "deprecated-workflow-command",
                "set-output"
            ),
            triple(
                "unused-suppression",
                "unused-suppression-selector",
                "# ignore[deprecated-commands]"
            ),
        ]
    );
    assert_eq!(outcome_at_alias.diagnostics[0].reported_through().len(), 1);
    let at_anchor = workflow_project(indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: &script echo "::set-output name=a::b" # ignore[deprecated-commands]
                  - run: *script
        "#});
    let outcome_at_anchor = outcome(&at_anchor, &SuppressionPolicy::default());
    assert_eq!(reported(&at_anchor, &outcome_at_anchor), []);
    assert_eq!(outcome_at_anchor.suppressed.len(), 1);
}

#[test]
fn severity_overrides_apply_to_rule_and_policy_diagnostics() {
    let project = workflow_project(&formatdoc!(
        r#"
            on: push
            jobs:
              my.job: # ignore[step-id]
            {CLEAN_JOB}"#
    ));
    let policy = SuppressionPolicy {
        enablement: RuleEnablement::every_rule_enabled()
            .with_state(
                RuleId::new("job-id").unwrap(),
                RuleState::EnabledWithSeverity(Severity::Warning),
            )
            .with_state(
                RuleId::new("unused-suppression").unwrap(),
                RuleState::EnabledWithSeverity(Severity::Error),
            ),
        ..SuppressionPolicy::default()
    };
    let severities: Vec<(String, Severity)> = outcome(&project, &policy)
        .diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.rule().to_string(), diagnostic.severity()))
        .collect();
    assert_eq!(
        severities,
        [
            ("job-id".to_owned(), Severity::Warning),
            ("unused-suppression".to_owned(), Severity::Error),
        ]
    );
    assert!(RuleState::EnabledWithSeverity(Severity::Error).is_enabled());
    assert!(!RuleState::Disabled.is_enabled());
    let silenced = SuppressionPolicy {
        enablement: RuleEnablement::every_rule_enabled().with_state(
            RuleId::new("unused-suppression").unwrap(),
            RuleState::Disabled,
        ),
        ..SuppressionPolicy::default()
    };
    assert_eq!(
        reported(&project, &outcome(&project, &silenced)),
        [triple("job-id", "invalid-job-id", "my.job")]
    );
    assert_eq!(
        policy
            .enablement
            .configured_states()
            .map(|(rule, _)| rule.to_string())
            .collect::<Vec<_>>(),
        ["job-id", "unused-suppression"]
    );
}

#[test]
fn unused_configured_ignores_are_withheld_from_an_incomplete_analysis() {
    let project = workflow_project(&formatdoc!(
        r#"
        on: push
        jobs:
          build:
        {CLEAN_JOB}"#
    ));
    let ignore = ignore(
        whole("job-id"),
        IgnoreLocation::new(None, Some("never"), None, None).unwrap(),
    );
    let reporting = SuppressionPolicy {
        configured_ignores: vec![ignore.clone()],
        ..SuppressionPolicy::default()
    };
    assert_eq!(outcome(&project, &reporting).diagnostics.len(), 1);
    let withholding = SuppressionPolicy {
        configured_ignores: vec![ignore],
        unused_configured_ignores:
            UnusedConfiguredIgnoreReporting::WithholdBecauseTheAnalysisIsIncomplete,
        ..SuppressionPolicy::default()
    };
    assert_eq!(outcome(&project, &withholding).diagnostics, []);
}

#[test]
fn file_selectors_match_the_repository_path_below_a_named_root() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "checkout/.github/workflows/ci.yml",
            formatdoc!(
                r#"
                on: push
                permissions: {{}}
                jobs:
                  my.job:
                {CLEAN_JOB}"#
            ),
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let project = builder.build();
    let ignore = ignore(
        whole("job-id"),
        IgnoreLocation::new(Some(".github/workflows/*.yml"), None, None, None).unwrap(),
    );
    let named_root = SuppressionPolicy {
        configured_ignores: vec![ignore.clone()],
        repository_root_in_source_names: RepositoryRootInSourceNames::SourceNamesStartWith(
            "checkout".to_owned(),
        ),
        ..SuppressionPolicy::default()
    };
    let suppressed = outcome(&project, &named_root);
    assert_eq!(suppressed.diagnostics, []);
    assert_eq!(suppressed.suppressed.len(), 1);
    let unnamed_root = SuppressionPolicy {
        configured_ignores: vec![ignore.clone()],
        ..SuppressionPolicy::default()
    };
    assert!(
        reported(&project, &outcome(&project, &unnamed_root)).contains(&triple(
            "job-id",
            "invalid-job-id",
            "my.job"
        ))
    );
    let other_root = SuppressionPolicy {
        configured_ignores: vec![ignore],
        repository_root_in_source_names: RepositoryRootInSourceNames::SourceNamesStartWith(
            "elsewhere".to_owned(),
        ),
        ..SuppressionPolicy::default()
    };
    assert!(
        reported(&project, &outcome(&project, &other_root)).contains(&triple(
            "job-id",
            "invalid-job-id",
            "my.job"
        ))
    );
}

#[test]
fn a_directive_naming_the_go_rule_id_selects_the_corresponding_rules() {
    let project = workflow_project(indoc! {r#"
            on: push
            jobs:
              my.job: # actionlint:ignore id
                runs-on: ubuntu-latest
                steps:
                  - id: 1st # ignore id
                    run: echo "${{ github }}" # ignore expression
                  - uses: actions/checkout # ignore[invalid-action-reference]
                  - uses: ./local
                    with:
                      a: ${{ github.event }}
                container:
                  image: node
                  credentials: ${{ 'text' }} # ignore expression
              other: # ignore id
                runs-on: ubuntu-latest
                steps:
                  - run: echo # ignore invalid-action-reference
        "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    assert_eq!(outcome.suppressed.len(), 5);
    assert_eq!(
        reported(&project, &outcome),
        [
            triple(
                "unused-suppression",
                "unused-suppression-selector",
                "# ignore id"
            ),
            triple(
                "unused-suppression",
                "unused-suppression-selector",
                "# ignore invalid-action-reference"
            ),
        ]
    );
    assert_eq!(
        messages(&outcome),
        [
            (
                "suppression of id matches no diagnostic on this line",
                Some("remove it")
            ),
            (
                "suppression of invalid-action-reference matches no diagnostic on this line",
                Some("remove it")
            ),
        ]
    );
}

#[test]
fn a_go_rule_id_without_a_corresponding_rule_stays_unknown() {
    let project = workflow_project(&formatdoc!(
        r#"
            on: push
            jobs:
              test: # actionlint:ignore ruff
            {CLEAN_JOB}  other: # actionlint:ignore idd
            {CLEAN_JOB}"#
    ));
    let outcome = outcome(&project, &SuppressionPolicy::default());
    assert_eq!(
        messages(&outcome),
        [
            ("suppression names the unknown rule \"ruff\"", None),
            (
                "suppression names the unknown rule \"idd\"",
                Some("write \"id\" instead")
            ),
        ]
    );
}

#[test]
fn a_configured_ignore_naming_a_go_rule_id_selects_the_corresponding_rules() {
    let project = workflow_project(&formatdoc!(
        r#"
        on: push
        jobs:
          my.job:
        {CLEAN_JOB}"#
    ));
    let rules = builtin_rule_set().unwrap();
    let selector = go_rule_selector("id", &rules.declarations()).unwrap();
    assert_eq!(selector.text(), "id");
    assert_eq!(
        selector
            .rules()
            .into_iter()
            .map(RuleId::as_str)
            .collect::<Vec<_>>(),
        ["action-input-id", "action-output-id", "job-id", "step-id"]
    );
    let policy = SuppressionPolicy {
        configured_ignores: vec![
            ignore(
                selector,
                IgnoreLocation::new(Some(".github/workflows/*.yml"), None, None, None).unwrap(),
            ),
            ignore(
                go_rule_selector("invalid-action-reference", &rules.declarations()).unwrap(),
                IgnoreLocation::new(Some(".github/workflows/*.yml"), None, None, None).unwrap(),
            ),
        ],
        enablement: builtin_rule_enablement()
            .unwrap()
            .with_state(RuleId::new("syntax-check").unwrap(), RuleState::Disabled)
            .with_state(RuleId::new("uses-reference").unwrap(), RuleState::Disabled),
        unused_configured_ignores: UnusedConfiguredIgnoreReporting::ReportUnusedConfiguredIgnores,
        ..SuppressionPolicy::default()
    };
    let outcome = outcome(&project, &policy);
    assert_eq!(outcome.suppressed.len(), 1);
    assert_eq!(reported(&project, &outcome), []);
    assert_eq!(go_rule_selector("ruff", &rules.declarations()), None);
    assert_eq!(go_rule_selector("id", &[]), None);
}

#[test]
fn every_go_rule_correspondence_names_declared_rules_and_codes_only() {
    let rules = builtin_rule_set().unwrap();
    let declarations = rules.declarations();
    for correspondence in GO_RULE_CORRESPONDENCES {
        assert_eq!(
            go_rule_correspondence(correspondence.go_rule),
            Some(correspondence)
        );
        let Some(SuppressionSelector::GoRule { checks, .. }) =
            go_rule_selector(correspondence.go_rule, &declarations)
        else {
            panic!("{} selects nothing", correspondence.go_rule);
        };
        let same_named = declarations
            .iter()
            .any(|declaration| declaration.id().as_str() == correspondence.go_rule);
        let mapped = if same_named {
            assert_eq!(
                checks.first(),
                Some(&RuleCheck::WholeRule {
                    rule: RuleId::new(correspondence.go_rule).unwrap()
                })
            );
            &checks[1..]
        } else {
            &checks[..]
        };
        assert_eq!(
            mapped.len(),
            correspondence.checks.len(),
            "{}",
            correspondence.go_rule
        );
        for (check, declared) in correspondence.checks.iter().zip(mapped) {
            assert_eq!(check.rule(), declared.rule().as_str());
            let expected = match declared {
                RuleCheck::WholeRule { rule } => rule.to_string(),
                RuleCheck::OneCode { rule, code } => format!("{rule}/{code}"),
            };
            assert_eq!(check.text(), expected);
        }
    }
    assert_eq!(go_rule_ids_selecting("job-id"), ["id"]);
    assert_eq!(
        go_rule_ids_selecting("syntax-check"),
        [
            "action-branding",
            "action-runtime",
            "context-availability",
            "empty-triggers",
            "events",
            "expression",
            "expression-syntax",
            "invalid-action-reference",
            "misspelled-action-metadata-key",
            "parallel-steps",
            "permissions",
            "shell-name",
            "workflow-call"
        ]
    );
    assert_eq!(go_rule_ids_selecting("shellcheck"), Vec::<&str>::new());
}

#[test]
fn a_go_rule_id_that_names_a_rule_here_also_selects_the_rules_its_checks_moved_to() {
    let project = workflow_project(indoc! {r#"
            on:
              workflow_dispatch:
                inputs:
                  a: # ignore events
                    type: choice
                  b: # ignore workflow-dispatch-input
                    type: choice
                  c: # ignore[events workflow-dispatch-input]
                    type: choice
              schedule: [] # ignore workflow-dispatch-input
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    assert_eq!(outcome.suppressed.len(), 3);
    assert_eq!(
        reported(&project, &outcome),
        [
            triple("events", "schedule-without-entries", "schedule: []"),
            triple(
                "unused-suppression",
                "unused-suppression-selector",
                "# ignore workflow-dispatch-input"
            ),
        ]
    );
    assert_eq!(
        messages(&outcome)[1],
        (
            "suppression of workflow-dispatch-input matches no diagnostic on this line",
            Some("remove it")
        )
    );
}

#[test]
fn the_go_rule_id_event_payload_selects_undocumented_event_properties() {
    let project = workflow_project(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - if: github.event.suppressed # ignore event-payload
                    run: echo
                  - if: github.event.reported
                    run: echo
        "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    assert_eq!(outcome.suppressed.len(), 1);
    assert_eq!(
        reported(&project, &outcome),
        [triple(
            "expression-reference",
            "undocumented-event-property",
            "reported"
        )]
    );
}

const CALLS_OF_UNCACHED_CALLEES: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      call:
        uses: owner/repository/.github/workflows/build.yml@v1
        with: # actionlint:ignore workflow-call
          version: 1
      build:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/checkout@v4
            with:
              fetch-depht: 1 # actionlint:ignore unknown-input
          - run: echo # actionlint:ignore unknown-input
"#};

#[test]
fn a_suppression_stays_unreported_where_its_rule_lacked_the_contract_of_the_callee() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            CALLS_OF_UNCACHED_CALLEES,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    builder
        .add_document(
            ".github/workflows/other.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v4 # actionlint:ignore unknown-input
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let sites: Vec<_> = builder
        .uses_sites()
        .into_iter()
        .map(|site| (site.id, site.specification.text.value.clone()))
        .collect();
    for (location, reference) in sites.into_iter().take(2) {
        builder
            .record_unavailable_reference(UnavailableReference {
                site: location,
                reference,
                reason: ReferenceUnavailability::NotCachedWhileOffline,
            })
            .unwrap();
    }
    let project = builder.build();
    let outcome = outcome(&project, &SuppressionPolicy::default());
    assert_eq!(
        reported(&project, &outcome)
            .into_iter()
            .filter(|(rule, _, _)| rule == "unused-suppression")
            .collect::<Vec<_>>(),
        [
            triple(
                "unused-suppression",
                "unused-suppression-selector",
                "# actionlint:ignore unknown-input"
            ),
            triple(
                "unused-suppression",
                "unused-suppression-selector",
                "# actionlint:ignore unknown-input"
            ),
        ]
    );
    let unused_lines: Vec<u32> = outcome
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "unused-suppression")
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            source
                .line_column(
                    diagnostic.origin().span.start(),
                    actionlint_source_text::ColumnUnit::Utf8Bytes,
                )
                .unwrap()
                .one_based_line
        })
        .collect();
    assert_eq!(unused_lines, [14, 7]);
}
