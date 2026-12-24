use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::{Blocking, Location};
use actionlint_project_model::{
    Action, ActionDeclaration, ActionIdentity, DocumentKind, DocumentRole, Project, ProjectBuilder,
    UsesResolution, UsesSiteId,
};
use actionlint_suppression_policy::{
    PolicyOutcome, SuppressionPolicy, SuppressionSource, apply_policy,
};
use actionlint_workflow_documents::model::{ActionHost, RepositoryReference};
use indoc::{formatdoc, indoc};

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
    let rules = builtin_rule_set().unwrap();
    let analysis = analyze(project, &rules);
    apply_policy(
        project,
        &rules.declarations(),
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
    reported_through: Vec<String>,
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
            reported_through: diagnostic
                .reported_through()
                .iter()
                .map(|call| text_at(project, *call))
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
            format!("github.com/octo-org/shared/action.yml@{REMOTE_COMMIT}"),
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
fn a_directive_on_one_call_of_a_remote_action_removes_that_call_from_the_remote_finding() {
    let rule = "container-action-runner";
    let code = "container-action-on-runner-without-linux";
    let call_by_tag = "octo-org/shared@v1".to_owned();
    let call_by_commit = format!("octo-org/shared@{REMOTE_COMMIT}");
    let container_step_reported_through = |calls: &[&String]| ReportedFinding {
        code: code.to_owned(),
        text_at_origin: "docker://alpine:3".to_owned(),
        reported_through: calls.iter().map(|call| (*call).clone()).collect(),
        blocking: Blocking::BlocksTheCheck,
    };
    for (comment_on_the_call_by_tag, comment_on_the_call_by_commit, reported, suppressed) in [
        (
            "",
            "",
            vec![container_step_reported_through(&[
                &call_by_tag,
                &call_by_commit,
            ])],
            Vec::new(),
        ),
        (
            " # ignore[container-action-runner]",
            "",
            vec![container_step_reported_through(&[&call_by_commit])],
            Vec::new(),
        ),
        (
            " # ignore[container-action-runner]",
            " # actionlint-ignore container-action-runner -- tracked upstream",
            Vec::new(),
            vec![SuppressedFinding {
                code: code.to_owned(),
                suppressing_comment: "# ignore[container-action-runner]".to_owned(),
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
            format!("github.com/octo-org/shared/.github/workflows/caller.yml@{REMOTE_COMMIT}"),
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
            format!("github.com/octo-org/shared/.github/workflows/called.yml@{REMOTE_COMMIT}"),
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
    let rule = "workflow-call";
    let code = "input-value-does-not-match-input-type";
    let call_by_tag = "octo-org/shared/.github/workflows/caller.yml@v1".to_owned();
    let call_by_commit = format!("octo-org/shared/.github/workflows/caller.yml@{REMOTE_COMMIT}");
    let wrong_input_type_reported_through = |calls: &[&String]| ReportedFinding {
        code: code.to_owned(),
        text_at_origin: "bananas".to_owned(),
        reported_through: calls.iter().map(|call| (*call).clone()).collect(),
        blocking: Blocking::BlocksTheCheck,
    };
    for (comment_on_the_call_by_tag, comment_on_the_call_by_commit, reported, suppressed) in [
        (
            "",
            "",
            vec![wrong_input_type_reported_through(&[
                &call_by_tag,
                &call_by_commit,
            ])],
            Vec::new(),
        ),
        (
            " # ignore[workflow-call]",
            "",
            vec![wrong_input_type_reported_through(&[&call_by_commit])],
            Vec::new(),
        ),
        (
            " # ignore[workflow-call]",
            " # ignore[workflow-call/input-value-does-not-match-input-type]",
            Vec::new(),
            vec![SuppressedFinding {
                code: code.to_owned(),
                suppressing_comment: "# ignore[workflow-call]".to_owned(),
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
