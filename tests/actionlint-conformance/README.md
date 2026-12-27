# actionlint-conformance

Run `mise run test:compatibility` from the workspace root to compare actionlint
with [Go actionlint](tests/comparison_against_go_findings.rs) and other
reference data.

To compare actionlint with
[recorded GitHub behaviour](tests/pipeline_against_github_probes.rs), run

```sh
cargo test -p actionlint-conformance --test pipeline_against_github_probes
```
