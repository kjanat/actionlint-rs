# Contributing to actionlint

## Set up the workspace

Install rustup and mise, then run these commands from the repository root.

```sh
mise bootstrap --yes --only tools,repos
mise deps
mise exec -- cargo run --bin actionlint -- check .github/workflows/ci.yml
```

[The Rust toolchain](rust-toolchain.toml) includes targets for the browser and
WebAssembly plugins. [mise](mise.toml) checks out the reference repositories in
`upstream/` for compatibility tests.

## Where to make a change

The CLI, language server and browser bindings all call
[actionlint](crates/actionlint/).

1. [Project loading](crates/actionlint-project-loading/) discovers files and
   resolves references. The crates in [runner/](runner/) parse YAML,
   expressions, patterns and individual documents.
2. The [project model](crates/actionlint-project-model/) connects documents
   through `uses:` calls. [Analysis](crates/actionlint-analysis/) runs rules on
   that model.
3. [actionlint](crates/actionlint/) applies configuration and renders findings.
   The [CLI](crates/actionlint-cli/) handles flags and terminal output.

Add a built-in rule to [actionlint-rules](crates/actionlint-rules/) and register
it in [`builtin_rule_set_with_inputs`](crates/actionlint-rules/src/lib.rs).
For a standalone plugin, start with the
[step name example](examples/actionlint-step-name-required/). See
[the architecture plan](PLAN.md) for crate boundaries and host interfaces.

## Test a change

Add a regression test in the affected crate. For example, run
`mise exec -- cargo test -p actionlint-glob` for pattern changes. Run
`mise run plugins` before testing code that loads compiled plugins. Use
[the conformance tests](tests/actionlint-conformance/) to compare behaviour with
Go actionlint or GitHub.

Use `mise run format` to format the workspace and `mise run check` for the
[CI checks](.github/workflows/ci.yml). Run `mise run test:compatibility`
separately for the reference comparisons.
