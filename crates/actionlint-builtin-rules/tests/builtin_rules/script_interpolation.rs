use crate::common::{ProjectFixture, findings, manifest_findings, texts, workflow_findings};
use indoc::{formatdoc, indoc};

const RULE: &str = "script-interpolation";
const SYNTAX: &str = "unknown-script-value";
const SCALAR: &str = "scalar-pasted-into-script-text";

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

fn codes_and_texts_for(template: &str, expressions: &[&str]) -> Vec<(String, String)> {
    let steps: String = expressions
        .iter()
        .map(|expression| {
            format!(
                "      - run: {}\n",
                template.replace("EXPRESSION", expression)
            )
        })
        .collect();
    codes_and_texts(&job_with_steps(&steps))
}

fn findings_for(template: &str, expressions: &[&str]) -> Vec<String> {
    codes_and_texts_for(template, expressions)
        .into_iter()
        .map(|(_, text)| text)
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
        expected: "the runner pastes this number, boolean or null into the script text, where it can form a command word or a redirection"
    );
    similar_asserts::assert_eq!(
        actual: findings[1].help.as_deref(),
        expected: Some("pass it through an environment variable and read the variable as data")
    );
}

#[test]
fn echo_arguments_take_matrix_values_that_not_every_combination_holds() {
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
#[test]
fn echo_arguments_take_numbers_booleans_comparisons_and_status_values() {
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
        "inputs.enabled && env.ARGUMENT || 'darwin'",
        "case(inputs.enabled, 'linux', env.ARGUMENT)",
        "inputs.enabled && 'a=b' || 'b c'",
        "format('{0}', inputs.text, 1)",
    ];
    let accepted = [
        "inputs.count",
        "inputs.enabled",
        "github.sha",
        "github.run_id",
        "steps[inputs.id].outcome",
        "needs[inputs.job].result",
        "hashFiles('**/go.sum')",
        "toJSON(github.repository == null)",
        "toJSON(!github.repository)",
        "toJSON(inputs.enabled)",
        "inputs.include-hidden-files != 'true' && '--exclude=.[^/]*' || ''",
        "inputs.enabled && 'a=b' || 'b'",
        "contains(inputs.text, 'x')",
        "(inputs.text == 'x')",
        "!inputs.enabled",
        "github.repository_owner",
        "matrix.target",
        "github",
        "fromJSON('[1,2]')",
        "github.repositoryUrl",
        "github['repositoryUrl']",
        "runner.os",
        "job.status",
        "steps.test.conclusion",
        "steps.test.outcome",
        "steps['TEST']['CONCLUSION']",
        "needs.build.result",
        "needs['BUILD']['RESULT']",
        "'linux-x64'",
        "inputs.enabled && 'linux' || 'darwin'",
        "true && matrix.target",
        "false && env.ARGUMENT",
        "'linux' || env.ARGUMENT",
        "case(inputs.enabled, 'linux', 'darwin')",
        "case(true, 'linux', env.ARGUMENT)",
        "case(false, env.ARGUMENT, 'linux')",
        "success()",
        "'argument with spaces'",
        "'$(command)'",
        "'safe; command'",
        "'safe\"command'",
        "toJSON('safe')",
        "'#comment'",
        "'a!b'",
        "'{a,b}'",
        "'--exclude=x'",
        "'*.go'",
        "'~/cache'",
        "null",
        "1",
    ];
    let all: Vec<&str> = reported.iter().chain(&accepted).copied().collect();
    similar_asserts::assert_eq!(actual: findings_for("echo x${{ EXPRESSION }}", &all), expected: reported);
}

const VALUES_THAT_FORM_NO_COMMAND_WORD_IN_A_DATA_ARGUMENT: [&str; 18] = [
    "inputs.count",
    "inputs.enabled",
    "inputs.text == 'x'",
    "!inputs.enabled",
    "contains(inputs.text, 'x')",
    "startsWith(inputs.text, 'x')",
    "endsWith(inputs.text, 'x')",
    "hashFiles('**/go.sum')",
    "github.sha",
    "github.run_number",
    "steps[inputs.id].outcome",
    "needs[inputs.job].result",
    "inputs.enabled && inputs.count || 'b'",
    "inputs.enabled && (inputs.text == 'x') || 'b'",
    "inputs.enabled && contains(inputs.text, 'x') || 'b'",
    "inputs.enabled && hashFiles('**/go.sum') || 'b'",
    "case(inputs.enabled, 1, steps[inputs.id].outcome)",
    "inputs.enabled && 'a=b' || 'b'",
];

#[test]
fn echo_and_printf_data_arguments_take_each_kind_of_proven_value() {
    for template in [
        "echo ${{ EXPRESSION }}",
        "echo \"${{ EXPRESSION }}\"",
        "printf '%s\\n' '${{ EXPRESSION }}'",
        "echo '${{ EXPRESSION }}'>out",
        "echo ${{ EXPRESSION }} >out",
    ] {
        similar_asserts::assert_eq!(
            actual: findings_for(template, &VALUES_THAT_FORM_NO_COMMAND_WORD_IN_A_DATA_ARGUMENT),
            expected: Vec::<String>::new(),
            "{template}"
        );
    }
}

#[test]
fn a_proven_value_is_reported_where_it_can_form_a_command_word_or_a_redirection() {
    for template in [
        "${{ EXPRESSION }}",
        "echo hello; ${{ EXPRESSION }}",
        "echo ${{ EXPRESSION }}>out",
        "echo 2${{ EXPRESSION }}<in",
        "VALUE=${{ EXPRESSION }} echo hello",
        "eval ${{ EXPRESSION }}",
        "ls ${{ EXPRESSION }}",
        "echo $((${{ EXPRESSION }}))",
    ] {
        similar_asserts::assert_eq!(
            actual: findings_for(template, &VALUES_THAT_FORM_NO_COMMAND_WORD_IN_A_DATA_ARGUMENT),
            expected: VALUES_THAT_FORM_NO_COMMAND_WORD_IN_A_DATA_ARGUMENT,
            "{template}"
        );
    }
}

#[test]
fn a_number_or_boolean_before_a_redirection_keeps_the_scalar_code() {
    similar_asserts::assert_eq!(
        actual: codes_and_texts_for("echo ${{ EXPRESSION }}>out", &["inputs.count", "inputs.enabled"]),
        expected: owned(&[(SCALAR, "inputs.count"), (SCALAR, "inputs.enabled")])
    );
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
            "inputs.enabled && '--exclude=x' || ''",
            "steps[inputs.id].outcome",
            "github.sha",
            "inputs.count",
            "toJSON(inputs.enabled)",
            "inputs.enabled && inputs.text || 'b'",
            "inputs.enabled || 'b'",
            "!inputs.enabled",
            "case(inputs.enabled, inputs.text, 'c')",
        ]
    );
}

#[test]
fn arguments_of_a_named_command_take_only_values_that_are_words() {
    let expressions = [
        "inputs.enabled && '--exclude=x' || ''",
        "'--allow-no-files --diff'",
        "'a; id'",
        "inputs.text",
        "inputs.count",
        "'--allow-no-files'",
    ];
    similar_asserts::assert_eq!(
        actual: findings_for("ls \"${{ EXPRESSION }}\"", &expressions),
        expected: [
            "inputs.enabled && '--exclude=x' || ''",
            "inputs.text",
            "inputs.count",
        ]
    );
}

#[test]
fn the_step_environment_proves_words_and_echo_argument_texts() {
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
                  ls x${{ env.ARGUMENT }}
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
            "env.ARGUMENT",
            "env.SPACES",
            "env.FLAGS",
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

#[test]
fn matrix_values_that_may_be_missing_or_vary_are_reported() {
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
                  - {name: a, list: [x, y], flag: true, labels: {a: x, b: 1}}
                  - {name: b, list: [x, z], flag: false, labels: {a: y}}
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
                  echo x${{ matrix.config.labels[github.ref_name] }}
                  ls x${{ matrix.config.labels[github.ref_name] }}
                  echo x${{ matrix.config.flag }}
                  echo x${{ matrix.extra }}
                  ls x${{ matrix.extra }}
                  x${{ matrix.config.list[github.run_number] }}
                  x${{ matrix.config.flag }}
                  x${{ matrix.extra }}
    "#};
    similar_asserts::assert_eq!(
        actual: codes_and_texts(text),
        expected: owned(&[
            (SYNTAX, "matrix.config[github.ref_name]"),
            (SYNTAX, "matrix.config.labels[github.ref_name]"),
            (SYNTAX, "matrix.extra"),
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
        expected: owned(&[(SCALAR, "inputs.count")])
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
                ls ${{ github.sha }}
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
            ("action.yml", SYNTAX, "github.sha"),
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
                  run: ls x${{ github.ref_name }} ${{ github.sha }}
        "#},
        caller,
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [
            ("local/action.yml", SYNTAX, "github.ref_name"),
            ("local/action.yml", SYNTAX, "github.sha"),
        ]
    );
}

#[test]
fn a_run_value_that_is_one_expression_is_a_command_word() {
    similar_asserts::assert_eq!(
        actual: findings_for("${{ EXPRESSION }}", &["inputs.text", "'linux'"]),
        expected: ["inputs.text"]
    );
}

#[test]
fn an_expression_whose_every_outcome_is_a_literal_of_the_file_is_the_authors_own_text() {
    similar_asserts::assert_eq!(
        actual: findings_for(
            "fmt --diff ${{ EXPRESSION }}",
            &[
                "case(inputs.text == 'true', ' --excludes .github', '')",
                "(inputs.enabled && ' --check; rm -rf x' || '')",
                "case(inputs.text == 'a', 'b', inputs.id)",
            ]
        ),
        expected: [
            "(inputs.enabled && ' --check; rm -rf x' || '')",
            "case(inputs.text == 'a', 'b', inputs.id)",
        ]
    );
}

#[test]
fn a_composite_action_pastes_values_its_caller_supplies_without_a_finding() {
    let manifest = indoc! {r#"
        name: n
        description: d
        inputs:
          extraArgs: {description: e}
        runs:
          using: composite
          steps:
            - id: from-inputs
              shell: bash
              run: echo "value=${{ inputs.extraArgs }}" >> "$GITHUB_OUTPUT"
            - id: from-github
              shell: bash
              run: echo "value=${{ github.ref_name }}" >> "$GITHUB_OUTPUT"
            - id: from-the-script
              shell: bash
              run: echo "value=$(date)" >> "$GITHUB_OUTPUT"
            - shell: bash
              run: |
                fmt ${{ inputs.extraArgs }} ${{ format('--x={0}', inputs.extraArgs) }}
                fmt ${{ steps.from-inputs.outputs.value }}
                fmt ${{ steps.from-github.outputs.value }}
                fmt ${{ steps.from-the-script.outputs.value }}
    "#};
    similar_asserts::assert_eq!(
        actual: texts(&manifest_findings(manifest, RULE)),
        expected: [
            ("action.yml", SYNTAX, "github.ref_name"),
            ("action.yml", SYNTAX, "steps.from-github.outputs.value"),
            ("action.yml", SYNTAX, "steps.from-the-script.outputs.value"),
        ]
    );
}

#[test]
fn a_workflow_run_script_keeps_the_finding_for_its_own_inputs() {
    similar_asserts::assert_eq!(
        actual: findings_for("fmt ${{ EXPRESSION }}", &["inputs.text"]),
        expected: ["inputs.text"]
    );
}

#[test]
fn a_composite_output_comes_from_the_caller_only_when_its_producer_writes_only_known_records() {
    let manifest = indoc! {r#"
        name: n
        description: d
        inputs:
          label: {description: l}
        runs:
          using: composite
          steps:
            - id: known
              shell: bash
              run: |
                echo "label=${{ inputs.label }}" >> "$GITHUB_OUTPUT"
                echo 'mode=fast' >> "$GITHUB_OUTPUT"
            - id: mixed
              shell: bash
              run: |
                echo "label=${{ inputs.label }}" >> "$GITHUB_OUTPUT"
                echo "home=$HOME" >> "$GITHUB_OUTPUT"
            - id: printed
              shell: bash
              run: echo "${{ inputs.label }}"
            - shell: bash
              run: |
                fmt ${{ steps.known.outputs.label }} ${{ steps.known.outputs.mode }}
                fmt ${{ steps.mixed.outputs.label }} ${{ steps.mixed.outputs.home }}
                fmt ${{ steps.printed.outputs.label }}
    "#};
    similar_asserts::assert_eq!(
        actual: texts(&manifest_findings(manifest, RULE)),
        expected: [
            ("action.yml", SYNTAX, "steps.mixed.outputs.label"),
            ("action.yml", SYNTAX, "steps.mixed.outputs.home"),
            ("action.yml", SYNTAX, "steps.printed.outputs.label"),
        ]
    );
}

#[test]
fn a_chain_of_composite_outputs_reads_each_producer_once() {
    let producers: String = (1..=40)
        .map(|step| {
            let previous = step - 1;
            formatdoc! {r#"
                - id: s{step}
                  shell: bash
                  run: echo "v=${{{{ steps.s{previous}.outputs.v }}}}${{{{ steps.s{previous}.outputs.v }}}}" >> "$GITHUB_OUTPUT"
            "#}
        })
        .flat_map(|step| {
            step.lines()
                .map(|line| format!("    {line}\n"))
                .collect::<Vec<_>>()
        })
        .collect();
    let manifest = formatdoc! {r#"
        name: n
        description: d
        inputs:
          label: {{description: l}}
        runs:
          using: composite
          steps:
            - id: s0
              shell: bash
              run: echo "v=${{{{ inputs.label }}}}" >> "$GITHUB_OUTPUT"
        {producers}    - shell: bash
              run: fmt ${{{{ steps.s40.outputs.v }}}} ${{{{ github.sha }}}}
    "#};
    similar_asserts::assert_eq!(
        actual: texts(&manifest_findings(&manifest, RULE)),
        expected: [("action.yml", SYNTAX, "github.sha")]
    );
}

#[test]
fn an_input_whose_default_holds_untrusted_input_keeps_its_finding_in_the_action() {
    let manifest = indoc! {r#"
        name: n
        description: d
        inputs:
          title:
            description: t
            default: ${{ github.event.pull_request.title }}
          label:
            description: l
            default: ${{ github.ref_name }}
        runs:
          using: composite
          steps:
            - shell: bash
              run: fmt ${{ inputs.title }} ${{ inputs.label }}
    "#};
    similar_asserts::assert_eq!(
        actual: texts(&manifest_findings(manifest, RULE)),
        expected: [("action.yml", SYNTAX, "inputs.title")]
    );
}

#[test]
fn an_input_whose_default_holds_a_secret_keeps_its_finding_in_the_action() {
    similar_asserts::assert_eq!(
        actual: texts(&manifest_findings(
            include_str!("fixtures/input-with-a-secret-default-pasted-into-a-script-action.yml"),
            RULE
        )),
        expected: [("action.yml", SYNTAX, "inputs.token")]
    );
}

#[test]
fn a_data_argument_is_safe_only_when_every_value_of_the_shell_is_bash_or_sh() {
    let reported_under = |shells: &str| {
        codes_and_texts(&formatdoc! {r#"
            on: push
            jobs:
              test:
                strategy:
                  matrix:
                    shell: {shells}
                runs-on: ubuntu-latest
                defaults:
                  run:
                    shell: ${{{{ matrix.shell }}}}
                steps:
                  - run: echo "${{{{ github.run_id }}}}"
        "#})
    };
    similar_asserts::assert_eq!(
        actual: ["[bash, sh]", "[bash, pwsh]"].map(reported_under),
        expected: [Vec::new(), owned(&[(SYNTAX, "github.run_id")])]
    );
}

#[test]
fn a_composite_output_comes_from_the_caller_when_every_shell_of_its_producer_writes_known_records()
{
    let manifest = indoc! {r#"
        name: n
        description: d
        inputs:
          label: {description: l}
          posix: {description: p}
        runs:
          using: composite
          steps:
            - id: readable
              shell: ${{ inputs.posix == 'true' && 'sh' || 'bash' }}
              run: echo "label=${{ inputs.label }}" >> "$GITHUB_OUTPUT"
            - id: partly-readable
              shell: ${{ inputs.posix == 'true' && 'fish {0}' || 'bash' }}
              run: echo "label=${{ inputs.label }}" >> "$GITHUB_OUTPUT"
            - shell: bash
              run: fmt ${{ steps.readable.outputs.label }} ${{ steps.partly-readable.outputs.label }}
    "#};
    similar_asserts::assert_eq!(
        actual: texts(&manifest_findings(manifest, RULE)),
        expected: [("action.yml", SYNTAX, "steps.partly-readable.outputs.label")]
    );
}

/// A parse of the whole script for each of its values takes minutes.
#[test]
fn every_value_of_a_script_with_two_thousand_values_is_judged_by_its_own_place() {
    const VALUES_OF_EACH_KIND: usize = 1000;
    let lines: String = (0..VALUES_OF_EACH_KIND)
        .flat_map(|number| ["echo".to_owned(), format!("run-{number}")])
        .map(|command| format!("          {command} ${{{{ github.sha }}}}\n"))
        .collect();
    let findings = codes_and_texts(&job_with_steps(&format!("      - run: |\n{lines}")));
    let mut other_findings = findings.clone();
    other_findings.retain(|finding| *finding != (SYNTAX.to_owned(), "github.sha".to_owned()));
    similar_asserts::assert_eq!(
        actual: (findings.len(), other_findings),
        expected: (VALUES_OF_EACH_KIND, vec![])
    );
}

/// A parse of the producing script for each read of its outputs takes minutes.
#[test]
fn every_output_of_a_composite_step_with_a_thousand_outputs_is_judged_by_its_own_record() {
    const OUTPUT_COUNT: usize = 1000;
    let writes: String = (0..OUTPUT_COUNT)
        .map(|number| {
            let value = if number % 2 == 0 {
                "inputs.name"
            } else {
                "github.actor"
            };
            format!("        echo \"o{number}=${{{{ {value} }}}}\" >> \"$GITHUB_OUTPUT\"\n")
        })
        .collect();
    let reads: String = (0..OUTPUT_COUNT)
        .map(|number| format!("        run ${{{{ steps.write.outputs.o{number} }}}}\n"))
        .collect();
    let manifest = formatdoc!(
        r#"
            name: n
            description: d
            inputs:
              name:
                description: d
            runs:
              using: composite
              steps:
                - id: write
                  shell: bash
                  run: |
            {writes}    - shell: bash
                  run: |
            {reads}"#
    );
    let reported: Vec<String> = manifest_findings(&manifest, RULE)
        .into_iter()
        .map(|finding| finding.text)
        .filter(|text| text.starts_with("steps."))
        .collect();
    similar_asserts::assert_eq!(
        actual: reported,
        expected: (0..OUTPUT_COUNT)
            .filter(|number| number % 2 == 1)
            .map(|number| format!("steps.write.outputs.o{number}"))
            .collect::<Vec<_>>()
    );
}
