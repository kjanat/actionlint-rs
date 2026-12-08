# actionlint-rs

actionlint in Rust: a linter for GitHub Actions workflows and actions. [PLAN.md](PLAN.md) holds the architecture and the order of work.

Today the code checks `${{ }}` expressions in one workflow file: syntax, context names, function names and argument counts. Every result lists the checks that ran in `coverage`.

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

`scripts/compare.mjs` and `tests/wasm.test.mjs` run the expression-only first slice through `actionlint first-slice-lint-text --format json --stdin-filename NAME -`.

## Browser

```js
import init, { lintText } from './pkg/actionlint_rs.js';

await init();
const result = lintText(workflowSource, 'workflow.yaml');
console.log(result.diagnostics, result.coverage);
```

`lintText(source, filepath?)` is synchronous after initialization. `pkg/` includes TypeScript definitions. `mise run wasm` rebuilds `pkg/`.

`pnpm run playground` serves the example at <http://127.0.0.1:4173>.

## GitHub Pages

`pnpm run site` creates `_site/` with the playground at its root and the Rust API documentation under `api/`. The Pages workflow builds, tests and deploys it on pushes to `master`.

## Compare with the Go implementation

The comparison needs Go and the checkout of [kjanat/actionlint](https://github.com/kjanat/actionlint) at `upstream/actionlint`.

```sh
node scripts/compare.mjs --strict
node scripts/compare.mjs --corpus --strict
```

The first command compares the fixtures in `tests/fixtures`. `--corpus` adds every workflow under the Go checkout's `testdata`. Both write `reports/latest/report.md`, `report.json` and the raw result of each input. `--reference PATH` selects another Go checkout. `--no-build` uses existing binaries.

A match needs the same message, kind, path, line and column for every finding, and the same exit status.

## License

[MIT](LICENSE)
