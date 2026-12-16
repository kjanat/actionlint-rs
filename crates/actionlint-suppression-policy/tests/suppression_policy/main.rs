use indoc::{formatdoc, indoc};
mod enforced_lifecycle_findings;
mod go_selectors;
mod remote_call_chains;
mod remote_call_site_directives;
mod suppressions_of_rules_that_left_a_location_unchecked;
mod unused_selector_removal;

use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::{builtin_rule_enablement, builtin_rule_set};
use actionlint_diagnostic::{
    Completeness, Diagnostic, DiagnosticCode, DiagnosticWording, IncompletenessNote, Location,
    RuleId, RuleNamespace, Severity, UnevaluatedPlace,
};
use actionlint_glob_matching::{FilterPatternKind, parse_filter_pattern};
use actionlint_project_model::{
    DocumentKind, DocumentRole, Project, ProjectBuilder, ReferenceUnavailability,
    UnavailableReference,
};
use actionlint_rule_api::{DeclaredCode, DeclaredCodeFamily, RuleDeclaration};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_suppression_policy::{
    ConfiguredIgnore, ForbiddenRules, ForbiddenSuppressionReporting, GO_RULE_CORRESPONDENCES,
    IgnoreLocation, IgnoreLocationDefect, PolicyOutcome, RepositoryRootInSourceNames, RuleCheck,
    RuleEnablement, RuleState, SuppressionPermission, SuppressionPolicy, SuppressionSelector,
    SuppressionSource, UnusedConfiguredIgnoreReporting, apply_policy, go_rule_correspondence,
    go_rule_ids_selecting, go_rule_selector, suppression_policy_rule_declarations,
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
    apply_policy(
        project,
        &rules.declarations(),
        analysis.diagnostics,
        &analysis.completeness,
        policy,
    )
    .unwrap()
}

fn finding(project: &Project, diagnostic: &Diagnostic) -> (String, String, String) {
    let source = project.source(diagnostic.origin().source).unwrap();
    (
        diagnostic.rule().to_string(),
        diagnostic.code().to_string(),
        source.slice(diagnostic.origin().span).unwrap().to_owned(),
    )
}

fn of_rules<'diagnostic>(
    diagnostics: impl IntoIterator<Item = &'diagnostic Diagnostic>,
    rules: &[&str],
) -> impl Iterator<Item = &'diagnostic Diagnostic> {
    let rules: Vec<String> = rules.iter().map(|rule| (*rule).to_owned()).collect();
    diagnostics
        .into_iter()
        .filter(move |diagnostic| rules.iter().any(|rule| rule == diagnostic.rule().as_str()))
}

fn reported(
    project: &Project,
    outcome: &PolicyOutcome,
    rules: &[&str],
) -> Vec<(String, String, String)> {
    of_rules(&outcome.diagnostics, rules)
        .map(|diagnostic| finding(project, diagnostic))
        .collect()
}

fn suppressed(
    project: &Project,
    outcome: &PolicyOutcome,
    rules: &[&str],
) -> Vec<((String, String, String), &'static str)> {
    outcome
        .suppressed
        .iter()
        .filter(|suppressed| {
            rules
                .iter()
                .any(|rule| *rule == suppressed.diagnostic.rule().as_str())
        })
        .map(|suppressed| {
            let source = match suppressed.suppression {
                SuppressionSource::InlineDirective { .. } => "inline directive",
                SuppressionSource::ConfiguredIgnore { .. } => "configured ignore",
            };
            (finding(project, &suppressed.diagnostic), source)
        })
        .collect()
}

fn triple(rule: &str, code: &str, text: &str) -> (String, String, String) {
    (rule.to_owned(), code.to_owned(), text.to_owned())
}

fn by_directive(rule: &str, code: &str, text: &str) -> ((String, String, String), &'static str) {
    (triple(rule, code, text), "inline directive")
}

fn by_configured_ignore(
    rule: &str,
    code: &str,
    text: &str,
) -> ((String, String, String), &'static str) {
    (triple(rule, code, text), "configured ignore")
}

fn messages<'outcome>(
    outcome: &'outcome PolicyOutcome,
    rules: &[&str],
) -> Vec<(&'outcome str, &'outcome str, Option<&'outcome str>)> {
    of_rules(&outcome.diagnostics, rules)
        .map(|diagnostic| {
            (
                diagnostic.rule().as_str(),
                diagnostic.message(),
                diagnostic.help(),
            )
        })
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
    let rules = ["job-id", "step-id", "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &rules),
        expected: [triple(
            "unused-suppression",
            "unused-suppression-selector",
            "# ignore[job-id/reserved-job-id-prefix, step-id]"
        )]
    );
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &rules),
        expected: [
            by_directive("job-id", "invalid-job-id", "my.job"),
            by_directive("job-id", "invalid-job-id", "0job"),
            by_directive("job-id", "invalid-job-id", "-job"),
            by_directive("job-id", "reserved-job-id-prefix", "__job"),
            by_directive("job-id", "invalid-job-id", ".job"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["unused-suppression"]),
        expected: [(
            "unused-suppression",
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
    let rules = ["deprecated-commands", "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &rules),
        expected: [triple(
            "deprecated-commands",
            "deprecated-workflow-command",
            "set-output"
        )]
    );
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &rules),
        expected: [by_directive(
            "deprecated-commands",
            "deprecated-workflow-command",
            "set-output"
        )]
    );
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
    let rules = ["step-id", "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &rules),
        expected: [triple("step-id", "invalid-step-id", "3rd")]
    );
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &rules),
        expected: [
            by_directive("step-id", "invalid-step-id", "1st"),
            by_directive("step-id", "invalid-step-id", "2nd"),
        ]
    );
}

#[test]
fn findings_inside_text_that_yaml_misreads_after_a_closing_quote_are_dropped() {
    let project = manifest_project(indoc! {r#"
            name: n
            description: d
            inputs:
              autofix:
                description: a
            runs:
              using: composite
              steps:
                - run: '"${DIR}/fmt" --diff ${{ case(inputs.autofix == 'true', ' --excludes .github', '') }}'
                  shell: bash
        "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let findings: Vec<(String, String, String)> = outcome
        .diagnostics
        .iter()
        .map(|diagnostic| finding(&project, diagnostic))
        .collect();
    similar_asserts::assert_eq!(
        actual: findings,
        expected: [triple("syntax-check", "quote-closes-scalar-inside-its-text", "'")]
    );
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
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &["action-branding", "unused-suppression"]),
        expected: [triple(
            "unused-suppression",
            "unused-suppression-selector",
            "# ignore[action-branding]"
        )]
    );
}

#[test]
fn text_after_the_closing_bracket_is_reported_at_that_text_and_other_defects_at_the_comment() {
    let project = workflow_project(&formatdoc!(
        r#"
            on: push
            jobs:
              a: # ignore[job-id]  reviewed later -- why
            {CLEAN_JOB}  b: # ignore[job-id
            {CLEAN_JOB}"#
    ));
    let outcome = outcome(&project, &SuppressionPolicy::default());
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &["inline-suppression"]),
        expected: [
            triple(
                "inline-suppression",
                "invalid-suppression-directive",
                "reviewed later"
            ),
            triple(
                "inline-suppression",
                "invalid-suppression-directive",
                "# ignore[job-id"
            ),
        ]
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
    let invalid = "inline-suppression";
    let expected = [
        (
            invalid,
            "suppression names the unknown rule \"step-idd\"",
            Some("write \"step-id\" instead"),
        ),
        (
            invalid,
            "suppression has \" -- \" and no reason after it",
            Some("write the reason or remove \" --\""),
        ),
        (
            invalid,
            "\"actionlint:ignore\" suppresses diagnostics on its own line, and this comment is alone on its line",
            Some("use actionlint:ignore-next-line before the declaration"),
        ),
        (
            invalid,
            "\"ignore-next-line\" is followed by a blank line or a comment, so it suppresses nothing",
            Some("put it directly before the declaration"),
        ),
        (
            invalid,
            "\"ignore-next-line\" suppresses the next line, so it must be alone on the line before the declaration",
            None,
        ),
        (
            invalid,
            "suppression \"ignore[\" has no closing \"]\"",
            Some("write ignore[RULE ...]"),
        ),
        (
            invalid,
            "suppression has \"because\" after \"]\"",
            Some("put a reason after \" -- \""),
        ),
        (
            invalid,
            "rule \"job-id\" has no diagnostic code \"no-such-code\"",
            None,
        ),
        (
            invalid,
            "\"actionlint:suppress\" is not a suppression directive",
            Some("write ignore RULE, ignore[RULE ...] or ignore-next-line RULE"),
        ),
        (
            invalid,
            "suppression names no rule",
            Some("name at least one rule, separated by commas or spaces"),
        ),
        (
            invalid,
            "suppression \"ignore[\" has no closing \"]\"",
            Some("write ignore[RULE ...]"),
        ),
    ];
    similar_asserts::assert_eq!(
        actual: messages(
            &outcome,
            &["job-id", "step-id", "inline-suppression", "unused-suppression"]
        ),
        expected: expected
    );
}

fn forbidding(reporting: ForbiddenSuppressionReporting) -> SuppressionPolicy {
    SuppressionPolicy {
        permission: SuppressionPermission::Forbidden {
            rules: ForbiddenRules::ListedChecks(vec![RuleCheck::WholeRule {
                rule: RuleId::new("job-id").unwrap(),
            }]),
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
    let rules = [
        "job-id",
        "step-id",
        "forbidden-suppression",
        "unused-suppression",
    ];
    let both = outcome(
        &project,
        &forbidding(ForbiddenSuppressionReporting::ReportSuppressionAndKeepFinding),
    );
    similar_asserts::assert_eq!(
        actual: reported(&project, &both, &rules),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: messages(&both, &["forbidden-suppression"]),
        expected: [(
            "forbidden-suppression",
            "the suppression policy forbids suppressing job-id",
            Some("fix the finding instead")
        )]
    );
    let suppressing = outcome(
        &project,
        &forbidding(ForbiddenSuppressionReporting::ReportSuppressionAndSuppressFinding),
    );
    similar_asserts::assert_eq!(
        actual: (
            reported(&project, &suppressing, &rules),
            suppressed(&project, &suppressing, &rules),
        ),
        expected: (
            vec![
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
            ],
            vec![by_directive("job-id", "invalid-job-id", "my.job")],
        )
    );
    let quiet = outcome(
        &project,
        &forbidding(ForbiddenSuppressionReporting::KeepFindingWithoutReport),
    );
    similar_asserts::assert_eq!(
        actual: reported(&project, &quiet, &rules),
        expected: [
            triple("job-id", "invalid-job-id", "my.job"),
            triple(
                "unused-suppression",
                "unused-suppression-selector",
                "# ignore[job-id, step-id]"
            ),
        ]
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
    similar_asserts::assert_eq!(
        actual: messages(&everything, &["forbidden-suppression"]),
        expected: [(
            "forbidden-suppression",
            "the suppression policy forbids suppressing job-id, step-id",
            Some("fix the finding instead")
        )]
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
    let rules = ["job-id", "step-id", "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &rules),
        expected: [
            by_configured_ignore("job-id", "invalid-job-id", "my.job"),
            by_configured_ignore("step-id", "invalid-step-id", "1st"),
            by_configured_ignore("step-id", "invalid-step-id", "2nd"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &rules),
        expected: [
            triple("unused-suppression", "unused-configured-ignore", "on"),
            triple("step-id", "invalid-step-id", "3rd"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["unused-suppression"]),
        expected: [(
            "unused-suppression",
            "ignore of step-id for file \"other/**\" matches no diagnostic",
            Some("remove it")
        )]
    );
    similar_asserts::assert_eq!(
        actual: IgnoreLocation::new(None, None, None, None),
        expected: Err(IgnoreLocationDefect::NoSelector)
    );
    let absolute_path_problems =
        parse_filter_pattern("/absolute", FilterPatternKind::RepositoryFilePath).unwrap_err();
    similar_asserts::assert_eq!(
        actual: IgnoreLocation::new(Some("/absolute"), None, None, None),
        expected: Err(IgnoreLocationDefect::InvalidFilePattern(
            absolute_path_problems
        ))
    );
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
    let rules = ["job-id", "unpinned-reference", "unused-suppression"];
    let unpinned_reference_disabled = SuppressionPolicy {
        enablement: RuleEnablement::every_rule_enabled().with_state(
            RuleId::new("unpinned-reference").unwrap(),
            RuleState::Disabled,
        ),
        ..SuppressionPolicy::default()
    };
    similar_asserts::assert_eq!(
        actual: reported(
            &project,
            &outcome(&project, &unpinned_reference_disabled),
            &rules
        ),
        expected: [triple("job-id", "invalid-job-id", "my.job")]
    );
    let job_id_disabled = SuppressionPolicy {
        enablement: RuleEnablement::every_rule_enabled()
            .with_state(RuleId::new("job-id").unwrap(), RuleState::Disabled),
        ..SuppressionPolicy::default()
    };
    let enabled = outcome(&project, &job_id_disabled);
    similar_asserts::assert_eq!(
        actual: (
            reported(&project, &enabled, &rules),
            suppressed(&project, &enabled, &rules),
        ),
        expected: (
            vec![],
            vec![by_directive(
                "unpinned-reference",
                "action-not-pinned-to-commit",
                "actions/checkout@v4"
            )],
        )
    );
}

#[test]
fn a_disabled_rule_leaves_no_unevaluated_place_and_a_shared_note_keeps_its_enabled_rules() {
    let script_rules = [
        "executable-bit",
        "rshellcheck",
        "rshellcheck:errexit-status",
    ];
    let rule_id = |text: &str| match text.split_once(':') {
        Some((plugin, local)) => RuleId::in_namespace(
            &RuleNamespace::new(plugin).unwrap(),
            &RuleId::new(local).unwrap(),
        ),
        None => RuleId::new(text).unwrap(),
    };
    let completeness = script_rules
        .iter()
        .fold(Completeness::complete(), |completeness, rule| {
            completeness.with_unevaluated_place(UnevaluatedPlace {
                rule: rule_id(rule),
                explanation: "cannot check the run scripts under shell \"bash -c {0}\", where the step passes the script path as the command string".to_owned(),
                document: ".github/workflows/ci.yml".to_owned(),
                location: declared_at(),
            })
        });
    let rules_of_each_note = |states: &[(&str, RuleState)]| {
        let enablement = states.iter().fold(
            RuleEnablement::every_rule_enabled(),
            |enablement, (rule, state)| enablement.with_state(rule_id(rule), *state),
        );
        enablement
            .completeness_of_enabled_rules(completeness.clone())
            .notes()
            .into_iter()
            .filter_map(|note| match note {
                IncompletenessNote::Unevaluated { rules, .. } => Some(
                    rules
                        .iter()
                        .map(|rule| rule.as_str().to_owned())
                        .collect::<Vec<_>>(),
                ),
                IncompletenessNote::Reason { .. } => None,
            })
            .collect::<Vec<_>>()
    };
    let owned = |rules: &[&str]| vec![rules.iter().map(|rule| (*rule).to_owned()).collect()];
    similar_asserts::assert_eq!(
        actual: vec![
            ("every rule enabled", rules_of_each_note(&[])),
            (
                "rshellcheck with its own severity",
                rules_of_each_note(&[(
                    "rshellcheck",
                    RuleState::EnabledWithSeverity(Severity::Warning),
                )]),
            ),
            (
                "rshellcheck and rshellcheck:errexit-status disabled",
                rules_of_each_note(&[
                    ("rshellcheck", RuleState::Disabled),
                    ("rshellcheck:errexit-status", RuleState::Disabled),
                ]),
            ),
            (
                "every script rule disabled",
                rules_of_each_note(&script_rules.map(|rule| (rule, RuleState::Disabled))),
            ),
        ],
        expected: vec![
            ("every rule enabled", owned(&script_rules)),
            ("rshellcheck with its own severity", owned(&script_rules)),
            (
                "rshellcheck and rshellcheck:errexit-status disabled",
                owned(&["executable-bit"]),
            ),
            ("every script rule disabled", Vec::new()),
        ],
    );
}

#[test]
fn a_rule_declared_disabled_until_the_configuration_enables_it_starts_disabled() {
    let declaration = |name: &str| {
        RuleDeclaration::new(
            RuleId::new(name).unwrap(),
            "description",
            "Step",
            Vec::new(),
            Vec::new(),
        )
        .unwrap()
    };
    let enablement = RuleEnablement::defaults_declared_by(&[
        declaration("enabled-by-default"),
        declaration("opt-in").disabled_until_the_configuration_enables_it(),
    ]);
    similar_asserts::assert_eq!(
        actual: ["enabled-by-default", "opt-in", "undeclared"]
            .map(|name| enablement.state_of(&RuleId::new(name).unwrap())),
        expected: [RuleState::Enabled, RuleState::Disabled, RuleState::Enabled]
    );
}

#[test]
fn suppression_of_an_aliased_script_is_evaluated_at_its_anchor() {
    let rules = ["deprecated-commands", "unused-suppression"];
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
    similar_asserts::assert_eq!(
        actual: reported(&at_alias, &outcome_at_alias, &rules),
        expected: [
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
    let source = at_alias
        .source(actionlint_source_text::SourceId::new(0))
        .unwrap();
    let reported_through: Vec<Vec<Option<&str>>> =
        of_rules(&outcome_at_alias.diagnostics, &["deprecated-commands"])
            .map(|diagnostic| {
                diagnostic
                    .reported_through()
                    .iter()
                    .map(|location| source.slice(location.span))
                    .collect()
            })
            .collect();
    similar_asserts::assert_eq!(
        actual: reported_through,
        expected: [vec![Some("*script")]]
    );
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
    similar_asserts::assert_eq!(
        actual: (
            reported(&at_anchor, &outcome_at_anchor, &rules),
            suppressed(&at_anchor, &outcome_at_anchor, &rules),
        ),
        expected: (
            vec![],
            vec![by_directive(
                "deprecated-commands",
                "deprecated-workflow-command",
                "set-output"
            )],
        )
    );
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
    let rules = ["job-id", "step-id", "unused-suppression"];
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
    let outcome_with_overrides = outcome(&project, &policy);
    let severities: Vec<(&str, Severity)> = of_rules(&outcome_with_overrides.diagnostics, &rules)
        .map(|diagnostic| (diagnostic.rule().as_str(), diagnostic.severity()))
        .collect();
    similar_asserts::assert_eq!(
        actual: severities,
        expected: [
            ("job-id", Severity::Warning),
            ("unused-suppression", Severity::Error),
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
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome(&project, &silenced), &rules),
        expected: [triple("job-id", "invalid-job-id", "my.job")]
    );
    similar_asserts::assert_eq!(
        actual: policy
            .enablement
            .configured_states()
            .map(|(rule, _)| rule.to_string())
            .collect::<Vec<_>>(),
        expected: ["job-id", "unused-suppression"]
    );
}

#[test]
fn a_configured_code_level_takes_precedence_over_the_github_verdict_and_the_code_default() {
    let project = workflow_project(indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            timeout-minutes: ${{ github.sha }}
            steps:
              - run: echo test
                timeout-minutes: ${{ github.ref }}
              - uses: ./inner
    "#});
    let rules = ["expression-type", "workspace-relative-uses"];
    let severities = |policy: &SuppressionPolicy| -> Vec<(String, String, Severity)> {
        of_rules(&outcome(&project, policy).diagnostics, &rules)
            .map(|diagnostic| {
                let (_, code, text) = finding(&project, diagnostic);
                (code, text, diagnostic.severity())
            })
            .collect()
    };
    let severity_of =
        |code: &str, text: &str, severity: Severity| (code.to_owned(), text.to_owned(), severity);
    similar_asserts::assert_eq!(
        actual: severities(&SuppressionPolicy::default()),
        expected: [
            severity_of("result-type", "${{ github.sha }}", Severity::Error),
            severity_of("result-type", "${{ github.ref }}", Severity::Warning),
            severity_of(
                "workspace-path-without-a-known-checkout",
                "./inner",
                Severity::Information
            ),
        ]
    );
    let configured = SuppressionPolicy {
        enablement: RuleEnablement::every_rule_enabled()
            .with_code_state(
                RuleId::new("expression-type").unwrap(),
                DiagnosticCode::new("result-type").unwrap(),
                RuleState::EnabledWithSeverity(Severity::Information),
            )
            .with_code_state(
                RuleId::new("workspace-relative-uses").unwrap(),
                DiagnosticCode::new("workspace-path-without-a-known-checkout").unwrap(),
                RuleState::EnabledWithSeverity(Severity::Error),
            ),
        ..SuppressionPolicy::default()
    };
    similar_asserts::assert_eq!(
        actual: severities(&configured),
        expected: [
            severity_of("result-type", "${{ github.sha }}", Severity::Information),
            severity_of("result-type", "${{ github.ref }}", Severity::Information),
            severity_of(
                "workspace-path-without-a-known-checkout",
                "./inner",
                Severity::Error
            ),
        ]
    );
}

const FAMILY_RULE: &str = "rshellcheck";

fn family_rule_declaration() -> RuleDeclaration {
    RuleDeclaration::new(
        RuleId::new(FAMILY_RULE).unwrap(),
        "Check bash and sh run scripts with ShellCheck",
        "RunScript",
        Vec::new(),
        vec![DeclaredCodeFamily {
            prefix: "SC".to_owned(),
        }],
    )
    .unwrap()
}

fn outcome_with_family_findings(
    project: &Project,
    findings: &[(&str, Severity, &str)],
    policy: &SuppressionPolicy,
) -> PolicyOutcome {
    let rules = builtin_rule_set().unwrap();
    let analysis = analyze(project, &rules);
    let mut declarations = rules.declarations();
    declarations.push(family_rule_declaration());
    let source = project.documents()[0].source();
    let mut diagnostics = analysis.diagnostics;
    for (code, severity, text) in findings {
        let start = source.text().find(text).unwrap();
        let span = Span::new(
            ByteOffset::from_usize(start).unwrap(),
            ByteOffset::from_usize(start + text.len()).unwrap(),
        )
        .unwrap();
        diagnostics.push(Diagnostic::new(
            RuleId::new(FAMILY_RULE).unwrap(),
            DiagnosticCode::new(code).unwrap(),
            *severity,
            Location {
                source: source.id(),
                span,
            },
            DiagnosticWording::stating("a finding of the wrapped tool"),
        ));
    }
    apply_policy(
        project,
        &declarations,
        diagnostics,
        &analysis.completeness,
        policy,
    )
    .unwrap()
}

const UNQUOTED_FINDINGS: [(&str, Severity, &str); 2] = [
    ("SC2086", Severity::Information, "$1"),
    ("SC2046", Severity::Warning, "$(date)"),
];

fn family_codes_and_severities(outcome: &PolicyOutcome) -> Vec<(&str, Severity)> {
    of_rules(&outcome.diagnostics, &[FAMILY_RULE])
        .map(|diagnostic| (diagnostic.code().as_str(), diagnostic.severity()))
        .collect()
}

fn with_family_code_state(code: &str, state: RuleState) -> SuppressionPolicy {
    SuppressionPolicy {
        enablement: RuleEnablement::every_rule_enabled().with_code_state(
            RuleId::new(FAMILY_RULE).unwrap(),
            DiagnosticCode::new(code).unwrap(),
            state,
        ),
        ..SuppressionPolicy::default()
    }
}

#[test]
fn a_severity_a_disable_and_a_directive_for_one_family_code_leave_the_other_codes_alone() {
    let project = workflow_project(indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo $1 $(date)
    "#});
    let with_policy = |policy: &SuppressionPolicy| {
        outcome_with_family_findings(&project, &UNQUOTED_FINDINGS, policy)
    };
    similar_asserts::assert_eq!(
        actual: family_codes_and_severities(&with_policy(&SuppressionPolicy::default())),
        expected: [("SC2086", Severity::Information), ("SC2046", Severity::Warning)]
    );
    similar_asserts::assert_eq!(
        actual: family_codes_and_severities(&with_policy(&with_family_code_state(
            "SC2086",
            RuleState::EnabledWithSeverity(Severity::Error)
        ))),
        expected: [("SC2086", Severity::Error), ("SC2046", Severity::Warning)]
    );
    similar_asserts::assert_eq!(
        actual: family_codes_and_severities(&with_policy(&with_family_code_state(
            "SC2086",
            RuleState::Disabled
        ))),
        expected: [("SC2046", Severity::Warning)]
    );
    let with_directive = workflow_project(indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo $1 $(date) # ignore[rshellcheck/SC2086]
    "#});
    let directive_outcome = outcome_with_family_findings(
        &with_directive,
        &UNQUOTED_FINDINGS,
        &SuppressionPolicy::default(),
    );
    let rules = [FAMILY_RULE, "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: (
            reported(&with_directive, &directive_outcome, &rules),
            suppressed(&with_directive, &directive_outcome, &rules),
        ),
        expected: (
            vec![triple(FAMILY_RULE, "SC2046", "$(date)")],
            vec![by_directive(FAMILY_RULE, "SC2086", "$1")],
        )
    );
    let directive_of_a_disabled_code = outcome_with_family_findings(
        &with_directive,
        &UNQUOTED_FINDINGS,
        &with_family_code_state("SC2086", RuleState::Disabled),
    );
    similar_asserts::assert_eq!(
        actual: reported(&with_directive, &directive_of_a_disabled_code, &rules),
        expected: [triple(FAMILY_RULE, "SC2046", "$(date)")]
    );
}

#[test]
fn a_directive_naming_a_code_outside_the_code_family_is_an_unknown_code() {
    let project = workflow_project(indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo $1 # ignore[rshellcheck/SC20x5]
              - run: echo $2 # ignore[rshellcheck/shellcheck-error]
    "#});
    let outcome = outcome_with_family_findings(&project, &[], &SuppressionPolicy::default());
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["inline-suppression"]),
        expected: [
            (
                "inline-suppression",
                "rule \"rshellcheck\" has no diagnostic code \"SC20x5\"",
                None,
            ),
            (
                "inline-suppression",
                "rule \"rshellcheck\" has no diagnostic code \"shellcheck-error\"",
                None,
            ),
        ]
    );
}

#[test]
fn a_code_state_applies_inside_an_enabled_rule_and_a_disabled_rule_disables_every_code() {
    let rule = RuleId::new(FAMILY_RULE).unwrap();
    let code = |name: &str| DiagnosticCode::new(name).unwrap();
    let rule_at_warning_with_codes = RuleEnablement::every_rule_enabled()
        .with_state(
            rule.clone(),
            RuleState::EnabledWithSeverity(Severity::Warning),
        )
        .with_code_state(rule.clone(), code("SC2086"), RuleState::Enabled)
        .with_code_state(
            rule.clone(),
            code("SC2046"),
            RuleState::EnabledWithSeverity(Severity::Error),
        );
    let disabled_rule_with_a_code = RuleEnablement::every_rule_enabled()
        .with_state(rule.clone(), RuleState::Disabled)
        .with_code_state(
            rule.clone(),
            code("SC2086"),
            RuleState::EnabledWithSeverity(Severity::Error),
        );
    similar_asserts::assert_eq!(
        actual: [
            rule_at_warning_with_codes.state_of_code(&rule, &code("SC2086")),
            rule_at_warning_with_codes.state_of_code(&rule, &code("SC2046")),
            rule_at_warning_with_codes.state_of_code(&rule, &code("SC2034")),
            disabled_rule_with_a_code.state_of_code(&rule, &code("SC2086")),
        ],
        expected: [
            RuleState::EnabledWithSeverity(Severity::Warning),
            RuleState::EnabledWithSeverity(Severity::Error),
            RuleState::EnabledWithSeverity(Severity::Warning),
            RuleState::Disabled,
        ]
    );
    similar_asserts::assert_eq!(
        actual: rule_at_warning_with_codes
            .configured_code_states()
            .map(|(rule, code, state)| (rule.as_str(), code.as_str(), state))
            .collect::<Vec<_>>(),
        expected: [
            (FAMILY_RULE, "SC2046", RuleState::EnabledWithSeverity(Severity::Error)),
            (FAMILY_RULE, "SC2086", RuleState::Enabled),
        ]
    );
}

#[test]
fn unused_configured_ignores_are_reported_unless_the_policy_withholds_them() {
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
    let rules = ["job-id", "unused-suppression"];
    let reporting = SuppressionPolicy {
        configured_ignores: vec![ignore.clone()],
        ..SuppressionPolicy::default()
    };
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome(&project, &reporting), &rules),
        expected: [triple(
            "unused-suppression",
            "unused-configured-ignore",
            "on"
        )]
    );
    let withholding = SuppressionPolicy {
        configured_ignores: vec![ignore],
        unused_configured_ignores:
            UnusedConfiguredIgnoreReporting::WithholdBecauseTheAnalysisIsIncomplete,
        ..SuppressionPolicy::default()
    };
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome(&project, &withholding), &rules),
        expected: []
    );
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
    let rules = ["job-id"];
    let with_root = |root: Option<&str>| SuppressionPolicy {
        configured_ignores: vec![ignore.clone()],
        repository_root_in_source_names: root
            .map_or(RepositoryRootInSourceNames::default(), |root| {
                RepositoryRootInSourceNames::SourceNamesStartWith(root.to_owned())
            }),
        ..SuppressionPolicy::default()
    };
    let roots = [Some("checkout"), None, Some("elsewhere")];
    let outcomes: Vec<_> = roots
        .into_iter()
        .map(|root| {
            let outcome = outcome(&project, &with_root(root));
            (
                root,
                reported(&project, &outcome, &rules),
                suppressed(&project, &outcome, &rules),
            )
        })
        .collect();
    let invalid_job_id = triple("job-id", "invalid-job-id", "my.job");
    similar_asserts::assert_eq!(
        actual: outcomes,
        expected: [
            (
                Some("checkout"),
                vec![],
                vec![(invalid_job_id.clone(), "configured ignore")],
            ),
            (None, vec![invalid_job_id.clone()], vec![]),
            (Some("elsewhere"), vec![invalid_job_id], vec![]),
        ]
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
    let rules = [
        "job-id",
        "step-id",
        "object-rendered-as-text",
        "syntax-check",
        "uses-reference",
        "unused-suppression",
    ];
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &rules),
        expected: [
            by_directive("job-id", "invalid-job-id", "my.job"),
            by_directive("step-id", "invalid-step-id", "1st"),
            by_directive(
                "object-rendered-as-text",
                "object-or-array-in-text",
                "${{ github }}"
            ),
            by_directive("syntax-check", "invalid-uses-reference", "actions/checkout"),
            by_directive("syntax-check", "wrong-value-shape", "${{ 'text' }}"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &rules),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["unused-suppression"]),
        expected: [
            (
                "unused-suppression",
                "suppression of id matches no diagnostic on this line",
                Some("remove it")
            ),
            (
                "unused-suppression",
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
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["inline-suppression", "unused-suppression"]),
        expected: [
            (
                "inline-suppression",
                "suppression names the unknown rule \"ruff\"",
                None
            ),
            (
                "inline-suppression",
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
    similar_asserts::assert_eq!(actual: selector.text(), expected: "id");
    similar_asserts::assert_eq!(
        actual: selector
            .rules()
            .into_iter()
            .map(RuleId::as_str)
            .collect::<Vec<_>>(),
        expected: ["action-input-id", "action-output-id", "job-id", "step-id"]
    );
    let policy = SuppressionPolicy {
        configured_ignores: vec![ignore(
            selector,
            IgnoreLocation::new(Some(".github/workflows/*.yml"), None, None, None).unwrap(),
        )],
        unused_configured_ignores: UnusedConfiguredIgnoreReporting::ReportUnusedConfiguredIgnores,
        ..SuppressionPolicy::default()
    };
    let outcome = outcome(&project, &policy);
    let selected_rules = [
        "action-input-id",
        "action-output-id",
        "job-id",
        "step-id",
        "unused-suppression",
    ];
    similar_asserts::assert_eq!(
        actual: (
            reported(&project, &outcome, &selected_rules),
            suppressed(&project, &outcome, &selected_rules),
        ),
        expected: (
            vec![],
            vec![by_configured_ignore("job-id", "invalid-job-id", "my.job")],
        )
    );
    similar_asserts::assert_eq!(
        actual: (
            go_rule_selector("ruff", &rules.declarations()),
            go_rule_selector("id", &[]),
        ),
        expected: (None, None)
    );
}

fn errexit_status_declaration_of_the_rshellcheck_plugin() -> RuleDeclaration {
    RuleDeclaration::new(
        RuleId::in_namespace(
            &RuleNamespace::new("rshellcheck").unwrap(),
            &RuleId::new("errexit-status").unwrap(),
        ),
        "Report a read of $? right after a command in a bash or sh run script under errexit",
        "RunScript",
        vec![DeclaredCode::new(
            DiagnosticCode::new("status-read-after-errexit-command").unwrap(),
            Severity::Warning,
        )],
        Vec::new(),
    )
    .unwrap()
}

#[test]
fn every_go_rule_correspondence_names_declared_rules_and_codes_only() {
    let declarations: Vec<RuleDeclaration> = builtin_rule_set()
        .unwrap()
        .declarations()
        .into_iter()
        .chain(suppression_policy_rule_declarations().unwrap())
        .chain([errexit_status_declaration_of_the_rshellcheck_plugin()])
        .collect();
    let (actual, expected): (Vec<_>, Vec<_>) = GO_RULE_CORRESPONDENCES
        .iter()
        .map(|correspondence| {
            let selected_checks = match go_rule_selector(correspondence.go_rule, &declarations) {
                Some(SuppressionSelector::GoRule { checks, .. }) => Some(
                    checks
                        .iter()
                        .map(|check| match check {
                            RuleCheck::WholeRule { rule } => rule.to_string(),
                            RuleCheck::OneCode { rule, code } => format!("{rule}/{code}"),
                        })
                        .collect::<Vec<_>>(),
                ),
                Some(_) | None => None,
            };
            let same_named_rule = declarations
                .iter()
                .find(|declaration| declaration.id().as_str() == correspondence.go_rule)
                .map(|declaration| declaration.id().to_string());
            let declared_checks = same_named_rule
                .into_iter()
                .chain(correspondence.checks.iter().map(|check| check.text()))
                .collect::<Vec<_>>();
            (
                (
                    correspondence.go_rule,
                    go_rule_correspondence(correspondence.go_rule).copied(),
                    selected_checks,
                ),
                (
                    correspondence.go_rule,
                    Some(*correspondence),
                    Some(declared_checks),
                ),
            )
        })
        .unzip();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
    similar_asserts::assert_eq!(actual: go_rule_ids_selecting("job-id"), expected: ["id"]);
    similar_asserts::assert_eq!(
        actual: go_rule_ids_selecting("snapshot-version-pattern"),
        expected: ["glob"]
    );
    similar_asserts::assert_eq!(
        actual: go_rule_ids_selecting("syntax-check"),
        expected: [
            "action-runtime",
            "context-availability",
            "empty-triggers",
            "events",
            "expression",
            "expression-syntax",
            "glob",
            "invalid-action-reference",
            "invalid-dockerfile",
            "parallel-steps",
            "permissions",
            "shell-name",
            "workflow-call"
        ]
    );
    similar_asserts::assert_eq!(
        actual: go_rule_ids_selecting("shellcheck"),
        expected: Vec::<&str>::new()
    );
}

#[test]
fn the_go_rule_errexit_status_selects_the_errexit_status_rule_of_rshellcheck() {
    let plugin_rule = RuleId::in_namespace(
        &RuleNamespace::new("rshellcheck").unwrap(),
        &RuleId::new("errexit-status").unwrap(),
    );
    let declarations = [RuleDeclaration::new(
        plugin_rule.clone(),
        "description",
        "Step",
        Vec::new(),
        Vec::new(),
    )
    .unwrap()];
    similar_asserts::assert_eq!(
        actual: (
            go_rule_selector("errexit-status", &declarations),
            go_rule_selector("errexit-status", &builtin_rule_set().unwrap().declarations()),
        ),
        expected: (
            Some(SuppressionSelector::GoRule {
                go_rule: "errexit-status".to_owned(),
                checks: vec![RuleCheck::WholeRule { rule: plugin_rule }],
            }),
            None,
        )
    );
}

#[test]
fn the_go_rule_id_glob_selects_the_glob_rule_and_snapshot_version_patterns() {
    let project = workflow_project(indoc! {r#"
            on:
              push:
                branches: ['[]'] # ignore glob
            jobs:
              ignored:
                runs-on: ubuntu-latest
                snapshot:
                  image-name: image
                  version: 'v[0-' # ignore glob
                steps:
                  - run: echo
              kept:
                runs-on: ubuntu-latest
                snapshot:
                  image-name: image
                  version: 'v[9-1]'
                steps:
                  - run: echo
        "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let rules = ["glob", "snapshot-version-pattern", "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: (
            reported(&project, &outcome, &rules),
            suppressed(&project, &outcome, &rules),
        ),
        expected: (
            vec![triple(
                "snapshot-version-pattern",
                "invalid-snapshot-version-pattern",
                "1"
            )],
            vec![
                by_directive("glob", "invalid-filter-pattern", "]"),
                by_directive(
                    "snapshot-version-pattern",
                    "invalid-snapshot-version-pattern",
                    "-"
                ),
            ],
        )
    );
}

#[test]
fn the_go_rule_id_for_misspelled_action_metadata_keys_selects_the_misspelled_key_of_an_input() {
    let project = manifest_project(include_str!(
        "fixtures/misspelled-input-key-under-a-go-directive-action.yml"
    ));
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let rules = [
        "misspelled-action-metadata-key",
        "syntax-check",
        "unused-suppression",
    ];
    similar_asserts::assert_eq!(
        actual: (
            reported(&project, &outcome, &rules),
            suppressed(&project, &outcome, &rules),
        ),
        expected: (
            Vec::new(),
            vec![by_directive(
                "misspelled-action-metadata-key",
                "key-one-edit-from-documented-key",
                "descripton"
            )],
        )
    );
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
    let rules = ["events", "workflow-dispatch-input", "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &rules),
        expected: [
            by_directive("workflow-dispatch-input", "choice-without-options", "a"),
            by_directive("workflow-dispatch-input", "choice-without-options", "b"),
            by_directive("workflow-dispatch-input", "choice-without-options", "c"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &rules),
        expected: [
            triple("events", "schedule-without-entries", "[]"),
            triple(
                "unused-suppression",
                "unused-suppression-selector",
                "# ignore workflow-dispatch-input"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["unused-suppression"]),
        expected: [(
            "unused-suppression",
            "suppression of workflow-dispatch-input matches no diagnostic on this line",
            Some("remove it")
        )]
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
    let rules = ["expression-reference", "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &rules),
        expected: [by_directive(
            "expression-reference",
            "undocumented-event-property",
            "suppressed"
        )]
    );
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &rules),
        expected: [triple(
            "expression-reference",
            "undocumented-event-property",
            "reported"
        )]
    );
}

#[test]
fn a_suppression_stays_unreported_where_its_rule_lacked_the_declared_inputs_of_the_callee() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  call:
                    uses: owner/repository/.github/workflows/build.yml@v1
                    with: # actionlint:ignore workflow-call -- on the uncached call
                      version: 1
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v4
                        with:
                          fetch-depht: 1 # actionlint:ignore unknown-input -- on the uncached action
                      - run: echo # actionlint:ignore unknown-input -- on the run step
            "#},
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
                      - uses: actions/checkout@v4 # actionlint:ignore unknown-input -- in other.yml
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let uncached: Vec<_> = builder
        .uses_sites()
        .into_iter()
        .filter(|site| site.location.document.source() == actionlint_source_text::SourceId::new(0))
        .map(|site| (site.id, site.specification.text.value.clone()))
        .collect();
    for (site, reference) in uncached {
        builder
            .record_unavailable_reference(UnavailableReference {
                site,
                reference,
                reason: ReferenceUnavailability::NotCachedWhileOffline,
            })
            .unwrap();
    }
    let project = builder.build();
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let unused: Vec<(&str, &str)> = of_rules(&outcome.diagnostics, &["unused-suppression"])
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            (
                source.name(),
                source.slice(diagnostic.origin().span).unwrap(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: unused,
        expected: [
            (
                ".github/workflows/ci.yml",
                "# actionlint:ignore unknown-input -- on the run step"
            ),
            (
                ".github/workflows/other.yml",
                "# actionlint:ignore unknown-input -- in other.yml"
            ),
        ]
    );
}
