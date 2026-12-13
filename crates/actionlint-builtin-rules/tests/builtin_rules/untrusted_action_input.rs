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

#[test]
fn an_input_forwarded_to_a_nested_action_that_pastes_it_is_reported_at_the_caller() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: pull_request
            permissions: {}
            jobs:
              format:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./wrapper
                    with:
                      title: ${{ github.event.pull_request.title }}
                      body: ${{ github.event.pull_request.body }}
        "#},
    );
    let wrapper = fixture.manifest(
        "wrapper/action.yml",
        indoc! {r#"
            name: Wrapper
            description: Forward to the inner action
            inputs:
              title: {description: t}
              body: {description: b}
            runs:
              using: composite
              steps:
                - uses: ./inner
                  with:
                    pasted: ${{ inputs.title }}
                    read: ${{ inputs.body }}
        "#},
    );
    let inner = fixture.manifest(
        "inner/action.yml",
        indoc! {r#"
            name: Inner
            description: Paste one input
            inputs:
              pasted: {description: p}
              read: {description: r}
            runs:
              using: composite
              steps:
                - shell: bash
                  env:
                    READ: ${{ inputs.read }}
                  run: echo ${{ inputs.pasted }} "$READ"
        "#},
    );
    fixture.resolve_all_to_manifest("./wrapper", wrapper, "wrapper");
    fixture.resolve_all_to_manifest("./inner", inner, "inner");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [("workflow.yml", CODE, "github.event.pull_request.title")]
    );
}

#[test]
fn an_action_that_calls_itself_is_read_once() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: pull_request
            permissions: {}
            jobs:
              format:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./loop
                    with:
                      value: ${{ github.event.pull_request.title }}
        "#},
    );
    let action = fixture.manifest(
        "loop/action.yml",
        indoc! {r#"
            name: Loop
            description: Call itself
            inputs:
              value: {description: v}
            runs:
              using: composite
              steps:
                - uses: ./loop
                  with:
                    value: ${{ inputs.value }}
                - shell: bash
                  run: echo ${{ inputs.value }}
        "#},
    );
    fixture.resolve_all_to_manifest("./loop", action, "loop");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [("workflow.yml", CODE, "github.event.pull_request.title")]
    );
}

#[test]
fn an_input_only_in_a_case_branch_that_cannot_be_chosen_is_no_finding() {
    let action = indoc! {r#"
        name: Format
        description: Format the code
        inputs:
          never: {description: n}
          afterChosen: {description: a}
          maybe: {description: m}
          mode: {description: o}
        runs:
          using: composite
          steps:
            - shell: bash
              run: |
                fmt ${{ case(false, inputs.never, 'safe') }}
                fmt ${{ case(true, 'safe', inputs.mode == 'x', inputs.afterChosen, 'safe') }}
                fmt ${{ case(inputs.mode == 'x', inputs.maybe, 'safe') }}
    "#};
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing_to(
            action,
            indoc! {r#"
                never: ${{ github.event.pull_request.title }}
                afterChosen: ${{ github.event.pull_request.title }}
                maybe: ${{ github.event.pull_request.body }}
            "#}
        ),
        expected: [finding("github.event.pull_request.body")]
    );
}

#[test]
fn an_action_that_calls_one_nested_action_twice_forwards_the_input_of_each_call() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: pull_request
            permissions: {}
            jobs:
              format:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./wrapper
                    with:
                      title: ${{ github.event.pull_request.title }}
                      body: ${{ github.event.pull_request.body }}
        "#},
    );
    let wrapper = fixture.manifest(
        "wrapper/action.yml",
        indoc! {r#"
            name: Wrapper
            description: Call the inner action twice
            inputs:
              title: {description: t}
              body: {description: b}
            runs:
              using: composite
              steps:
                - uses: ./inner
                  with:
                    pasted: ${{ inputs.title }}
                - uses: ./inner
                  with:
                    pasted: ${{ inputs.body }}
        "#},
    );
    let inner = fixture.manifest(
        "inner/action.yml",
        indoc! {r#"
            name: Inner
            description: Paste one input
            inputs:
              pasted: {description: p}
            runs:
              using: composite
              steps:
                - shell: bash
                  run: echo ${{ inputs.pasted }}
        "#},
    );
    fixture.resolve_all_to_manifest("./wrapper", wrapper, "wrapper");
    fixture.resolve_all_to_manifest("./inner", inner, "inner");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [
            ("workflow.yml", CODE, "github.event.pull_request.title"),
            ("workflow.yml", CODE, "github.event.pull_request.body"),
        ]
    );
}

#[test]
fn a_secret_for_an_input_the_action_pastes_into_a_script_is_reported_at_the_caller() {
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing(indoc! {r#"
            extraArgs: --token ${{ secrets.TOKEN }}
            safe: ${{ secrets.OTHER }}
        "#}),
        expected: [(
            "workflow.yml".to_owned(),
            "secret-pasted-into-action-script".to_owned(),
            "secrets.TOKEN".to_owned()
        )]
    );
}

#[test]
fn an_input_only_in_a_logical_operand_that_is_never_chosen_is_no_finding() {
    let action = indoc! {r#"
        name: Format
        description: Format the code
        inputs:
          afterTruthy: {description: a}
          afterFalsy: {description: f}
          chosen: {description: c}
        runs:
          using: composite
          steps:
            - shell: bash
              run: |
                fmt ${{ 'safe' || inputs.afterTruthy }}
                fmt ${{ false && inputs.afterFalsy }}
                fmt ${{ inputs.mode == 'x' && inputs.chosen }}
    "#};
    similar_asserts::assert_eq!(
        actual: findings_of_a_caller_passing_to(
            action,
            indoc! {r#"
                afterTruthy: ${{ github.event.pull_request.title }}
                afterFalsy: ${{ github.event.pull_request.title }}
                chosen: ${{ github.event.pull_request.body }}
            "#}
        ),
        expected: [finding("github.event.pull_request.body")]
    );
}

#[test]
fn an_untrusted_default_forwarded_to_a_nested_action_that_pastes_it_is_reported_at_the_forward() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("fixtures/caller-omitting-an-input-with-an-untrusted-default-workflow.yml"),
    );
    let wrapper = fixture.manifest(
        "wrapper/action.yml",
        include_str!("fixtures/wrapper-with-an-untrusted-default-action.yml"),
    );
    let inner = fixture.manifest(
        "inner/action.yml",
        include_str!("fixtures/inner-pasting-an-input-action.yml"),
    );
    fixture.resolve_all_to_manifest("./wrapper", wrapper, "wrapper");
    fixture.resolve_all_to_manifest("./inner", inner, "inner");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [("wrapper/action.yml", CODE, "${{ inputs.title }}")]
    );
}

#[test]
fn a_secret_default_forwarded_to_a_nested_action_that_pastes_it_is_reported_at_the_forward() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("fixtures/caller-omitting-an-input-with-an-untrusted-default-workflow.yml"),
    );
    let wrapper = fixture.manifest(
        "wrapper/action.yml",
        include_str!("fixtures/wrapper-with-a-secret-default-action.yml"),
    );
    let inner = fixture.manifest(
        "inner/action.yml",
        include_str!("fixtures/inner-pasting-an-input-action.yml"),
    );
    fixture.resolve_all_to_manifest("./wrapper", wrapper, "wrapper");
    fixture.resolve_all_to_manifest("./inner", inner, "inner");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [(
            "wrapper/action.yml",
            "secret-pasted-into-action-script",
            "${{ inputs.token }}"
        )]
    );
}

#[test]
fn a_property_of_a_forwarded_input_carries_the_input_to_the_nested_action() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("fixtures/caller-passing-an-untrusted-payload-workflow.yml"),
    );
    let wrapper = fixture.manifest(
        "wrapper/action.yml",
        include_str!("fixtures/wrapper-forwarding-a-property-of-a-payload-action.yml"),
    );
    let inner = fixture.manifest(
        "inner/action.yml",
        include_str!("fixtures/inner-pasting-an-input-action.yml"),
    );
    fixture.resolve_all_to_manifest("./wrapper", wrapper, "wrapper");
    fixture.resolve_all_to_manifest("./inner", inner, "inner");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [("workflow.yml", CODE, "github.event.pull_request")]
    );
}
