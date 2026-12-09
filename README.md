# actionlint-rs

actionlint in Rust: a linter for GitHub Actions workflows and actions.
[PLAN.md](PLAN.md) holds the architecture and the order of work.

## Build and test

```sh
mise bootstrap --only tools,repos
pnpm install
mise run check
```

`mise run check` builds the WebAssembly package and the site, runs the Node.js
and Rust tests, checks formatting and runs Clippy.

## Command line

```sh
cargo run --bin actionlint -- check
cargo run --bin actionlint -- check --format json path/to/repository
cargo run --bin actionlint -- check .github/workflows/ci.yml
```

`check` lints each directory argument, or the current directory without
arguments: the workflows in `.github/workflows` and every `action.yml` or
`action.yaml`. It also lints named files, and the local actions that their
`uses:` keys reference. Inside a Git working tree, `check` takes the file list
from Git and skips ignored files. `--format` selects `pretty` (the default) or
`json`. The command exits 0 without error diagnostics, 1 with error diagnostics
and 2 on an operational failure.

`actionlint lsp` runs the language server on standard input and output.

## Browser

```js
import init, { lintFiles } from './pkg/actionlint_rs.js';

await init();
const result = lintFiles([
  { path: '.github/workflows/ci.yml', text: workflowSource },
  { path: 'actions/setup/action.yml', text: actionSource },
]);
console.log(result.diagnostics, result.incompleteness);
```

`lintFiles(files, configuration?)` runs `actionlint check` on the given files,
read as a repository: workflows in `.github/workflows`, action manifests and the
local actions that `uses:` names. The optional `configuration` is a
configuration file with its path. It is synchronous after initialization.
Columns count UTF-16 code units. `incompleteness` names what the browser leaves
out: ShellCheck, Git file modes, plugins and remote actions. `pkg/` includes
TypeScript definitions. `mise run wasm` rebuilds `pkg/`.

`pnpm run playground` serves the example at <http://127.0.0.1:4173>.

## GitHub Pages

`pnpm run site` creates `_site/` with the playground at its root and the Rust
API documentation under `api/`. The Pages workflow builds, tests and deploys it
on pushes to `master`.

## Compare with the Go implementation

`crates/actionlint-conformance-testing/go_findings.json` records what the Go
implementation at the commit pinned for `upstream/actionlint` reports on the
fixtures in `tests/fixtures` and on every workflow under
`internal/development/tests/integration/workflow/testdata` of that checkout.
Both sides run offline, with ShellCheck and other external tools off.
`go_differences.json` assigns every difference between that record and
`actionlint check` to an assessment group with a category, a rationale and its
evidence.
`cargo test -p actionlint-conformance-testing --test comparison_against_go_findings`
fails on a difference without an assessment and on an assessment whose
difference is gone, and prints the counts per category.

After a change to the pin or to `tests/fixtures`, run
`mise run record:go-findings`. It needs Go and the pinned checkout.
`cargo run -p actionlint-conformance-testing --example go_comparison_differences`
prints the current differences with the messages of both sides.

`node scripts/compare.mjs --corpus --strict` runs both binaries side by side and
writes `reports/latest/report.md`, `report.json` and the raw result of each
input. `--no-build` uses existing binaries; `--reference PATH` selects another
Go checkout.

## License

[MIT](LICENSE)
