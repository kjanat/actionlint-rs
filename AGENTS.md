# Repository instructions

actionlint-rs is the Rust implementation of actionlint, a linter for GitHub
Actions workflows and actions. [PLAN.md](PLAN.md) says which crate holds what and
where new code goes. It describes the model and the rule interface.
Read it before you add a module or change a crate boundary, a model type or the `Rule` trait.

`actionlint` checks a repository as configured: the command line, the language
server and the browser package call its `check` pipeline.

No crate re-exports an item of another workspace crate. Import a type from the
crate that declares it.

## The Go implementation

`upstream/` holds four pinned checkouts that `mise bootstrap --only tools,repos`
creates from `[bootstrap.repos]` in `mise.toml`: `actionlint` (the Go implementation),
`actions-languageservices`, `actions-runner` and `yaml-test-suite`.
Renovate bumps their commits. Use them as sources of GitHub behaviour, and read
upstream files from there.

- Port a behaviour when a source shows it: a conformance test under `internal/development/tests/conformance`,
  an `actions/runner` source line, a hosted probe, or an issue with
  measured output. Port that source with it as test data.
- Design structure from PLAN.md: document kinds, parsing flow, model shapes,
  rule declaration, registration, applicability, suppression and the plugin protocol.
- For a behaviour question, find what GitHub does. Read `upstream/` for the answer
  before you rely on recall.
- Rank the sources in this order when they disagree:
  1. A measurement on GitHub: a workflow that runs there, a hosted probe, or a
     reviewed finding in `upstream/actionlint/internal/development/tests/conformance/testdata/assessments.json`.
  2. The `actions/runner` source.
  3. The `actions/languageservices` schema.
  4. The Go implementation.
- `upstream/actionlint/.github/workflows` holds workflows that run on GitHub.
  They use `parallel` steps and `concurrency.queue`.
- Record each disagreement between two sources as test data with its assessment.
- The runner source and the schemas describe parts of GitHub. The service that
  loads a workflow file is stricter than the runner in some places and looser
  than the strict schema in others. When a source decides between an error and an
  accepted file, measure it with a probe.

## Probes

A probe is one workflow file that varies one thing. It lives under `crates/actionlint-conformance-testing/probes/github/<date>-<topic>/`.

- Give it `on: push` with `branches: ['probe/**']`, `permissions: {}` and
  `runs-on: ubuntu-slim`.
  With `push` as a trigger, a valid file starts a run and an invalid file gives
  a failed run named after its path.
- Push the files as `.github/workflows/` of a commit on a `probe/<topic>` branch.
  Build that commit with `git read-tree`, `git update-index --cacheinfo`, `git write-tree`
  and `git commit-tree` on a temporary index, and leave the working tree alone.
  Before writing the tree, add a root `vercel.json` to that same index to
  disable Vercel deployments even when the probe has no application files:

  ```sh
  config=$(printf '%s\n' '{"git":{"deploymentEnabled":false}}' | git hash-object -w --stdin)
  git update-index --add --cacheinfo "100644,$config,vercel.json"
  ```

- Add the file and GitHub's verdict to `tests/pipeline_against_github_probes.rs`.
- Keep the probe directories. A test includes each file.

## Model invariants

<!-- rumdl-disable line-length -->

- A document is a file: `WorkflowFile` or `ActionManifestFile`. An action is the target of a `uses:`.
- Discovery and resolution assign a document's role. `read_document` receives the document kind, and rules read the role.
- A rule names one subject type. The engine runs the rule on every occurrence of that subject. Applicability comes from the subject.
- A rule reads extra data through `scope()`, `inherited()`, `preceding()` and `callee()`.
- Every rule owns the code that produces its diagnostics.
- A crate does one job. A syntax or matching crate returns typed problems with spans and typed data. The rule that reports a problem writes its message.
- A message names an invisible or unusual character by code point, such as `U+200B`.
- Syntax differences between file kinds live in the `FileDialect` table.
- File, Git and network access happens before analysis. Analysis reads an immutable `Project`.
- A `portable` crate builds for `wasm32-unknown-unknown` and for the host from one source.

## GitHub Actions behaviour

<!-- rumdl-disable line-length -->

- `action.yml` rejects YAML anchors and aliases. Workflow files accept them.
- A mapping can repeat the key `${{ insert }}`. YAML calls that a duplicate key, and GitHub Actions accepts it.
- An `${{ insert }}` that repeats a key of the mapping it inserts into, such as `os` in `strategy.matrix` or `fail-fast` in `strategy`, loads, and the run fails at startup.
- A mapping or sequence under `${{ insert }}` in `env`, `with` or another mapping of string values fails a workflow file at load and the step that uses an action manifest.
- `uses: ./path` on a step resolves against the runner workspace. Inside an action from another repository, that is the caller's checkout.
- `uses: $/path` resolves against the declaring repository at the same revision.
- A directory with a `Dockerfile` and without `action.yml` is an action. `action.yml` can also name a Dockerfile in `runs.image`.
- `uses: docker://image` runs a registry image as an action.
- The runner parses YAML with YamlDotNet.Signed 5.3.0. The workflow service accepts two things that parser rejects: `:` inside a plain scalar in a flow collection, and a bare `!` tag. Both fail in an action manifest.
- An event name matches without case: `PULL_REQUEST` is `pull_request`, and `push` next to `PUSH` is a duplicate key. An unknown event name fails the file.
- GitHub loads a file with an unknown key, filter or activity type under an event other than `workflow_call`. Lowering reports an unknown key under `workflow_call` as rejected, after `workflow-call-mapping` of the runner schema, and no probe has measured it. GitHub rejects an unknown key at the workflow root and on a step.
- `schedule` needs at least one entry with `cron`, and a known time zone. `workflow_run` rejects `workflows: []`.
- A job container mapping needs a non-empty `image`. `container: ''` runs the job without a container. A service needs an image.
- `background` takes no expression. `wait` and `cancel` take one. `wait-all: false` fails the file.
- `concurrency` rejects `queue: max` together with `cancel-in-progress: true`.
- An expression that gives `queue: max` together with `cancel-in-progress: true` loads, and the run fails at startup.
- A job calls a local reusable workflow as `./.github/workflows/<file>` or `$/.github/workflows/<file>`. Both prefixes resolve to the repository that declares the job, at the revision it was called with. The file must lie directly in `.github/workflows`. GitHub rejects a local path in a subdirectory or outside it, and the outside case fails with "invalid value workflow reference: no version specified".
- `cache-mode` is a key of the workflow root and of a job.
- A `workflow_call` input default reads every `inputs` value as empty. A literal default of another type than the input fails the run at startup.
- A call fails at startup on a `with` value of the wrong type for a `number` or `boolean` input, `null` included. A `null`, `~` or empty value for a `string` input reads as an empty string.
- A called workflow receives no `env` of the calling workflow.
- GitHub rejects a workflow file in a loop of workflow calls. A call chain whose callee job requests more permissions than the caller grants fails at startup.
- A reusable-workflow input of type `number` takes a number, and one of type `boolean` takes a boolean. A string converts to neither, `'5'` and `'true'` included, as a literal or as an expression result. A `string` input takes a string, a number, a boolean or `null`.
- A string context value such as `${{ github.run_number }}` fails a `number` input. `${{ fromJSON(github.run_number) }}` passes a number.
- A top-level workflow can nest ten reusable-workflow calls. The eleventh fails the file.
- GitHub rejects a workflow file that calls a missing workflow file or a workflow without the `workflow_call` trigger.
- A `with` value of the wrong type for a `number` input fails the run at startup, also from a job with `if: ${{ false }}`.
- A cron list with an empty item, such as `0,,30`, loads and runs.
- GitHub rejects a filter pattern for a syntax defect, such as `[]`, `[1-]`, `[9-1]`, `[a-9]`, `[_1]`, `*+` or `*?`. A pattern that no Git reference name or path can match, such as `v1..2`, `/docs/**` or `docs//**`, loads.
- `background` on a step inside a `parallel` group loads and changes nothing.
- A `./path` action with `runs.image: alpine:3` and without `docker://` pulls and runs the registry image.
- The `ubuntu-slim` runner has the `docker` command and no Docker daemon at `/var/run/docker.sock`. A Docker container action there fails with "Docker pull failed with exit code 1".
- `max-parallel` takes at most 2147483647. GitHub rejects 2147483648 and above, -4294967296, `.nan`, `.inf` and `-.inf` at load.
- An inserted mapping with an empty key fails the job at set-up in a workflow or job `env`, and fails the step in a step `env`.
- A `docker://` image with an empty tag or a `%` in its name fails the job while it pulls the image, before the first step.
- A cache action that the cache-mode forbids logs a warning, and its step succeeds.
- A called job that asks for more cache access than its caller grants fails the run at startup, also through a nested call.
- A local `uses` path that matches its directory only without case fails the step on Linux and runs on Windows.
- GitHub rejects a workflow file that is empty or holds only a comment.
- A branch filter with a backslash before a letter, such as `release-\a`, loads and matches no branch.
- A job container or a service on `ubuntu-slim` fails the job at "Initialize containers".
- GitHub rejects `snapshot.version` with a pattern syntax defect, such as `v[0-`.
- `snapshot.image-name` takes an expression, such as `${{ github.event_name }}`.
- GitHub reads an infinity literal only as `Infinity`, and rejects `-infinity` at load.
- `NaN` equals no value, itself included. `if: ${{ NaN }}` skips the step, and `timeout-minutes: ${{ NaN }}` runs the job.
- A job or step runs with a plain `timeout-minutes` number past the range of a double, such as 400 nines.
- A call that gives such a number to a `number` input starts, and the called job takes a runner and never runs a step.
- GitHub keeps the first 10 errors, 10 warnings and 10 notices of a step and 50 annotations of a job, and drops the others without a message.
- GitHub stores an annotation over several lines without its columns and shows every annotation under the last line of its span. The diff view keeps the line breaks and leading spaces of a message. The file view shows no annotations.
- An expression result of the wrong type in `strategy`, `runs-on`, `environment`, `concurrency.group` or a job `timeout-minutes` or `continue-on-error` fails the run at startup with no job.
- An expression result of the wrong type in `defaults.run`, a job `env` or a container `ports` fails the job at "Set up job".
- A step `timeout-minutes` expression that yields a string logs an error, and the step runs without a timeout.
- The runner reads a step `continue-on-error` only after the step failed, and an expression of the wrong type there reads as false.
- A matrix include value nested 30 levels deep loads, and its job never starts. A value nested 60 levels fails the file at load, also in a skipped job.
- GitHub rejects a workflow file whose aliases expand to more than 50000 YAML events.
- `concurrency.group` takes at most 400 characters. GitHub rejects an empty group and one of 401 characters at load.
- GitHub rejects an expression longer than 21000 characters at load, a value that is one string literal expression included. Text around an expression counts toward the `format()` call GitHub builds from it.
- `case` takes an odd number of arguments. GitHub rejects an even count, and a wrong argument count of any function, at load.
- A step id starts with a letter or `_`, holds letters, digits, `-` and `_`, and is shorter than 100 characters. An id that starts with `__` is reserved. GitHub rejects other ids at load.
- GitHub rejects a workflow file with a step `uses` that names a workflow file.
- A step `uses: https://github.com/owner/repository@ref` fails the job at "Set up job".
- `shell: dash` fails the step, and so does a shell command without `{0}`, such as `bash -e`.
- `shell: sh` runs on a hosted Windows runner, through `C:\Program Files\Git\bin\sh.EXE`.
- GitHub rejects a `needs` on an unknown job, a cycle of `needs`, a workflow without a job free of `needs`, and an empty `jobs` mapping at load.
- GitHub rejects an empty matrix include or exclude entry and an exclude key the matrix lacks at load.
- GitHub rejects `!!int` on a quoted scalar or a word, `!!bool` on `yes`, an unknown tag such as `!custom`, and a second `%TAG` for one handle at load.
- A YAML anchor, alias, merge key, bare `!` tag, `:` inside a flow plain scalar or second document in an action manifest fails the step that uses the action. A merge key in a workflow file fails the file at load.
- GitHub reads the first document of a workflow file up to its root node and ignores the rest. A workflow file that holds only `"a" "b"` reads as the scalar `a` and fails at load.
- GitHub loads a `wait` or `cancel` target that matches an earlier step ID only in another case, and the step waits for or cancels nothing.
- GitHub loads a `wait` or `cancel` that names a child of a `parallel` group, and it waits for or cancels nothing.
- GitHub skips a step or job under a constant-false `if` and the run succeeds, so a finding that fails that step or job when it runs is dropped, and a finding at load or at startup stays.

## Commands

`mise bootstrap --only tools,repos` provides Rust, Node.js, pnpm, the wasm-bindgen
CLI and the `upstream/` checkouts. Keep `--only tools,repos`: a bare `mise bootstrap`
also applies the machine setup of the global mise configuration.

| Command                          | What it does                                                                                             |
| -------------------------------- | -------------------------------------------------------------------------------------------------------- |
| `mise run format`                | Formats the repository with kprint.                                                                      |
| `mise run lint`                  | Checks formatting and crate boundaries. Runs Clippy for the host and WebAssembly.                        |
| `mise run test`                  | Runs the Rust tests.                                                                                     |
| `mise run wasm`                  | Rebuilds `pkg/` and formats it.                                                                          |
| `mise run test:js`               | Builds the site and runs the Node.js tests.                                                              |
| `mise run test:compatibility`    | Builds the plugins, records Go findings, then checks each recording. The Compatibility workflow runs it. |
| `mise run check`                 | Runs `test:js`, `test` and `lint` through Turborepo.                                                     |
| `mise run plugins`               | Builds the plugins, the example plugin and the fixture plugin for `wasm32-wasip2`. `test` runs it first. |
| `mise run record:go-findings`    | Rebuilds `go_findings.json` with the Go package that pkg.pr.new builds from `master`.                    |
| `mise run record:event-payloads` | Rebuilds the `github.event` payload table from the Go checkout's payload catalogue.                      |
| `mise run record:loose-mappings` | Rebuilds the table of mappings without properties from the workflow and action schemas.                  |

`pkg/` is build output and stays out of Git. `mise run wasm` and `mise run test:js` build it.

A crate declares each workspace crate it uses in its own `Cargo.toml`.
A new crate needs one of the reasons in PLAN.md and sets `compile-target` under `[package.metadata.actionlint]`.
The compile-target class is `portable`, `native`, `wasip2-guest`, `browser-artefact` or `development`.
A `portable` crate is one source for `wasm32-unknown-unknown` and for the host.
`mise run lint` fails on a crate without a class, and on a `portable` crate with one of these:

- a Clippy warning or a build failure for WebAssembly or for the host
- a normal dependency on a crate of another class
- a call or a type of the standard library that touches files, processes, threads, the network,
  environment variables or the clock, outside tests.
  `scripts/clippy-for-portable-crates/clippy.toml` lists them for Clippy and says where such code goes
- a line with a `cfg`, `cfg_attr` or `cfg!` that names `target_os`, `target_arch`, `target_family`,
  `target_env`, `unix`, `windows` or `feature`, in a comment or a test too
- a dependency under a `[target.…]` table
- a normal external dependency outside the list that `scripts/check-crate-boundaries.mjs` keeps for that crate

It fails on a `wasip2-guest` crate with a normal dependency on a crate of another class,
on a `native` or `browser-artefact` crate with a normal dependency on a `development` crate,
and on `lsp_types` in `crates/actionlint-language-server/src/editor_features`, in a comment or a test too.

A program outside this workspace can use `actionlint-yaml-syntax`, `actionlint-glob-matching`,
`actionlint-github-actions-expressions` and `actionlint-workflow-documents` alone. An example of
each shows the main calls of the crate on one built-in input, in at most 80 lines, and holds one
test of its output. The example program imports only the crate and its normal dependencies.
`mise run lint` fails on such a crate without an example, on an example without `test = true` in
the `Cargo.toml`, and on a workspace crate that only the dev dependencies name.

Put new native HTTP, Git, file system and plugin code in a `native` crate,
behind a trait that the `portable` crate declares.

After a push to `master`, check the two workflows: CI and Pages. Compatibility starts by hand.

A test that checks a recording against an `upstream/` pin or against Go at `master` carries
`#[ignore]` and runs in `mise run test:compatibility`. The `test:compatibility` script in
`package.json` names its test targets.
`mise run test` stays green when a pin moves. A test of our own behaviour against a reference stays in `mise run test`.

Name crates, types and functions in full words that say what they hold or do:
`actionlint-github-actions-expressions`, `StepSequenceOwner`, `lower_action_manifest`.
`mise run lint` fails on a banned word in any text file of the repository. The words and the
reason for each are listed in `scripts/check-banned-words.mjs`.

## Tests

A test fails for one reason: the behaviour in its name changed.
Read [the writing-tests skill](.claude/skills/writing-tests/SKILL.md) before you
write, move or delete a test. Its main rules:

- The crate that holds a piece of logic tests it. A crate above it trusts it.
- A test compares a span by the source text under it. A line number, a column
  number or a byte offset appears only in tests of the code that computes it.
- The crate that renders a text or writes a wording tests it, in memory.
  A test above it compares typed data, such as rule codes from `--json`.
- A test owns its input, inline or in a fixture that it alone reads.
- An equality assertion names its sides:
  `similar_asserts::assert_eq!(actual: …, expected: …)`.
- A check of `upstream/` content against its pin runs in `mise run test:compatibility`.

## Diagnostics

A rule writes the words of a finding as a `DiagnosticWording`: a statement, an optional cause and an optional help text.

- Write a message the way you would say it to a colleague, in short everyday words.
- The statement says which text in the file is wrong and what happens because of it, such as
  `GitHub rounds max-parallel: 2.7 down to 2`. A reader who sees only that line knows what is wrong.
  It starts in lower case and ends without a full stop.
- "this value", "has an error" and "does nothing" say too little. Name the value, the error or the effect.
- A finding on a `uses:` line about the called file states what that file does to the run.
  Its cause says what is wrong at the first place there: `.with_cause(cause)`.
- The fix carries the correction, and its diff shows it. Write a fix wherever one correction is right.
- A help text, `DiagnosticWording::stating(statement).with_help(help)`, says what neither the statement
  nor the fix says: a decision to make, or a step outside the file. Most findings have none.
- Every value in a message comes from the file, the configuration or a published list. Never make one up.
- A statement holds no `;`. A sentence that needs one is a statement and a help text.
- Text the reader types, such as a key, a command or a value, stands in the help text as written.
- Every report format prints the parts apart. A test asserts each part on its own.

## Code a person reads

A person reads this code and these tests. Write for that reader.

- Text with line breaks looks in the source as it looks in its file.
  A whole document (workflow, action manifest, configuration, expected report)
  is a fixture file read with `include_str!`.
  A short text sits inline as `indoc! {r#"..."#}`, one source line per line of text.
  `formatdoc!` and `writedoc!` take the place of `format!` and `write!`.
- A text with tabs, carriage returns or trailing spaces is `concat!` with one
  string per line of text, so each invisible character shows as its escape.
- `mise run lint` fails on a string literal with two or more `\n`.
- A value type that many places declare has a constructor for what every value has and one
  method for each property that only some values have, such as
  `RuleCode::new(…).reporting_deprecated_text()`.
- A property that resists a plain method name is a sign that the type holds two things.
  Split it into two types or an enum.
- `mise run lint` fails on a field that more than five literals of one type set to an empty
  value, such as `None`, `&[]` or `Vec::new()`. It counts test code and product code apart.
- A comment on a constant, function, type, trait, module or `impl` is a documentation
  comment, `///`, so an editor shows it where the item is used. `//` is for a
  remark inside a function body.
- A comment line ends at column 100. A sentence that is longer continues on the
  next line. A link definition line may be longer.
  `mise run lint` fails on a wider comment line.
- A documentation comment is Markdown. An editor and rustdoc render it.
  Write a sentence, a blank line, then a list, with reference-style links and
  their definitions at the end of the comment.
- A comment that states a GitHub behaviour may show the YAML in a code block.
- A test checks behaviour of the product. A test of test helpers has no place here.
- `cargo fmt` and `mise run format` run on a clean tree only.

<!-- rumdl-disable-file list-item-spacing -->
