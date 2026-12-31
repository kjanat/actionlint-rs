# Inspect step inputs

Build the plugin and the CLI from the same checkout.

```sh
cargo build --release --target wasm32-wasip2 -p actionlint-plugin-debug
cargo build -p actionlint-cli --bin actionlint
plugin=target/wasm32-wasip2/release/actionlint_plugin_debug.wasm
target/debug/actionlint check --debug --plugin "$plugin" .github/workflows/ci.yml
```

The plugin writes one JSON object per batch of steps to standard output. Each
object contains the full document, plugin options and an array of steps. Steps
share the runner's built-in environment names in `runtime_names`. Each step
includes its owner, source spans, callers, environment and either `run`, `uses`
or `other`. Each `run` target pairs a runner with the shell commands and
expression values that apply to it. When a target sees a different set of
variables or values, its `variables` list replaces `environment.variables` for
that target. Otherwise the target uses the step's list.

Inspect the `node-caches` step in this repository.

```sh
target/debug/actionlint check --debug --plugin "$plugin" .github/workflows/ci.yml \
  | jq '.steps[] | select(.id.text == "node-caches")'
```

Compare the runner's default Bash command with the command for `shell: bash`.

```sh
target/debug/actionlint check --debug --plugin "$plugin" \
  crates/actionlint-cli/tests/command_line/fixtures/debug-plugin.yml \
  | jq '.steps[].run.targets[]?.possible_shells[].command | {origin, invocation}'
```

The plugin reports no findings. When a plugin writes to standard output,
actionlint sends pretty findings to standard error. Only `check --debug`
forwards output from plugins named with `--plugin`. To save a separate JSON
lint report, use `-o json=report.json`. Using `--json` reserves standard output
for that report and silences plugins.

The trace includes workflow text and literal values. Check it for secrets
before sharing it.
