# actionlint-cli

Run `actionlint check` to lint the current directory or
`actionlint check .github/workflows/ci.yml` to check one file. Editors can start
`actionlint lsp` over standard input and output. Both commands enter through
[`run_the_actionlint_command`](src/lib.rs).
