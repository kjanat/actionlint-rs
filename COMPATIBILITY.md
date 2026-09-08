# Compatibility experiment result

The callable Rust/WASM prototype works. Compatibility is not sufficient to
replace actionlint or begin a release migration.

## Measured snapshot

Measured on Windows x86-64, 2026-09-08, against the local Go checkout at
`dbf2f0b0e357501bbcd6f54d6d5e3128d273f476`, with uncommitted changes. The
[full JSON report](reports/latest/report.json) records the reference state,
binary hashes, input hashes, and every raw result. No Go source or expected
output was modified by this experiment.

| Comparison set                        | Exact shared-result matches | Mismatches |
| ------------------------------------- | --------------------------: | ---------: |
| Bounded workflow/configuration trials |                      8 / 12 |          4 |
| Discovered reference workflow inputs  |                   178 / 348 |        170 |
| Combined                              |                   186 / 360 |        174 |

A match requires every diagnostic's message, kind, path, line, column, and order,
plus the exit status and stderr. The harness does not filter rules or exempt
known mismatches. **171 of the 186 matches have no findings in either tool**;
only 15 matching cases exercise diagnostic output. These counts are input
agreement, not a percentage of implemented features.

All 360 inputs completed without crashes or timeouts. The sole output-protocol
failure is the explicit configuration probe: Go accepts the custom runner
configuration; Rust rejects `--config-file` with exit 2. This remains a failure
in the report. The strict comparison exits 2.

The other three bounded mismatches are different malformed-YAML diagnostics,
missing expression argument type validation, and the missing runner-label rule.
The matching trials include syntax errors, unknown variables/functions, quoted
delimiters, Unicode prefixes, aliases, and multiline scalars.

Raw CLI stdout matches **0 / 360** inputs. The Rust API includes a coverage
envelope, while Go emits an array with snippet/end-column fields. Full raw
outputs are retained in [the report](reports/latest/report.md).

## Coverage limits

Discovery found 680 files in `testdata`, of which 434 are YAML and 348 are
workflow candidates. Metadata/configuration YAML is listed separately. One
dataset archive was not expanded. Go unit tests were not run against Rust;
their project-aware setup is not reproduced by isolated stdin comparisons.
The checkout was being edited concurrently, so these are snapshot counts.

The implemented slice covers expression grammar plus context/function names and
arity, structural YAML parsing, scalar expression traversal, implicit job/step
conditions, and bounded alias handling. Every API result exposes its supported
and unsupported checks with `coverage.complete: false`.

Full expression types/property schemas, per-key context availability, workflow
schema/rules, env-key expressions, configuration, project discovery, cross-file
action/workflow validation, external linters, and CLI format compatibility remain
missing. Some YAML/tag/position behavior differs. Windows subprocess behavior,
Go library migrations, NAPI-RS, and PyO3 remain untested or unimplemented.

## Validation

- `cargo test --locked --workspace`: 26 tests passed.
- `cargo fmt --check` and native Clippy with warnings denied passed.
- Actual wasm-bindgen web-target release build succeeded.
- 13 comparison-harness tests passed, including stale-binary/build-directory
  protection and detection of changed/missing diagnostics and failed processes.
- 3 WASM tests passed, including exact native/WASM results on all 11 workflow
  trial files and recovery after malformed input.
- Chrome loaded the browser package and produced the expected unknown-context,
  quoted-delimiter, and malformed-YAML results; checking worked after an error.
- Independent component reviews found and fixed alias-name diagnostics, NUL and
  invisible Unicode errors, and stale custom-binary handling in the harness.

The generated WASM binary is 198,578 bytes; its JavaScript glue is 9,926 bytes
(uncompressed). This is an artifact measurement, not a size advantage over Go:
the implementations have very different coverage. No comparable performance or
memory benchmark was conducted. Harness timings include process startup.

The next bounded milestone should port expression type/context checking and
measure it with the same harness before adding more bindings or widening the
port. The Go implementation should remain the release source.
