# Local action path case

The pushed commit holds `probe-case-action/action.yml` at the repository root, next to the four
workflow files under `.github/workflows/`. Two workflows call the action as
`./Probe-Case-Action`, the other two as `./probe-case-action`, each on `ubuntu-slim` and on
`windows-latest`.
