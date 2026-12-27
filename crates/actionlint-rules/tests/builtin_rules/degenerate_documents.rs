use crate::common::ProjectFixture;
use actionlint_builtin_rules::builtin_rule_set;
use actionlint_rule_analysis::project_analysis::analyze;
use indoc::indoc;

#[test]
fn degenerate_documents_produce_no_rule_defects() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on:
              schedule:
                - cron:
              push:
            defaults:
              run:
            jobs:
              call:
                uses:
              steps:
                runs-on: ubuntu-latest
                defaults:
                  run:
                    shell:
                steps:
                  - uses:
                    with:
                      a: b
                  - run:
                    shell:
                  - with:
                      a: b
                  - uses: ${{ inputs.action }}
                    with: {}
        "#},
    );
    fixture.manifest("broken.yml", "runs: [\n");
    fixture.manifest("empty.yml", "");
    fixture.manifest(
        "composite.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - uses:
                - run:
                - shell: bash
        "#},
    );
    let report = analyze(&fixture.build(), &builtin_rule_set().unwrap());
    similar_asserts::assert_eq!(actual: report.rule_defects, expected: []);
    let rules_that_find_nothing = [
        "unpinned-reference",
        "cron-schedule",
        "shell-name",
        "unknown-input",
        "executable-bit",
    ];
    similar_asserts::assert_eq!(
        actual: rules_that_find_nothing
            .iter()
            .map(|rule| {
                (
                    *rule,
                    report
                        .diagnostics
                        .iter()
                        .filter(|diagnostic| diagnostic.rule().as_str() == *rule)
                        .map(|diagnostic| diagnostic.code().to_string())
                        .collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>(),
        expected: rules_that_find_nothing
            .iter()
            .map(|rule| (*rule, Vec::<String>::new()))
            .collect::<Vec<_>>()
    );
}
