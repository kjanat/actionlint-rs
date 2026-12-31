# Inspect the inputs to a plugin

From the repository root, build the debug plugin and run it on a workflow.

```sh
cargo build --release --target wasm32-wasip2 -p actionlint-plugin-debug
cargo run -p actionlint-cli -- check --debug \
  --plugin target/wasm32-wasip2/release/actionlint_plugin_debug.wasm \
  crates/actionlint-cli/tests/command_line/fixtures/debug-plugin.yml
```

Replace the last path with your workflow. The plugin prints each call to
standard output and returns no findings.

The `step` call shows each step and its owner. The `run-script` call covers the
six built-in shell languages (`bash`, `sh`, `cmd`, `powershell`, `pwsh` and
`python`). It shows the script, its source spans, the shell, the runner
platform, expression alternatives and the environment. In the example, look for
`VERSION` in the second script to see the value and source of the first step's
write to `$GITHUB_ENV`.

The output includes the full document and literal values. Check it for secrets
before sharing it.

To capture only the plugin output, add `-o json=report.json` and redirect
standard output to a file. Only `check --debug` forwards output from components
passed with `--plugin`. Any report on standard output must use the default
`pretty` format for this to work.
