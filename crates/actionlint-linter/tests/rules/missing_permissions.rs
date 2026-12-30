use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::Severity;
use actionlint_linter::analysis::analyze;
use actionlint_linter::rules::builtin_rule_set;
use actionlint_semantic::Project;
use indoc::formatdoc;

use crate::common::ProjectFixture;
use crate::common::applied_fix;
use crate::common::applied_workflow_fixes;
use crate::common::findings;
use crate::common::workflow_findings;

const RULE: &str = "missing-permissions";

fn project_with(workflow: &str) -> Project {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", workflow);
    fixture.build()
}

/// The reported text of each finding with its help text.
fn help_texts(project: &Project) -> Vec<(String, String)> {
    findings(project, RULE)
        .into_iter()
        .map(|finding| (finding.text, finding.help.unwrap_or_default()))
        .collect()
}

/// The reported text of each finding with the permissions between the braces of its help text.
fn certain_permissions(project: &Project) -> Vec<(String, String)> {
    help_texts(project)
        .into_iter()
        .map(|(job, help)| {
            let permissions = help
                .split_once('{')
                .and_then(|(_, rest)| rest.split_once('}'))
                .map_or("", |(permissions, _)| permissions);
            (job, permissions.to_owned())
        })
        .collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(job, text)| ((*job).to_owned(), (*text).to_owned()))
        .collect()
}

/// The cases follow the Go implementation, which reports each job of the workflow.
///
/// - [`missing-permissions.go`, lines 40 to 76][go-rule]
///
/// [go-rule]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/checking/rules/security/missing-permissions.go#L40-L76
#[test]
fn job_or_workflow_declaration_covers_job() {
    let jobs_with_findings = |trigger: &str, workflow_permissions: &str, job_permissions: &str| {
        let workflow = formatdoc! {"
            on: {trigger}
            {workflow_permissions}
            jobs:
              steps:
                {job_permissions}
                runs-on: ubuntu-latest
                steps: [{{run: echo ok}}]
              call:
                {job_permissions}
                uses: example/repository/.github/workflows/build.yml@main
        "};
        workflow_findings(&workflow, RULE)
            .into_iter()
            .map(|finding| finding.text)
            .collect::<Vec<_>>()
    };
    for permissions in [
        "permissions: {}",
        "permissions: read-all",
        "permissions: write-all",
        "permissions: {contents: read}",
    ] {
        similar_asserts::assert_eq!(actual: jobs_with_findings("push", permissions, ""), expected: [""; 0]);
        similar_asserts::assert_eq!(actual: jobs_with_findings("push", "", permissions), expected: [""; 0]);
    }
    for (trigger, reported) in [
        ("push", &["jobs"][..]),
        ("workflow_dispatch", &["jobs"]),
        ("[workflow_call, push]", &["jobs"]),
        ("workflow_call", &[]),
        ("{workflow_call: {}}", &[]),
        ("{}", &[]),
        ("", &[]),
    ] {
        similar_asserts::assert_eq!(
            actual: jobs_with_findings(trigger, "", ""),
            expected: reported,
            "{trigger}"
        );
    }
}

#[test]
fn missing_declaration_warning_names_job_or_every_job() {
    let severities_and_messages = |workflow: &str| -> Vec<(Severity, String)> {
        analyze(&project_with(workflow), &builtin_rule_set().unwrap())
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.rule().as_str() == RULE)
            .map(|diagnostic| (diagnostic.severity(), diagnostic.message().to_owned()))
            .collect()
    };
    let warning = |message: &str| (Severity::Warning, message.to_owned());
    similar_asserts::assert_eq!(
        actual: severities_and_messages(include_str!(
            "fixtures/missing_permissions/one-job-with-a-complete-list-workflow.yml"
        )),
        expected: [warning(
            "job \"build\" doesn't set permissions, so the token gets the repository default"
        )]
    );
    similar_asserts::assert_eq!(
        actual: severities_and_messages(include_str!(
            "fixtures/missing_permissions/complete-lists-in-every-job-workflow.yml"
        )),
        expected: [warning(
            "no job sets permissions, so every token gets the repository default"
        )]
    );
    similar_asserts::assert_eq!(
        actual: severities_and_messages(include_str!(
            "fixtures/missing_permissions/caller-of-reusable-workflows-workflow.yml"
        ))
        .first(),
        expected: Some(&warning(
            "job \"permissions-of-each-job\" doesn't set permissions, so the called workflow gets up to the repository default"
        ))
    );
}

#[test]
fn known_action_job_gets_complete_permission_list() {
    let expected = [
        ("setup-only", ""),
        ("skipped-steps", ""),
        ("checkout", "contents: read"),
        ("checkout-with-another-token", ""),
        ("checkout-of-the-wiki", "contents: read"),
        ("checkout-of-the-pull-request", "contents: read"),
        (
            "checkout-of-another-repository-beside-the-own",
            "contents: read",
        ),
        (
            "codeql",
            "actions: read, contents: read, security-events: write",
        ),
        (
            "upload-sarif",
            "actions: read, contents: read, security-events: write",
        ),
        (
            "release-please",
            "contents: write, issues: write, pull-requests: write",
        ),
        ("ruby-without-an-install", ""),
        ("pnpm-without-an-install", ""),
        (
            "pull-request-with-one-token",
            "contents: write, pull-requests: write",
        ),
        ("pages", "id-token: write, pages: write"),
        (
            "stale",
            "actions: write, contents: write, issues: write, pull-requests: write",
        ),
        ("paths-filter", "pull-requests: read"),
        ("aws-role", "id-token: write"),
        ("aws-key", ""),
        ("pypi-with-a-password", ""),
        (
            "dependency-review-with-a-comment",
            "contents: read, pull-requests: write",
        ),
        ("dependency-review-without-a-comment", "contents: read"),
        ("artifact-of-another-run", "actions: read"),
        ("release-with-another-token", ""),
        ("release-with-the-token-of-an-env", "contents: write"),
        (
            "commit-with-the-credentials-of-the-checkout",
            "contents: write",
        ),
        ("commit-without-credentials", "contents: read"),
        (
            "changesets-without-a-script",
            "contents: write, pull-requests: write",
        ),
        (
            "category-with-a-text",
            "contents: write, discussions: write",
        ),
        ("login-on-another-registry", ""),
        ("service-without-the-token", ""),
    ]
    .map(|(job, permissions)| {
        (
            job.to_owned(),
            format!("add permissions: {{{permissions}}} to this job or the workflow"),
        )
    });
    similar_asserts::assert_eq!(
        actual: help_texts(&project_with(include_str!(
            "fixtures/missing_permissions/jobs-of-known-actions-workflow.yml"
        ))),
        expected: expected
    );
}

#[test]
fn open_ended_job_gets_certain_permissions_without_fix() {
    let workflow =
        include_str!("fixtures/missing_permissions/jobs-with-an-incomplete-list-workflow.yml");
    similar_asserts::assert_eq!(
        actual: help_texts(&project_with(workflow)),
        expected: pairs(&[
            ("script", "add permissions to this job or the workflow for what its scripts may need"),
            ("script-after-a-checkout", "the job needs at least permissions: {contents: read}, and its scripts may need more"),
            ("python-script", "add permissions to this job or the workflow for what its scripts may need"),
            ("unknown-action", "the job needs at least permissions: {contents: read}, and \"actions/github-script\" may need more"),
            ("container-image", "add permissions to this job or the workflow for what \"docker://alpine:3\" may need"),
            ("five-unknown-actions-and-a-script", "the job needs at least permissions: {contents: read}, and its scripts, \"example/a\", \"example/b/sub\", \"example/c\" and 2 others may need more"),
            ("checkout-of-a-named-repository", "add permissions to this job or the workflow for what \"actions/checkout\" may need"),
            ("checkout-with-a-token-that-can-be-missing", "add permissions to this job or the workflow for what \"actions/checkout\" may need"),
            ("another-token-in-the-environment", "add permissions to this job or the workflow for what \"softprops/action-gh-release\" may need"),
            ("inputs-from-an-expression", "add permissions to this job or the workflow for what \"actions/labeler\" may need"),
            ("input-that-an-expression-decides", "the job needs at least permissions: {pages: read}, and \"actions/configure-pages\" may need more"),
            ("four-unknown-actions", "add permissions to this job or the workflow for what \"example/a\", \"example/b\", \"example/c\" and 1 other may need"),
            ("image-build-after-a-login-on-two-registries", "add permissions to this job or the workflow for what \"aws-actions/amazon-ecr-login\", \"docker/build-push-action\" and \"docker/login-action\" may need"),
            ("login-with-a-list-of-registries", "add permissions to this job or the workflow for what \"docker/login-action\" may need"),
            ("commit-after-checkouts-with-two-tokens", "the job needs at least permissions: {contents: read}, and \"stefanzweifel/git-auto-commit-action\" may need more"),
            ("login-on-ghcr", "add permissions to this job or the workflow for what \"docker/login-action\" may need"),
            ("login-with-open-id-connect", "add permissions to this job or the workflow for what \"docker/login-action\" may need"),
            ("registry-from-an-expression", "add permissions to this job or the workflow for what \"docker/login-action\" may need"),
            ("changesets-with-a-script", "the job needs at least permissions: {contents: write, pull-requests: write}, and \"changesets/action\" may need more"),
            ("changesets-with-a-script-for-the-version", "the job needs at least permissions: {contents: write, pull-requests: write}, and \"changesets/action\" may need more"),
            ("release-draft-on-a-pull-request", "the job needs at least permissions: {contents: write, pull-requests: read}, and \"release-drafter/release-drafter\" may need more"),
            ("labeler", "the job needs at least permissions: {contents: read, pull-requests: write}, and \"actions/labeler\" may need more"),
            ("dependency-review-with-a-configuration-file", "the job needs at least permissions: {contents: read}, and \"actions/dependency-review-action\" may need more"),
            ("codeql-with-packs", "the job needs at least permissions: {actions: read, contents: read, security-events: write}, and \"github/codeql-action/init\" may need more"),
            ("codeql-build-with-the-token", "the job needs at least permissions: {actions: read, contents: read, security-events: write}, and \"github/codeql-action/autobuild\" may need more"),
            ("codeql-analysis-that-builds-with-the-token", "the job needs at least permissions: {actions: read, contents: read, security-events: write}, and \"github/codeql-action/analyze\" may need more"),
            ("lint-of-go-with-the-token", "the job needs at least permissions: {contents: read}, and \"golangci/golangci-lint-action\" may need more"),
            ("ruby-with-an-install", "add permissions to this job or the workflow for what \"ruby/setup-ruby\" may need"),
            ("pnpm-with-an-install", "add permissions to this job or the workflow for what \"pnpm/action-setup\" may need"),
            ("pull-request-with-another-token-for-the-branch", "the job needs at least permissions: {pull-requests: write}, and \"peter-evans/create-pull-request\" may need more"),
            ("pull-request-with-the-job-token-for-the-branch", "add permissions to this job or the workflow for what \"peter-evans/create-pull-request\" may need"),
            ("password-that-can-be-empty", "add permissions to this job or the workflow for what \"pypa/gh-action-pypi-publish\" may need"),
            ("key-that-can-be-empty", "add permissions to this job or the workflow for what \"jamesives/github-pages-deploy-action\" may need"),
            ("category-that-can-be-empty", "the job needs at least permissions: {contents: write}, and \"softprops/action-gh-release\" may need more"),
            ("role-that-can-be-empty", "add permissions to this job or the workflow for what \"aws-actions/configure-aws-credentials\" may need"),
            ("role-with-earlier-credentials", "add permissions to this job or the workflow for what \"aws-actions/configure-aws-credentials\" may need"),
            ("managed-identity", "add permissions to this job or the workflow for what \"azure/login\" may need"),
            ("commit-after-a-checkout-with-a-key-that-can-be-empty", "the job needs at least permissions: {contents: read}, and \"stefanzweifel/git-auto-commit-action\" may need more"),
            ("service-with-the-token", "the job needs at least permissions: {contents: read}, and its containers may need more"),
            ("service-behind-an-alias", "add permissions to this job or the workflow for what its containers may need"),
            ("service-with-an-alias-on-the-next-line", "add permissions to this job or the workflow for what its containers may need"),
            ("container-behind-an-alias", "add permissions to this job or the workflow for what its containers may need"),
            ("container-with-the-token", "add permissions to this job or the workflow for what its containers may need"),
            ("called-workflow", "add permissions to this job or the workflow for what \"example/repository/.github/workflows/build.yml\" may need"),
        ])
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(workflow, RULE), expected: []);
}

#[test]
fn pull_request_actions_depend_on_events() {
    let workflow =
        include_str!("fixtures/missing_permissions/jobs-without-a-pull-request-event-workflow.yml");
    similar_asserts::assert_eq!(
        actual: help_texts(&project_with(workflow)),
        expected: pairs(&[
            (
                "release-draft",
                "add permissions: {contents: write, pull-requests: read} to this job or the workflow",
            ),
            ("paths-filter", "add permissions: {} to this job or the workflow"),
        ])
    );
}

#[test]
fn caller_secret_or_event_leaves_list_incomplete() {
    let workflow =
        include_str!("fixtures/missing_permissions/workflow-with-another-caller-workflow.yml");
    similar_asserts::assert_eq!(
        actual: help_texts(&project_with(workflow)),
        expected: pairs(&[
            ("secret-from-a-caller", "add permissions to this job or the workflow for what \"softprops/action-gh-release\" may need"),
            ("own-job-token", "add permissions: {contents: write} to this job or the workflow"),
            ("event-of-a-caller", "add permissions to this job or the workflow for what \"dorny/paths-filter\" may need"),
        ])
    );
}

#[test]
fn gh_command_adds_endpoint_permission_in_own_repository() {
    similar_asserts::assert_eq!(
        actual: certain_permissions(&project_with(include_str!(
            "fixtures/missing_permissions/scripts-with-gh-workflow.yml"
        ))),
        expected: pairs(&[
            ("release", "contents: write"),
            ("pull-request", "pull-requests: write"),
            (
                "checks-of-a-pull-request",
                "actions: read, checks: read, pull-requests: read, statuses: read",
            ),
            ("attestation", "attestations: read"),
            ("address-of-the-own-repository", "issues: read"),
            ("address-in-another-option", "issues: write"),
            ("in-a-function-and-a-substitution", "actions: read, issues: write"),
            ("matrix-of-shells", "issues: write"),
            ("token-before-the-command", "issues: write"),
            ("own-repository-in-a-variable", "issues: write"),
            ("token-for-open-id-connect", "id-token: write"),
            ("runs-of-one-workflow", "actions: read"),
            ("outside-the-table", ""),
            ("without-the-usual-request", ""),
            ("another-repository", ""),
            ("another-repository-in-a-variable", ""),
            ("another-repository-in-the-workspace", "actions: read"),
            ("after-another-remote", ""),
            ("after-a-remote-in-the-configuration", ""),
            ("after-another-default-repository", ""),
            ("after-a-fork", ""),
            ("after-a-clone", ""),
            ("another-token-in-an-env", ""),
            ("another-token-in-the-script", ""),
            ("a-wrapper-without-the-variables", ""),
            ("another-directory", ""),
            ("another-token-from-an-earlier-step", ""),
            ("variables-from-an-expression", ""),
            ("a-shell-without-a-reader", ""),
            ("a-script-with-a-syntax-error", ""),
        ])
    );
}

#[test]
fn git_push_with_job_token_adds_contents_write() {
    similar_asserts::assert_eq!(
        actual: certain_permissions(&project_with(include_str!(
            "fixtures/missing_permissions/scripts-with-git-workflow.yml"
        ))),
        expected: pairs(&[
            ("push", "contents: write"),
            ("push-to-the-wiki", "contents: write"),
            ("push-with-the-token-in-the-address", "contents: write"),
            ("push-with-the-token-in-the-remote", "contents: write"),
            ("fetch", "contents: read"),
            ("push-without-credentials", "contents: read"),
            ("push-with-a-key", "contents: read"),
            ("push-with-another-token", "contents: read"),
            ("push-of-another-clone", "contents: read"),
            ("push-to-the-own-address", "contents: write"),
            ("push-to-another-address", "contents: read"),
            ("push-to-another-remote", "contents: read"),
            ("push-in-another-directory", "contents: read"),
            ("push-after-a-change-of-the-remote", "contents: read"),
            ("push-after-a-change-of-the-configuration", "contents: read"),
        ])
    );
}

#[test]
fn ghcr_push_or_pull_with_job_token_adds_packages() {
    similar_asserts::assert_eq!(
        actual: certain_permissions(&project_with(include_str!(
            "fixtures/missing_permissions/scripts-with-a-container-registry-workflow.yml"
        ))),
        expected: pairs(&[
            ("push", "packages: write"),
            ("build-with-a-push", "packages: write"),
            ("build-with-a-push-and-a-joined-option", "packages: write"),
            ("chart", "packages: write"),
            ("pull", "packages: read"),
            ("push-after-the-login-of-an-action", "packages: write"),
            ("login-only", ""),
            ("push-to-another-registry", ""),
            ("image-from-a-variable", "id-token: write"),
            ("push-after-a-login-with-another-token", ""),
            ("push-after-a-login-on-a-registry-from-a-variable", ""),
            ("login-with-another-token", ""),
        ])
    );
}

#[test]
fn repository_composite_steps_count_for_caller() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("fixtures/missing_permissions/caller-of-local-actions-workflow.yml"),
    );
    for (name, manifest) in [
        (
            "known-steps",
            include_str!("fixtures/missing_permissions/known-steps-action.yml"),
        ),
        (
            "script-and-token-output",
            include_str!("fixtures/missing_permissions/script-and-token-output-action.yml"),
        ),
        (
            "javascript",
            include_str!("fixtures/missing_permissions/javascript-action.yml"),
        ),
    ] {
        let manifest = fixture.manifest(&format!("{name}/action.yml"), manifest);
        fixture.resolve_all_to_manifest(&format!("./{name}"), manifest, name);
    }
    fixture.resolve_all_to_dockerfile("./dockerfile", "dockerfile");
    let complete = |permissions: &str| {
        format!("add permissions: {{{permissions}}} to this job or the workflow")
    };
    let unknown = |action: &str| {
        format!("add permissions to this job or the workflow for what \"{action}\" may need")
    };
    similar_asserts::assert_eq!(
        actual: help_texts(&fixture.build()),
        expected: [
            ("known-steps".to_owned(), complete("contents: write")),
            ("known-steps-with-another-token".to_owned(), complete("")),
            ("known-steps-with-the-default-token".to_owned(), complete("contents: write")),
            (
                "script-and-token-output".to_owned(),
                "the job needs at least permissions: {issues: write}, and its scripts and \"./script-and-token-output\" may need more".to_owned(),
            ),
            ("javascript".to_owned(), unknown("./javascript")),
            ("dockerfile".to_owned(), unknown("./dockerfile")),
            ("missing".to_owned(), unknown("./missing")),
        ]
    );
}

#[test]
fn call_needs_permissions_of_callee_jobs() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "caller.yml",
        include_str!("fixtures/missing_permissions/caller-of-reusable-workflows-workflow.yml"),
    );
    for (name, workflow) in [
        (
            "permissions-of-each-job",
            include_str!(
                "fixtures/missing_permissions/called-permissions-of-each-job-workflow.yml"
            ),
        ),
        (
            "read-all",
            include_str!("fixtures/missing_permissions/called-read-all-workflow.yml"),
        ),
        (
            "one-job-without-permissions",
            include_str!(
                "fixtures/missing_permissions/called-one-job-without-permissions-workflow.yml"
            ),
        ),
    ] {
        let called = fixture.workflow(&format!("{name}.yml"), workflow);
        fixture.resolve_jobs_to_workflow(&format!("./.github/workflows/{name}.yml"), called);
    }
    similar_asserts::assert_eq!(
        actual: help_texts(&fixture.build()),
        expected: pairs(&[
            (
                "permissions-of-each-job",
                "add permissions: {contents: read, packages: write} to this job or the workflow",
            ),
            (
                "read-all",
                "add permissions to this job or the workflow for what \"./.github/workflows/read-all.yml\" may need",
            ),
            (
                "one-job-without-permissions",
                "the job needs at least permissions: {packages: write}, and \"./.github/workflows/one-job-without-permissions.yml\" may need more",
            ),
        ])
    );
}

#[test]
fn a_workflow_without_any_declaration_gets_one_help_text_for_every_job() {
    for (workflow, help) in [
        (
            include_str!("fixtures/missing_permissions/complete-lists-in-every-job-workflow.yml"),
            "add permissions: {contents: read} to the workflow, permissions: {id-token: write, pages: write} to job \"pages\" and permissions: {} to job \"setup\"",
        ),
        (
            include_str!("fixtures/missing_permissions/write-access-in-every-job-workflow.yml"),
            "add permissions: {contents: write} to the workflow",
        ),
        (
            include_str!(
                "fixtures/missing_permissions/one-incomplete-list-among-complete-lists-workflow.yml"
            ),
            "jobs \"test\" and \"lint\" need at least permissions: {contents: read}, job \"release\" needs at least permissions: {contents: write}, and the scripts may need more",
        ),
        (
            include_str!(
                "fixtures/missing_permissions/the-same-need-in-every-job-with-a-script-workflow.yml"
            ),
            "each job needs at least permissions: {contents: read}, and the scripts and \"example/lint\" may need more",
        ),
        (
            include_str!("fixtures/missing_permissions/scripts-only-in-every-job-workflow.yml"),
            "add permissions to each job or the workflow for what the scripts may need",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: help_texts(&project_with(workflow)),
            expected: pairs(&[("jobs", help)])
        );
    }
}

#[test]
fn a_fix_adds_the_complete_lists_above_the_comments_of_the_next_key() {
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(
            include_str!("fixtures/missing_permissions/one-job-with-a-complete-list-workflow.yml"),
            RULE
        ),
        expected: [applied_fix(
            "Add permissions: {contents: read}",
            FixApplicability::NeedsReview,
            include_str!(
                "fixtures/missing_permissions/one-job-with-a-complete-list-fixed-workflow.yml"
            ),
            &[]
        )]
    );
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(
            include_str!("fixtures/missing_permissions/complete-lists-in-every-job-workflow.yml"),
            RULE
        ),
        expected: [applied_fix(
            "Add the permissions that each job needs",
            FixApplicability::NeedsReview,
            include_str!(
                "fixtures/missing_permissions/complete-lists-in-every-job-fixed-workflow.yml"
            ),
            &[]
        )]
    );
}

#[test]
fn a_fix_keeps_the_line_ends_of_the_file() {
    let with_carriage_returns = |text: &str| text.replace('\n', "\r\n");
    let fixed_texts: Vec<String> = applied_workflow_fixes(
        &with_carriage_returns(include_str!(
            "fixtures/missing_permissions/one-job-with-a-complete-list-workflow.yml"
        )),
        RULE,
    )
    .into_iter()
    .map(|fix| fix.fixed_text)
    .collect();
    similar_asserts::assert_eq!(
        actual: fixed_texts,
        expected: [with_carriage_returns(include_str!(
            "fixtures/missing_permissions/one-job-with-a-complete-list-fixed-workflow.yml"
        ))]
    );
}

#[test]
fn no_fix_is_offered_with_an_incomplete_list_or_without_a_place_for_a_new_line() {
    for workflow in [
        include_str!(
            "fixtures/missing_permissions/one-incomplete-list-among-complete-lists-workflow.yml"
        ),
        include_str!("fixtures/missing_permissions/jobs-in-flow-style-workflow.yml"),
        include_str!("fixtures/missing_permissions/jobs-behind-an-alias-workflow.yml"),
    ] {
        similar_asserts::assert_eq!(
            actual: applied_workflow_fixes(workflow, RULE),
            expected: [],
            "{workflow}"
        );
    }
}

#[test]
fn uncertain_build_token_prevents_group_fix_even_when_minimums_match() {
    for value in [
        "secrets.OTHER || github.token",
        "inputs.credential",
        "secrets.OTHER",
    ] {
        let workflow = formatdoc! {"
            on: push
            jobs:
              checkout:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v7
              lint:
                runs-on: ubuntu-latest
                steps:
                  - uses: golangci/golangci-lint-action@v9
                    env:
                      BUILD_TOKEN: ${{{{ {value} }}}}
        "};
        let fixes = applied_workflow_fixes(&workflow, RULE);
        let help = if value == "secrets.OTHER" {
            similar_asserts::assert_eq!(actual: fixes.len(), expected: 1);
            "add permissions: {contents: read} to the workflow"
        } else {
            assert!(fixes.is_empty());
            "each job needs at least permissions: {contents: read}, and \"golangci/golangci-lint-action\" may need more"
        };
        similar_asserts::assert_eq!(actual: help_texts(&project_with(&workflow)), expected: pairs(&[("jobs", help)]), "{value}");
    }
}

#[test]
fn dynamic_checkout_inputs_invalidate_earlier_git_credentials() {
    let workflow = indoc::indoc! {"
        on: push
        jobs:
          update:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v7
              - uses: actions/checkout@v7
                with: ${{ fromJSON(inputs.settings) }}
              - uses: stefanzweifel/git-auto-commit-action@v6
              - run: gh issue create --title bug --body details
                env:
                  GH_TOKEN: ${{ github.token }}
    "};
    similar_asserts::assert_eq!(
        actual: certain_permissions(&project_with(workflow)),
        expected: pairs(&[("update", "contents: read")])
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(workflow, RULE), expected: []);
}

#[test]
fn conditional_checkout_cannot_guarantee_credentials_for_later_commit() {
    let workflow = indoc::indoc! {"
        on: push
        jobs:
          update:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v7
                if: github.ref == 'refs/heads/main'
              - uses: stefanzweifel/git-auto-commit-action@v6
    "};
    similar_asserts::assert_eq!(
        actual: help_texts(&project_with(workflow)),
        expected: pairs(&[("update", "the job needs at least permissions: {contents: read}, and \"stefanzweifel/git-auto-commit-action\" may need more")])
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(workflow, RULE), expected: []);
}

#[test]
fn action_token_cannot_rule_out_a_build_token_in_the_environment() {
    let workflow = indoc::indoc! {"
        on: push
        jobs:
          lint:
            runs-on: ubuntu-latest
            steps:
              - uses: golangci/golangci-lint-action@v9
                with: {github-token: '${{ secrets.OTHER }}'}
                env: {BUILD_TOKEN: '${{ inputs.credential || github.token }}'}
    "};
    similar_asserts::assert_eq!(
        actual: help_texts(&project_with(workflow)),
        expected: pairs(&[("lint", "add permissions to this job or the workflow for what \"golangci/golangci-lint-action\" may need")])
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(workflow, RULE), expected: []);
}

#[test]
fn git_commit_uses_persisted_credentials_even_with_another_environment_token() {
    let workflow = indoc::indoc! {"
        on: push
        jobs:
          update:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v7
              - uses: stefanzweifel/git-auto-commit-action@v6
                env: {GITHUB_TOKEN: '${{ secrets.OTHER }}'}
    "};
    similar_asserts::assert_eq!(
        actual: certain_permissions(&project_with(workflow)),
        expected: pairs(&[("update", "contents: write")])
    );
}

#[test]
fn unconditional_checkout_establishes_credentials_after_conditional_checkout() {
    let workflow = indoc::indoc! {"
        on: push
        jobs:
          update:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v7
                if: github.ref == 'refs/heads/main'
              - uses: actions/checkout@v7
              - uses: stefanzweifel/git-auto-commit-action@v6
    "};
    similar_asserts::assert_eq!(
        actual: certain_permissions(&project_with(workflow)),
        expected: pairs(&[("update", "contents: write")])
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(workflow, RULE).len(), expected: 1);
}

#[test]
fn ghcr_push_needs_confirmed_login_on_every_path() {
    let workflow = indoc::indoc! {"
        on: push
        jobs:
          conditional:
            runs-on: ubuntu-latest
            steps:
              - uses: docker/login-action@v4
                if: github.ref == 'refs/heads/main'
                with: {registry: ghcr.io, username: x, password: '${{ github.token }}'}
              - run: docker push ghcr.io/org/image:tag
          dynamic:
            runs-on: ubuntu-latest
            steps:
              - uses: docker/login-action@v4
                with: {registry: ghcr.io, username: x, password: '${{ github.token }}'}
              - uses: docker/login-action@v4
                with: ${{ fromJSON(inputs.login) }}
              - run: docker push ghcr.io/org/image:tag
          declared:
            permissions: {}
            runs-on: ubuntu-latest
            steps: [{run: echo done}]
    "};
    similar_asserts::assert_eq!(
        actual: certain_permissions(&project_with(workflow)),
        expected: pairs(&[("conditional", ""), ("dynamic", "")])
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(workflow, RULE), expected: []);
}
