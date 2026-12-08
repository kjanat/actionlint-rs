# actionlint-rs

actionlint in Rust: a linter for GitHub Actions workflows and actions. [PLAN.md](PLAN.md) holds the architecture and the order of work.

## Build and test

```sh
mise bootstrap --only tools,repos
pnpm install
mise run check
```

`mise run check` builds the WebAssembly package and the site, runs the Node.js and Rust tests, checks formatting and runs Clippy.

## Command line

```sh
cargo run --bin actionlint -- check
cargo run --bin actionlint -- check --format json path/to/repository
cargo run --bin actionlint -- check .github/workflows/ci.yml
```

`check` lints each directory argument, or the current directory without arguments: the workflows in `.github/workflows` and every `action.yml` or `action.yaml`. It also lints named files, and the local actions that their `uses:` keys reference. Inside a Git working tree, `check` takes the file list from Git and skips ignored files. `--format` selects `pretty` (the default) or `json`. The command exits 0 without error diagnostics, 1 with error diagnostics and 2 on an operational failure.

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

`lintFiles(files, configuration?)` runs `actionlint check` on the given files, read as a repository: workflows in `.github/workflows`, action manifests and the local actions that `uses:` names. The optional `configuration` is a configuration file with its path. It is synchronous after initialization. Columns count UTF-16 code units. `incompleteness` names what the browser leaves out: ShellCheck, Git file modes, plugins and remote actions. `pkg/` includes TypeScript definitions. `mise run wasm` rebuilds `pkg/`.

`pnpm run playground` serves the example at <http://127.0.0.1:4173>.

## GitHub Pages

`pnpm run site` creates `_site/` with the playground at its root and the Rust API documentation under `api/`. The Pages workflow builds, tests and deploys it on pushes to `master`.

## Compare with the Go implementation

The comparison needs Go and the checkout of [kjanat/actionlint](https://github.com/kjanat/actionlint) at `upstream/actionlint`.

```sh
node scripts/compare.mjs --strict
node scripts/compare.mjs --corpus --strict
```

The first command compares `actionlint check --format json` with the Go implementation on the fixtures in `tests/fixtures`. `--corpus` adds every workflow under `internal/development/tests/integration/workflow/testdata` of the Go checkout. Both write `reports/latest/report.md`, `report.json` and the raw result of each input. `--reference PATH` selects another Go checkout. `--no-build` uses existing binaries.

A match needs the same findings at the same path, line, column and kind, where kind is the rule id. The comparison ignores messages and exit statuses.

## License

[MIT](LICENSE)
