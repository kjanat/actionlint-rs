#[cfg(feature = "shellcheck")]
use crate::common::{ProjectFixture, findings, manifest_findings};
use crate::common::{texts, workflow_findings};
use indoc::{formatdoc, indoc};

const RULE: &str = "script-interpolation";
const SYNTAX: &str = "unknown-script-value";
const SCALAR: &str = "scalar-outside-data-argument";

fn codes_and_texts(text: &str) -> Vec<(String, String)> {
    workflow_findings(text, RULE)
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

const DISPATCH_INPUTS: &str = indoc! {r#"
    on:
      workflow_dispatch:
        inputs:
          enabled: {type: boolean}
          count: {type: number}
          text: {type: string}
          id: {type: string}
          job: {type: string}
          property: {type: string}
          include-hidden-files: {type: string}
"#};

fn job_with_steps(steps: &str) -> String {
    formatdoc!(
        r#"
            {DISPATCH_INPUTS}permissions: {{}}
            jobs:
              build:
                runs-on: ubuntu-latest
                outputs:
                  result: x
                steps:
                  - run: echo
              test:
                needs: build
                runs-on: ubuntu-latest
                strategy:
                  matrix:
                    target: [linux-x64]
                steps:
                  - id: test
                    run: echo
            {steps}"#
    )
}

fn findings_for(template: &str, expressions: &[&str]) -> Vec<String> {
    let steps: String = expressions
        .iter()
        .map(|expression| {
            format!(
                "      - run: {}\n",
                template.replace("EXPRESSION", expression)
            )
        })
        .collect();
    workflow_findings(&job_with_steps(&steps), RULE)
        .into_iter()
        .map(|finding| finding.text)
        .collect()
}

#[test]
fn script_interpolation_reports_the_go_contextual_matrix_example() {
    let findings = workflow_findings(
        include_str!("testdata/script_interpolation/examples-contextual_matrix_values.yaml"),
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("workflow.yml", SYNTAX, "matrix.os"),
            ("workflow.yml", SCALAR, "matrix.node"),
            ("workflow.yml", SYNTAX, "matrix.package.name"),
            ("workflow.yml", SCALAR, "matrix.package.optional"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "the runner pastes this value into the script text, where its characters may change the script's syntax"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: Some("pass it through an environment variable and read the variable as data")
    );
    similar_asserts::assert_eq!(
        actual: findings[1].message,
        expected: "the runner pastes this number, boolean or null into the script text outside a data argument of echo or printf, where it can form a command word or a redirection"
    );
    similar_asserts::assert_eq!(
        actual: findings[1].help.as_deref(),
        expected: Some("pass it through an environment variable and read the variable as data")
    );
}

#[cfg(feature = "shellcheck")]
#[test]
fn constant_matrix_rows_are_folded_like_the_go_fromjson_fixture() {
    similar_asserts::assert_eq!(
        actual: codes_and_texts(include_str!(
            "testdata/script_interpolation/err-invalid_json_in_fromjson.yaml"
        )),
        expected: owned(&[(SYNTAX, "matrix.invalid-1")])
    );
}

/// The cases follow `TestScriptInterpolationValueSafety` in the Go implementation.
///
/// - [`script-interpolation_test.go`, line 49][value-safety]
///
/// [value-safety]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/script-interpolation_test.go#L49
#[cfg(feature = "shellcheck")]
#[test]
fn data_arguments_of_echo_accept_the_values_go_proves_safe() {
    let reported = [
        "env.ARGUMENT",
        "inputs.text",
        "steps.test.outputs.value",
        "vars.ARGUMENT",
        "steps.test.outputs.conclusion",
        "needs.build.outputs.result",
        "steps.test[inputs.property]",
        "github.ref_name",
        "github.workflow",
        "github.actor",
        "'argument with spaces'",
        "'$(command)'",
        "'safe; command'",
        "'safe\"command'",
        "inputs.enabled && env.ARGUMENT || 'darwin'",
        "case(inputs.enabled, 'linux', env.ARGUMENT)",
        "toJSON('safe')",
        "'#comment'",
        "'a!b'",
        "'{a,b}'",
        "inputs.enabled && 'a=b' || 'b c'",
        "format('{0}', inputs.text, 1)",
    ];
    let accepted = [
        "matrix.target",
        "inputs.count",
        "inputs.enabled",
        "github",
        "fromJSON('[1,2]')",
        "github.repositoryUrl",
        "github['repositoryUrl']",
        "github.sha",
        "github.run_id",
        "runner.os",
        "job.status",
        "steps.test.conclusion",
        "steps.test.outcome",
        "steps['TEST']['CONCLUSION']",
        "steps[inputs.id].outcome",
        "needs.build.result",
        "needs['BUILD']['RESULT']",
        "needs[inputs.job].result",
        "'linux-x64'",
        "inputs.enabled && 'linux' || 'darwin'",
        "true && matrix.target",
        "false && env.ARGUMENT",
        "case(inputs.enabled, 'linux', 'darwin')",
        "case(true, 'linux', env.ARGUMENT)",
        "case(false, env.ARGUMENT, 'linux')",
        "hashFiles('**/go.sum')",
        "toJSON(github.repository == null)",
        "toJSON(!github.repository)",
        "toJSON(inputs.enabled)",
        "inputs.include-hidden-files != 'true' && '--exclude=.[^/]*' || ''",
        "'--exclude=x'",
        "inputs.enabled && 'a=b' || 'b'",
        "'*.go'",
        "'~/cache'",
        "contains(inputs.text, 'x')",
        "success()",
        "(inputs.text == 'x')",
        "!inputs.enabled",
        "null",
        "1",
        "github.repository_owner",
    ];
    let all: Vec<&str> = reported.iter().chain(&accepted).copied().collect();
    similar_asserts::assert_eq!(actual: findings_for("echo x${{ EXPRESSION }}", &all), expected: reported);
}

#[test]
fn command_words_need_values_that_are_words_even_when_echo_would_take_them() {
    let expressions = [
        "'a=b'",
        "'*.go'",
        "inputs.enabled && '--exclude=x' || ''",
        "steps[inputs.id].outcome",
        "steps.test.outcome",
        "github.sha",
        "github.repository",
        "matrix.target",
        "inputs.count",
        "toJSON(inputs.enabled)",
        "'linux'",
        "'fi'",
        "'2'",
        "inputs.enabled && inputs.text || 'b'",
        "inputs.enabled || 'b'",
        "(inputs.enabled && 'a') || 'b'",
        "!inputs.enabled",
        "case(inputs.enabled, 'a', inputs.text == 'x', 'b', 'c')",
        "case(inputs.enabled, inputs.text, 'c')",
        "fromJSON('{}')",
    ];
    similar_asserts::assert_eq!(
        actual: findings_for("x${{ EXPRESSION }} y", &expressions),
        expected: [
            "'a=b'",
            "'*.go'",
            "inputs.enabled && '--exclude=x' || ''",
            "steps[inputs.id].outcome",
            "github.sha",
            "inputs.count",
            "toJSON(inputs.enabled)",
            "'fi'",
            "'2'",
            "inputs.enabled && inputs.text || 'b'",
            "inputs.enabled || 'b'",
            "!inputs.enabled",
            "case(inputs.enabled, inputs.text, 'c')",
        ]
    );
}

#[cfg(feature = "shellcheck")]
#[test]
fn whole_literal_arguments_of_a_named_command_accept_closed_argument_lists() {
    let expressions = [
        "inputs.enabled && '--exclude=x' || ''",
        "'--allow-no-files --diff'",
        "'a; id'",
        "inputs.text",
        "inputs.count",
    ];
    similar_asserts::assert_eq!(
        actual: findings_for("ls \"${{ EXPRESSION }}\"", &expressions),
        expected: ["'a; id'", "inputs.text", "inputs.count"]
    );
    similar_asserts::assert_eq!(
        actual: findings_for("${{ EXPRESSION }} ls", &["'--allow-no-files --diff'"]),
        expected: ["'--allow-no-files --diff'"]
    );
}

#[cfg(feature = "shellcheck")]
#[test]
fn the_step_environment_proves_values_and_argument_lists() {
    let text = indoc! {r#"
        on:
          workflow_dispatch:
            inputs:
              text: {type: string}
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - env:
                  WORD: linux
                  ARGUMENT: a=b
                  SPACES: a b
                  BAD: a;b
                  FLAGS: --a --b
                  COMPUTED: ${{ inputs.text }}
                run: |
                  x${{ env.WORD }}
                  x${{ env.ARGUMENT }}
                  echo x${{ env.ARGUMENT }}
                  echo x${{ env.SPACES }}
                  ls ${{ env.FLAGS }}
                  ls ${{ env.SPACES }}
                  ls ${{ env.BAD }}
                  x${{ env.COMPUTED }}
                  x${{ env.word }}
                  x${{ env['WORD'] }}
    "#};
    similar_asserts::assert_eq!(
        actual: workflow_findings(text, RULE)
            .into_iter()
            .map(|finding| finding.text)
            .collect::<Vec<_>>(),
        expected: vec![
            "env.ARGUMENT",
            "env.SPACES",
            "env.BAD",
            "env.COMPUTED",
            "env.word",
        ],
    );
}

#[test]
fn windows_runners_compare_environment_names_ignoring_case() {
    let text = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: windows-latest
            steps:
              - env:
                  Word: linux
                shell: bash
                run: x${{ env.WORD }}
              - shell: bash
                run: x${{ env.WORD }}
    "#};
    similar_asserts::assert_eq!(actual: codes_and_texts(text), expected: owned(&[(SYNTAX, "env.WORD")]));
}

#[cfg(feature = "shellcheck")]
#[test]
fn matrix_values_that_may_be_missing_or_vary_hold_only_as_data_arguments() {
    let text = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                os: [linux, macos]
                config:
                  - {name: a, list: [x, y]}
                  - {name: b, list: [x]}
                include:
                  - os: linux
                    extra: e
                  - os: windows
                    other: 'o p'
                node-version: [20]
                computed: ['${{ github.sha }}']
            steps:
              - run: |
                  x${{ matrix.os }}
                  x${{ matrix.extra }}
                  echo x${{ matrix.extra }}
                  echo x${{ matrix.other }}
                  x${{ matrix.config.name }}
                  x${{ matrix.config['name'] }}
                  x${{ matrix.config.list[0] }}
                  x${{ matrix.config.list[1] }}
                  echo x${{ matrix.config.list[1] }}
                  echo x${{ matrix.config.list[github.run_number] }}
                  x${{ matrix.config.list[github.run_number] }}
                  echo x${{ matrix.config[github.ref_name] }}
    "#};
    similar_asserts::assert_eq!(
        actual: codes_and_texts(text),
        expected: owned(&[
            (SYNTAX, "matrix.os"),
            (SYNTAX, "matrix.extra"),
            (SYNTAX, "matrix.extra"),
            (SYNTAX, "matrix.other"),
            (SYNTAX, "matrix.config.name"),
            (SYNTAX, "matrix.config['name']"),
            (SYNTAX, "matrix.config.list[0]"),
            (SYNTAX, "matrix.config.list[1]"),
            (SYNTAX, "matrix.config.list[1]"),
            (SYNTAX, "matrix.config.list[github.run_number]"),
            (SYNTAX, "matrix.config.list[github.run_number]"),
            (SYNTAX, "matrix.config[github.ref_name]"),
        ])
    );
}

#[cfg(feature = "shellcheck")]
#[test]
fn literal_matrix_values_prove_paths_through_objects_and_arrays() {
    let text = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                os: [linux, macos]
                config:
                  - {name: a, list: [x, y], flag: true}
                  - {name: b, list: [x, z], flag: false}
                include:
                  - os: linux
                    extra: e
                  - os: macos
                    extra: f
            steps:
              - run: |
                  x${{ matrix.os }}
                  x${{ matrix.config.name }}
                  x${{ matrix.config['NAME'] }}
                  x${{ matrix.config.list[1] }}
                  echo x${{ matrix.config.list[github.run_number] }}
                  echo x${{ matrix.config[github.ref_name] }}
                  echo x${{ matrix.config.flag }}
                  echo x${{ matrix.extra }}
                  x${{ matrix.config.list[github.run_number] }}
                  x${{ matrix.config.flag }}
                  x${{ matrix.extra }}
    "#};
    similar_asserts::assert_eq!(
        actual: codes_and_texts(text),
        expected: owned(&[
            (SYNTAX, "matrix.config[github.ref_name]"),
            (SYNTAX, "matrix.config.list[github.run_number]"),
            (SCALAR, "matrix.config.flag"),
            (SYNTAX, "matrix.extra"),
        ])
    );
}

#[test]
fn computed_matrices_and_unknown_shells_prove_nothing() {
    let computed = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                os: [linux]
                computed: ['${{ github.sha }}']
            steps:
              - run: x${{ matrix.os }}
    "#};
    similar_asserts::assert_eq!(actual: codes_and_texts(computed), expected: owned(&[(SYNTAX, "matrix.os")]));
    let pwsh = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - shell: pwsh
                run: |
                  echo ${{ 'linux' }}
                  echo ${{ inputs.count }}
                  echo ${{ github }}
    "#};
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&format!(
            "{DISPATCH_INPUTS}{}",
            pwsh.trim_start_matches("on: push\n")
        )),
        expected: owned(&[(SYNTAX, "'linux'"), (SCALAR, "inputs.count")])
    );
}

#[test]
fn untrusted_values_and_invalid_expressions_are_left_to_other_rules() {
    let text = indoc! {r#"
        on:
          workflow_dispatch:
            inputs:
              text: {type: string}
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: |
                  x${{ github.event.issue.title }}
                  x${{ secrets.TOKEN }}
                  x${{ inputs.missing }}
                  x${{ unknown.context }}
    "#};
    similar_asserts::assert_eq!(actual: workflow_findings(text, RULE), expected: vec![]);
}

#[cfg(feature = "shellcheck")]
#[test]
fn composite_action_run_steps_and_github_script_inputs_are_checked() {
    let manifest = indoc! {r#"
        name: n
        description: d
        inputs:
          value: {description: v}
        runs:
          using: composite
          steps:
            - shell: bash
              run: |
                echo x${{ inputs.value }}
                echo ${{ github.sha }}
            - shell: pwsh
              run: echo ${{ github.sha }}
            - uses: actions/github-script@v7
              with:
                script: console.log('${{ github.sha }}')
                github-token: ${{ inputs.value }}
    "#};
    let findings = manifest_findings(manifest, RULE);
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("action.yml", SYNTAX, "inputs.value"),
            ("action.yml", SYNTAX, "github.sha"),
            ("action.yml", SYNTAX, "github.sha"),
        ]
    );
    let workflow = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/github-script@v7
                with:
                  script: console.log(${{ github.run_id }}, '${{ github.sha }}', ${{ fromJSON('[1]') }})
                  retries: ${{ github.run_id }}
    "#};
    similar_asserts::assert_eq!(
        actual: codes_and_texts(workflow),
        expected: owned(&[(SYNTAX, "github.run_id"), (SYNTAX, "github.sha")])
    );
}

#[cfg(feature = "shellcheck")]
#[test]
fn composite_steps_run_through_the_rule_from_a_calling_workflow() {
    let mut fixture = ProjectFixture::new();
    let workflow = fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./local
        "#},
    );
    let caller = fixture.caller_steps(workflow, "./local")[0];
    fixture.manifest_called_by(
        "local/action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - shell: sh
                  run: printf '%s' x${{ github.ref_name }} ${{ github.sha }}
        "#},
        caller,
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [("local/action.yml", SYNTAX, "github.ref_name")]
    );
}

#[test]
fn data_arguments_are_proved_only_by_the_shell_parser() {
    let found = findings_for("echo x${{ EXPRESSION }}", &["inputs.count", "github.sha"]);
    #[cfg(feature = "shellcheck")]
    similar_asserts::assert_eq!(actual: found, expected: Vec::<String>::new());
    #[cfg(not(feature = "shellcheck"))]
    similar_asserts::assert_eq!(actual: found, expected: ["inputs.count", "github.sha"]);
}

#[test]
fn a_run_value_that_is_one_expression_is_a_command_word() {
    similar_asserts::assert_eq!(
        actual: findings_for("${{ EXPRESSION }}", &["inputs.text", "'linux'"]),
        expected: ["inputs.text"]
    );
}
