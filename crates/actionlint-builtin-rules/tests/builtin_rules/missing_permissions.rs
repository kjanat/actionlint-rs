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
            "actions: read, checks: read, pull-requests: read, statuses: read",
        ),
        (
            "gh pr view 1",
            "actions: read, checks: read, pull-requests: read, statuses: read",
        ),
        (
            "gh pr view 1 --json title,statusCheckRollup --jq .title",
            "actions: read, checks: read, pull-requests: read, statuses: read",
        ),
        (
            "gh pr list --json=statusCheckRollup",
            "actions: read, checks: read, pull-requests: read, statuses: read",
        ),
        ("gh pr view 1 --json title", "pull-requests: read"),
        ("gh pr view 1 --web", "pull-requests: read"),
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
        (
            "gh release view v1 --repo $GITHUB_REPOSITORY_OWNER/other",
            "gh release view",
        ),
        ("GH_REPO=cli/cli gh release view v1", "gh release view"),
        (
            "export GH_REPO=cli/cli; gh release view v1",
            "gh release view",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: proposal_for_steps(&step(command)),
            expected: format!("add permissions with the access that \"{name}\" needs"),
            "{command}"
        );
    }
    similar_asserts::assert_eq!(
        actual: proposal_for_steps(&step("gh pr view 1 --json \"$FIELDS\"")),
        expected: "add permissions: {pull-requests: read}, plus the access that \"gh pr view\" needs"
    );
}

#[test]
fn the_github_command_line_works_on_the_repository_in_its_variable() {
    let step = |repository: &str, command: &str| {
        proposal_for_steps(&formatdoc! {"
            - run: {command}
              env: {{GH_TOKEN: '${{{{ github.token }}}}', GH_REPO: '{repository}'}}
        "})
    };
    for (repository, command, proposal) in [
        (
            "cli/cli",
            "gh release list",
            "add permissions with the access that \"gh release list\" needs",
        ),
        (
            "${{ github.repository_owner }}/other",
            "gh release list",
            "add permissions with the access that \"gh release list\" needs",
        ),
        (
            "${{ github.repository }}",
            "gh release list",
            "add permissions: {contents: read}",
        ),
        (
            "cli/cli",
            "gh release list --repo ${{ github.repository }}",
            "add permissions: {contents: read}",
        ),
        (
            "cli/cli",
            "GH_REPO=$GITHUB_REPOSITORY gh release list",
            "add permissions: {contents: read}",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: step(repository, command),
            expected: proposal,
            "{repository} {command}"
        );
    }
}

#[test]
fn a_token_in_the_standard_input_of_a_program_counts_as_its_use() {
    for (script, proposal) in [
        (
            indoc! {r#"
                echo ${{ github.token }} | oras login ghcr.io --username x --password-stdin
                oras push ghcr.io/x/y:1 file
            "#},
            "add permissions: {packages: write}",
        ),
        (
            indoc! {r#"
                echo "${{ secrets.GITHUB_TOKEN }}" | helm registry login ghcr.io --username "$GITHUB_ACTOR" --password-stdin
                helm push chart.tgz oci://ghcr.io/example
            "#},
            "add permissions: {packages: write}",
        ),
        (
            indoc! {r#"
                podman login ghcr.io --username x --password-stdin <<< "${{ github.token }}"
                podman push ghcr.io/x/y
            "#},
            "add permissions: {packages: write}",
        ),
        (
            indoc! {r#"
                printf '%s' "${{ github.token }}" | base64 | skopeo login ghcr.io --username x --password-stdin
                skopeo inspect docker://ghcr.io/x/y
            "#},
            "add permissions: {packages: read}",
        ),
        (
            "crane auth login ghcr.io -u x -p ${{ github.token }}",
            "add permissions: {packages: read}, plus the access that \"crane auth login\" needs",
        ),
        (
            "echo ${{ github.token }} | oras login registry.example.com --username x --password-stdin",
            "add permissions with the access that \"oras login\" needs",
        ),
        (
            "echo ${{ github.token }} | docker login registry.example.com --username x --password-stdin",
            "add permissions with the access that \"docker login\" needs",
        ),
        (
            "helm push chart.tgz oci://registry.example.com/example",
            "add permissions: {}",
        ),
        (
            "echo ${{ github.token }} | ./release.sh",
            "add permissions with the access that \"./release.sh\" needs",
        ),
        (
            "echo ${{ github.token }} | $PROGRAM",
            "add permissions with the access that \"$PROGRAM\" needs",
        ),
        (
            "./release.sh <<< \"${{ github.token }}\"",
            "add permissions with the access that \"./release.sh\" needs",
        ),
        (
            indoc! {r#"
                curl --config - https://example.com <<'EOF'
                user = "x:${{ github.token }}"
                EOF
            "#},
            "add permissions with the access that \"curl\" needs",
        ),
        (
            indoc! {r#"
                login() { ./login.sh; }
                echo ${{ github.token }} | login
            "#},
            "add permissions with the access that \"login\" needs",
        ),
        (
            indoc! {r#"
                call() { curl --header "$1" https://example.com; }
                call "Bearer ${{ github.token }}"
            "#},
            "add permissions with the access that \"call\" needs",
        ),
        (
            indoc! {r#"
                read -r value <<< "${{ github.token }}"
                curl --user "x:$value" https://example.com
            "#},
            "add permissions with the access that \"curl\" needs",
        ),
        (
            indoc! {r#"
                for value in ${{ github.token }}; do
                  curl --user "x:$value" https://example.com
                done
            "#},
            "add permissions with the access that \"curl\" needs",
        ),
        (
            "echo ${{ github.token }} | npm config set token -",
            "add permissions with the access that \"npm config\" needs",
        ),
        (
            indoc! {r#"
                echo "https://x:${{ github.token }}@github.com" | git credential approve
                git push
            "#},
            "add permissions: {contents: write}",
        ),
        (
            indoc! {r#"
                docker login "$REGISTRY" --username x --password-stdin < <(echo ${{ github.token }})
                docker pull "$REGISTRY/x/y"
            "#},
            "add permissions: {packages: read}",
        ),
        ("echo ${{ github.token }} | wc -c", "add permissions: {}"),
        (
            "echo ${{ github.token }} | wc -c | ./report.sh",
            "add permissions: {}",
        ),
        (
            "test -n \"${{ github.token }}\" | ./report.sh",
            "add permissions: {}",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: proposal_for_steps(&run_step(script, "")),
            expected: proposal,
            "{script}"
        );
    }
    for (script, proposal) in [
        (
            "printenv TOKEN | oras login ghcr.io --username x --password-stdin; oras pull ghcr.io/x/y",
            "add permissions: {packages: read}",
        ),
        (
            "env | sort | curl --data @- https://example.com",
            "add permissions with the access that \"curl\" and \"env\" need",
        ),
        (
            "helm install app oci://ghcr.io/x/y",
            "add permissions with the access that \"helm install\" needs",
        ),
        (
            "echo $(curl --user \"x:$TOKEN\" https://example.com) | cat | wget --input-file - ",
            "add permissions with the access that \"curl\" needs",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: proposal_for_steps(&run_step(script, "env: {TOKEN: '${{ github.token }}'}")),
            expected: proposal,
            "{script}"
        );
    }
    similar_asserts::assert_eq!(
        actual: proposal_for_steps(indoc! {r#"
            - run: gh issue create
              env: {GH_TOKEN: '${{ github.token }}'}
            - run: |
                gh auth login --with-token <<< "${{ github.token }}"
                curl --header "Bearer $(gh auth token)" https://example.com
        "#}),
        expected: "add permissions: {issues: write}, plus the access that \"curl\" needs"
    );
}

/// A step with a script in a block scalar and the other keys of the step.
fn run_step(script: &str, other_keys: &str) -> String {
    let lines: Vec<String> = script
        .trim_end()
        .lines()
        .map(|line| format!("    {line}"))
        .collect();
    let keys = if other_keys.is_empty() {
        String::new()
    } else {
        format!("\n  {other_keys}")
    };
    format!("- run: |\n{}{keys}", lines.join("\n"))
}

#[test]
fn a_file_with_the_job_token_counts_for_the_command_that_reads_it() {
    let checkout = indoc! {"
        - uses: actions/checkout@v7
          with: {persist-credentials: false}
    "};
    for (steps, proposal) in [
        (
            [
                run_step(
                    r#"echo "//npm.pkg.github.com/:_authToken=${{ secrets.GITHUB_TOKEN }}" > ~/.npmrc"#,
                    "",
                ),
                run_step("npm publish", ""),
            ],
            "add permissions: {packages: write}",
        ),
        (
            [
                run_step(
                    r#"echo "//npm.pkg.github.com/:_authToken=$TOKEN" >> .npmrc"#,
                    "env: {TOKEN: '${{ github.token }}'}",
                ),
                run_step("npm ci", ""),
            ],
            "add permissions with the access that \"npm ci\" needs",
        ),
        (
            [
                run_step(
                    r#"echo "https://x:${{ github.token }}@github.com" > ~/.git-credentials"#,
                    "",
                ),
                run_step("git push", ""),
            ],
            "add permissions: {contents: write}",
        ),
        (
            [
                run_step(
                    indoc! {r#"
                        cat <<EOF > ~/.netrc
                        machine github.com login x password ${{ github.token }}
                        EOF
                    "#},
                    "",
                ),
                run_step("git fetch origin", ""),
            ],
            "add permissions: {contents: read}",
        ),
        (
            [
                run_step(
                    indoc! {r#"
                        cat <<EOF > settings.xml
                        <password>${{ github.token }}</password>
                        EOF
                    "#},
                    "",
                ),
                run_step("mvn --settings settings.xml deploy", ""),
            ],
            "add permissions with the access that \"mvn\" and the reader of \"settings.xml\" need",
        ),
        (
            [
                run_step(r#"echo "${{ github.token }}" > token.txt"#, ""),
                run_step(
                    "gh auth login --with-token < token.txt; gh issue create",
                    "",
                ),
            ],
            "add permissions: {issues: write}",
        ),
        (
            [
                run_step(r#"echo "${{ github.token }}" > "$HOME/token.txt""#, ""),
                run_step(
                    "gh auth login --with-token < \"$HOME/token.txt\"; gh issue create",
                    "",
                ),
            ],
            "add permissions: {issues: write}",
        ),
        (
            [
                run_step(r#"echo "${{ github.token }}" > token.txt"#, ""),
                run_step(
                    "cat token.txt | gh auth login --with-token; ./release.sh",
                    "",
                ),
            ],
            "add permissions with the access that \"./release.sh\" needs",
        ),
        (
            [
                run_step(r#"echo "${{ github.token }}" | tee token.txt"#, ""),
                run_step(
                    "curl --header \"Bearer $(<token.txt)\" https://example.com",
                    "",
                ),
            ],
            "add permissions with the access that \"curl\" and the reader of \"token.txt\" need",
        ),
        (
            [
                run_step(r#"sed -i "s/TOKEN/${{ github.token }}/" config.json"#, ""),
                run_step("echo ok", ""),
            ],
            "add permissions with the access that the reader of \"config.json\" needs",
        ),
        (
            [
                run_step(
                    indoc! {r#"
                        { echo first; echo "${{ github.token }}"; } > token.txt
                    "#},
                    "",
                ),
                run_step("echo ok", ""),
            ],
            "add permissions with the access that the reader of \"token.txt\" needs",
        ),
        (
            [
                run_step(
                    indoc! {r#"
                        echo "${{ github.token }}" > /dev/null
                        echo "${{ github.token }}" >> "$GITHUB_STEP_SUMMARY"
                        cat <<'EOF' > script.sh
                        echo "$TOKEN"
                        EOF
                    "#},
                    "env: {TOKEN: '${{ github.token }}'}",
                ),
                run_step("echo ok", ""),
            ],
            "add permissions: {}",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: proposal_for_steps(&steps.join("\n")),
            expected: proposal,
            "{steps:?}"
        );
    }
    similar_asserts::assert_eq!(
        actual: proposal_and_fixes_for_steps(&format!(
            "{checkout}{}",
            run_step(
                indoc! {r#"
                    echo "//npm.pkg.github.com/:_authToken=${{ secrets.GITHUB_TOKEN }}" > ~/.npmrc
                    npm ci
                    npm publish
                "#},
                ""
            )
        )),
        expected: (
            "add permissions: {contents: read, packages: write}, plus the access that \"npm ci\" needs".to_owned(),
            vec![],
        )
    );
}

#[test]
fn a_step_output_with_the_job_token_holds_it_for_later_steps() {
    let later_step = |script: &str, output: &str| {
        proposal_for_steps(&format!(
            "{}\n{}",
            run_step(script, "id: Token"),
            run_step(
                "gh pr comment 1",
                &format!("env: {{GH_TOKEN: \"${{{{ {output} }}}}\"}}")
            )
        ))
    };
    let writes_the_value =
        r#"echo "value=${{ secrets.BOT_TOKEN || github.token }}" >> "$GITHUB_OUTPUT""#;
    let writes_a_group = indoc! {r#"
        {
          echo "number=1"
          printf 'value=%s\nother=x\n' "${{ github.token }}"
        } >> "$GITHUB_OUTPUT"
    "#};
    for (script, output, proposal) in [
        (
            writes_the_value,
            "steps.token.outputs.value",
            "add permissions: {pull-requests: write}",
        ),
        (
            writes_the_value,
            "steps.token.outputs['value']",
            "add permissions: {pull-requests: write}",
        ),
        (
            writes_the_value,
            "toJSON(steps.token.outputs)",
            "add permissions: {pull-requests: write}",
        ),
        (
            writes_the_value,
            "toJSON(steps)",
            "add permissions: {pull-requests: write}",
        ),
        (
            "echo -n \"value=${{ github.token }}\" >> $GITHUB_OUTPUT",
            "steps.token.outputs.other",
            "add permissions: {}",
        ),
        (
            writes_the_value,
            "steps.token.outputs.other",
            "add permissions: {}",
        ),
        (
            writes_a_group,
            "steps.token.outputs.value",
            "add permissions: {pull-requests: write}",
        ),
        (
            "echo value=1 >> $GITHUB_OUTPUT",
            "steps.token.outputs.value",
            "add permissions: {}",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: later_step(script, output),
            expected: proposal,
            "{script} {output}"
        );
    }
    similar_asserts::assert_eq!(
        actual: proposal_for_steps(indoc! {r#"
            - id: token
              shell: pwsh
              run: |
                "value=${{ github.token }}" >> $env:GITHUB_OUTPUT
                "GH_TOKEN=${{ github.token }}" >> $env:GITHUB_ENV
            - run: gh issue create
            - run: gh pr comment 1
              env: {GH_TOKEN: '${{ steps.token.outputs.value }}'}
        "#}),
        expected: "add permissions: {issues: write, pull-requests: write}, plus the access that a \"pwsh\" script needs"
    );
    similar_asserts::assert_eq!(
        actual: help_with_an_action(
            indoc! {r#"
                - uses: example/tool@v1
                  id: tool
                - run: gh pr comment 1
                  env: {GH_TOKEN: '${{ steps.tool.outputs.token }}'}
            "#},
            indoc! {r#"
                name: tool
                description: tool
                outputs:
                  token: {description: token, value: '${{ steps.inner.outputs.value }}'}
                runs:
                  using: composite
                  steps:
                    - id: inner
                      run: echo "value=${{ github.token }}" >> "$GITHUB_OUTPUT"
                      shell: bash
            "#}
        ),
        expected: "add permissions: {pull-requests: write} to this job or the workflow"
    );
}

#[test]
fn a_variable_for_later_steps_holds_the_token_under_its_name() {
    let later_step = |script: &str| {
        proposal_for_steps(&format!(
            "{}\n{}",
            run_step(script, "env: {TOKEN: '${{ github.token }}'}"),
            run_step("gh pr comment 1", "")
        ))
    };
    for (script, proposal) in [
        (
            "echo \"GH_TOKEN=$TOKEN\" >> \"$GITHUB_ENV\"",
            "add permissions: {pull-requests: write}",
        ),
        (
            "echo \"OTHER=$TOKEN\" >> \"$GITHUB_ENV\"",
            "add permissions: {}",
        ),
        (
            "cat <<< \"GH_TOKEN=$TOKEN\" >> \"$GITHUB_ENV\"",
            "add permissions: {pull-requests: write}",
        ),
    ] {
        similar_asserts::assert_eq!(actual: later_step(script), expected: proposal, "{script}");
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
            "- run: env GH_TOKEN=${{ github.token }} timeout 60 gh pr comment 1",
            "add permissions: {pull-requests: write}",
        ),
        (
            indoc! {r#"
                - run: |
                    GH_TOKEN=${{ secrets.GITHUB_TOKEN }}
                    export GH_TOKEN
                    gh pr comment 1
            "#},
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
            indoc! {r#"
                - run: ./dump.sh
                  env: {CONTEXT: '${{ toJSON(github) }}'}
            "#},
            "add permissions with the access that \"./dump.sh\" needs",
        ),
        (
            indoc! {r#"
                - run: ./dump.sh
                  env: {CONTEXT: '${{ toJSON(secrets) }}'}
            "#},
            "add permissions with the access that \"./dump.sh\" needs",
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
        (
            "",
            "timeout 60 git push",
            "add permissions: {contents: write}",
        ),
        (
            "",
            "git lfs push origin main",
            "add permissions: {contents: write}",
        ),
        (
            "",
            "git subtree push --prefix dist origin gh-pages",
            "add permissions: {contents: write}",
        ),
        ("", "git lfs pull", "add permissions: {contents: read}"),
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
        ("run: eval \"$COMMAND\"", "\"eval\""),
        ("run: bash -c \"git push\"", "\"bash -c\""),
        ("run: bash -euo pipefail -c './release.sh'", "\"bash\""),
        ("run: bash -O extglob release.sh", "\"bash\""),
        ("run: bash", "\"bash\""),
        ("run: node <<< \"require('child_process')\"", "\"node\""),
        ("run: curl https://example.com | bash", "\"bash\""),
        ("run: bash -s -- release <<< ./release.sh", "\"bash\""),
        ("run: python release.py", "\"python release.py\""),
        ("run: python -m mkdocs gh-deploy", "\"python -m mkdocs\""),
        (
            "run: python -c 'import subprocess; subprocess.run(x)'",
            "\"python -c\"",
        ),
        (
            "run: node -e \"require('child_process').exec(x)\"",
            "\"node\"",
        ),
        ("run: trap 'git push' EXIT", "\"trap\""),
        ("run: command $PROGRAM", "\"command\""),
        ("run: command make release", "\"make release\""),
        ("run: timeout 60 ./release.sh", "\"./release.sh\""),
        ("run: timeout $LIMIT make release", "\"make release\""),
        ("run: env VERSION=1 make release", "\"make release\""),
        ("run: xargs -I {} ./release.sh {}", "\"./release.sh\""),
        ("run: eval 'git -C docs push'", "\"eval\""),
        ("run: eval 'git lfs push'", "\"eval\""),
        ("run: eval 'nice -n 5 ./release.sh'", "\"eval\""),
        ("run: eval 'timeout 60 ./release.sh'", "\"eval\""),
        ("run: release.sh", "\"release.sh\""),
        ("run: .github/release", "\".github/release\""),
        (
            "run: $GITHUB_WORKSPACE/bin/release",
            "\"$GITHUB_WORKSPACE/bin/release\"",
        ),
        ("run: $PROGRAM push", "\"$PROGRAM\""),
        (
            "run: ${{ matrix.devScript }} layout",
            "\"${{ matrix.devScript }}\"",
        ),
        ("run: make release", "\"make release\""),
        ("run: make $TARGET", "\"make\""),
        ("run: make -C docs build-and-deploy", "\"make\""),
        ("run: just release", "\"just release\""),
        ("run: turbo run release", "\"turbo run release\""),
        ("run: mise run release", "\"mise run release\""),
        ("run: mise exec -- ./release.sh", "\"mise exec\""),
        ("run: ./gradlew release", "\"./gradlew release\""),
        ("run: mvn release:prepare", "\"mvn release:prepare\""),
        ("run: cargo xtask release", "\"cargo xtask\""),
        ("run: cargo xtask", "\"cargo xtask\""),
        ("run: cargo make deploy", "\"cargo make\""),
        ("run: cargo run --bin release", "\"cargo run\""),
        ("run: go run ./cmd/release", "\"go run ./cmd/release\""),
        ("run: dotnet run --project build", "\"dotnet run\""),
        ("run: deno run -A release.ts", "\"deno run\""),
        ("run: deno task release", "\"deno task\""),
        ("run: npm run deploy", "\"npm run deploy\""),
        ("run: npm start", "\"npm start\""),
        ("run: npm exec gh-pages", "\"npm exec gh-pages\""),
        (
            "run: bun run scripts/test.ts",
            "\"bun run scripts/test.ts\"",
        ),
        ("run: bun release.ts", "\"bun release.ts\""),
        ("run: yarn deploy", "\"yarn deploy\""),
        ("run: yarn workspace site deploy", "\"yarn workspace\""),
        (
            "run: yarn workspaces foreach run deploy",
            "\"yarn workspaces\"",
        ),
        ("run: uv run release.py", "\"uv run release.py\""),
        ("run: npx gh-pages -d dist", "\"npx gh-pages\""),
        (
            "run: node_modules/.bin/release-it",
            "\"node_modules/.bin/release-it\"",
        ),
        ("run: lerna publish", "\"lerna publish\""),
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
        ("{run: '& $tool release', shell: pwsh}", "a \"pwsh\" script"),
        (
            "{run: '$result = ./release.ps1', shell: pwsh}",
            "a \"pwsh\" script",
        ),
        (
            "{run: 'if (Test-Path x) { ./release.ps1 }', shell: pwsh}",
            "a \"pwsh\" script",
        ),
        ("{run: call release.bat, shell: cmd}", "a \"cmd\" script"),
        ("{run: iex $script, shell: pwsh}", "a \"pwsh\" script"),
        (
            "{run: 'os.system(command)', shell: python}",
            "a \"python\" script",
        ),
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
        "run: whoami",
        "run: node -v",
        "run: env | sort",
        "run: tsc --noEmit",
        "run: eslint .",
        "run: ruff check .",
        "run: shellcheck scripts/*.sh",
        "run: terraform fmt -check",
        "run: pytest",
        "run: python -m pip install -e .",
        "run: python -m build",
        "run: python3 -m pytest tests",
        "run: python --version",
        "run: python -c 'print(1)'",
        "run: node -p \"require('./package.json').version\"",
        "run: node --test",
        "run: perl -pi -e 's/a/b/' file",
        "run: bash --version",
        "run: bash -c 'npm test'",
        "run: bash -euo pipefail -c 'npm test'",
        "run: python <<< 'print(1)'",
        "run: uvx ruff check",
        "run: timeout 60 git fetch",
        "run: eval \"$(ssh-agent -s)\"",
        "run: source .venv/bin/activate",
        "run: dotnet restore && dotnet build && dotnet test",
        "run: npm test",
        "run: npm run build",
        "run: npm run test:unit -- --watch=false",
        "run: npm --prefix site run lint",
        "run: npm exec eslint .",
        "run: pnpm test",
        "run: pnpm --filter site lint",
        "run: yarn build",
        "run: yarn eslint .",
        "run: yarn workspace site build",
        "run: yarn workspaces foreach run build",
        "run: bun test",
        "run: bun",
        "run: npx eslint .",
        "run: node_modules/.bin/eslint .",
        "run: $(go env GOPATH)/bin/staticcheck ./...",
        "{run: '\"$HOME/.local/bin/tool\" check'}",
        "run: bundle install && bundle exec rspec",
        "run: uv sync && uv run pytest",
        "run: mise install && mise run test && mise exec -- pytest",
        "run: go get && go generate ./... && go vet ./...",
        "run: go run github.com/example/tool@v1.0.0",
        "run: cargo xtask check",
        "run: cargo make build",
        "run: cargo clippy",
        "run: deno task test && deno lint",
        "run: ./gradlew build",
        "run: ./mvnw --batch-mode verify",
        "run: ./configure && make && make install",
        "run: make -C docs test VERSION=1",
        "run: just test",
        "run: just",
        "run: timeout 60 npm test",
        "run: nohup",
        "run: command -v make",
        "run: command npm test",
        "run: git submodule foreach 'git checkout main'",
        "{run: npm test, shell: pwsh}",
        "{run: '$version = Get-Content version.txt', shell: pwsh}",
        "{run: '$json | ConvertTo-Json', shell: pwsh}",
        "{run: 'REM release.bat', shell: cmd}",
        "{run: 'print(1)', shell: python}",
        "run: cargo +nightly test --locked",
        "run: npm ci",
        "run: yarn --frozen-lockfile",
        "run: go build ./...",
        "run: make --version",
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
            expected: "add permissions: {contents: read}",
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
    for (repository, proposal) in [
        (
            "${{ github.repository }}",
            "add permissions: {contents: read}",
        ),
        (
            "${{ github.event.pull_request.head.repo.full_name || github.repository }}",
            "add permissions: {contents: read}",
        ),
        (
            "${{ matrix.repository }}",
            "add permissions with contents: read if this repository is \"${{ matrix.repository }}\"",
        ),
        (
            "${{ github.repository_owner }}/docs",
            "add permissions with contents: read if this repository is \"${{ github.repository_owner }}/docs\"",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: proposal_for_steps(&formatdoc! {"
                - uses: actions/checkout@v7
                  with: {{repository: '{repository}'}}
            "}),
            expected: proposal,
            "{repository}"
        );
    }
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
                  - run: npm run deploy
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
        expected: "add permissions: {contents: read} to the workflow and permissions: {} to job \"lint\", plus contents: write if one of \"./release.sh\" in job \"script\" and \"npm run deploy\" in job \"test\" runs git push and contents: read if this repository is \"example/own\" in job \"lint\""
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

#[test]
fn a_script_is_read_under_each_shell_that_can_run_it() {
    let help = |runs_on: &str, matrix: &str, shell: &str, script: &str| {
        help_texts(&formatdoc! {"
            on: push
            jobs:
              build:
                runs-on: {runs_on}
                strategy: {{matrix: {matrix}}}
                steps:
                  - uses: actions/checkout@v7
                  - run: {script}
                    {shell}
        "})
        .replace(" to this job or the workflow", "")
    };
    let pwsh = "add permissions: {contents: read}, plus contents: write if a \"pwsh\" script runs git push";
    for (runs_on, matrix, shell, script, expected) in [
        (
            "windows-latest",
            "{}",
            "",
            "npm test",
            "add permissions: {contents: read}",
        ),
        ("windows-latest", "{}", "", "./release.ps1", pwsh),
        ("[self-hosted, windows]", "{}", "", "./release.ps1", pwsh),
        (
            "${{ matrix.os }}",
            "{os: [ubuntu-latest, windows-latest]}",
            "",
            "./release",
            "add permissions: {contents: read}, plus contents: write if \"./release\" runs git push",
        ),
        (
            "ubuntu-latest",
            "{shell: [bash, pwsh]}",
            "shell: '${{ matrix.shell }}'",
            "./release",
            "add permissions: {contents: read}, plus contents: write if one of \"./release\" and a \"pwsh\" script runs git push",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: help(runs_on, matrix, shell, script),
            expected: expected,
            "{runs_on} {matrix} {script}"
        );
    }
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
    for (step, expected) in [
        ("- uses: example/tool@v1", no_use),
        (
            indoc! {r#"
                - uses: example/tool@v1
                  env: {GITHUB_TOKEN: '${{ github.token }}'}
            "#},
            unknown,
        ),
        (
            indoc! {r#"
                - uses: actions/checkout@v7
                - uses: example/tool@v1
            "#},
            "add permissions: {contents: read} to this job or the workflow, plus contents: write if \"example/tool@v1\" runs git push",
        ),
    ] {
        let mut fixture = ProjectFixture::new();
        fixture.workflow("workflow.yml", &workflow_with_one_job(step));
        fixture.resolve_all_to_dockerfile("example/tool@v1", "tool");
        similar_asserts::assert_eq!(
            actual: help_of(findings(&fixture.build(), RULE)),
            expected: expected,
            "{step}"
        );
    }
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

/// The first input is the job of the [starter workflow `blank.yml`][blank] of GitHub.
///
/// [blank]: https://github.com/actions/starter-workflows/blob/e3c451d60f119b71caebf13c98ac45da6e15b4b7/ci/blank.yml
#[test]
fn a_fix_stands_above_the_comment_of_the_key_after_it() {
    let fixed_texts = |workflow: &str| {
        applied_workflow_fixes(workflow, RULE)
            .into_iter()
            .map(|fix| fix.fixed_text)
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: fixed_texts(indoc! {"
            on: push

            jobs:
              # This workflow contains a single job called \"build\"
              build:
                # The type of runner that the job will run on
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v4
        "}),
        expected: [indoc! {"
            on: push

            jobs:
              # This workflow contains a single job called \"build\"
              build:
                permissions:
                  contents: read
                # The type of runner that the job will run on
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v4
        "}]
    );
    similar_asserts::assert_eq!(
        actual: fixed_texts(indoc! {"
            on: push
            # A remark about the trigger.

            # The jobs of this workflow.
            # They print a word.
            jobs:
              first:
                runs-on: ubuntu-latest
                steps: [{run: echo ok}]
              second:
                runs-on: ubuntu-latest
                steps: [{run: echo ok}]
        "}),
        expected: [indoc! {"
            on: push
            # A remark about the trigger.

            permissions: {}

            # The jobs of this workflow.
            # They print a word.
            jobs:
              first:
                runs-on: ubuntu-latest
                steps: [{run: echo ok}]
              second:
                runs-on: ubuntu-latest
                steps: [{run: echo ok}]
        "}]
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
