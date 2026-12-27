# actionlint-cli

Run `actionlint check` to lint the current directory or
`actionlint check .github/workflows/ci.yml` to check one file. Editors can start
`actionlint lsp` over standard input and output. Both commands enter through
[`run_the_actionlint_command`](src/lib.rs).

Use `actionlint rename .github/workflows/ci.yml:7:5 unit` to rename the job ID
or environment variable at line 7, column 5 to `unit`. Lines and columns start
at 1. You can point to the declaration or a reference. The command updates the
file in place. Add `--json` to print the edits as well.
