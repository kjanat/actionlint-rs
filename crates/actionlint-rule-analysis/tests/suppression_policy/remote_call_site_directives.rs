use actionlint_diagnostic::Blocking;
use actionlint_diagnostic::Location;
use actionlint_project_model::Action;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::ActionIdentity;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::UsesSiteId;
use actionlint_rule_analysis::legacy_rule_names::LegacyRuleNames;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::suppression::PolicyOutcome;
use actionlint_rule_analysis::suppression::SuppressionPolicy;
use actionlint_rule_analysis::suppression::SuppressionSource;
use actionlint_rule_analysis::suppression::apply_policy;
use actionlint_workflow_documents::model::ActionHost;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model::RepositoryReference;
use indoc::formatdoc;
use indoc::indoc;

use crate::file_on_github;
use crate::rules_declared_for_these_tests::rules_declared_for_these_tests;

const REMOTE_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn resolve_each_uses_that_names(
    builder: &mut ProjectBuilder,
    uses: &str,
    resolution: UsesResolution,
) {
    let sites: Vec<UsesSiteId> = builder
        .uses_sites()
        .into_iter()
        .filter(|site| site.specification.text.value == uses)
        .map(|site| site.id)
        .collect();
    assert_ne!(sites, Vec::new(), "no uses names {uses}");
    for site in sites {
        builder.resolve_uses(site, resolution).unwrap();
    }
}

fn policy_outcome(project: &Project) -> PolicyOutcome {
    let rules = rules_declared_for_these_tests();
    let analysis = analyze(project, &rules);
    apply_policy(
        project,
        &rules.declarations(),
        LegacyRuleNames::default(),
        analysis.diagnostics,
        &analysis.completeness,
        &SuppressionPolicy::default(),
    )
    .unwrap()
}

fn text_at(project: &Project, location: Location) -> String {
    project
        .source(location.source)
        .unwrap()
        .slice(location.span)
        .unwrap()
        .to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReportedFinding {
    code: String,
    text_at_origin: String,
    texts_found_inside: Vec<String>,
    blocking: Blocking,
}

fn reported_findings_of_rule(
    project: &Project,
    outcome: &PolicyOutcome,
    rule: &str,
) -> Vec<ReportedFinding> {
    outcome
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == rule)
        .map(|diagnostic| ReportedFinding {
            code: diagnostic.code().to_string(),
            text_at_origin: text_at(project, diagnostic.origin()),
            texts_found_inside: diagnostic
                .found_inside()
                .iter()
                .map(|place| text_at(project, *place))
                .collect(),
            blocking: diagnostic.blocking(),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SuppressedFinding {
    code: String,
    suppressing_comment: String,
}

fn suppressed_findings_of_rule(
    project: &Project,
    outcome: &PolicyOutcome,
    rule: &str,
) -> Vec<SuppressedFinding> {
    outcome
        .suppressed
        .iter()
        .filter(|suppressed| suppressed.diagnostic.rule().as_str() == rule)
        .map(|suppressed| SuppressedFinding {
            code: suppressed.diagnostic.code().to_string(),
            suppressing_comment: match &suppressed.suppression {
                SuppressionSource::InlineDirective { comment } => text_at(project, *comment),
                SuppressionSource::ConfiguredIgnore { .. } => {
                    panic!("{:?}", suppressed.suppression)
                }
            },
        })
        .collect()
}

fn two_windows_jobs_that_call_a_remote_action_with_a_container_step(
    comment_on_the_call_by_tag: &str,
    comment_on_the_call_by_commit: &str,
) -> Project {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            formatdoc!(
                r#"
                    on: push
                    permissions: {{}}
                    jobs:
                      first:
                        runs-on: windows-latest
                        steps:
                          - uses: octo-org/shared@v1{comment_on_the_call_by_tag}
                      second:
                        runs-on: windows-latest
                        steps:
                          - uses: octo-org/shared@{REMOTE_COMMIT}{comment_on_the_call_by_commit}
                "#
            ),
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let manifest = builder
        .add_remote_document(
            &file_on_github("octo-org/shared", "action.yml", REMOTE_COMMIT),
            indoc! {r#"
                name: Docker step
                description: Run a container
                runs:
                  using: composite
                  steps:
                    - uses: docker://alpine:3
            "#},
            DocumentKind::ActionManifest,
            DocumentRole::ActionReferencedByUses,
        )
        .unwrap();
    let action = builder
        .add_action(Action {
            identity: ActionIdentity::Repository(RepositoryReference {
                host: ActionHost::DefaultHost,
                owner: "octo-org".to_owned(),
                repository: "shared".to_owned(),
                subpath: None,
                git_ref: Some(REMOTE_COMMIT.to_owned()),
            }),
            declaration: ActionDeclaration::ManifestFile { manifest },
        })
        .unwrap();
    for uses in [
        "octo-org/shared@v1".to_owned(),
        format!("octo-org/shared@{REMOTE_COMMIT}"),
    ] {
        resolve_each_uses_that_names(&mut builder, &uses, UsesResolution::Action(action));
    }
    builder.build()
}

#[test]
fn a_directive_on_one_call_of_a_remote_action_removes_the_finding_of_that_line() {
    let rule = "action-call-check";
    let code = "container-image";
    let call_by_tag = "octo-org/shared@v1".to_owned();
    let call_by_commit = format!("octo-org/shared@{REMOTE_COMMIT}");
    let container_step_reported_at = |call: &String| ReportedFinding {
        code: code.to_owned(),
        text_at_origin: call.clone(),
        texts_found_inside: vec!["docker://alpine:3".to_owned()],
        blocking: Blocking::BlocksTheCheck,
    };
    for (comment_on_the_call_by_tag, comment_on_the_call_by_commit, reported, suppressed) in [
        (
            "",
            "",
            vec![
                container_step_reported_at(&call_by_tag),
                container_step_reported_at(&call_by_commit),
            ],
            Vec::new(),
        ),
        (
            " # ignore[action-call-check]",
            "",
            vec![container_step_reported_at(&call_by_commit)],
            Vec::new(),
        ),
        (
            " # ignore[action-call-check]",
            " # actionlint-ignore action-call-check -- tracked upstream",
            Vec::new(),
            vec![SuppressedFinding {
                code: code.to_owned(),
                suppressing_comment: "# ignore[action-call-check]".to_owned(),
            }],
        ),
    ] {
        let project = two_windows_jobs_that_call_a_remote_action_with_a_container_step(
            comment_on_the_call_by_tag,
            comment_on_the_call_by_commit,
        );
        let outcome = policy_outcome(&project);
        similar_asserts::assert_eq!(
            actual: reported_findings_of_rule(&project, &outcome, rule),
            expected: reported,
            "{comment_on_the_call_by_tag:?} {comment_on_the_call_by_commit:?}"
        );
        similar_asserts::assert_eq!(
            actual: suppressed_findings_of_rule(&project, &outcome, rule),
            expected: suppressed,
            "{comment_on_the_call_by_tag:?} {comment_on_the_call_by_commit:?}"
        );
    }
}

fn two_jobs_that_call_a_remote_workflow_with_a_wrong_input_type(
    comment_on_the_call_by_tag: &str,
    comment_on_the_call_by_commit: &str,
) -> Project {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            formatdoc!(
                r#"
                    on: push
                    permissions: {{}}
                    jobs:
                      first:
                        uses: octo-org/shared/.github/workflows/caller.yml@v1{comment_on_the_call_by_tag}
                      second:
                        uses: octo-org/shared/.github/workflows/caller.yml@{REMOTE_COMMIT}{comment_on_the_call_by_commit}
                "#
            ),
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let caller = builder
        .add_remote_document(
            &file_on_github(
                "octo-org/shared",
                ".github/workflows/caller.yml",
                REMOTE_COMMIT,
            ),
            indoc! {r#"
                on:
                  workflow_call:
                permissions: {}
                jobs:
                  call:
                    uses: ./.github/workflows/called.yml
                    with:
                      qty: bananas
            "#},
            DocumentKind::Workflow,
            DocumentRole::ReusableWorkflowReferencedByUses,
        )
        .unwrap();
    let called = builder
        .add_remote_document(
            &file_on_github(
                "octo-org/shared",
                ".github/workflows/called.yml",
                REMOTE_COMMIT,
            ),
            indoc! {r#"
                on:
                  workflow_call:
                    inputs:
                      qty:
                        type: number
                permissions: {}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo build
            "#},
            DocumentKind::Workflow,
            DocumentRole::ReusableWorkflowReferencedByUses,
        )
        .unwrap();
    for uses in [
        "octo-org/shared/.github/workflows/caller.yml@v1".to_owned(),
        format!("octo-org/shared/.github/workflows/caller.yml@{REMOTE_COMMIT}"),
    ] {
        resolve_each_uses_that_names(
            &mut builder,
            &uses,
            UsesResolution::ReusableWorkflow(caller),
        );
    }
    resolve_each_uses_that_names(
        &mut builder,
        "./.github/workflows/called.yml",
        UsesResolution::ReusableWorkflow(called),
    );
    builder.build()
}

#[test]
fn a_directive_on_one_call_of_a_remote_workflow_leaves_the_other_call_blocking() {
    let rule = "workflow-call-check";
    let code = "text-input-value";
    let call_by_tag = "octo-org/shared/.github/workflows/caller.yml@v1".to_owned();
    let call_by_commit = format!("octo-org/shared/.github/workflows/caller.yml@{REMOTE_COMMIT}");
    let wrong_input_type_reported_at = |call: &String| ReportedFinding {
        code: code.to_owned(),
        text_at_origin: call.clone(),
        texts_found_inside: vec!["bananas".to_owned()],
        blocking: Blocking::BlocksTheCheck,
    };
    for (comment_on_the_call_by_tag, comment_on_the_call_by_commit, reported, suppressed) in [
        (
            "",
            "",
            vec![
                wrong_input_type_reported_at(&call_by_tag),
                wrong_input_type_reported_at(&call_by_commit),
            ],
            Vec::new(),
        ),
        (
            " # ignore[workflow-call-check]",
            "",
            vec![wrong_input_type_reported_at(&call_by_commit)],
            Vec::new(),
        ),
        (
            " # ignore[workflow-call-check]",
            " # ignore[workflow-call-check/text-input-value]",
            Vec::new(),
            vec![SuppressedFinding {
                code: code.to_owned(),
                suppressing_comment: "# ignore[workflow-call-check]".to_owned(),
            }],
        ),
    ] {
        let project = two_jobs_that_call_a_remote_workflow_with_a_wrong_input_type(
            comment_on_the_call_by_tag,
            comment_on_the_call_by_commit,
        );
        let outcome = policy_outcome(&project);
        similar_asserts::assert_eq!(
            actual: reported_findings_of_rule(&project, &outcome, rule),
            expected: reported,
            "{comment_on_the_call_by_tag:?} {comment_on_the_call_by_commit:?}"
        );
        similar_asserts::assert_eq!(
            actual: suppressed_findings_of_rule(&project, &outcome, rule),
            expected: suppressed,
            "{comment_on_the_call_by_tag:?} {comment_on_the_call_by_commit:?}"
        );
    }
}
