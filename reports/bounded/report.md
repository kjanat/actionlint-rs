# Rust/Go compatibility experiment

Generated 2026-09-08T21:19:35.901Z. Reference commit: dbf2f0b0e357501bbcd6f54d6d5e3128d273f476; dirty checkout: true.

8/12 inputs match all shared diagnostic fields, diagnostic order, exit code and stderr. 4 mismatches; 1 inputs have process/JSON failures.

Raw CLI output matches: 0/12. Rust emits a diagnostic/coverage envelope; Go emits an array with snippet/end_column. Matching normalized results do not imply interchangeable CLI output.

Discovered 680 files in testdata, including 434 YAML files and 342 workflow candidates. 0 corpus workflows executed. 1 archives not expanded.

Discovery: Direct YAML children of ok, err, examples, bench, format and reusable_workflow_metadata; workflows/reusable descendants of projects and find_project. Hidden directories included. Archives are not expanded.

## Scope

- Identical UTF-8 text and logical filename are sent through stdin in the same working directory.
- Every diagnostic is compared without filtering by rule, suppressing findings, or expected-mismatch exemptions.
- Only message, filepath, line, column and kind are shared API fields. Full Go snippet/end_column and both raw outputs are preserved separately.
- Shellcheck and Pyflakes are disabled in the reference. External linters and their Windows subprocess behavior remain untested.
- One custom-runner configuration probe compares Go -config-file with Rust --config-file. Unsupported configuration produces a visible mismatch.
- Corpus inputs are isolated text comparisons. Automatic project/config discovery, local actions/reusable workflow resolution, file traversal and Go library consumers are not validated.
- Existing Go tests, source inputs and expected .out files are not modified. This report does not execute Go unit tests or reproduce their project-aware setup.
- Cold process elapsed times are observations including startup, not performance, memory or package-size claims.

## Explicit Rust coverage

Supported declarations: UTF-8 byte offsets; YAML anchors and aliases with bounded traversal and recursion diagnostics; YAML syntax parsing with native parser diagnostics; builtin function names and argument counts; case() argument parity; expression lexing and precedence parsing; expressions in decoded YAML scalar values; comments and mapping keys excluded; global context names; implicit expressions in job and step if conditions; plain, quoted, literal, and folded YAML scalars; single quoted strings with doubled quote escapes and embedded delimiters.

Unsupported declarations: Go CLI flags, text/SARIF templates, and Go library API compatibility; Unicode template-prefix columns preserve Go byte-offset quirks; action metadata, reusable workflows, and cross-file validation; complete workflow schema, field-specific expression availability, and type rules; configuration variable and secret declarations; context and special function availability at individual workflow keys; exact Go YAML parser error wording and YAML tag semantics; expression type inference and operand or argument type validation; external shellcheck/pyflakes and Windows subprocess compatibility; format() placeholder validation and fromJSON() JSON validation; multiple YAML documents and YAML merge-key semantics; native JavaScript NAPI-RS and Python PyO3 bindings; object property schemas and dynamic matrix, needs, steps, inputs or jobs contexts; project/configuration discovery and policy rules; source-exact expression locations after YAML escapes, folding, and multiline content; untrusted input and constant expression checks. Complete: false.

## Results

| Input                          | Result   | Go diagnostics | Rust diagnostics | Exit Go/Rust |
| ------------------------------ | -------- | -------------: | ---------------: | ------------ |
| bounded/clean.yml              | match    |              0 |                0 | 0/0          |
| bounded/expression-syntax.yml  | match    |              1 |                1 | 1/1          |
| bounded/unknown-context.yml    | match    |              1 |                1 | 1/1          |
| bounded/unknown-function.yml   | match    |              1 |                1 | 1/1          |
| bounded/quoted-delimiter.yml   | match    |              0 |                0 | 0/0          |
| bounded/unicode-position.yml   | match    |              1 |                1 | 1/1          |
| bounded/anchors.yml            | match    |              1 |                1 | 1/1          |
| bounded/malformed-yaml.yml     | MISMATCH |              1 |                1 | 1/1          |
| bounded/multiline.yml          | match    |              2 |                2 | 1/1          |
| bounded/type-error.yml         | MISMATCH |              2 |                0 | 1/0          |
| bounded/unsupported-runner.yml | MISMATCH |              1 |                0 | 1/0          |
| bounded/configured-runner      | MISMATCH |              0 |          invalid | 0/2          |

Full diagnostics, stdout, stderr, coverage, timing, input hashes and mismatch reasons are preserved in report.json and per-fixture JSON files. Timing includes process startup and is not a performance benchmark.
