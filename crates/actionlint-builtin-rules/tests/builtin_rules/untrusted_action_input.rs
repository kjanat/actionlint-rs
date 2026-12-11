use crate::common::{ProjectFixture, findings, texts};
use indoc::{formatdoc, indoc};

const RULE: &str = "untrusted-action-input";
const CODE: &str = "untrusted-value-pasted-into-action-script";

const FORMAT_ACTION: &str = indoc! {r#"
    name: Format
    description: Format the code
    inputs:
      autofix: {description: a}
      extraArgs: {description: e}
      derived: {description: d}
      safe: {description: s}
    runs:
      using: composite
      steps:
        - id: args
          shell: bash
          run: echo "value=${{ inputs.derived }}" >> "$GITHUB_OUTPUT"
        - shell: bash
          env:
            SAFE: ${{ inputs.safe }}
          run: |
            fmt ${{ case(inputs.autofix == 'true', ' --excludes .github', '') }} ${{ inputs.extraArgs }}
            fmt ${{ steps.args.outputs.value }} "$SAFE"
"#};

fn findings_of_a_caller_passing(with: &str) -> Vec<(String, String, String)> {
    findings_of_a_caller_passing_to(FORMAT_ACTION, with)
}

fn findings_of_a_caller_passing_to(action: &str, with: &str) -> Vec<(String, String, String)> {
    let with: String = with
        .lines()
        .map(|line| format!("          {line}\n"))
        .collect();
    let workflow = formatdoc! {r#"
        on: pull_request
        permissions: {{}}
        jobs:
          format:
            runs-on: ubuntu-latest
            steps:
              - uses: ./format
                with:
        {with}"#};
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", &workflow);
    let action = fixture.manifest("format/action.yml", action);
    fixture.resolve_all_to_manifest("./format", action, "format");
    texts(&findings(&fixture.build(), RULE))
        .into_iter()
        .map(|(file, code, text)| (file.to_owned(), code.to_owned(), text.to_owned()))
        .collect()
}

fn finding(text: &str) -> (String, String, String) {
    ("workflow.yml".to_owned(), CODE.to_owned(), text.to_owned())
}

#[test]
fn an_untrusted_value_for_an_input_the_action_pastes_into_a_script_is_reported_at_the_caller() {
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing(indoc! {r#"
            extraArgs: --title ${{ github.event.pull_request.title }}
            derived: ${{ github.head_ref }}
        "#}),
        expected: [
            finding("github.event.pull_request.title"),
            finding("github.head_ref"),
        ]
    );
}

#[test]
fn an_untrusted_value_for_an_input_the_action_reads_as_data_or_compares_is_no_finding() {
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing(indoc! {r#"
            autofix: ${{ github.event.pull_request.title }}
            safe: ${{ github.event.pull_request.body }}
            extraArgs: ${{ github.sha }}
        "#}),
        expected: []
    );
}

#[test]
fn an_input_that_only_decides_between_literals_of_the_action_is_no_finding() {
    let action = indoc! {r#"
        name: Format
        description: Format the code
        inputs:
          flag: {description: f}
        runs:
          using: composite
          steps:
            - shell: bash
              run: fmt ${{ inputs.flag && '--fix' || '' }}
    "#};
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing_to(
            action,
            "flag: ${{ github.event.pull_request.title }}\n"
        ),
        expected: []
    );
}

#[test]
fn an_input_the_action_pastes_into_a_github_script_is_reported_at_the_caller() {
    let action = indoc! {r#"
        name: Comment
        description: Comment on the pull request
        inputs:
          message: {description: m}
        runs:
          using: composite
          steps:
            - uses: actions/github-script@v7
              with:
                script: console.log('${{ inputs.message }}')
    "#};
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing_to(
            action,
            "message: ${{ github.event.pull_request.title }}\n"
        ),
        expected: [finding("github.event.pull_request.title")]
    );
}
