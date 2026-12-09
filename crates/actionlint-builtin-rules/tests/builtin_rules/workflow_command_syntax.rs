use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::IncompletenessNote;
use indoc::indoc;

use crate::common::{ProjectFixture, texts, workflow_findings};

const RULE: &str = "workflow-command-syntax";

const HELP: &str = "write ::name::message or ::name key=value::message, and wrap an intended example in ::stop-commands::";

fn reported(workflow: &str) -> Vec<(String, String, String, Option<String>)> {
    workflow_findings(workflow, RULE)
        .into_iter()
        .map(|finding| (finding.code, finding.text, finding.message, finding.help))
        .collect()
}

#[test]
fn an_unknown_command_name_is_reported_from_the_go_fixture() {
    assert_eq!(
        reported(include_str!(
            "../../../../tests/fixtures/go-codes/workflow-command-syntax/unknown-workflow-command.yml"
        )),
        [(
            "unknown-workflow-command".to_owned(),
            "\"::notise::Up to date\"".to_owned(),
            "the runner knows no workflow command \"notise\", so it prints this line as text"
                .to_owned(),
            Some(HELP.to_owned()),
        )]
    );
}

#[test]
fn a_command_without_its_closing_separator_is_reported_from_the_go_fixture() {
    assert_eq!(
        reported(include_str!(
            "../../../../tests/fixtures/go-codes/workflow-command-syntax/workflow-command-without-closing-separator.yml"
        )),
        [(
            "workflow-command-without-closing-separator".to_owned(),
            "\"::notice:Up to date\"".to_owned(),
            "workflow command \"notice\" has no \"::\" after its name and properties, so the runner prints this line as text"
                .to_owned(),
            Some(HELP.to_owned()),
        )]
    );
}

#[test]
fn only_printed_lines_before_unknown_output_are_read() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: |
                      # echo "::notise::in a comment"
                      set -eu
                      echo 'ok' >> "$GITHUB_OUTPUT"
                      printf '::warning::fine\n::debg::first\n'
                      echo "::stop-commands::example-token"
                      echo "::notise::an example"
                      echo "::example-token::"
                      echo "::endgroup:"
                      make
                      echo "::notise::after unknown output"
                  - run: |
                      cat > notes.txt <<'EOF'
                      ::notise::in a file
                      EOF
                  - run: echo '::notise::${{ inputs.text }}'
                  - run: echo "::notise::$TEXT"
        "#},
        RULE,
    );
    assert_eq!(
        texts(&findings),
        [
            (
                "workflow.yml",
                "unknown-workflow-command",
                r"'::warning::fine\n::debg::first\n'"
            ),
            (
                "workflow.yml",
                "workflow-command-without-closing-separator",
                "\"::endgroup:\""
            ),
        ]
    );
    assert_eq!(
        findings[0].message,
        "the runner knows no workflow command \"debg\", so it prints this line as text"
    );
}

#[test]
fn scripts_the_rule_cannot_read_are_noted_as_skipped() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: Write-Output "::notise::text"
                    shell: pwsh
                  - run: echo "unterminated
        "#},
    );
    let project = fixture.build();
    let report = analyze(&project, &builtin_rule_set().unwrap());
    assert_eq!(
        report
            .completeness
            .notes()
            .into_iter()
            .filter_map(|note| match note {
                IncompletenessNote::RulesSkipped { rules, reason, .. }
                    if rules
                        .iter()
                        .any(|rule| rule.as_str() == "workflow-command-syntax") =>
                {
                    Some(reason)
                }
                IncompletenessNote::Reason { .. } | IncompletenessNote::RulesSkipped { .. } => None,
            })
            .collect::<Vec<_>>(),
        [
            "cannot check the run scripts under shell \"pwsh\", a shell other than bash and sh in workflow.yml",
            "cannot check a run script that fails to parse in workflow.yml",
        ]
    );
}
