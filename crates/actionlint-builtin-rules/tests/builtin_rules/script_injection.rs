use crate::common::{ProjectFixture, findings, texts, workflow_findings};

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
        "\"github.event.pull_request.title\" is untrusted input, and the runner pastes it into the script text before the script runs, so it can run as code; pass it through an environment variable and read the variable"
    );
    assert_eq!(
        findings[2].message,
        "the object filter extracts the untrusted inputs \"github.event.issue.body\", \"github.event.pull_request.body\", \"github.event.comment.body\", \"github.event.review.body\", \"github.event.discussion.body\", and the runner pastes them into the script text before the script runs, so they can run as code; pass the value through an environment variable and read the variable"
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
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: GH_TOKEN=\"${{ secrets.TOKEN }}\" gh api user\n      - run: docker login --password \"${{ github.token }}\"\n      - env:\n          GH_TOKEN: ${{ secrets.TOKEN }}\n        run: gh api user\n      - if: secrets.TOKEN != ''\n        run: echo ${{ secrets.TOKEN != '' }}\n",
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
        "secret \"secrets.TOKEN\" is pasted into the script text, where tracing, error messages and process listings can show it; pass it through an environment variable and read the variable"
    );
}

#[test]
fn script_injection_reports_job_steps_and_composite_steps_only_in_scripts() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        "on: issues\nrun-name: ${{ github.event.issue.title }}\nenv:\n  TITLE: ${{ github.event.issue.title }}\njobs:\n  test:\n    name: ${{ github.event.issue.title }}\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo \"${{ github.event.issue.body }}\"\n      - uses: actions/github-script@v9\n        with:\n          github-token: ${{ github.event.issue.title }}\n          script: console.log(${{ github.event.issue.title }})\n      - uses: actions/stale@v10\n        with:\n          script: ${{ github.event.issue.title }}\n",
    );
    fixture.manifest(
        "action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - run: echo ${{ github.event.comment.body }}\n      shell: bash\n      env:\n        BODY: ${{ github.event.comment.body }}\n",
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
