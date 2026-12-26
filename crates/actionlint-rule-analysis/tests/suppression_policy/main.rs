use indoc::formatdoc;
use indoc::indoc;
mod directives_of_workflows_reached_only_through_calls;
mod findings_on_the_calling_line;
mod findings_under_constant_false_conditions;
mod legacy_rule_names;
mod remote_call_chains;
mod remote_call_site_directives;
mod rules_declared_for_these_tests;
mod selectors_naming_a_code;
mod suppressions_of_rules_that_left_a_location_unchecked;
mod unused_selector_removal;

use actionlint_diagnostic::Completeness;
use actionlint_diagnostic::Diagnostic;
use actionlint_diagnostic::DiagnosticCode;
use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::IncompletenessNote;
use actionlint_diagnostic::Location;
use actionlint_diagnostic::RuleId;
use actionlint_diagnostic::Severity;
use actionlint_diagnostic::UnevaluatedPlace;
use actionlint_glob_matching::FilterPatternKind;
use actionlint_glob_matching::parse_filter_pattern;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ReferenceUnavailability;
use actionlint_project_model::UnavailableReference;
use actionlint_project_model::host_ports::RemoteFileLocation;
use actionlint_project_model::host_ports::RemoteRepository;
use actionlint_project_model::host_ports::RemoteRepositoryHost;
use actionlint_project_model::host_ports::RemoteRevision;
use actionlint_rule_analysis::legacy_rule_names::LegacyRuleNames;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::rule_declarations::DeclaredCodeFamily;
use actionlint_rule_analysis::rule_declarations::RuleDeclaration;
use actionlint_rule_analysis::rule_enablement::RuleEnablement;
use actionlint_rule_analysis::rule_enablement::RuleState;
use actionlint_rule_analysis::rule_selectors::RuleCheck;
use actionlint_rule_analysis::rule_selectors::SuppressionSelector;
use actionlint_rule_analysis::suppression::ConfiguredIgnore;
use actionlint_rule_analysis::suppression::ForbiddenRules;
use actionlint_rule_analysis::suppression::ForbiddenSuppressionReporting;
use actionlint_rule_analysis::suppression::IgnoreLocation;
use actionlint_rule_analysis::suppression::IgnoreLocationDefect;
use actionlint_rule_analysis::suppression::PolicyOutcome;
use actionlint_rule_analysis::suppression::RepositoryRootInSourceNames;
use actionlint_rule_analysis::suppression::SuppressionPermission;
use actionlint_rule_analysis::suppression::SuppressionPolicy;
use actionlint_rule_analysis::suppression::SuppressionSource;
use actionlint_rule_analysis::suppression::UnusedConfiguredIgnoreReporting;
use actionlint_rule_analysis::suppression::apply_policy;
use actionlint_rule_analysis::suppression::suppression_policy_rule_declarations;
use actionlint_source_text::ByteOffset;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::DocumentKind;

use crate::rules_declared_for_these_tests::rules_declared_for_these_tests;

fn file_on_github(repository: &str, path: &str, git_ref: &str) -> RemoteFileLocation {
    let (owner, name) = repository.split_once('/').unwrap();
    RemoteFileLocation {
        revision: RemoteRevision {
            repository: RemoteRepository {
                host: RemoteRepositoryHost::GitHubDotCom,
                owner: owner.to_owned(),
                name: name.to_owned(),
            },
            git_ref: git_ref.to_owned(),
        },
        path: path.to_owned(),
    }
}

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
    outcome_with_legacy_rule_names(project, LegacyRuleNames::default(), policy)
}

fn outcome_with_legacy_rule_names(
    project: &Project,
    legacy_rule_names: LegacyRuleNames,
    policy: &SuppressionPolicy,
) -> PolicyOutcome {
    let rules = rules_declared_for_these_tests();
    let analysis = analyze(project, &rules);
    apply_policy(
        project,
        &rules.declarations(),
        legacy_rule_names,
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
              my.job: # actionlint:ignore job-id-check
            {CLEAN_JOB}  0job: # actionlint-ignore job-id-check -- generated name
            {CLEAN_JOB}  # ignore-next-line job-id-check
              -job:
            {CLEAN_JOB}  __job: # ignore[job-id-check/reserved-job-id, step-id-check]
            {CLEAN_JOB}  .job: # ignore job-id-check
            {CLEAN_JOB}"#
    ));
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let rules = ["job-id-check", "step-id-check", "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &rules),
        expected: [triple(
            "unused-suppression",
            "unused-suppression-selector",
            "# ignore[job-id-check/reserved-job-id, step-id-check]"
        )]
    );
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &rules),
        expected: [
            by_directive("job-id-check", "unexpected-job-id", "my.job"),
            by_directive("job-id-check", "unexpected-job-id", "0job"),
            by_directive("job-id-check", "unexpected-job-id", "-job"),
            by_directive("job-id-check", "reserved-job-id", "__job"),
            by_directive("job-id-check", "unexpected-job-id", ".job"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["unused-suppression"]),
        expected: [(
            "unused-suppression",
            "suppression of step-id-check matches no diagnostic on this line",
            None
        )]
    );
}

#[test]
fn a_finding_that_stands_for_several_places_splits_when_one_of_them_is_suppressed() {
    let findings = |trigger_comment: &str, first_comment: &str, second_comment: &str, ignored| {
        let project = workflow_project(&formatdoc!(
            r#"
                on: push{trigger_comment}
                jobs:
                  grouped-first:{first_comment}
                {CLEAN_JOB}  grouped-second:{second_comment}
                {CLEAN_JOB}"#
        ));
        let configured_ignores = [ignored]
            .into_iter()
            .flatten()
            .map(|job| {
                ignore(
                    whole("grouped-job-check"),
                    IgnoreLocation::new(None, Some(job), None, None).unwrap(),
                )
            })
            .collect();
        let outcome = outcome(
            &project,
            &SuppressionPolicy {
                configured_ignores,
                ..SuppressionPolicy::default()
            },
        );
        let rules = ["grouped-job-check", "unused-suppression"];
        (
            reported(&project, &outcome, &rules),
            suppressed(&project, &outcome, &rules),
        )
    };
    let grouped = |text: &str| triple("grouped-job-check", "grouped-job", text);
    let ignored_by_directive = |text: &str| by_directive("grouped-job-check", "grouped-job", text);
    let directive = " # ignore[grouped-job-check]";
    similar_asserts::assert_eq!(
        actual: findings("", "", "", None),
        expected: (vec![grouped("push")], vec![])
    );
    similar_asserts::assert_eq!(
        actual: findings("", directive, "", None),
        expected: (vec![grouped("grouped-second")], vec![ignored_by_directive("grouped-first")])
    );
    similar_asserts::assert_eq!(
        actual: findings("", directive, directive, None),
        expected: (
            vec![],
            vec![ignored_by_directive("grouped-first"), ignored_by_directive("grouped-second")]
        )
    );
    similar_asserts::assert_eq!(
        actual: findings(directive, "", directive, None),
        expected: (vec![], vec![ignored_by_directive("push")])
    );
    similar_asserts::assert_eq!(
        actual: findings("", "", "", Some("grouped-first")),
        expected: (
            vec![grouped("grouped-second")],
            vec![by_configured_ignore("grouped-job-check", "grouped-job", "grouped-first")]
        )
    );
}

#[test]
fn each_place_is_reported_when_the_finding_for_all_of_them_has_an_invalid_fix() {
    let project = workflow_project(&formatdoc! {"
        name: invalid fix
        on: push
        jobs:
          grouped-first:
        {CLEAN_JOB}  grouped-second:
        {CLEAN_JOB}"});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let grouped = |text: &str| triple("grouped-job-check", "grouped-job", text);
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &["grouped-job-check"]),
        expected: [grouped("grouped-first"), grouped("grouped-second")]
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
                  - run: | # ignore[expression-check]
                      echo ok
                      echo "${{ github.nope }}"
                  - run: |
                      echo "${{ github.nope }}"
        "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let rules = ["expression-check", "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &rules),
        expected: [triple(
            "expression-check",
            "unknown-property",
            "${{ github.nope }}"
        )]
    );
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &rules),
        expected: [by_directive(
            "expression-check",
            "unknown-property",
            "${{ github.nope }}"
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
                - id: 1st # actionlint:ignore step-id-check -- kept for callers
                  run: echo
                  shell: bash
                # actionlint:ignore-next-line step-id-check
                - id: 2nd
                  run: echo
                  shell: bash
                - id: 3rd
                  run: echo
                  shell: bash
        "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let rules = ["step-id-check", "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &rules),
        expected: [triple("step-id-check", "unexpected-step-id", "3rd")]
    );
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &rules),
        expected: [
            by_directive("step-id-check", "unexpected-step-id", "1st"),
            by_directive("step-id-check", "unexpected-step-id", "2nd"),
        ]
    );
}

#[test]
fn unused_directives_are_reported_in_a_manifest() {
    let project = manifest_project(indoc! {r#"
            name: n # ignore[step-id-check]
            description: d
            runs:
              using: composite
              steps:
                - run: echo
                  shell: bash
        "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &["step-id-check", "unused-suppression"]),
        expected: [triple(
            "unused-suppression",
            "unused-suppression-selector",
            "# ignore[step-id-check]"
        )]
    );
}

#[test]
fn text_after_the_closing_bracket_is_reported_at_that_text_and_other_defects_at_the_comment() {
    let project = workflow_project(&formatdoc!(
        r#"
            on: push
            jobs:
              a: # ignore[job-id-check]  reviewed later -- why
            {CLEAN_JOB}  b: # ignore[job-id-check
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
                "# ignore[job-id-check"
            ),
        ]
    );
}

#[test]
fn invalid_directives_are_reported() {
    let project = workflow_project(&formatdoc!(
        r#"
            on: push # actionlint:ignore step-id-chek
            jobs:
              a: # actionlint:ignore job-id-check --
            {CLEAN_JOB}  # actionlint:ignore job-id-check
              b:
            {CLEAN_JOB}  # ignore-next-line job-id-check

              c:
            {CLEAN_JOB}  d: # ignore-next-line job-id-check
            {CLEAN_JOB}  e: # ignore[job-id-check
            {CLEAN_JOB}  f: # ignore[job-id-check] because
            {CLEAN_JOB}  g: # actionlint:ignore job-id-check/no-such-code
            {CLEAN_JOB}  h: # actionlint:suppress job-id-check
            {CLEAN_JOB}  i: # actionlint:ignore
            {CLEAN_JOB}  j: # ignore unknown files
            {CLEAN_JOB}  k: # ignore
            {CLEAN_JOB}  l: # ignore[job-id-check[x]]
            {CLEAN_JOB}"#
    ));
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let invalid = "inline-suppression";
    let expected = [
        (
            invalid,
            "\"step-id-chek\" should be \"step-id-check\"",
            None,
        ),
        (invalid, "the reason after \" -- \" is missing", None),
        (
            invalid,
            "\"actionlint:ignore\" covers only its own line, and this line holds nothing else",
            Some("actionlint:ignore-next-line covers the line below it"),
        ),
        (
            invalid,
            "\"ignore-next-line\" covers the next line, which is blank or a comment",
            Some("put it directly above the line it covers"),
        ),
        (
            invalid,
            "\"ignore-next-line\" must be alone on the line above what it covers",
            None,
        ),
        (invalid, "\"ignore[\" has no closing \"]\"", None),
        (
            invalid,
            "suppression has \"because\" after \"]\"",
            Some("put a reason after \" -- \""),
        ),
        (
            invalid,
            "rule \"job-id-check\" has no diagnostic code \"no-such-code\"",
            None,
        ),
        (
            invalid,
            "\"actionlint:suppress\" is not a suppression directive",
            Some("write ignore RULE, ignore[RULE ...] or ignore-next-line RULE"),
        ),
        (invalid, "this names no rule", None),
        (invalid, "\"ignore[\" has no closing \"]\"", None),
    ];
    similar_asserts::assert_eq!(
        actual: messages(
            &outcome,
            &["job-id-check", "step-id-check", "inline-suppression", "unused-suppression"]
        ),
        expected: expected
    );
}

fn forbidding(reporting: ForbiddenSuppressionReporting) -> SuppressionPolicy {
    SuppressionPolicy {
        permission: SuppressionPermission::Forbidden {
            rules: ForbiddenRules::ListedChecks(vec![RuleCheck::WholeRule {
                rule: RuleId::new("job-id-check").unwrap(),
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
              my.job: # ignore[job-id-check, step-id-check]
            {CLEAN_JOB}"#
    ));
    let rules = [
        "job-id-check",
        "step-id-check",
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
            triple("job-id-check", "unexpected-job-id", "my.job"),
            triple(
                "forbidden-suppression",
                "forbidden-suppression",
                "# ignore[job-id-check, step-id-check]"
            ),
            triple(
                "unused-suppression",
                "unused-suppression-selector",
                "# ignore[job-id-check, step-id-check]"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: messages(&both, &["forbidden-suppression"]),
        expected: [(
            "forbidden-suppression",
            "the suppression policy forbids suppressing job-id-check",
            None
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
                    "# ignore[job-id-check, step-id-check]"
                ),
                triple(
                    "unused-suppression",
                    "unused-suppression-selector",
                    "# ignore[job-id-check, step-id-check]"
                ),
            ],
            vec![by_directive("job-id-check", "unexpected-job-id", "my.job")],
        )
    );
    let quiet = outcome(
        &project,
        &forbidding(ForbiddenSuppressionReporting::KeepFindingWithoutReport),
    );
    similar_asserts::assert_eq!(
        actual: reported(&project, &quiet, &rules),
        expected: [
            triple("job-id-check", "unexpected-job-id", "my.job"),
            triple(
                "unused-suppression",
                "unused-suppression-selector",
                "# ignore[job-id-check, step-id-check]"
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
            "the suppression policy forbids suppressing job-id-check, step-id-check",
            None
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
                whole("job-id-check"),
                IgnoreLocation::new(Some(".github/workflows/*.yml"), None, None, None).unwrap(),
            ),
            ignore(
                SuppressionSelector::OneCode {
                    rule: RuleId::new("step-id-check").unwrap(),
                    code: DiagnosticCode::new("unexpected-step-id").unwrap(),
                },
                IgnoreLocation::new(None, Some("my.job"), Some("First step"), None).unwrap(),
            ),
            ignore(
                whole("step-id-check"),
                IgnoreLocation::new(None, None, None, Some("actions/checkout@v4")).unwrap(),
            ),
            ignore(
                whole("step-id-check"),
                IgnoreLocation::new(Some("other/**"), None, None, None).unwrap(),
            ),
        ],
        enablement: RuleEnablement::defaults_declared_by(
            &rules_declared_for_these_tests().declarations(),
        ),
        ..SuppressionPolicy::default()
    };
    let outcome = outcome(&project, &policy);
    let rules = ["job-id-check", "step-id-check", "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &rules),
        expected: [
            by_configured_ignore("job-id-check", "unexpected-job-id", "my.job"),
            by_configured_ignore("step-id-check", "unexpected-step-id", "1st"),
            by_configured_ignore("step-id-check", "unexpected-step-id", "2nd"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &rules),
        expected: [
            triple("unused-suppression", "unused-configured-ignore", "on"),
            triple("step-id-check", "unexpected-step-id", "3rd"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["unused-suppression"]),
        expected: [(
            "unused-suppression",
            "ignore of step-id-check for file \"other/**\" matches no diagnostic",
            None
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
                  - id: 1st # ignore[step-id-check]
                    run: echo
              my.job:
            {CLEAN_JOB}"#
    ));
    let rules = ["job-id-check", "step-id-check", "unused-suppression"];
    let step_id_check_disabled = SuppressionPolicy {
        enablement: RuleEnablement::every_rule_enabled()
            .with_state(RuleId::new("step-id-check").unwrap(), RuleState::Disabled),
        ..SuppressionPolicy::default()
    };
    similar_asserts::assert_eq!(
        actual: reported(
            &project,
            &outcome(&project, &step_id_check_disabled),
            &rules
        ),
        expected: [triple("job-id-check", "unexpected-job-id", "my.job")]
    );
    let job_id_check_disabled = SuppressionPolicy {
        enablement: RuleEnablement::every_rule_enabled()
            .with_state(RuleId::new("job-id-check").unwrap(), RuleState::Disabled),
        ..SuppressionPolicy::default()
    };
    let enabled = outcome(&project, &job_id_check_disabled);
    similar_asserts::assert_eq!(
        actual: (
            reported(&project, &enabled, &rules),
            suppressed(&project, &enabled, &rules),
        ),
        expected: (
            vec![],
            vec![by_directive(
                "step-id-check",
                "unexpected-step-id",
                "1st"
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
    let rule_id = |text: &str| RuleId::from_text_with_optional_namespace(text).unwrap();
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
    let rules = ["expression-check", "unused-suppression"];
    let at_alias = workflow_project(indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: &script echo "${{ github.nope }}"
                  - run: *script # ignore[expression-check]
        "#});
    let outcome_at_alias = outcome(&at_alias, &SuppressionPolicy::default());
    similar_asserts::assert_eq!(
        actual: reported(&at_alias, &outcome_at_alias, &rules),
        expected: [
            triple(
                "expression-check",
                "unknown-property",
                "${{ github.nope }}"
            ),
            triple(
                "unused-suppression",
                "unused-suppression-selector",
                "# ignore[expression-check]"
            ),
        ]
    );
    let source = at_alias
        .source(actionlint_source_text::SourceId::new(0))
        .unwrap();
    let reported_through: Vec<Vec<Option<&str>>> =
        of_rules(&outcome_at_alias.diagnostics, &["expression-check"])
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
                  - run: &script echo "${{ github.nope }}" # ignore[expression-check]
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
                "expression-check",
                "unknown-property",
                "${{ github.nope }}"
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
              my.job: # ignore[step-id-check]
            {CLEAN_JOB}"#
    ));
    let rules = ["job-id-check", "step-id-check", "unused-suppression"];
    let policy = SuppressionPolicy {
        enablement: RuleEnablement::every_rule_enabled()
            .with_state(
                RuleId::new("job-id-check").unwrap(),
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
            ("job-id-check", Severity::Warning),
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
        expected: [triple("job-id-check", "unexpected-job-id", "my.job")]
    );
    similar_asserts::assert_eq!(
        actual: policy
            .enablement
            .configured_states()
            .map(|(rule, _)| rule.to_string())
            .collect::<Vec<_>>(),
        expected: ["job-id-check", "unused-suppression"]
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
              - id: 3rd
                run: echo test
    "#});
    let rules = ["expression-check", "step-id-check"];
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
            severity_of("expression-as-timeout", "${{ github.sha }}", Severity::Error),
            severity_of("expression-as-timeout", "${{ github.ref }}", Severity::Warning),
            severity_of(
                "unexpected-step-id",
                "3rd",
                Severity::Information
            ),
        ]
    );
    let configured = SuppressionPolicy {
        enablement: RuleEnablement::every_rule_enabled()
            .with_code_state(
                RuleId::new("expression-check").unwrap(),
                DiagnosticCode::new("expression-as-timeout").unwrap(),
                RuleState::EnabledWithSeverity(Severity::Information),
            )
            .with_code_state(
                RuleId::new("step-id-check").unwrap(),
                DiagnosticCode::new("unexpected-step-id").unwrap(),
                RuleState::EnabledWithSeverity(Severity::Error),
            ),
        ..SuppressionPolicy::default()
    };
    similar_asserts::assert_eq!(
        actual: severities(&configured),
        expected: [
            severity_of("expression-as-timeout", "${{ github.sha }}", Severity::Information),
            severity_of("expression-as-timeout", "${{ github.ref }}", Severity::Information),
            severity_of(
                "unexpected-step-id",
                "3rd",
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
    let rules = rules_declared_for_these_tests();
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
        LegacyRuleNames::default(),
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
        whole("job-id-check"),
        IgnoreLocation::new(None, Some("never"), None, None).unwrap(),
    );
    let rules = ["job-id-check", "unused-suppression"];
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
        whole("job-id-check"),
        IgnoreLocation::new(Some(".github/workflows/*.yml"), None, None, None).unwrap(),
    );
    let rules = ["job-id-check"];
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
    let unexpected_job_id = triple("job-id-check", "unexpected-job-id", "my.job");
    similar_asserts::assert_eq!(
        actual: outcomes,
        expected: [
            (
                Some("checkout"),
                vec![],
                vec![(unexpected_job_id.clone(), "configured ignore")],
            ),
            (None, vec![unexpected_job_id.clone()], vec![]),
            (Some("elsewhere"), vec![unexpected_job_id], vec![]),
        ]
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
                    with: # actionlint:ignore workflow-call-check -- on the uncached call
                      version: 1
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v4
                        with:
                          fetch-depht: 1 # actionlint:ignore action-call-check -- on the uncached action
                      - run: echo # actionlint:ignore action-call-check -- on the run step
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
                      - uses: actions/checkout@v4 # actionlint:ignore action-call-check -- in other.yml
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
                "# actionlint:ignore action-call-check -- on the run step"
            ),
            (
                ".github/workflows/other.yml",
                "# actionlint:ignore action-call-check -- in other.yml"
            ),
        ]
    );
}

#[test]
fn the_suppression_policy_declares_its_three_rules_with_their_codes() {
    let declared: Vec<(String, Vec<String>)> = suppression_policy_rule_declarations()
        .unwrap()
        .iter()
        .map(|declaration| {
            (
                declaration.id().to_string(),
                declaration
                    .codes()
                    .iter()
                    .map(|declared| declared.code.to_string())
                    .collect(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: declared,
        expected: [
            (
                "inline-suppression".to_owned(),
                vec!["invalid-suppression-directive".to_owned()]
            ),
            (
                "unused-suppression".to_owned(),
                vec![
                    "unused-suppression-selector".to_owned(),
                    "unused-configured-ignore".to_owned()
                ]
            ),
            (
                "forbidden-suppression".to_owned(),
                vec!["forbidden-suppression".to_owned()]
            ),
        ]
    );
}
