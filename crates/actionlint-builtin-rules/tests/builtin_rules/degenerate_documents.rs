use crate::common::{ProjectFixture, findings};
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
    let project = fixture.build();
    for rule in [
        "syntax-check",
        "unpinned-reference",
        "cron-schedule",
        "shell-name",
        "unknown-input",
        "executable-bit",
    ] {
        let reported = findings(&project, rule);
        if rule != "syntax-check" {
            assert_eq!(reported, [], "{rule}");
        }
    }
}
