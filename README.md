# actionlint-rs

[![CI](https://github.com/kjanat/actionlint-rs/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/kjanat/actionlint-rs/actions/workflows/ci.yml)
[![Compatibility](https://github.com/kjanat/actionlint-rs/actions/workflows/compatibility.yml/badge.svg?branch=master)](https://github.com/kjanat/actionlint-rs/actions/workflows/compatibility.yml)

A linter for GitHub Actions workflows and actions, written in Rust. It runs as a
command, as a language server and in the browser.

## Usage

```sh
actionlint check # the repository in the current directory
actionlint check path/to/repository
actionlint check .github/workflows/ci.yml
actionlint check --format json
actionlint lsp # language server on stdin and stdout
```

`check` lints the workflows in `.github/workflows`, every `action.yml` and
`action.yaml`, and the local actions that `uses:` references. In a Git working
tree it skips ignored files.

| Option     | Values                       |
| ---------- | ---------------------------- |
| `--format` | `pretty` (default) or `json` |

| Exit code | Meaning                                                                       |
| --------- | ----------------------------------------------------------------------------- |
| 0         | clean, or warnings only                                                       |
| 1         | error diagnostics                                                             |
| 2         | the check failed to run, or a rule or plugin failed and the report is partial |

A note names a place the analysis left out and the reason, such as a run script
that no rule reads or the error of a plugin. The command line prints notes on
standard error, the JSON report lists them in `reasons_for_incompleteness`, and
the language server shows them as messages. A note keeps the exit code.

## Language server

`actionlint lsp` publishes diagnostics, offers fixes as code actions, explains
rules on hover, and renames environment variables across declarations and uses.

Clients can opt in to two extensions:

| Extension                                        | Opt in with                                                   |
| ------------------------------------------------ | ------------------------------------------------------------- |
| `actionlint/analysisNotes`                       | `capabilities.experimental["actionlint/analysisNotes"]: true` |
| `data: { rule, statement, help }` on diagnostics | `textDocument.publishDiagnostics.dataSupport`                 |

`actionlint/analysisNotes` sends `{ "notes": [...] }` after each analysis: the
parts the analysis left out.

## ShellCheck

ShellCheck runs as the plugin `plugins/rshellcheck`:

```sh
mise run plugins
actionlint plugin install target/wasm32-wasip2/release/actionlint_plugin_rshellcheck.wasm
```

```yaml
plugins:
  - name: rshellcheck
    component: plugins/rshellcheck.wasm
    options:
      exclude: [SC2034] # codes to skip
      severity: warning # lowest severity: error, warning, info or style
```

Findings read `rshellcheck/SC2086`. The plugin also holds
`rshellcheck:errexit-status`, which reports a read of `$?` right after a command
under errexit in bash and sh scripts.

`exclude` and `severity` apply to ShellCheck codes only.
`rshellcheck:errexit-status` is off until the configuration turns it on:

```yaml
lint:
  rules:
    suspicious:
      rshellcheck:errexit-status: warn
```

## Script languages

Plugin rules on `run:` scripts declare the languages they read. `rules list`
and `plugin inspect <component>` show them.

| Shell                                               | Language                                                              |
| --------------------------------------------------- | --------------------------------------------------------------------- |
| `bash`, `sh`, `pwsh`, `powershell`, `python`, `cmd` | its own name, with or without arguments                               |
| none                                                | `bash` on Linux and macOS, `pwsh` on Windows, `sh` in a job container |
| an expression, such as `${{ matrix.shell }}`        | each literal value it can have                                        |
| any other command                                   | the `shells` table of the configuration                               |

```yaml
shells:
  - command: nix develop -c bash {0}
    language: bash
    options: [errexit] # shell command options, bash and sh only
  - command: actions-shell rust-script {0}
    language: rust
```

`command` matches the step's `shell:` exactly, with runs of spaces and tabs
read as one space. Each command may appear once.

When a plugin reads run scripts, scripts that no rule reads get a note, such as
`"pwsh": not checked (no plugin)` or `"perl {0}": not checked (unknown shell)`.

### Rules on script text

These built-in rules read run scripts in bash, sh, Python, JavaScript and
TypeScript, and Rust:

| Rule                      | Checks                                                                           | Default |
| ------------------------- | -------------------------------------------------------------------------------- | ------- |
| `invalid-output-file`     | records written as literal text to `GITHUB_OUTPUT`, `GITHUB_ENV`, `GITHUB_STATE` | on      |
| `workflow-command-syntax` | printed lines that start like a workflow command, such as `::notice::`           | off     |

They parse each script with a parser for its language. A script in another
language, or a Python, JavaScript or Rust script that fails to parse, stays
unchecked and gets a note. A file that also receives text the reader cannot
work out stays unchecked from that point on.
The language server renames environment variables in these scripts the same
way, and refuses a rename where a script reads a variable by a computed name,
reads the whole environment or evaluates code.

## Browser

```js
import init, { lintFiles } from './pkg/actionlint_rs.js';

await init();
const result = lintFiles(
  [
    { path: '.github/workflows/ci.yml', text: workflowSource },
    { path: 'actions/setup/action.yml', text: actionSource },
  ],
  null,
  null,
  new Date(),
);
console.log(result.diagnostics, result.incompleteness);
```

`lintFiles(files, configuration?, retrievedRemoteData?, assessmentDate?)` lints
the files as a repository. It is synchronous after `init()`. Columns count
UTF-16
code units. Without `assessmentDate`, the rules runner-support and
runtime-lifecycle report nothing.
`pkg/` includes TypeScript definitions.

The package reads remote actions and reusable workflows only from answers the
caller passes:

1. Read `result.unansweredRemoteRequests`.
2. Fetch each one from github.com.
3. Call `lintFiles` again with the answers as `retrievedRemoteData`.
4. Repeat until the list is empty.

`examples/playground-remote-retrieval.mjs` does this with `fetch`.
`result.incompleteness` lists what is still missing. Plugins run only in the
command line and the language server.

`LanguageServer` is the language server compiled to WebAssembly:

```js
import init, { LanguageServer } from './pkg/actionlint_rs.js';

await init();
const server = new LanguageServer();
const sent = server.handleMessage(JSON.stringify(message));
if (server.hasScheduledAnalysis()) {
  sent.push(...server.runScheduledAnalysis(new Date()));
}
```

`handleMessage` returns the messages the server sends. For remote data the
server sends `actionlint/retrieveRemoteData` with `{ "requests": [...] }`; the
client answers `{ "retrieved": [...] }`.

### Playground

```sh
pnpm run build:wasm
pnpm exec vite # http://localhost:5173/
```

An editor with a file explorer, problems panel, quick fixes, hovers and rename
(F2), running `LanguageServer` in a Web Worker. It stores files in local storage
and fetches remote actions from api.github.com and raw.githubusercontent.com.

## Development

```sh
mise bootstrap --only tools,repos
pnpm install
mise run check
```

| Command                       | Does                                                        |
| ----------------------------- | ----------------------------------------------------------- |
| `mise run check`              | Node.js and Rust tests, formatting, Clippy                  |
| `mise run test:compatibility` | tests against the pinned `upstream/` checkouts              |
| `mise run record:go-findings` | records the Go implementation's findings after a pin change |
| `mise run wasm`               | rebuilds `pkg/`                                             |
| `turbo run build:site`        | builds the GitHub Pages site into `_site/`                  |

The `mise` tasks run their `turbo.json` tasks. Turborepo restores the output
of a task whose inputs are unchanged from its cache, and the CI and Pages
workflows share that cache through the Vercel Remote Cache.

[PLAN.md](PLAN.md) describes the architecture.

### Compatibility with the Go implementation

`mise run test:compatibility` covers:

- the findings of the Go implementation (`go_findings.json`) against
  `actionlint check`, one test per input that passes when both report the same
  findings;
- every diagnostic of the Go implementation (`go_diagnostic_inventory.json`),
  each with a fixture under `tests/fixtures/go-codes`;
- the `github.event` payload table, the YamlDotNet verdicts and the reference
  suite case counts.

Both sides run offline, with ShellCheck off. Only the Compatibility workflow
runs
these, on every push to `master`.

```sh
cargo run -p actionlint-conformance-testing --example go_comparison_differences
node scripts/compare.mjs --corpus --strict # writes reports/latest/
```

Both commands pair a Go finding with the check that
`crates/actionlint-suppression-policy/go_rule_correspondences.json` lists for
its Go rule at the same position.

## License

[MIT](LICENSE). `plugins/rshellcheck` is
[GPL-3.0-or-later](plugins/rshellcheck/LICENSE).
