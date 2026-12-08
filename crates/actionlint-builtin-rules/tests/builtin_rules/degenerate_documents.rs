use crate::common::{ProjectFixture, findings};

#[test]
fn degenerate_documents_produce_no_rule_defects() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        "on:\n  schedule:\n    - cron:\n  push:\ndefaults:\n  run:\njobs:\n  call:\n    uses:\n  steps:\n    runs-on: ubuntu-latest\n    defaults:\n      run:\n        shell:\n    steps:\n      - uses:\n        with:\n          a: b\n      - run:\n        shell:\n      - with:\n          a: b\n      - uses: ${{ inputs.action }}\n        with: {}\n",
    );
    fixture.manifest("broken.yml", "runs: [\n");
    fixture.manifest("empty.yml", "");
    fixture.manifest(
        "composite.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses:\n    - run:\n    - shell: bash\n",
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
