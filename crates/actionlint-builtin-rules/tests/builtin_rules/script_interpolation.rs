#[cfg(feature = "shellcheck")]
use crate::common::{ProjectFixture, findings, manifest_findings};
use crate::common::{texts, workflow_findings};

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

const DISPATCH_INPUTS: &str = "on:\n  workflow_dispatch:\n    inputs:\n      enabled: {type: boolean}\n      count: {type: number}\n      text: {type: string}\n      id: {type: string}\n      job: {type: string}\n      property: {type: string}\n      include-hidden-files: {type: string}\n";

fn job_with_steps(steps: &str) -> String {
    format!(
        "{DISPATCH_INPUTS}permissions: {{}}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    outputs:\n      result: x\n    steps:\n      - run: echo\n  test:\n    needs: build\n    runs-on: ubuntu-latest\n    strategy:\n      matrix:\n        target: [linux-x64]\n    steps:\n      - id: test\n        run: echo\n{steps}"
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
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", SYNTAX, "matrix.os"),
            ("workflow.yml", SCALAR, "matrix.node"),
            ("workflow.yml", SYNTAX, "matrix.package.name"),
            ("workflow.yml", SCALAR, "matrix.package.optional"),
        ]
    );
    assert_eq!(
        findings[0].message,
        "the runner pastes this value into the script text, where its characters may change the script's syntax; pass it through an environment variable and read the variable as data. Quotes around ${{ }} do not help: the runner substitutes the value before the shell reads the quotes"
    );
    assert_eq!(
        findings[1].message,
        "the runner pastes this number, boolean or null into the script text outside a data argument of echo or printf, where it can form a command word or a redirection; pass it through an environment variable and read the variable as data"
    );
}

#[cfg(feature = "shellcheck")]
#[test]
fn constant_matrix_rows_are_folded_like_the_go_fromjson_fixture() {
    assert_eq!(
        codes_and_texts(include_str!(
            "testdata/script_interpolation/err-invalid_json_in_fromjson.yaml"
        )),
        owned(&[(SYNTAX, "matrix.invalid-1")])
    );
}

// The cases follow TestScriptInterpolationValueSafety in upstream/actionlint internal/checking/rules/correctness/script-interpolation_test.go:49.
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
    assert_eq!(findings_for("echo x${{ EXPRESSION }}", &all), reported);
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
    assert_eq!(
        findings_for("x${{ EXPRESSION }} y", &expressions),
        [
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
    assert_eq!(
        findings_for("ls \"${{ EXPRESSION }}\"", &expressions),
        ["'a; id'", "inputs.text", "inputs.count"]
    );
    assert_eq!(
        findings_for("${{ EXPRESSION }} ls", &["'--allow-no-files --diff'"]),
        ["'--allow-no-files --diff'"]
    );
}

#[cfg(feature = "shellcheck")]
#[test]
fn the_step_environment_proves_values_and_argument_lists() {
    let text = job_with_steps(
        "      - env:\n          WORD: linux\n          ARGUMENT: a=b\n          SPACES: a b\n          BAD: a;b\n          FLAGS: --a --b\n          COMPUTED: ${{ inputs.text }}\n        run: |\n          x${{ env.WORD }}\n          x${{ env.ARGUMENT }}\n          echo x${{ env.ARGUMENT }}\n          echo x${{ env.SPACES }}\n          ls ${{ env.FLAGS }}\n          ls ${{ env.SPACES }}\n          ls ${{ env.BAD }}\n          x${{ env.COMPUTED }}\n          x${{ env.word }}\n          x${{ env['WORD'] }}\n",
    );
    assert_eq!(
        workflow_findings(&text, RULE)
            .into_iter()
            .map(|finding| finding.text)
            .collect::<Vec<_>>(),
        [
            "env.ARGUMENT",
            "env.SPACES",
            "env.BAD",
            "env.COMPUTED",
            "env.word",
        ]
    );
}

#[test]
fn windows_runners_compare_environment_names_ignoring_case() {
    let text = "on: push\npermissions: {}\njobs:\n  test:\n    runs-on: windows-latest\n    steps:\n      - env:\n          Word: linux\n        shell: bash\n        run: x${{ env.WORD }}\n      - shell: bash\n        run: x${{ env.WORD }}\n";
    assert_eq!(codes_and_texts(text), owned(&[(SYNTAX, "env.WORD")]));
}

#[cfg(feature = "shellcheck")]
#[test]
fn matrix_values_that_may_be_missing_or_vary_hold_only_as_data_arguments() {
    let text = "on: push\npermissions: {}\njobs:\n  test:\n    runs-on: ubuntu-latest\n    strategy:\n      matrix:\n        os: [linux, macos]\n        config:\n          - {name: a, list: [x, y]}\n          - {name: b, list: [x]}\n        include:\n          - os: linux\n            extra: e\n          - os: windows\n            other: 'o p'\n        node-version: [20]\n        computed: ['${{ github.sha }}']\n    steps:\n      - run: |\n          x${{ matrix.os }}\n          x${{ matrix.extra }}\n          echo x${{ matrix.extra }}\n          echo x${{ matrix.other }}\n          x${{ matrix.config.name }}\n          x${{ matrix.config['name'] }}\n          x${{ matrix.config.list[0] }}\n          x${{ matrix.config.list[1] }}\n          echo x${{ matrix.config.list[1] }}\n          echo x${{ matrix.config.list[github.run_number] }}\n          x${{ matrix.config.list[github.run_number] }}\n          echo x${{ matrix.config[github.ref_name] }}\n";
    assert_eq!(
        codes_and_texts(text),
        owned(&[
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
    let text = "on: push\npermissions: {}\njobs:\n  test:\n    runs-on: ubuntu-latest\n    strategy:\n      matrix:\n        os: [linux, macos]\n        config:\n          - {name: a, list: [x, y], flag: true}\n          - {name: b, list: [x, z], flag: false}\n        include:\n          - os: linux\n            extra: e\n          - os: macos\n            extra: f\n    steps:\n      - run: |\n          x${{ matrix.os }}\n          x${{ matrix.config.name }}\n          x${{ matrix.config['NAME'] }}\n          x${{ matrix.config.list[1] }}\n          echo x${{ matrix.config.list[github.run_number] }}\n          echo x${{ matrix.config[github.ref_name] }}\n          echo x${{ matrix.config.flag }}\n          echo x${{ matrix.extra }}\n          x${{ matrix.config.list[github.run_number] }}\n          x${{ matrix.config.flag }}\n          x${{ matrix.extra }}\n";
    assert_eq!(
        codes_and_texts(text),
        owned(&[
            (SYNTAX, "matrix.config[github.ref_name]"),
            (SYNTAX, "matrix.config.list[github.run_number]"),
            (SCALAR, "matrix.config.flag"),
            (SYNTAX, "matrix.extra"),
        ])
    );
}

#[test]
fn computed_matrices_and_unknown_shells_prove_nothing() {
    let computed = "on: push\npermissions: {}\njobs:\n  test:\n    runs-on: ubuntu-latest\n    strategy:\n      matrix:\n        os: [linux]\n        computed: ['${{ github.sha }}']\n    steps:\n      - run: x${{ matrix.os }}\n";
    assert_eq!(codes_and_texts(computed), owned(&[(SYNTAX, "matrix.os")]));
    let pwsh = "on: push\npermissions: {}\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - shell: pwsh\n        run: |\n          echo ${{ 'linux' }}\n          echo ${{ inputs.count }}\n          echo ${{ github }}\n";
    assert_eq!(
        codes_and_texts(&format!(
            "{DISPATCH_INPUTS}{}",
            pwsh.trim_start_matches("on: push\n")
        )),
        owned(&[(SYNTAX, "'linux'"), (SCALAR, "inputs.count")])
    );
}

#[test]
fn untrusted_values_and_invalid_expressions_are_left_to_other_rules() {
    let text = job_with_steps(
        "      - run: |\n          x${{ github.event.issue.title }}\n          x${{ secrets.TOKEN }}\n          x${{ inputs.missing }}\n          x${{ unknown.context }}\n",
    );
    assert_eq!(
        findings_for("x${{ EXPRESSION }}", &[]),
        Vec::<String>::new()
    );
    assert_eq!(workflow_findings(&text, RULE), []);
}

#[cfg(feature = "shellcheck")]
#[test]
fn composite_action_run_steps_and_github_script_inputs_are_checked() {
    let manifest = "name: n\ndescription: d\ninputs:\n  value: {description: v}\nruns:\n  using: composite\n  steps:\n    - shell: bash\n      run: |\n        echo x${{ inputs.value }}\n        echo ${{ github.sha }}\n    - shell: pwsh\n      run: echo ${{ github.sha }}\n    - uses: actions/github-script@v7\n      with:\n        script: console.log('${{ github.sha }}')\n        github-token: ${{ inputs.value }}\n";
    let findings = manifest_findings(manifest, RULE);
    assert_eq!(
        texts(&findings),
        [
            ("action.yml", SYNTAX, "inputs.value"),
            ("action.yml", SYNTAX, "github.sha"),
            ("action.yml", SYNTAX, "github.sha"),
        ]
    );
    let workflow = "on: push\npermissions: {}\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/github-script@v7\n        with:\n          script: console.log(${{ github.run_id }}, '${{ github.sha }}', ${{ fromJSON('[1]') }})\n          retries: ${{ github.run_id }}\n";
    assert_eq!(
        codes_and_texts(workflow),
        owned(&[(SYNTAX, "github.run_id"), (SYNTAX, "github.sha")])
    );
}

#[cfg(feature = "shellcheck")]
#[test]
fn composite_steps_run_through_the_rule_from_a_calling_workflow() {
    let mut fixture = ProjectFixture::new();
    let workflow = fixture.workflow(
        "workflow.yml",
        "on: push\npermissions: {}\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./local\n",
    );
    let caller = fixture.caller_steps(workflow, "./local")[0];
    fixture.manifest_called_by(
        "local/action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - shell: sh\n      run: printf '%s' x${{ github.ref_name }} ${{ github.sha }}\n",
        caller,
    );
    assert_eq!(
        texts(&findings(&fixture.build(), RULE)),
        [("local/action.yml", SYNTAX, "github.ref_name")]
    );
}

#[test]
fn data_arguments_are_proved_only_by_the_shell_parser() {
    let found = findings_for("echo x${{ EXPRESSION }}", &["inputs.count", "github.sha"]);
    #[cfg(feature = "shellcheck")]
    assert_eq!(found, Vec::<String>::new());
    #[cfg(not(feature = "shellcheck"))]
    assert_eq!(found, ["inputs.count", "github.sha"]);
}

#[test]
fn a_run_value_that_is_one_expression_is_a_command_word() {
    assert_eq!(
        findings_for("${{ EXPRESSION }}", &["inputs.text", "'linux'"]),
        ["inputs.text"]
    );
}
