use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::IncompletenessNote;
use indoc::{formatdoc, indoc};

use crate::common::{ProjectFixture, workflow_findings};

const RULE: &str = "errexit-status";

const MAKE_THEN_READ: &str = indoc! {r#"
    make
    echo "$?"
"#};

#[test]
fn a_status_read_after_a_command_under_errexit_is_reported_from_the_go_fixture() {
    let findings = workflow_findings(
        include_str!(
            "../../../../tests/fixtures/go-codes/errexit-status/status-read-after-errexit-command.yml"
        ),
        RULE,
    );
    assert_eq!(
        findings
            .iter()
            .map(|finding| (
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref()
            ))
            .collect::<Vec<_>>(),
        [(
            "status-read-after-errexit-command",
            "$?",
            "errexit ends the script when the command before this read fails, so \"$?\" reads 0 every time",
            Some("test the command in an if condition, or capture its status with || status=$?"),
        )]
    );
}

fn reported_reads(shell: &str, script: &str) -> usize {
    let indented: String = script
        .lines()
        .map(|line| format!("          {line}\n"))
        .collect();
    let workflow = formatdoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - shell: {shell}
                run: |
        {indented}"#};
    let findings = workflow_findings(&workflow, RULE);
    assert!(
        findings.iter().all(|finding| finding.text.starts_with("$")),
        "{findings:?}"
    );
    findings.len()
}

#[test]
fn a_read_after_a_command_that_errexit_ignores_or_without_errexit_is_left_alone() {
    for script in [
        indoc! {r#"
            make || status=$?
            echo "$status"
        "#},
        indoc! {r#"
            set +e
            make
            echo "$?"
        "#},
        indoc! {r#"
            set +o errexit
            make
            echo "$?"
        "#},
        indoc! {r#"
            if make; then :; fi
            echo "$?"
        "#},
        indoc! {r#"
            make && echo done
            echo "$?"
        "#},
        indoc! {r#"
            make
            echo '$?'
            # echo $?
        "#},
        indoc! {r#"
            trap 'echo "$?"' ERR
            make
        "#},
        indoc! {r#"
            . ./options.sh
            make
            echo "$?"
        "#},
        indoc! {r#"
            make
            echo '${{ inputs.text }}' "$?"
        "#},
        indoc! {r#"
            { make; status=$?; } || :
        "#},
        indoc! {r#"
            if test -e options; then set +e; fi
            make
            echo "$?"
        "#},
        indoc! {r#"
            f() { set +e; }
            f
            make
            echo "$?"
        "#},
        indoc! {r#"
            make
            value=$(echo "$?")
        "#},
    ] {
        assert_eq!(reported_reads("bash", script), 0, "{script}");
    }
    for shell in ["bash {0}", "sh {0}", "bash -n -e {0}"] {
        assert_eq!(reported_reads(shell, MAKE_THEN_READ), 0, "{shell}");
    }
}

#[test]
fn a_read_after_a_command_under_errexit_is_reported() {
    for script in [
        indoc! {r#"
            CHANGED="$(git diff --exit-code)"
            EXIT_CODE=$?
        "#},
        indoc! {r#"
            set +e
            set -e
            make
            status=${?}
        "#},
        indoc! {r#"
            (set +e; make; inner=$?)
            make
            outer=$?
        "#},
        indoc! {r#"
            make
            : "$?"
            true
            echo "$?"
        "#},
        indoc! {r#"
            set +e &
            make
            echo "status $?"
        "#},
        indoc! {r#"
            for target in a b; do
              make "$target"
              echo "$?"
            done
        "#},
    ] {
        assert_eq!(reported_reads("bash", script), 1, "{script}");
    }
    for shell in ["bash -e {0}", "sh"] {
        assert_eq!(reported_reads(shell, MAKE_THEN_READ), 1, "{shell}");
    }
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
                  - run: make; Write-Output $?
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
                    if rules.iter().any(|rule| rule.as_str() == "errexit-status") =>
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
