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
    assert_eq!(
        texts(&findings),
        [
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
    assert_eq!(
        findings[0].message,
        "\"github.event.pull_request.title\" is untrusted input, and the runner pastes it into the script text before the script runs, so it can run as code"
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("pass it through an environment variable and read the variable in the script")
    );
    assert_eq!(
        findings[2].message,
        "the object filter extracts the untrusted inputs \"github.event.issue.body\", \"github.event.pull_request.body\", \"github.event.comment.body\", \"github.event.review.body\", \"github.event.discussion.body\", and the runner pastes them into the script text before the script runs, so they can run as code"
    );
}

#[test]
fn script_injection_reports_the_go_error_fixtures() {
    assert_eq!(
        injection_texts(include_str!(
            "testdata/script_injection/err-github_script_untrusted_input.yaml"
        )),
        owned(&[("untrusted-interpolation", "github.event.issue.title")])
    );
    assert_eq!(
        injection_texts(include_str!(
            "testdata/script_injection/err-nested_untrusted_input.yaml"
        )),
        owned(&[(
            "untrusted-interpolation",
            "github.event.pages[github.event.commits[github.event.issue.title].author.name].page_name"
        )])
    );
    assert_eq!(
        injection_texts(include_str!(
            "testdata/script_injection/ok-untrusted_inputs.yaml"
        )),
        []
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
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "secret-interpolation", "secrets.TOKEN"),
            ("workflow.yml", "secret-interpolation", "github.token"),
        ]
    );
    assert_eq!(
        findings[0].message,
        "secret \"secrets.TOKEN\" is pasted into the script text, where tracing, error messages and process listings can show it"
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("pass it through an environment variable and read the variable in the script")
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
    assert_eq!(
        texts(&findings),
        [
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

#[test]
fn untrusted_input_stays_untrusted_through_a_property_of_a_computed_value() {
    assert_eq!(
        injection_texts(indoc! {r#"
            on: issues
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo "${{ fromJSON(github.event.issue.body).title }}"
                  - run: echo "${{ fromJSON(github.event.issue.body)['title'] }}"
        "#}),
        owned(&[
            ("untrusted-interpolation", "github.event.issue.body"),
            ("untrusted-interpolation", "github.event.issue.body"),
        ])
    );
}
