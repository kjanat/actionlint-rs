# actionlint-rs

[![CI](https://github.com/kjanat/actionlint-rs/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/kjanat/actionlint-rs/actions/workflows/ci.yml)
[![Compatibility](https://github.com/kjanat/actionlint-rs/actions/workflows/compatibility.yml/badge.svg?branch=master)](https://github.com/kjanat/actionlint-rs/actions/workflows/compatibility.yml)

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

## Compatibility

`mise run test:compatibility` runs the tests that depend on where an `upstream/`
pin stands:

- the comparison with the findings of the Go implementation,
- the list of every diagnostic of the Go implementation against its source,
- the `github.event` payload table against the payload catalogue,
- the YamlDotNet verdicts against the inputs they were recorded on,
- the number of cases in each reference suite.

The Compatibility workflow runs it on every push to `master`. `mise run check`
and the CI workflow leave these tests out, so a pull request that moves a pin
passes CI before its recordings are renewed. The tests of our own parser against
the reference suites, YamlDotNet and yaml-rust2 stay in `mise run check`.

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

`actionlint lsp` runs the language server on standard input and output. It
publishes diagnostics, offers their fixes as code actions, explains the rule of
a finding on hover, and renames an environment variable at its declaration and
its uses. Each analysis runs on its own thread, and a newer edit cancels it.

Two extensions of the protocol reach only a client that asks for them:

- `actionlint/analysisNotes`, a notification after each published analysis
  with `{ "notes": [...] }`, the parts the analysis left out. A client asks
  for it with `capabilities.experimental["actionlint/analysisNotes"]: true`.
- `data: { "rule", "statement", "help" }` on each diagnostic, for a client that
  declares `textDocument.publishDiagnostics.dataSupport`.

## ShellCheck

ShellCheck runs as the plugin `plugins/rshellcheck`, a WebAssembly component
that links `rshellcheck-core`. `mise run plugins` builds it to
`target/wasm32-wasip2/release/actionlint_plugin_rshellcheck.wasm`, and
`actionlint plugin install <component>` declares it in the configuration file.
Its findings read `rshellcheck/SC2086`. Its options sit under the `options` key
of its `plugins` entry:

```yaml
plugins:
  - name: rshellcheck
    component: plugins/rshellcheck.wasm
    options:
      exclude: [SC2034]
      severity: warning
```

`exclude` adds ShellCheck codes to the codes the plugin never reports, and
`severity` sets the lowest severity it reports: `error`, `warning`, `info` or
`style`.

The plugin holds one more rule, `rshellcheck:errexit-status`. It reads bash and
sh scripts with the ShellCheck parser and reports a read of `$?` right after a
command under errexit. `options` sets `exclude` and `severity` for the
ShellCheck codes alone. `rshellcheck:errexit-status` stays off until the
configuration enables it:

```yaml
lint:
  rules:
    suspicious:
      rshellcheck:errexit-status: warn
```

## Script languages

A plugin rule on `run:` scripts declares the script languages it reads.
`rshellcheck` reads `bash` and `sh`. The check sends each script to every rule
that reads the language of its shell, and `rules list` and
`plugin inspect <component>` show the languages of each rule.

- `bash`, `sh`, `pwsh`, `powershell`, `python` and `cmd` name their own
  language, alone or with arguments. A step without a shell runs `bash` on Linux
  and macOS, `pwsh` on Windows and `sh` in a job container.
- The `shells` table of the configuration names the language of any other
  command, such as `nix develop -c bash {0}` or `/usr/bin/bash {0}`.
- A shell expression, such as `${{ matrix.shell }}`, takes the language of each
  literal value it can have.

```yaml
shells:
  - command: nix develop -c bash {0}
    language: bash
    options: [errexit]
  - command: actions-shell rust-script {0}
    language: rust
```

`command` matches the `shell:` value of a step exactly, after each run of
spaces and tabs becomes one space. A later entry wins over an earlier entry
with the same command. `options` lists the shell options that are on when the
script starts. Only `bash` and `sh` take options.

While a plugin reads run scripts, the check notes each script that no rule
reads, such as `"pwsh": not checked (no plugin)` or
`"perl {0}": not checked (unknown shell)`.

Two built-in rules read the text of a run script in its language: bash, sh,
PowerShell, Python, JavaScript and TypeScript, Ruby, Perl, PHP, Rust, Go, C# and
`cmd`. They match the usual forms of each language and parse no grammar:

- `invalid-output-file` checks the records that a script writes as literal text
  to `GITHUB_OUTPUT`, `GITHUB_ENV` and `GITHUB_STATE`.
- `workflow-command-syntax` checks the literal lines that a script prints and
  that start like a workflow command, such as `::notice::`. It stays off until
  the configuration enables it.

Both rules report what the reading finds. A file that also receives text the
reader cannot tell, and the output after such text, stay unchecked. A script in
another language gets no finding and no note. The language server renames an
environment variable in a script with the same reading, and refuses the rename
where the script reads a variable by a computed name, reads the whole
environment or evaluates code.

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

`lintFiles(files, configuration?, retrievedRemoteData?)` runs `actionlint check`
on the given files, read as a repository: workflows in `.github/workflows`,
action manifests and the local actions that `uses:` names. The optional
`configuration` is a configuration file with its path. It is synchronous after
initialization. Columns count UTF-16 code units.

The package reads no network. `unansweredRemoteRequests` lists what the check
needs from github.com: the commit of a revision, then the text of a file at
that commit. Retrieve each one, pass the answers as `retrievedRemoteData`, and
lint again until the list is empty. `examples/playground-remote-retrieval.mjs`
does this with `fetch`.

`incompleteness` names what the result leaves out: plugins and
remote data the caller has yet to retrieve. `pkg/` includes TypeScript
definitions. `mise run wasm` rebuilds `pkg/`.

`LanguageServer` is the language server of `actionlint lsp`, compiled to
WebAssembly. It speaks the same protocol through strings of JSON-RPC:

```js
import init, { LanguageServer } from './pkg/actionlint_rs.js';

await init();
const server = new LanguageServer();
const sent = server.handleMessage(JSON.stringify(message));
if (server.hasScheduledAnalysis()) sent.push(...server.runScheduledAnalysis());
```

`handleMessage` takes one client message and returns the messages the server
sends. An edit schedules an analysis, and `runScheduledAnalysis` runs the newest
one. An edit that arrives before the run replaces the scheduled analysis. The
open documents are the files of the workspace folder. For remote data the
server sends the request `actionlint/retrieveRemoteData` with
`{ "requests": [...] }`, the same requests as `unansweredRemoteRequests`. The
client answers `{ "retrieved": [...] }` in the form of `retrievedRemoteData`,
and the server checks again. The notes name plugins as unavailable.

The package runs no plugin, so it reports no finding of `rshellcheck`.

`pnpm run playground` starts the Vite development server for the playground at
<http://localhost:5173/playground.html>. Run `pnpm run build:wasm` before it to
create `pkg/`. The playground is an editor with a file explorer, tabs, a
problems panel, quick fixes, hovers and rename (F2). It runs `LanguageServer` in
a Web Worker (`examples/playground-language-server-worker.mjs`), and
`examples/playground-language-client.mjs` connects it to the Monaco editor. It
keeps its files and its layout in the browser's local storage, and asks
api.github.com and raw.githubusercontent.com for remote actions and reusable
workflows.

## GitHub Pages

`pnpm run site` builds `pkg/` and the Rust API documentation, bundles the
playground with Vite (`vite.config.mjs`) and creates `_site/` with the
playground at its root, its content-hashed files under `assets/` and the Rust
API documentation under `api/`. The Pages workflow builds, tests and deploys it
on pushes to `master`.

## Compare with the Go implementation

`crates/actionlint-conformance-testing/go_findings.json` records what the Go
implementation at the commit pinned for `upstream/actionlint` reports on the
fixtures in `tests/fixtures` and on every workflow under
`internal/development/tests/integration/workflow/testdata` of that checkout.
Both sides run offline. The Go implementation runs with its external tools off,
and `actionlint check` loads no plugin, so neither side runs ShellCheck.
`go_differences.json` assigns every difference between that record and
`actionlint check` to an assessment group with a category, a rationale and its
sources.
`mise run test:compatibility` fails on a difference without an assessment and on
an assessment whose
difference is gone, and prints the counts per category.

`go_diagnostic_inventory.json` lists every diagnostic the Go implementation can
report: its rule, code and message, whether this implementation reports the
same defect, and the fixture under `tests/fixtures/go-codes` that makes Go
report it. A gap of this implementation is a difference in the
`actionlint-gap` category. `mise run test:compatibility` fails when the pinned
Go source holds a rule or code the list lacks, when the list holds one the
source lacks, and when a fixture makes Go report anything other than its row.
A fixture under
`.github/workflows` of a directory brings that directory to both runs as a
project, so a call can resolve its callee.

After a change to the pin or to `tests/fixtures`, run
`mise run record:go-findings`. It needs Go and the pinned checkout.
`cargo run -p actionlint-conformance-testing --example go_comparison_differences`
prints the current differences with the messages of both sides.

`node scripts/compare.mjs --corpus --strict` runs both binaries side by side and
writes `reports/latest/report.md`, `report.json` and the raw result of each
input. `--no-build` uses existing binaries; `--reference PATH` selects another
Go checkout.

## License

[MIT](LICENSE). `plugins/rshellcheck` is
[GPL-3.0-or-later](plugins/rshellcheck/LICENSE).
