# actionlint-rs experiment

A bounded Go → Rust porting trial with one in-memory Rust core, a JSON CLI, and a
browser-ready wasm-bindgen `lintText()` API. The sibling Go implementation remains
the release source. **This is not a complete actionlint replacement.**

Every result includes `coverage.complete: false`, the implemented checks, and the
missing functionality. An empty diagnostic list only means the implemented slice
found nothing. No NAPI-RS or PyO3 packages are implemented yet.

The Cargo workspace keeps the CLI in the root package and the reusable core in
`crates/core`. Its native and WASM builds use the same implementation.

## Build and run

Requires Rust with the `wasm32-unknown-unknown` target, Node.js, and wasm-bindgen
CLI 0.2.127 (pinned to the library version). Comparing requires Go and the sibling
`../actionlint` checkout. This repository retains the upstream MIT license.

```sh
cargo build --locked
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.127 --locked
npm run build:wasm
npm run test:wasm
npm run test:harness
```

The CLI reads one file or stdin and returns JSON:

```sh
cargo run -- --format json workflow.yaml
cargo run -- --format json --stdin-filename workflow.yaml -
```

Exit codes are 0 for no findings in this slice, 1 for findings, and 2 for usage or
I/O failure. Unsupported flags fail explicitly. Configuration files, project
discovery, external linters, and Go output templates are not supported.

## JavaScript / browser API

```js
import init, { lintText } from './pkg/actionlint_rs.js';

await init();
const result = lintText(workflowSource, 'workflow.yaml');
console.log(result.diagnostics, result.coverage);
```

`lintText(source, filepath?)` is synchronous after WASM initialization; the
default filename is `workflow.yaml`. `pkg/` includes generated TypeScript
definitions. No subprocess or Go runtime is involved. The core reads no files
and makes no network requests. Native JavaScript and Python bindings can reuse
the Rust API later.

Run `npm run playground` and open <http://127.0.0.1:4173> for the browser example.
The server binds only to loopback and serves the example and generated assets.
The displayed coverage is part of the result, including known position limits.

## GitHub Pages

`pnpm run site` builds WASM and Rust API documentation, then creates `_site/`
with the playground at its root and rustdoc under `api/`. Relative asset URLs
support both a custom domain and a project path such as `/actionlint-rs/`.

```sh
pnpm install --frozen-lockfile
pnpm run site
pnpm run test:site
```

The Pages workflow builds and checks this artifact on relevant pushes to
`master` or manual dispatch. Enable **Settings → Pages → Build and deployment →
Source: GitHub Actions** before its first deployment.

## Compatibility

See [PORTING.md](PORTING.md) for the trial's rules and expansion gate. The
comparison harness preserves the Go output and compares every finding's message,
kind, path, line, and column plus process exit status. It does not discard missing
rules. Native and WASM results are checked against each other for all local trial
fixtures. Node executes the generated web-target WASM for this check.

```sh
# Build both native implementations and compare the bounded cases.
node scripts/compare.mjs --strict
# Include every discovered reference workflow input.
node scripts/compare.mjs --corpus --strict
```

These commands write `reports/latest/report.md`, `report.json`, and per-input
raw results. `--reference PATH` selects a different Go checkout; `--no-build`
uses existing binaries. Strict comparisons currently fail: missing checks stay
visible. Configuration rejection produces exit 2; otherwise mismatches produce
exit 1 in strict mode. An ordinary non-strict report may exit 0 despite semantic
mismatches; it still exits 2 for process or output protocol failures.

The measured snapshot matches **8/12 bounded cases** and **178/348 corpus
inputs**. See [COMPATIBILITY.md](COMPATIBILITY.md) for interpretation and
[the full report](reports/latest/report.md) for every result. Older `bounded/`
and `preliminary-corpus/` reports are development snapshots; `latest/` is the
final comparison from this experiment.

The full Go schema/rule set, expression type and context-availability checks,
configuration behavior, cross-file checks, external linters, and output formats
remain outside this slice. YAML parser diagnostics may differ. Source positions
follow the Go reference's existing behavior, including known multiline and
Unicode prefix quirks; they are not guaranteed UTF-16 editor coordinates.

Performance, memory, and size comparisons are not claims of improvement: the
prototype implements much less functionality. Replacement needs equivalent
coverage before useful speed or size comparisons can be made.
