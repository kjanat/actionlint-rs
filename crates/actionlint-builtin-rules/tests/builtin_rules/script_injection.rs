use crate::common::{ProjectFixture, findings, texts, workflow_findings};
use indoc::indoc;

fn injection_texts(text: &str) -> Vec<(String, String)> {
    workflow_findings(text, "script-injection")
        .into_iter()
        .map(|finding| (finding.code, finding.text))
        .collect()
}

fn owned(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(code, text)| ((*code).to_owned(), (*text).to_owned()))
        .collect()
}

#[test]
fn script_injection_reports_the_go_example_workflow() {
    let findings = workflow_findings(
        include_str!("testdata/script_injection/examples-untrusted_input.yaml"),
        "script-injection",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "untrusted-interpolation",
                "github.event.pull_request.title"
            ),
            (
                "workflow.yml",
                "untrusted-interpolation",
                "github.event.head_commit.author.name"
            ),
            (
                "workflow.yml",
                "untrusted-interpolation",
                "github.event.*.body"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "\"github.event.pull_request.title\" is untrusted input, and the runner pastes it into the script text before the script runs, so it can run as code"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: Some("pass it through an environment variable and read the variable in the script")
    );
    similar_asserts::assert_eq!(
        actual: findings[2].message,
        expected: "the object filter extracts the untrusted inputs \"github.event.issue.body\", \"github.event.pull_request.body\", \"github.event.comment.body\", \"github.event.review.body\", \"github.event.discussion.body\", and the runner pastes them into the script text before the script runs, so they can run as code"
    );
}

#[test]
fn script_injection_reports_the_go_error_fixtures() {
    similar_asserts::assert_eq!(
        actual: injection_texts(include_str!(
            "testdata/script_injection/err-github_script_untrusted_input.yaml"
        )),
        expected: owned(&[("untrusted-interpolation", "github.event.issue.title")])
    );
    similar_asserts::assert_eq!(
        actual: injection_texts(include_str!(
            "testdata/script_injection/err-nested_untrusted_input.yaml"
        )),
        expected: owned(&[(
            "untrusted-interpolation",
            "github.event.pages[github.event.commits[github.event.issue.title].author.name].page_name"
        )])
    );
    similar_asserts::assert_eq!(
        actual: injection_texts(include_str!(
            "testdata/script_injection/ok-untrusted_inputs.yaml"
        )),
        expected: []
    );
}

#[test]
fn script_injection_reports_secrets_in_script_text() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: GH_TOKEN="${{ secrets.TOKEN }}" gh api user
                  - run: docker login --password "${{ github.token }}"
                  - env:
                      GH_TOKEN: ${{ secrets.TOKEN }}
                    run: gh api user
                  - if: secrets.TOKEN != ''
                    run: echo ${{ secrets.TOKEN != '' }}
        "#},
        "script-injection",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("workflow.yml", "secret-interpolation", "secrets.TOKEN"),
            ("workflow.yml", "secret-interpolation", "github.token"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "secret \"secrets.TOKEN\" is pasted into the script text, where tracing, error messages and process listings can show it"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: Some("pass it through an environment variable and read the variable in the script")
    );
}

/// An array or object index selects no secret, and the runner gives null.
#[test]
fn a_secret_selected_by_an_object_index_is_no_secret_interpolation() {
    similar_asserts::assert_eq!(
        actual: injection_texts(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo "${{ secrets[github] }}"
                  - run: echo "${{ secrets[env.NAME] }}"
        "#}),
        expected: owned(&[("secret-interpolation", "secrets[env.NAME]")])
    );
}

#[test]
fn a_secret_in_a_composite_action_is_reported_only_as_an_unavailable_context() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ secrets.TOKEN }}
        "#},
    );
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: echo ${{ secrets.TOKEN }}
                  shell: bash
        "#},
    );
    let project = fixture.build();
    similar_asserts::assert_eq!(
        actual: texts(&findings(&project, "context-availability")),
        expected: [("action.yml", "unavailable-context", "secrets")]
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings(&project, "script-injection")),
        expected: [("workflow.yml", "secret-interpolation", "secrets.TOKEN")]
    );
}

#[test]
fn script_injection_reports_job_steps_and_composite_steps_only_in_scripts() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: issues
            run-name: ${{ github.event.issue.title }}
            env:
              TITLE: ${{ github.event.issue.title }}
            jobs:
              test:
                name: ${{ github.event.issue.title }}
                runs-on: ubuntu-latest
                steps:
                  - run: echo "${{ github.event.issue.body }}"
                  - uses: actions/github-script@v9
                    with:
                      github-token: ${{ github.event.issue.title }}
                      script: console.log(${{ github.event.issue.title }})
                  - uses: actions/stale@v10
                    with:
                      script: ${{ github.event.issue.title }}
        "#},
    );
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: echo ${{ github.event.comment.body }}
                  shell: bash
                  env:
                    BODY: ${{ github.event.comment.body }}
        "#},
    );
    let findings = findings(&fixture.build(), "script-injection");
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "untrusted-interpolation",
                "github.event.issue.body"
            ),
            (
                "workflow.yml",
                "untrusted-interpolation",
                "github.event.issue.title"
            ),
            (
                "action.yml",
                "untrusted-interpolation",
                "github.event.comment.body"
            ),
        ]
    );
}
