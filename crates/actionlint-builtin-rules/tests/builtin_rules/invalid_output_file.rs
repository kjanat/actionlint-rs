use actionlint_builtin_rules::BuiltinRuleInputs;
use actionlint_builtin_rules::builtin_rule_set_with_inputs;
use actionlint_project_model::step_shells::CustomShell;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_project_model::step_shells::ScriptLanguage;
use actionlint_rule_analysis::project_analysis::analyze;
use indoc::indoc;

use crate::common::ProjectFixture;
use crate::common::UnevaluatedPlaceParts;
use crate::common::findings;
use crate::common::owned_texts;
use crate::common::texts;
use crate::common::unevaluated_place_parts;
use crate::common::unevaluated_places_naming_rule;
use crate::common::workflow_findings;

const RULE: &str = "invalid-output-file";

const HELP: &str =
    "a value of several lines is NAME<<DELIMITER, the lines, and DELIMITER on its own line";

fn reported(workflow: &str) -> Vec<(String, String, String, Option<String>)> {
    workflow_findings(workflow, RULE)
        .into_iter()
        .map(|finding| (finding.code, finding.text, finding.message, finding.help))
        .collect()
}

fn finding(code: &str, statement: &str) -> (String, String, String, Option<String>) {
    (
        code.to_owned(),
        "\"$GITHUB_OUTPUT\"".to_owned(),
        statement.to_owned(),
        Some(HELP.to_owned()),
    )
}

#[test]
fn a_delimiter_line_with_a_carriage_return_ends_a_record_only_on_a_windows_runner() {
    let on_runner = |runner: &str| {
        reported(&format!(
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: {runner}
                    steps:
                      - run: printf 'name<<EOF\nEOF\r\n' >> "$GITHUB_OUTPUT"
                        shell: bash
            "#},
            runner = runner
        ))
        .len()
    };
    similar_asserts::assert_eq!(
        actual: [on_runner("ubuntu-latest"), on_runner("windows-latest")],
        expected: [1, 0],
    );
}

#[test]
fn a_line_without_a_record_form_is_reported_at_the_output_file() {
    similar_asserts::assert_eq!(
        actual: reported(include_str!(
            "../../../../tests/fixtures/go-codes/invalid-output-file/line-neither-name-value-nor-heredoc.yml"
        )),
        expected: [finding(
            "line-without-a-record-form",
            "GITHUB_OUTPUT gets the line \"available\", which isn't NAME=value",
        )]
    );
}

#[test]
fn a_delimited_record_without_a_name_or_a_delimiter_is_reported() {
    similar_asserts::assert_eq!(
        actual: reported(include_str!(
            "../../../../tests/fixtures/go-codes/invalid-output-file/multiline-record-empty-name-or-delimiter.yml"
        )),
        expected: [finding(
            "delimited-record-without-name-or-delimiter",
            "GITHUB_OUTPUT gets \"name<<\", which has no name or delimiter",
        )]
    );
}

#[test]
fn a_delimited_record_without_its_closing_delimiter_is_reported() {
    similar_asserts::assert_eq!(
        actual: reported(include_str!(
            "../../../../tests/fixtures/go-codes/invalid-output-file/multiline-record-without-matching-delimiter.yml"
        )),
        expected: [finding(
            "delimited-record-without-closing-delimiter",
            "GITHUB_OUTPUT receives the record \"name<<EOF\" and no line \"EOF\" that ends it",
        )]
    );
}

#[test]
fn the_environment_and_state_files_follow_the_same_record_format_and_the_summary_is_free_text() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo 'PATH_ENTRY' >> "$GITHUB_ENV"
                  - run: echo 'saved<<END' >> "$GITHUB_STATE"
                  - run: printf 'name=value\n' >> "$GITHUB_OUTPUT"
                  - run: echo '# Report' >> "$GITHUB_STEP_SUMMARY"
                  - run: echo '/opt/tool/bin' >> "$GITHUB_PATH"
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "line-without-a-record-form",
                "\"$GITHUB_ENV\""
            ),
            (
                "workflow.yml",
                "delimited-record-without-closing-delimiter",
                "\"$GITHUB_STATE\""
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| finding.message.as_str())
            .collect::<Vec<_>>(),
        expected: [
            "GITHUB_ENV gets the line \"PATH_ENTRY\", which isn't NAME=value",
            "GITHUB_STATE receives the record \"saved<<END\" and no line \"END\" that ends it",
        ]
    );
}

#[test]
fn a_python_script_is_checked_and_a_script_without_a_reader_or_that_fails_to_parse_is_unevaluated()
{
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              linux:
                runs-on: ubuntu-latest
                steps:
                  - shell: python
                    run: |
                      import os
                      with open(os.environ["GITHUB_OUTPUT"], "a") as output:
                          output.write("ready\n")
                  - shell: python
                    run: print(
                  - shell: pwsh
                    run: '"notes<<EOF" >> $env:GITHUB_OUTPUT'
              windows:
                runs-on: windows-latest
                steps:
                  - shell: cmd
                    run: echo done>>"%GITHUB_OUTPUT%"
        "#},
    );
    let project = fixture.build();
    similar_asserts::assert_eq!(
        actual: (
            owned_texts(&findings(&project, RULE)),
            unevaluated_places_naming_rule(&project, RULE)
        ),
        expected: (
            vec![(
                "workflow.yml".to_owned(),
                "line-without-a-record-form".to_owned(),
                "output".to_owned()
            )],
            vec![
                unevaluated_place_parts(
                    "cannot check a run script that fails to parse: unexpected EOF while parsing",
                    "workflow.yml",
                    &["print("]
                ),
                unevaluated_place_parts(
                    "cannot check a run script in pwsh, a language without a reader",
                    "workflow.yml",
                    &["\"notes<<EOF\" >> $env:GITHUB_OUTPUT"]
                ),
                unevaluated_place_parts(
                    "cannot check a run script in cmd, a language without a reader",
                    "workflow.yml",
                    &["echo done>>\"%GITHUB_OUTPUT%\""]
                ),
            ]
        )
    );
}

#[test]
fn a_custom_shell_from_the_configuration_is_read_in_its_language() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - shell: node {0}
                    run: require('fs').appendFileSync(process.env.GITHUB_OUTPUT, 'ready\n')
                  - shell: lua {0}
                    run: io.open(os.getenv("GITHUB_OUTPUT"), "a"):write("ready\n")
        "#},
    );
    let project = fixture.build();
    let shells = CustomShells::new(vec![
        CustomShell::new("node {0}", ScriptLanguage::new("javascript").unwrap()),
        CustomShell::new("lua {0}", ScriptLanguage::new("lua").unwrap()),
    ]);
    let report = analyze(
        &project,
        &builtin_rule_set_with_inputs(BuiltinRuleInputs {
            custom_shells: shells,
            ..BuiltinRuleInputs::default()
        })
        .unwrap(),
    );
    let reported: Vec<(String, &str)> = report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == RULE)
        .map(|diagnostic| {
            (
                diagnostic.code().to_string(),
                project
                    .source(diagnostic.origin().source)
                    .unwrap()
                    .slice(diagnostic.origin().span)
                    .unwrap(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: reported,
        expected: [(
            "line-without-a-record-form".to_owned(),
            "process.env.GITHUB_OUTPUT"
        )]
    );
}

#[test]
fn text_the_reader_cannot_tell_leaves_its_file_alone() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo '${{ inputs.line }}' >> "$GITHUB_OUTPUT"
                  - run: |
                      echo 'notes<<EOF' >> "$GITHUB_OUTPUT"
                      cat notes.md >> "$GITHUB_OUTPUT"
                  - shell: python
                    run: |
                      import os
                      with open(os.environ["GITHUB_OUTPUT"], "a") as output:
                          output.write("notes<<EOF\n")
                          output.write(f"{notes}\nEOF\n")
                  - run: |
                      echo 'ready' >> "$GITHUB_OUTPUT"
                      echo 'ready=true' > "$GITHUB_OUTPUT"
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(actual: texts(&findings), expected: []);
}

#[test]
fn a_script_without_a_reader_gets_no_finding_and_no_note() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - shell: fish {0}
                    run: echo 'available' >> $GITHUB_OUTPUT
                  - shell: ${{ inputs.shell }}
                    run: echo 'available' >> "$GITHUB_OUTPUT"
                  - shell: bash -c 'true' {0}
                    run: echo 'available' >> "$GITHUB_OUTPUT"
        "#},
    );
    let project = fixture.build();
    similar_asserts::assert_eq!(
        actual: (
            owned_texts(&findings(&project, RULE)),
            unevaluated_places_naming_rule(&project, RULE)
        ),
        expected: (Vec::new(), Vec::<UnevaluatedPlaceParts>::new())
    );
}

#[test]
fn a_shell_that_reads_the_script_without_running_it_writes_no_record() {
    similar_asserts::assert_eq!(
        actual: reported(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo 'available' >> "$GITHUB_OUTPUT"
                    shell: bash -n {0}
                  - run: echo 'available' >> "$GITHUB_OUTPUT"
                    shell: bash -o noexec {0}
                  - run: echo 'available' >> "$GITHUB_OUTPUT"
                    shell: bash -e {0}
        "#}),
        expected: [finding(
            "line-without-a-record-form",
            "GITHUB_OUTPUT gets the line \"available\", which isn't NAME=value",
        )]
    );
}

#[test]
fn a_script_is_read_once_for_each_value_of_its_shell() {
    let reported_under = |shells: &str| {
        reported(&format!(
            indoc! {r#"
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
                      - run: echo 'available' >> "$GITHUB_OUTPUT"
            "#},
            shells = shells
        ))
    };
    let one_finding = vec![finding(
        "line-without-a-record-form",
        "GITHUB_OUTPUT gets the line \"available\", which isn't NAME=value",
    )];
    similar_asserts::assert_eq!(
        actual: [
            "[bash, sh]",
            "['bash -n {0}', sh]",
            "['bash -n {0}', 'fish {0}']",
        ]
        .map(reported_under),
        expected: [one_finding.clone(), one_finding, Vec::new()]
    );
}
