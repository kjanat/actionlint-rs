use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::{FixApplicability, Severity};
use actionlint_rule_analysis::project_analysis::analyze;
use indoc::{formatdoc, indoc};

use crate::common::{
    Finding, ProjectFixture, applied_fix, applied_workflow_fixes, findings, workflow_findings,
};

const RULE: &str = "missing-permissions";

fn texts_and_messages(workflow: &str) -> Vec<(String, String)> {
    workflow_findings(workflow, RULE)
        .into_iter()
        .map(|finding| (finding.text, finding.message))
        .collect()
}

/// The help text of every finding, one per line.
fn help_of(findings: Vec<Finding>) -> String {
    findings
        .into_iter()
        .map(|finding| finding.help.unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
}

fn help_texts(workflow: &str) -> String {
    help_of(workflow_findings(workflow, RULE))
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
    help_texts(&workflow_with_one_job(steps))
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
        similar_asserts::assert_eq!(actual: reported_jobs("push", permissions, ""), expected: [""; 0]);
        similar_asserts::assert_eq!(actual: reported_jobs("push", "", permissions), expected: [""; 0]);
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
        actual: help_texts(workflow),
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
            "add permissions with contents: read if this repository is \"other/repository\"",
        ),
        (
            indoc! {r#"
                - uses: actions/checkout@v7
                - uses: actions/checkout@v7
                  with: {repository: other/repository, path: other}
            "#},
            "add permissions: {contents: read}",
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
            "contents: read, security-events: write",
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
        actual: help_texts(indoc! {"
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
        (
            "gh pr update-branch 1",
            "contents: write, pull-requests: write",
        ),
        ("gh pr close 1", "pull-requests: write"),
        (
            "gh pr close 1 --delete-branch",
            "contents: write, pull-requests: write",
        ),
        ("gh pr close 1 -d", "contents: write, pull-requests: write"),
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
        (
            "gh release create v1 --discussion-category=General",
            "contents: write, discussions: write",
        ),
        ("gh workflow view ci.yml", "actions: read"),
        (
            "gh workflow view ci.yml --yaml",
            "actions: read, contents: read",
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

/// The proposal and the titles of the fixes.
fn proposal_and_fixes_for_steps(steps: &str) -> (String, Vec<String>) {
    let fixes = applied_workflow_fixes(&workflow_with_one_job(steps), RULE)
        .into_iter()
        .map(|fix| fix.title)
        .collect();
    (proposal_for_steps(steps), fixes)
}

#[test]
fn a_program_that_can_push_with_the_credentials_of_the_checkout_leaves_the_list_open() {
    let after_checkout = |run: &str| {
        proposal_and_fixes_for_steps(&formatdoc! {"
            - uses: actions/checkout@v7
            - {run}
        "})
    };
    for (run, pushing) in [
        ("run: ./release.sh", "\"./release.sh\""),
        ("run: ./test", "\"./test\""),
        ("run: bash scripts/build.sh", "\"bash scripts/build.sh\""),
        ("run: source ./release.sh", "\"source ./release.sh\""),
        ("run: . ./release.sh", "\". ./release.sh\""),
        ("run: eval \"git push\"", "\"eval\""),
        ("run: bash -c \"git push\"", "\"bash -c\""),
        ("run: python -m build", "\"python -m build\""),
        ("run: trap 'git push' EXIT", "\"trap\""),
        ("run: command $PROGRAM", "\"command\""),
        ("run: $PROGRAM push", "\"$PROGRAM\""),
        (
            "run: ${{ matrix.devScript }} layout",
            "\"${{ matrix.devScript }}\"",
        ),
        ("run: make release", "\"make release\""),
        ("run: just release", "\"just release\""),
        ("run: cargo xtask release", "\"cargo xtask\""),
        ("run: npm run deploy", "\"npm run deploy\""),
        ("run: npm test", "\"npm test\""),
        ("run: yarn deploy", "\"yarn deploy\""),
        ("run: npx gh-pages -d dist", "\"npx gh-pages\""),
        ("run: mkdocs gh-deploy --force", "\"mkdocs gh-deploy\""),
        ("run: git $COMMAND", "\"git\""),
        (
            "run: git submodule foreach 'git push'",
            "\"git submodule foreach\"",
        ),
        (
            "run: docker run --volume $PWD:/work alpine",
            "\"docker run\"",
        ),
        ("run: docker compose up", "\"docker compose\""),
        ("{run: ./release.ps1, shell: pwsh}", "a \"pwsh\" script"),
        (
            "{run: make release, shell: 'run-fish {0}'}",
            "a \"run-fish {0}\" script",
        ),
        (
            "{run: make release, shell: 'nix develop --command bash {0}'}",
            "\"make release\"",
        ),
        ("uses: docker://alpine:3", "\"docker://alpine:3\""),
        ("run: make a && make b", "one of \"make a\" and \"make b\""),
        (
            "run: make a && make b && make c && make d",
            "one of \"make a\", \"make b\", \"make c\" and 1 more",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: after_checkout(run),
            expected: (
                format!("add permissions: {{contents: read}}, plus contents: write if {pushing} runs git push"),
                vec![],
            ),
            "{run}"
        );
    }
    for run in [
        "run: cargo +nightly test --locked",
        "run: npm ci",
        "run: yarn --frozen-lockfile",
        "run: go build ./...",
        "run: make --version",
        "run: command -v make",
        "run: trap 'rm file; -' EXIT",
        "run: trap cleanup EXIT; cleanup() { rm file; }",
        "run: find . -name '*.md'",
        "run: /usr/bin/grep x file",
        "run: docker run alpine",
        "run: docker compose --file compose.yml down",
    ] {
        similar_asserts::assert_eq!(
            actual: after_checkout(run),
            expected: (
                "add permissions: {contents: read}".to_owned(),
                vec!["Add permissions: {contents: read}".to_owned()],
            ),
            "{run}"
        );
    }
    similar_asserts::assert_eq!(
        actual: proposal_for_steps(indoc! {r#"
            - uses: actions/checkout@v7
            - run: ./release.sh
            - run: git push
        "#}),
        expected: "add permissions: {contents: write}"
    );
}

#[test]
fn a_script_in_a_shell_without_a_reader_pushes_with_the_words_git_and_push_in_one_command() {
    let after_checkout = |shell: &str, script: &str| {
        proposal_for_steps(&formatdoc! {"
            - uses: actions/checkout@v7
            - run: {script}
              shell: {shell}
        "})
    };
    for (shell, script) in [
        ("pwsh", "git add . ; git push"),
        ("pwsh", "git -C docs push origin"),
        ("cmd", "git commit -m x && git.exe push"),
        ("python", "'subprocess.run([\"git\", \"push\"])'"),
    ] {
        similar_asserts::assert_eq!(
            actual: after_checkout(shell, script),
            expected: "add permissions: {contents: write}",
            "{shell} {script}"
        );
    }
    for script in ["'# git push'", "git commit push", "push git"] {
        similar_asserts::assert_eq!(
            actual: after_checkout("pwsh", script),
            expected: "add permissions: {contents: read}, plus contents: write if a \"pwsh\" script runs git push",
            "{script}"
        );
    }
}

#[test]
fn a_checkout_of_a_repository_by_its_name_needs_access_when_that_is_this_repository() {
    let named = indoc! {"
        - uses: actions/checkout@v7
          with: {repository: example/own}
    "};
    for (steps, proposal) in [
        (
            format!("{named}- run: git push"),
            "add permissions with contents: write if this repository is \"example/own\"",
        ),
        (
            format!("{named}- uses: stefanzweifel/git-auto-commit-action@v7"),
            "add permissions with contents: write if this repository is \"example/own\"",
        ),
        (
            formatdoc! {"
                {named}- uses: actions/checkout@v7
                - run: git push
            "},
            "add permissions: {contents: write}",
        ),
        (
            formatdoc! {"
                - uses: actions/checkout@v7
                - uses: actions/checkout@v7
                  with: {{repository: example/own, path: own}}
                - run: git push
            "},
            "add permissions: {contents: write}",
        ),
        (
            formatdoc! {"
                - uses: actions/checkout@v7
                - uses: actions/checkout@v7
                  with: {{path: own, persist-credentials: false}}
                - run: git push
            "},
            "add permissions: {contents: write}",
        ),
        (
            formatdoc! {"
                - uses: actions/checkout@v7
                - uses: actions/checkout@v7
                  with: {{token: '${{{{ secrets.OTHER }}}}'}}
                - run: git push
            "},
            "add permissions: {contents: read}",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: proposal_for_steps(&steps),
            expected: proposal,
            "{steps}"
        );
    }
}

#[test]
fn a_docker_command_that_passes_the_variable_with_the_token_on_has_no_known_need() {
    let with_the_token = |command: &str| {
        proposal_for_steps(&formatdoc! {"
            - run: {command}
              env: {{GITHUB_TOKEN: '${{{{ github.token }}}}'}}
        "})
    };
    for (command, name) in [
        ("docker run -e GITHUB_TOKEN alpine", "docker run"),
        ("docker run --env=GITHUB_TOKEN alpine", "docker run"),
        ("docker run --env GITHUB_TOKEN=x alpine", "docker run"),
        ("docker run --env-file .env alpine", "docker run"),
        ("docker run $OPTIONS alpine", "docker run"),
        ("docker run \"${OPTIONS[@]}\" alpine", "docker run"),
        ("docker exec -e GITHUB_TOKEN x sh", "docker exec"),
        ("docker create -e GITHUB_TOKEN alpine", "docker create"),
        (
            "docker build --secret id=token,env=GITHUB_TOKEN .",
            "docker build",
        ),
        ("docker build --build-arg GITHUB_TOKEN .", "docker build"),
        ("docker buildx bake", "docker buildx"),
        ("docker compose up", "docker compose"),
        ("docker stack deploy app", "docker stack"),
    ] {
        similar_asserts::assert_eq!(
            actual: with_the_token(command),
            expected: format!("add permissions with the access that \"{name}\" needs"),
            "{command}"
        );
    }
    for command in [
        "docker run alpine",
        "docker run --rm $IMAGE",
        "docker run -e MY_GITHUB_TOKEN alpine",
        "docker compose down",
    ] {
        similar_asserts::assert_eq!(
            actual: with_the_token(command),
            expected: "add permissions: {}",
            "{command}"
        );
    }
    similar_asserts::assert_eq!(
        actual: proposal_for_steps("- run: X=${{ github.token }} docker run -e X alpine"),
        expected: "add permissions with the access that \"docker run\" needs"
    );
    similar_asserts::assert_eq!(
        actual: proposal_for_steps(indoc! {r#"
            - run: echo X=${{ github.token }} >> $GITHUB_ENV
            - run: docker run -e X alpine
        "#}),
        expected: "add permissions with the access that \"docker run\" needs"
    );
}

#[test]
fn a_docker_build_from_the_git_context_reads_contents_with_the_job_token() {
    for (step, permissions) in [
        ("- uses: docker/build-push-action@v7", "contents: read"),
        (
            indoc! {r#"
                - uses: docker/build-push-action@v7
                  with: {context: .}
            "#},
            "",
        ),
        (
            indoc! {r#"
                - uses: docker/build-push-action@v7
                  with: {context: '{{defaultContext}}:image'}
            "#},
            "contents: read",
        ),
        (
            indoc! {r#"
                - uses: docker/build-push-action@v7
                  with: {context: '{{defaultContext}}:${{ matrix.image }}'}
            "#},
            "contents: read",
        ),
        (
            indoc! {r#"
                - uses: docker/build-push-action@v7
                  with: {context: '${{ matrix.image }}'}
            "#},
            "",
        ),
        (
            indoc! {r#"
                - uses: docker/build-push-action@v7
                  with: {github-token: '${{ secrets.OTHER }}'}
            "#},
            "",
        ),
        ("- uses: docker/bake-action@v7", "contents: read"),
        (
            indoc! {r#"
                - uses: docker/bake-action@v7
                  with: {source: .}
            "#},
            "",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: proposal_for_steps(step),
            expected: format!("add permissions: {{{permissions}}}"),
            "{step}"
        );
    }
}

/// [Run 45208798784][run] of a workflow with `permissions: contents: read` installed its packages
/// from `npm.pkg.github.com` with this step and succeeded.
///
/// - [`buildtest.yml`, lines 1 to 31][workflow]
///
/// [run]: https://github.com/actions/languageservices/actions/runs/45208798784
/// [workflow]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/.github/workflows/buildtest.yml#L1-L31
#[test]
fn an_install_from_the_package_registry_names_no_permission_for_certain() {
    similar_asserts::assert_eq!(
        actual: proposal_and_fixes_for_steps(indoc! {"
            - uses: actions/checkout@v4
            - uses: actions/setup-node@v4
              with: {registry-url: 'https://npm.pkg.github.com'}
            - run: npm ci --engine-strict
              env: {NODE_AUTH_TOKEN: '${{ secrets.GITHUB_TOKEN }}'}
        "}),
        expected: (
            "add permissions: {contents: read}, plus the access that \"npm ci\" needs".to_owned(),
            vec![],
        )
    );
}

#[test]
fn an_open_need_is_named_with_its_jobs_in_the_finding_for_the_workflow() {
    similar_asserts::assert_eq!(
        actual: help_texts(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v7
                  - run: npm test
              script:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v7
                  - run: ./release.sh
              lint:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v7
                    with: {repository: example/own}
        "#}),
        expected: "add permissions: {contents: read} to the workflow and permissions: {} to job \"lint\", plus contents: write if one of \"./release.sh\" in job \"script\" and \"npm test\" in job \"test\" runs git push and contents: read if this repository is \"example/own\" in job \"lint\""
    );
}

#[test]
fn write_access_stands_on_the_job_unless_every_job_needs_it() {
    let help = |first: &str, second: &str| {
        help_texts(&formatdoc! {"
            on: push
            jobs:
              first:
                runs-on: ubuntu-latest
                steps:
                  - uses: {first}
              second:
                runs-on: ubuntu-latest
                steps:
                  - uses: {second}
        "})
    };
    let release = "softprops/action-gh-release@v3";
    similar_asserts::assert_eq!(
        actual: help(release, release),
        expected: "add permissions: {contents: write} to the workflow"
    );
    similar_asserts::assert_eq!(
        actual: help(release, "actions/checkout@v7"),
        expected: "add permissions: {contents: read} to the workflow and permissions: {contents: write} to job \"first\""
    );
    similar_asserts::assert_eq!(
        actual: help(release, "actions/labeler@v6"),
        expected: "add permissions: {} to the workflow, permissions: {contents: write} to job \"first\" and permissions: {contents: read, pull-requests: write} to job \"second\""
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
                  with: {context: ., push: "${{ github.event_name == 'push' }}"}
            "#},
            "add permissions: {packages: write}",
        ),
        (
            indoc! {r#"
                - uses: docker/build-push-action@v7
                  with: {outputs: 'type=image,push=true'}
            "#},
            "add permissions: {contents: read, packages: write}",
        ),
        (
            indoc! {r#"
                - uses: docker/build-push-action@v7
                  with: {context: ., push: false}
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
            "add permissions with the access that \"docker build\" needs",
        ),
        (
            indoc! {r#"
                - uses: docker/login-action@v4
                  with: {username: x, password: '${{ secrets.OTHER }}'}
                - uses: docker/build-push-action@v7
                  with: {context: ., push: true}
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
            "add permissions with the access that \"npm ci\" needs",
        ),
        (
            "npm publish --provenance",
            "NODE_AUTH_TOKEN",
            "add permissions: {id-token: write, packages: write}",
        ),
        (
            "npm run release",
            "NODE_AUTH_TOKEN",
            "add permissions with the access that \"npm run release\" needs",
        ),
        (
            "npm ci",
            "GITHUB_TOKEN",
            "add permissions with the access that \"npm ci\" needs",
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
        actual: help_texts(indoc! {"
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
        actual: help_texts(indoc! {"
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
    help_of(findings(&fixture.build(), RULE))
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
                - uses: actions/checkout@v7
                - uses: example/tool@v1
            "#},
            without_an_input,
            "add permissions: {contents: read} to this job or the workflow, plus contents: write if \"example/tool@v1\" runs git push",
        ),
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
        actual: help_texts(&workflow_with_one_job("- uses: example/tool@v1")),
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
        help_of(findings(&fixture.build(), RULE))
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
        actual: help_texts(indoc! {"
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
        workflow_with_one_job(indoc! {r#"
            - uses: actions/checkout@v7
              with: {repository: example/repository}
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
            actual: applied_workflow_fixes(&workflow, RULE),
            expected: [],
            "{workflow}"
        );
    }
}
