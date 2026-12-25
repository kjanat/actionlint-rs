use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::{FixApplicability, Severity};
use actionlint_rule_analysis::project_analysis::analyze;
use indoc::{formatdoc, indoc};

use crate::common::{
    ProjectFixture, applied_fix, applied_workflow_fixes, findings, workflow_findings,
};

const RULE: &str = "missing-permissions";

fn texts_and_messages(workflow: &str) -> Vec<(String, String)> {
    workflow_findings(workflow, RULE)
        .into_iter()
        .map(|finding| (finding.text, finding.message))
        .collect()
}

fn only_help(workflow: &str) -> String {
    let findings = workflow_findings(workflow, RULE);
    similar_asserts::assert_eq!(actual: findings.len(), expected: 1, "{workflow}");
    findings.into_iter().next().unwrap().help.unwrap()
}

fn workflow_with_one_job(steps: &str) -> String {
    let steps = steps.trim_end().replace('\n', "\n      ");
    formatdoc! {"
        on: [push, pull_request]
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              {steps}
    "}
}

/// The help text without the words around the permissions and the uses without a known need.
fn proposal_for_steps(steps: &str) -> String {
    only_help(&workflow_with_one_job(steps))
        .replace(" to this job or the workflow", "")
        .replace("the job shows no use of the token, so ", "")
}

/// The cases follow the Go implementation, which reports each job of the workflow.
///
/// - [`missing-permissions.go`, lines 40 to 76][go-rule]
///
/// [go-rule]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/checking/rules/security/missing-permissions.go#L40-L76
#[test]
fn a_declaration_on_the_job_or_the_workflow_covers_the_job() {
    let reported_jobs = |trigger: &str, workflow_permissions: &str, job_permissions: &str| {
        texts_and_messages(&formatdoc! {"
            on: {trigger}
            {workflow_permissions}
            jobs:
              build:
                {job_permissions}
                runs-on: ubuntu-latest
                steps: [{{run: echo ok}}]
        "})
        .len()
    };
    for permissions in [
        "permissions: {}",
        "permissions: read-all",
        "permissions: write-all",
        "permissions: {contents: read}",
    ] {
        similar_asserts::assert_eq!(actual: reported_jobs("push", permissions, ""), expected: 0);
        similar_asserts::assert_eq!(actual: reported_jobs("push", "", permissions), expected: 0);
    }
    for (trigger, reported) in [
        ("push", 1),
        ("workflow_dispatch", 1),
        ("[workflow_call, push]", 1),
        ("workflow_call", 0),
        ("{workflow_call: {}}", 0),
        ("{}", 0),
        ("", 0),
    ] {
        similar_asserts::assert_eq!(
            actual: reported_jobs(trigger, "", ""),
            expected: reported,
            "{trigger}"
        );
    }
}

#[test]
fn a_missing_declaration_is_a_warning() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", &workflow_with_one_job("- run: echo ok"));
    let severities: Vec<Severity> = analyze(&fixture.build(), &builtin_rule_set().unwrap())
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == RULE)
        .map(actionlint_diagnostic::Diagnostic::severity)
        .collect();
    similar_asserts::assert_eq!(actual: severities, expected: [Severity::Warning]);
}

#[test]
fn a_job_beside_a_job_with_permissions_is_reported_on_its_own() {
    similar_asserts::assert_eq!(
        actual: texts_and_messages(indoc! {"
            on: push
            jobs:
              covered:
                permissions: {}
                runs-on: ubuntu-latest
                steps: [{run: echo ok}]
              steps:
                runs-on: ubuntu-latest
                steps: [{run: echo ok}]
              call:
                uses: example/repository/.github/workflows/build.yml@main
        "}),
        expected: [
            (
                "steps".to_owned(),
                "job \"steps\" does not declare token permissions, so the token gets the repository default".to_owned(),
            ),
            (
                "call".to_owned(),
                "job \"call\" does not declare token permissions, so the called workflow gets up to the repository default".to_owned(),
            ),
        ]
    );
}

#[test]
fn a_workflow_without_any_declaration_gets_one_finding_with_the_permissions_of_every_job() {
    let workflow = indoc! {"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v7
          lint:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v7
          pages:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/deploy-pages@v5
          first:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
          last:
            runs-on: ubuntu-latest
            steps:
              - run: curl --user x:${{ github.token }} https://api.github.com
    "};
    similar_asserts::assert_eq!(
        actual: texts_and_messages(workflow),
        expected: [(
            "jobs".to_owned(),
            "no job declares token permissions, so the token of each job gets the repository default".to_owned(),
        )]
    );
    similar_asserts::assert_eq!(
        actual: only_help(workflow),
        expected: "add permissions: {} to the workflow, permissions: {contents: read} to jobs \"test\" and \"lint\" and permissions: {id-token: write, pages: write} to job \"pages\", plus the access that \"curl\" in job \"last\" needs"
    );
}

#[test]
fn a_job_without_a_token_use_needs_no_permission_and_a_checkout_needs_to_read_contents() {
    for (steps, proposal) in [
        ("- run: echo ok", "add permissions: {}"),
        ("- uses: actions/setup-node@v7", "add permissions: {}"),
        (
            "- uses: actions/checkout@v7",
            "add permissions: {contents: read}",
        ),
        (
            indoc! {r#"
                - uses: actions/checkout@v7
                  with: {token: '${{ secrets.OTHER }}'}
            "#},
            "add permissions: {}",
        ),
        (
            indoc! {r#"
                - uses: actions/checkout@v7
                  with: {repository: other/repository}
            "#},
            "add permissions: {}",
        ),
        (
            indoc! {r#"
                - uses: actions/checkout@v7
                  if: ${{ false }}
            "#},
            "add permissions: {}",
        ),
        (
            indoc! {r#"
                - run: git push
                  if: ${{ false }}
                - run: python build.py
                  shell: python
            "#},
            "add permissions: {}",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: proposal_for_steps(steps),
            expected: proposal,
            "{steps}"
        );
    }
}

#[test]
fn a_published_action_needs_the_permissions_of_its_documentation() {
    for (step, permissions) in [
        (
            "- uses: actions/stale@v10",
            "actions: write, issues: write, pull-requests: write",
        ),
        (
            indoc! {r#"
                - uses: actions/stale@v10
                  with: {delete-branch: true}
            "#},
            "actions: write, contents: write, issues: write, pull-requests: write",
        ),
        (
            "- uses: Actions/Labeler@v6",
            "contents: read, pull-requests: write",
        ),
        (
            "- uses: github/codeql-action/upload-sarif@v4",
            "security-events: write",
        ),
        ("- uses: actions/configure-pages@v6", "pages: read"),
        ("- uses: dorny/paths-filter@v4", "pull-requests: read"),
        (
            indoc! {r#"
                - uses: aws-actions/configure-aws-credentials@v6
                  with: {role-to-assume: role}
            "#},
            "id-token: write",
        ),
        (
            indoc! {r#"
                - uses: aws-actions/configure-aws-credentials@v6
                  with: {role-to-assume: role, aws-access-key-id: key}
            "#},
            "",
        ),
        (
            "- uses: pypa/gh-action-pypi-publish@release/v1",
            "id-token: write",
        ),
        (
            indoc! {r#"
                - uses: pypa/gh-action-pypi-publish@release/v1
                  with: {password: '${{ secrets.PYPI }}'}
            "#},
            "",
        ),
        (
            indoc! {r#"
                - uses: actions/dependency-review-action@v5
                  with: {comment-summary-in-pr: always}
            "#},
            "contents: read, pull-requests: write",
        ),
        (
            indoc! {r#"
                - uses: actions/dependency-review-action@v5
                  with: {comment-summary-in-pr: never}
            "#},
            "contents: read",
        ),
        ("- uses: actions/download-artifact@v8", ""),
        (
            indoc! {r#"
                - uses: actions/download-artifact@v8
                  with: {github-token: '${{ github.token }}'}
            "#},
            "actions: read",
        ),
        (
            indoc! {r#"
                - uses: softprops/action-gh-release@v3
                  with: {token: '${{ secrets.OTHER }}'}
            "#},
            "",
        ),
        (
            indoc! {r#"
                - uses: softprops/action-gh-release@v3
                  with: {token: '${{ secrets.OTHER || github.token }}'}
            "#},
            "contents: write",
        ),
        ("- uses: stefanzweifel/git-auto-commit-action@v7", ""),
        (
            indoc! {r#"
                - uses: actions/checkout@v7
                - uses: stefanzweifel/git-auto-commit-action@v7
            "#},
            "contents: write",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: proposal_for_steps(step),
            expected: format!("add permissions: {{{permissions}}}"),
            "{step}"
        );
    }
}

#[test]
fn a_pull_request_permission_needs_a_pull_request_trigger() {
    similar_asserts::assert_eq!(
        actual: only_help(indoc! {"
            on: push
            jobs:
              changes:
                runs-on: ubuntu-latest
                steps:
                  - uses: dorny/paths-filter@v4
        "}),
        expected: "the job shows no use of the token, so add permissions: {} to this job or the workflow"
    );
}

#[test]
fn an_action_that_reads_another_token_from_the_environment_has_no_known_need() {
    similar_asserts::assert_eq!(
        actual: proposal_for_steps(
            indoc! {r#"
                - uses: softprops/action-gh-release@v1
                  env: {GITHUB_TOKEN: '${{ secrets.OTHER }}'}
            "#}
        ),
        expected: "add permissions with the access that \"softprops/action-gh-release@v1\" needs"
    );
}

#[test]
fn a_github_command_with_the_job_token_needs_the_permission_of_its_endpoint() {
    let step = |command: &str| {
        formatdoc! {"
            - run: {command}
              env: {{GH_TOKEN: '${{{{ github.token }}}}'}}
        "}
    };
    for (command, permissions) in [
        ("gh pr comment 1 --body text", "pull-requests: write"),
        (
            "gh pr checks",
            "checks: read, pull-requests: read, statuses: read",
        ),
        ("gh pr checkout 1", "contents: read, pull-requests: read"),
        (
            "gh pr merge --auto",
            "contents: write, pull-requests: write",
        ),
        ("gh pr list", "pull-requests: read"),
        ("gh issue list", "issues: read"),
        ("gh issue create", "issues: write"),
        ("gh label list", "issues: read"),
        ("gh label create bug", "issues: write"),
        ("gh release view v1", "contents: read"),
        (
            "gh release create v1 --repo $GITHUB_REPOSITORY",
            "contents: write",
        ),
        ("gh run list", "actions: read"),
        ("gh run rerun 1", "actions: write"),
        ("gh workflow list", "actions: read"),
        ("gh workflow run build.yml", "actions: write"),
        ("gh cache list", "actions: read"),
        ("gh cache delete 1", "actions: write"),
        ("gh attestation verify file", "attestations: read"),
        ("gh --version", ""),
        ("command -v gh", ""),
    ] {
        similar_asserts::assert_eq!(
            actual: proposal_for_steps(&step(command)),
            expected: format!("add permissions: {{{permissions}}}"),
            "{command}"
        );
    }
    for (command, name) in [
        ("gh api user", "gh api"),
        ("gh secret set NAME", "gh secret set"),
        ("gh release view v1 --repo cli/cli", "gh release view"),
        ("gh release view v1 -R cli/cli", "gh release view"),
        ("gh release view v1 --repo=cli/cli", "gh release view"),
    ] {
        similar_asserts::assert_eq!(
            actual: proposal_for_steps(&step(command)),
            expected: format!("add permissions with the access that \"{name}\" needs"),
            "{command}"
        );
    }
}

#[test]
fn the_variable_that_a_program_reads_decides_which_token_it_gets() {
    for (step, proposal) in [
        ("- run: gh pr comment 1", "add permissions: {}"),
        (
            indoc! {r#"
                - run: gh pr comment 1
                  env: {GH_TOKEN: '${{ secrets.OTHER }}', GITHUB_TOKEN: '${{ github.token }}'}
            "#},
            "add permissions: {}",
        ),
        (
            "- run: GH_TOKEN=${{ github.token }} gh pr comment 1",
            "add permissions: {pull-requests: write}",
        ),
        (
            indoc! {r#"
                - run: |
                    export GH_TOKEN=${{ secrets.GITHUB_TOKEN }}
                    gh pr comment 1
            "#},
            "add permissions: {pull-requests: write}",
        ),
        (
            indoc! {r#"
                - run: |
                    echo ${{ github.token }} | gh auth login --with-token
                    gh pr comment 1
            "#},
            "add permissions: {pull-requests: write}",
        ),
        (
            indoc! {r#"
                - run: echo GH_TOKEN=${{ github.token }} >> $GITHUB_ENV
                - run: gh pr comment 1
            "#},
            "add permissions: {pull-requests: write}",
        ),
        (
            indoc! {r#"
                - run: ./release.sh
                  env: {GITHUB_TOKEN: '${{ github.token }}'}
            "#},
            "add permissions with the access that \"./release.sh\" needs",
        ),
        (
            indoc! {r#"
                - run: node tools/release.mjs
                  env: {GITHUB_TOKEN: '${{ github.token }}'}
            "#},
            "add permissions with the access that \"node tools/release.mjs\" needs",
        ),
        (
            indoc! {r#"
                - run: $PROGRAM
                  env: {GITHUB_TOKEN: '${{ github.token }}'}
            "#},
            "add permissions with the access that \"$PROGRAM\" needs",
        ),
        (
            indoc! {r#"
                - run: curl https://example.com
                  env: {GITHUB_TOKEN: '${{ github.token }}'}
            "#},
            "add permissions: {}",
        ),
        (
            indoc! {r#"
                - run: |
                    header="Bearer $GITHUB_TOKEN"
                    curl --header "$header" https://example.com
                  env: {GITHUB_TOKEN: '${{ github.token }}'}
            "#},
            "add permissions with the access that \"curl\" needs",
        ),
        (
            indoc! {r#"
                - run: |
                    comment() { gh pr comment 1; }
                    comment
                  env: {GH_TOKEN: '${{ github.token }}'}
            "#},
            "add permissions: {pull-requests: write}",
        ),
        (
            indoc! {r#"
                - run: import os
                  shell: python
                  env: {GITHUB_TOKEN: '${{ github.token }}'}
            "#},
            "add permissions with the access that a \"python\" script needs",
        ),
        (
            indoc! {r#"
                - run: if true; then
                  env: {GITHUB_TOKEN: '${{ github.token }}'}
            "#},
            "add permissions with the access that a \"bash\" script needs",
        ),
        (
            "- run: echo \"$ACTIONS_ID_TOKEN_REQUEST_URL\"",
            "add permissions: {id-token: write}",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: proposal_for_steps(step),
            expected: proposal,
            "{step}"
        );
    }
}

#[test]
fn git_push_needs_to_write_contents_with_the_credentials_of_the_job_token() {
    let after_checkout = |inputs: &str, command: &str| {
        proposal_for_steps(&formatdoc! {"
            - uses: actions/checkout@v7
              with: {{{inputs}}}
            - run: {command}
        "})
    };
    for (inputs, command, proposal) in [
        (
            "",
            "git push origin HEAD",
            "add permissions: {contents: write}",
        ),
        (
            "",
            "git -c user.name=bot push",
            "add permissions: {contents: write}",
        ),
        ("", "git fetch --tags", "add permissions: {contents: read}"),
        (
            "persist-credentials: false",
            "git push",
            "add permissions: {contents: read}",
        ),
        (
            "ssh-key: '${{ secrets.KEY }}'",
            "git push",
            "add permissions: {contents: read}",
        ),
        (
            "token: '${{ secrets.OTHER }}'",
            "git push",
            "add permissions: {}",
        ),
        (
            "",
            "git push https://example.com/other.git",
            "add permissions: {contents: read}",
        ),
        (
            "persist-credentials: false",
            "git push https://x:${{ github.token }}@github.com/${{ github.repository }}",
            "add permissions: {contents: write}",
        ),
        (
            "persist-credentials: false",
            "git remote set-url origin https://x:${{ github.token }}@github.com/a/b && git push",
            "add permissions: {contents: write}",
        ),
        (
            "persist-credentials: false",
            "git clone https://x:${{ github.token }}@github.com/a/b",
            "add permissions: {contents: read}",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: after_checkout(inputs, command),
            expected: proposal,
            "{inputs} {command}"
        );
    }
    similar_asserts::assert_eq!(
        actual: proposal_for_steps(indoc! {"
            - uses: actions/checkout@v7
            - run: git push
              shell: pwsh
        "}),
        expected: "add permissions: {contents: write}"
    );
}

#[test]
fn a_login_to_the_container_registry_with_the_job_token_needs_packages() {
    let login = indoc! {"
        - uses: docker/login-action@v4
          with: {registry: ghcr.io, username: x, password: '${{ secrets.GITHUB_TOKEN }}'}
    "};
    for (later_steps, proposal) in [
        (
            indoc! {r#"
                - uses: docker/build-push-action@v7
                  with: {push: "${{ github.event_name == 'push' }}"}
            "#},
            "add permissions: {packages: write}",
        ),
        (
            indoc! {r#"
                - uses: docker/build-push-action@v7
                  with: {outputs: 'type=image,push=true'}
            "#},
            "add permissions: {packages: write}",
        ),
        (
            indoc! {r#"
                - uses: docker/build-push-action@v7
                  with: {push: false}
            "#},
            "add permissions: {packages: read}",
        ),
        (
            "- run: docker push ghcr.io/owner/image",
            "add permissions: {packages: write}",
        ),
        (
            "- run: docker buildx build --push .",
            "add permissions: {packages: write}",
        ),
        (
            "- run: docker buildx build --output type=image,push=true .",
            "add permissions: {packages: write}",
        ),
        (
            "- run: docker build --tag pushover .",
            "add permissions: {packages: read}, plus the access that \"docker/login-action@v4\" needs",
        ),
        (
            "- run: docker pull ghcr.io/owner/image",
            "add permissions: {packages: read}",
        ),
        (
            "- run: echo ok",
            "add permissions: {packages: read}, plus the access that \"docker/login-action@v4\" needs",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: proposal_for_steps(&format!("{login}{later_steps}")),
            expected: proposal,
            "{later_steps}"
        );
    }
    for (steps, proposal) in [
        (
            indoc! {r#"
                - run: |
                    echo "$TOKEN" | docker login ghcr.io -u x --password-stdin
                    docker push ghcr.io/owner/image
                  env: {TOKEN: '${{ github.token }}'}
            "#},
            "add permissions: {packages: write}",
        ),
        (
            "- run: docker login ghcr.io -p ${{ github.token }}",
            "add permissions: {packages: read}, plus the access that \"docker login\" needs",
        ),
        (
            "- run: docker build --build-arg token=${{ github.token }} .",
            "add permissions with the access that \"docker\" needs",
        ),
        (
            indoc! {r#"
                - uses: docker/login-action@v4
                  with: {username: x, password: '${{ secrets.OTHER }}'}
                - uses: docker/build-push-action@v7
                  with: {push: true}
            "#},
            "add permissions: {}",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: proposal_for_steps(steps),
            expected: proposal,
            "{steps}"
        );
    }
}

#[test]
fn the_package_registry_token_of_node_needs_packages() {
    let step = |command: &str, variable: &str| {
        proposal_for_steps(&formatdoc! {"
            - run: {command}
              env: {{{variable}: '${{{{ github.token }}}}'}}
        "})
    };
    for (command, variable, proposal) in [
        (
            "npm publish",
            "NODE_AUTH_TOKEN",
            "add permissions: {packages: write}",
        ),
        (
            "npm ci",
            "NODE_AUTH_TOKEN",
            "add permissions: {packages: read}",
        ),
        (
            "npm publish --provenance",
            "NODE_AUTH_TOKEN",
            "add permissions: {id-token: write, packages: write}",
        ),
        (
            "npm run release",
            "NODE_AUTH_TOKEN",
            "add permissions with the access that \"npm\" needs",
        ),
        (
            "npm ci",
            "GITHUB_TOKEN",
            "add permissions with the access that \"npm\" needs",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: step(command, variable),
            expected: proposal,
            "{command} {variable}"
        );
    }
}

#[test]
fn a_container_that_the_job_token_pulls_needs_to_read_packages() {
    similar_asserts::assert_eq!(
        actual: only_help(indoc! {"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                services:
                  database:
                    image: ghcr.io/owner/database
                    credentials: {username: x, password: '${{ github.token }}'}
                steps:
                  - run: echo ok
        "}),
        expected: "add permissions: {packages: read} to this job or the workflow"
    );
}

#[test]
fn a_token_in_the_environment_of_the_job_reaches_every_step() {
    similar_asserts::assert_eq!(
        actual: only_help(indoc! {"
            on: push
            env:
              GH_TOKEN: ${{ github.token }}
            jobs:
              build:
                runs-on: ${{ matrix.os }}
                strategy: {matrix: {os: [ubuntu-latest, windows-latest]}}
                env: {COPY: '${{ env.GH_TOKEN }}'}
                steps:
                  - run: gh issue create
                  - run: make
                  - uses: docker://alpine:3
        "}),
        expected: "add permissions: {issues: write} to this job or the workflow, plus the access that \"docker://alpine:3\" and \"make\" need"
    );
}

#[test]
fn a_help_text_names_three_uses_without_a_known_need_and_counts_the_others() {
    similar_asserts::assert_eq!(
        actual: proposal_for_steps(indoc! {"
            - run: |
                alpha
                beta
                delta
                gamma
                zeta
              env: {TOKEN: '${{ github.token }}'}
        "}),
        expected: "add permissions with the access that \"alpha\", \"beta\", \"delta\" and 2 more need"
    );
}

fn help_with_an_action(step: &str, manifest: &str) -> String {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", &workflow_with_one_job(step));
    let manifest = fixture.manifest("tool/action.yml", manifest);
    fixture.resolve_all_to_manifest("example/tool@v1", manifest, "tool");
    findings(&fixture.build(), RULE).remove(0).help.unwrap()
}

#[test]
fn an_action_without_published_permissions_is_unknown_only_when_it_gets_the_token() {
    let without_an_input = indoc! {"
        name: tool
        description: tool
        runs: {using: node24, main: index.js}
    "};
    let with_the_token_as_a_default = indoc! {"
        name: tool
        description: tool
        inputs:
          token: {description: token, default: '${{ github.token }}'}
        runs: {using: node24, main: index.js}
    "};
    let unknown = "add permissions to this job or the workflow with the access that \"example/tool@v1\" needs";
    let no_use =
        "the job shows no use of the token, so add permissions: {} to this job or the workflow";
    for (step, manifest, expected) in [
        ("- uses: example/tool@v1", without_an_input, no_use),
        (
            indoc! {r#"
                - uses: example/tool@v1
                  env: {GITHUB_TOKEN: '${{ github.token }}'}
            "#},
            without_an_input,
            unknown,
        ),
        (
            "- uses: example/tool@v1",
            with_the_token_as_a_default,
            unknown,
        ),
        (
            indoc! {r#"
                - uses: example/tool@v1
                  with: {token: '${{ secrets.OTHER }}'}
            "#},
            with_the_token_as_a_default,
            no_use,
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: help_with_an_action(step, manifest),
            expected: expected,
            "{step}"
        );
    }
    similar_asserts::assert_eq!(
        actual: only_help(&workflow_with_one_job("- uses: example/tool@v1")),
        expected: unknown
    );
}

#[test]
fn the_steps_of_a_composite_action_count_for_its_caller() {
    similar_asserts::assert_eq!(
        actual: help_with_an_action(
            indoc! {r#"
                - uses: example/tool@v1
                  with: {token: '${{ github.token }}'}
            "#},
            indoc! {"
                name: tool
                description: tool
                inputs:
                  token: {description: token}
                runs:
                  using: composite
                  steps:
                    - uses: example/tool@v1
                    - run: gh release upload v1 file
                      shell: bash
                      env: {GH_TOKEN: '${{ inputs.token }}'}
            "}
        ),
        expected: "add permissions: {contents: write} to this job or the workflow"
    );
}

#[test]
fn a_call_needs_the_permissions_that_the_jobs_of_the_called_workflow_need() {
    let help = |called: &str| {
        let mut fixture = ProjectFixture::new();
        fixture.workflow(
            "caller.yml",
            indoc! {"
                on: push
                jobs:
                  call:
                    uses: ./.github/workflows/called.yml
                    secrets: {token: '${{ secrets.GITHUB_TOKEN }}'}
            "},
        );
        let called = fixture.workflow("called.yml", called);
        fixture.resolve_jobs_to_workflow("./.github/workflows/called.yml", called);
        findings(&fixture.build(), RULE).remove(0).help.unwrap()
    };
    similar_asserts::assert_eq!(
        actual: help(indoc! {"
            on: workflow_call
            permissions: {contents: read}
            jobs:
              declared:
                permissions: {packages: write, issues: none}
                runs-on: ubuntu-latest
                steps: [{run: echo ok}]
              covered:
                runs-on: ubuntu-latest
                steps: [{run: gh issue create}]
        "}),
        expected: "add permissions: {contents: read, packages: write} to this job or the workflow"
    );
    similar_asserts::assert_eq!(
        actual: help(indoc! {"
            on: workflow_call
            jobs:
              read:
                runs-on: ubuntu-latest
                steps:
                  - run: gh issue create
                    env: {GH_TOKEN: '${{ secrets.token }}'}
              again:
                uses: ./.github/workflows/called.yml
        "}),
        expected: "add permissions: {issues: write} to this job or the workflow"
    );
    similar_asserts::assert_eq!(
        actual: help(indoc! {"
            on: workflow_call
            permissions: read-all
            jobs:
              read:
                runs-on: ubuntu-latest
                steps: [{run: echo ok}]
        "}),
        expected: "add permissions to this job or the workflow with the access that \"./.github/workflows/called.yml\" needs"
    );
    similar_asserts::assert_eq!(
        actual: only_help(indoc! {"
            on: push
            jobs:
              call:
                uses: example/repository/.github/workflows/build.yml@v1
        "}),
        expected: "add permissions to this job or the workflow with the access that \"example/repository/.github/workflows/build.yml@v1\" needs"
    );
}

#[test]
fn a_fix_adds_the_certain_permissions_for_review() {
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(
            indoc! {"
                on: push

                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v7
            "},
            RULE
        ),
        expected: [applied_fix(
            "Add permissions: {contents: read}",
            FixApplicability::NeedsReview,
            indoc! {"
                on: push

                jobs:
                  build:
                    permissions:
                      contents: read
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v7
            "},
            &[]
        )]
    );
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(
            indoc! {"
                on: push

                jobs:
                  first:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo ok
                  second:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v7
            "},
            RULE
        ),
        expected: [applied_fix(
            "Add the permissions that each job needs",
            FixApplicability::NeedsReview,
            indoc! {"
                on: push

                permissions: {}

                jobs:
                  first:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo ok
                  second:
                    permissions:
                      contents: read
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v7
            "},
            &[]
        )]
    );
}

#[test]
fn a_fix_keeps_the_line_ends_of_the_file() {
    let lines = |permissions: &[&str]| {
        let before = ["on: push", "jobs:", "  build:"];
        let after = [
            "    runs-on: ubuntu-latest",
            "    steps:",
            "      - uses: actions/checkout@v7",
            "",
        ];
        [&before[..], permissions, &after[..]].concat().join("\r\n")
    };
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&lines(&[]), RULE)
            .into_iter()
            .map(|fix| fix.fixed_text)
            .collect::<Vec<_>>(),
        expected: [lines(&["    permissions:", "      contents: read"])]
    );
}

#[test]
fn no_fix_is_offered_without_certain_permissions_or_a_place_for_a_new_line() {
    for workflow in [
        workflow_with_one_job("- uses: actions/github-script@v9"),
        workflow_with_one_job(indoc! {r#"
            - uses: actions/checkout@v7
            - run: ./build.sh
        "#}),
        workflow_with_one_job(indoc! {r#"
            - uses: actions/checkout@v7
            - run: bash scripts/build.sh
        "#}),
        indoc! {r#"
            on: push
            jobs: {build: {runs-on: ubuntu-latest, steps: [{run: echo ok}]}}
        "#}
        .to_owned(),
        indoc! {r#"
            on: push
            jobs:
              build: {runs-on: ubuntu-latest, steps: [{run: echo ok}]}
        "#}
        .to_owned(),
        indoc! {"
            on: push
            jobs:
              first: &job
                runs-on: ubuntu-latest
                steps: [{uses: actions/checkout@v7}]
              second: *job
              third:
                runs-on: ubuntu-latest
                steps: [{run: echo ok}]
              fourth:
                runs-on: ubuntu-latest
                steps: [{run: echo ok}]
              fifth:
                runs-on: ubuntu-latest
                steps: [{run: echo ok}]
        "}
        .to_owned(),
    ] {
        similar_asserts::assert_eq!(
            actual: applied_workflow_fixes(&workflow, RULE).len(),
            expected: 0,
            "{workflow}"
        );
    }
}
