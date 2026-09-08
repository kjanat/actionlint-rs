# Porting experiment

The Go implementation in the sibling `../actionlint` checkout remains the release
source. This repository is a bounded experiment, not a replacement. The first
deliverable is a callable Rust/WASM `lintText()` with measured compatibility.

## Reference and evidence

- Use the current Go checkout as the behavioral oracle; record its revision and
  dirty status with each comparison. Do not modify its sources or expected files.
- Establish the comparison harness before claiming parity. The five shared
  diagnostic fields and process exit status must match exactly. Preserve raw
  outputs for inspection; output schema differences are separate limitations.
- Never suppress an unimplemented rule in a comparison, rewrite an expectation
  to match the port, or count an empty diagnostic result as implementation.
- Separate hand-picked trial results from the full discovered workflow corpus.
  Count non-workflow fixtures separately; Go unit tests need deliberate ports.

## Architecture and porting rules

- Keep the core in safe Rust and independent of filesystem/process/JS/Python
  runtime APIs. CLI and wasm-bindgen call the same `lint_text` function.
- Match expression grammar, precedence, messages, and position behavior to the
  Go source before introducing refactors. Preserve the upstream MIT notice.
- YAML must be parsed structurally. Include malformed YAML, aliases/anchors,
  Unicode, quoted delimiters, implicit `if`, and multiline scalars in trials.
- Record parser and source-position divergences. A different YAML parser does
  not establish YAML compatibility by itself.
- Bound recursion/traversal. Unsupported functionality is documented in the
  result's `coverage` object and cannot be called complete.
- Build and run actual WASM, then compare its results with the native core.
- Review components independently from their implementers. Integration belongs
  to one owner, who resolves review findings and runs the final checks.

## Expansion gate

Do not scale into a full port or change the release source until syntax,
semantics, locations, configuration, CLI output, and exit-code compatibility have
been measured against representative fixtures and the full reference corpus.
Replacement also needs Windows subprocess/external-linter testing, a migration
plan for Go library consumers, and repeatable performance/memory/package-size
measurements with equivalent functionality. NAPI-RS and PyO3 are later bindings,
not implemented placeholders in this slice.

The method is informed by [Bun's porting account](https://bun.com/blog/bun-in-rust):
a written guide, bounded trials, independent review, and existing tests. It is
not a budget or performance prediction for this project.
