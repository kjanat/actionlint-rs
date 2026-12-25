---
name: writing-tests
description: Where a test goes and what it compares in actionlint-rs. Use before you write, move, review or delete a test in any crate or in `tests/*.test.mjs`, and when a test fails after a change to a fixture, a report format, a wording or a line position.
---

# Where a test goes and what it compares

A test fails for one reason: the behaviour in its name changed.

A test tests the wrong thing when it fails after a fixture gained a line, a
report format changed a separator, or a rule in another crate changed its
wording. Fix that test.

## Two kinds of test

**A unit test** gives an input and compares the output, in memory. It covers
logic of one crate that can go wrong. It starts no process and reads no disk,
no Git repository and no network. Loading a fixture file with `include_str!`
is fine.

A crate whose logic is a native implementation tests it on the real thing:
`actionlint-native-host-implementations` runs `NativeFileSystem` and `git` on a
directory the test makes and writes the files of the remote file cache,
`actionlint-command-line` writes the downloaded policy documents, the remote
documents that an editor opens and the fixed files, and `actionlint-plugin-host`
compiles a real component.

**An integration test** covers what only exists when parts meet. It asserts
that meeting point and nothing below it. Examples:

- A file changes on disk while the language server runs, and the server
  analyses the new content.
- An editor sends a buffer change, and the server analyses the buffer.
- An open buffer wins over the disk content of the same file, and the disk
  counts again after `textDocument/didClose`.
- A change of an unrelated file publishes nothing, and an unchanged result
  publishes nothing.
- `fix` rewrites a file on disk, and a second `check` of that file is clean.
- The command line finds the configuration file of the project root.
- A plugin from the configuration file runs, and its finding reaches the
  report.
- The browser package checks a set of virtual files without a file system.
- The engine runs a rule on every occurrence of its subject, and a rule reads
  `scope()`, `inherited()`, `preceding()` and `callee()`.

## Rules

1. **One owner.** The crate that holds a piece of logic tests it. A crate
   above it trusts it. A test case is a duplicate when it varies only input
   that a lower crate classifies and that crate already tests that input.
   Delete the duplicate. When the lower crate lacks the test, move it there.
   A rule that only forwards the problems of a lower crate keeps one test per
   problem source, and the cases live in the lower crate.
2. **A span is compared by its text.** A test compares the source text under
   the span, and the text before it when the same text occurs twice:
   `("run: ", "${{ x }}")`. The helpers do this: `findings` and `texts` in
   `actionlint-builtin-rules`, `problem_texts` in
   `actionlint-workflow-documents`,
   `problems` in `actionlint-yaml-syntax`.
3. **A number that names a place appears in the code that computes it.**
   These places compute one and test it with literal values on inline input:
   - `actionlint-source-text`: an offset to a line and a column.
   - `actionlint-yaml-syntax`: the line of a comment.
   - `plugins/rshellcheck`: a ShellCheck line and column to an offset.
   - `actionlint-language-server`: an offset to an LSP position.
   - `actionlint-webassembly-bindings`: an offset to a UTF-16 column.
   - `examples/playground-language-client.mjs`: an LSP range to a Monaco
     range.
   - A parser of a one-line text, such as the expression lexer, the glob
     parser and the loose JSON reader: a byte offset into that line.
   - Code that does arithmetic on spans without a source text, such as fixes
     in `actionlint-diagnostic`.
   - The Go comparison in `mise run test:compatibility`. It pairs findings by
     line and column, and it fails after a finding moves until
     `mise run record:go-findings` runs.

   Every other test follows rule 2. A rule never writes a line number into
   its statement. It points at the other place with a related location.
4. **A rendered text is tested by the crate that renders it.** That crate
   passes typed values and compares the text, in memory. Each format test has
   its own small input.
   - `actionlint-diagnostic`: the sentence of an incompleteness note.
   - `actionlint-rule-analysis`: the sentence of a rule defect.
   - `actionlint`: every report format and the rule listing.
   - `actionlint-language-server`: the editor message and the hover Markdown.
   - `actionlint-command-line`: its own help texts, operational messages, the
     line `config validate` prints and unified diffs.

   A test above it compares typed data: rule codes, severities, counts and
   the typed parts of a note, read from the library or from `--json`.
5. **The crate that writes a wording tests it.** The rule tests the words of
   its finding. A test above the rule compares the rule code. A test above an
   error type builds the expected text from the inner error's `to_string()`.
   No test compares the wording of ShellCheck, wasmtime or the Rust standard
   library.
6. **A test owns its input.** The input stands inline (`indoc!`) or in a
   fixture file that this test alone reads. A fixture that several tests
   share is a stage: a test on it compares what the test is about and never a
   line number, a count of all findings or a full report.
   Probe files and Go fixtures are shared on purpose. A test on one of them
   compares GitHub's verdict and the codes that support it.
7. **A test runs the product.** A test that checks the pipeline uses
   `actionlint_builtin_rules::builtin_rule_set()` and the product's resolver. A
   test of one rule filters the findings to that rule. A test above
   `actionlint-rule-analysis` builds no rule list and no resolver of its own. A
   test of `actionlint-rule-analysis` declares the rules it runs.
8. **A command-line test asserts command-line behaviour.** Flags, the exit
   code, the stream, the file it found, the file it wrote.
9. **The language server session is tested without a driver.**
   `LanguageServerSession` takes messages and returns messages and snapshots.
   A session test calls `analyze_snapshot` with an `InMemoryFileSystem` in the
   `CheckEnvironment`. The threaded driver (`serve` of
   `actionlint-command-line` over `Connection::memory()`), the
   `CallerDrivenLanguageServer` and the WebAssembly export keep the tests of
   what they add: threads, shutdown, a panic in the worker, the requests for
   remote data, and that messages pass through.
10. **An equality assertion names its sides.**
    `similar_asserts::assert_eq!(actual: …, expected: …)` prints both texts
    as lines with a diff. In Node.js:
    `assert.deepStrictEqual(actual, expected)`.
11. **A test compares the value.** These print nothing useful when they fail:
    - `assert!(text.contains("x"))` and `assert!(matches!(value, …))`:
      compare the value, or the part of it the test is about.
    - `assert_eq!(findings.len(), 1)` followed by an index: compare the list.
    - `all(…)` over many values: collect the offenders and compare with `[]`.

    A boolean is right when the predicate is the product, such as `matches`,
    `is_truthy` and `f64::is_nan`. A table of inputs then names the input in
    the message.
12. **A check of `upstream/` content runs in `mise run test:compatibility`.**
    A test that compares a recording, a generated table, a count of upstream
    cases or a list of upstream keys with the pin carries `#[ignore]`. It
    fails when `upstream/` is absent. A test of our own behaviour on the
    reference suites stays in `mise run test`.
13. **A generator is tested on its typed table.** No test compares text that
    `rustfmt` laid out.
14. **A table row spells out what most rows have.** A row type takes the
    values every row has in a constructor and each rare value through a
    method, such as `ProbeFile::new(…).with_required_findings(…)` in
    `pipeline_against_github_probes.rs`. When two kinds of row hold different
    things, use two row types.

## What stays

- A test of a crate's own logic, however small.
- A test that cites a probe, a run, a runner source line, the YAML test suite
  or a Go conformance case. That source is its reason. When it sits in the
  wrong crate, move it with its citation.
- `tests/pipeline_against_github_probes.rs`: each probe file with GitHub's
  verdict. A test includes every probe file.

## What goes

- A test that repeats a lower crate's test through a higher entry point.
- A comparison of a rendered text or a wording outside the crate that writes
  it.
- A line number, a column number or a byte offset outside the places rule 3
  names.
- A test that starts the binary or reads the disk for behaviour an in-memory
  call shows.
- An assertion that cannot fail, and an assertion about a table the test
  built itself.
- A test of a test helper.

## Before you add a test

1. Name the behaviour in one sentence. That sentence is the test name.
2. Find the crate that holds the code for it. The test goes there.
3. Search that crate's tests for the behaviour. Extend the table of an
   existing test when one covers the same code path.
4. Write the input inline and compare typed values with named sides.
