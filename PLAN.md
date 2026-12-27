# Plan

actionlint-rs is the Rust implementation of actionlint: a linter for GitHub
Actions workflows and actions, with a command line, a language server, a browser
package and plugins. The binary is named `actionlint`.

This document says which crate holds what and where new code goes.

<!-- rumdl-disable line-length -->

## Where a user starts

| User                                                      | Starts at                                                                                      |
| --------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| A person or a CI job                                      | the `actionlint` binary of `actionlint-cli`                                                    |
| An editor that starts a process                           | `actionlint lsp`                                                                               |
| An editor host in Rust                                    | `LanguageServerSession` or `CallerDrivenLanguageServer` of `actionlint-lsp`                    |
| A web page or an editor in the browser                    | `lintFiles`, `DocumentSnapshot` and `LanguageServer` of `pkg/`, which `actionlint-wasm` builds |
| A Rust program that checks a repository                   | `check_paths_with_configuration` of `actionlint`, or `actionlint::in_memory_check` for texts   |
| A Rust program with its own rules                         | `actionlint_analysis::project_analysis::analyze`                                               |
| A Rust program that reads one file, expression or pattern | `actionlint-workflow-documents`, or one of the three syntax crates it builds on                |
| A plugin author                                           | `actionlint-plugin-sdk`, with `examples/actionlint-step-name-required` to copy                 |
| A rule author                                             | `actionlint-rules`, with the `Rule` trait of `actionlint_analysis::rule_interface`             |

A program that embeds `actionlint` passes its hosts in a `CheckEnvironment`.
`actionlint_project_loading::native` has hosts for the disk, Git and HTTPS,
and `actionlint-plugin-host` has the one that loads plugins.

### Rename an environment variable or a job ID

`actionlint::editor_features::rename` renames the environment variable or job ID
at the cursor, from its declaration or a reference. `rename_at` reads a
`DocumentSnapshot` and returns a `Rename` with a `Fix` and the edited text. It
runs without linting.

| Use                             | Call                                                                | Answer                                              |
| ------------------------------- | ------------------------------------------------------------------- | --------------------------------------------------- |
| Command line                    | `actionlint rename .github/workflows/ci.yml:7:5 NEW_NAME`           | writes the file, and with `--json` prints the edits |
| Language Server Protocol client | `textDocument/prepareRename`, `textDocument/rename`                 | a `WorkspaceEdit` for the text in the editor        |
| Browser package                 | `new DocumentSnapshot(file).rename(currentText, position, newName)` | `edits`, or `undefined` at other positions          |

A refused rename changes nothing. The command exits with status 2, the language
server answers with an error, and the browser package throws an `Error` with
`help`. The column of the command counts characters. The `position` of the
browser package counts lines and UTF-16 code units from 1.

## Where new code goes

| New code                                                                  | Place                                                                                 |
| ------------------------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| A rule                                                                    | a module of `actionlint-rules`, added to `builtin_rule_set_with_inputs`               |
| A linter for one script language, or a rule that parses with it           | a plugin in `plugins/`                                                                |
| A subject of rules, or data that a rule reads through its context         | `actionlint-analysis`: `subjects`, `rule_interface`                                   |
| Suppression, the state of a rule, a selector of rules                     | `actionlint-analysis`: `suppression`, `rule_enablement`, `rule_selectors`             |
| A key of a workflow or an action manifest                                 | `actionlint-workflow-documents`: `model`, `lowering`                                  |
| A syntax difference between workflow files and action manifests           | the table in `file_dialects` of `actionlint-workflow-documents`                       |
| A value that one file determines, such as the job graph                   | `model_queries` of `actionlint-workflow-documents`                                    |
| A value that takes several files, such as a call graph                    | `actionlint-project-model`                                                            |
| A function, a context, a type or the taint of an expression               | `actionlint-actions-expressions`                                                      |
| The payload of an event                                                   | `github_event_payloads` of `actionlint-project-model`                                 |
| A `shell:` command: its language, interpreter and options                 | `step_shells` of `actionlint-project-model`                                           |
| What a script reads, runs, prints or writes                               | `actionlint_analysis::scripts`                                                        |
| A configuration key                                                       | `actionlint::configuration`                                                           |
| A report format                                                           | `actionlint::report_rendering`                                                        |
| A key in the JSON of a finding                                            | `actionlint_diagnostics::serialized_findings`                                         |
| An editor feature                                                         | `editor_features` of `actionlint`                                                     |
| A message or type of the Language Server Protocol                         | `protocol` of `actionlint-lsp`                                                        |
| A command, a flag or a text that names a flag                             | `actionlint-cli`                                                                      |
| A read or write of files, Git or the network                              | a trait in `host_ports` and an implementation in `actionlint_project_loading::native` |
| A read of the clock                                                       | a `native` crate or the browser host. A check receives its date as a value            |
| A type or function that a plugin sees                                     | `actionlint-plugin-sdk`: `wit/plugin.wit` and the guest code                          |
| A comparison with GitHub, the runner, YamlDotNet or the Go implementation | `actionlint-conformance`                                                              |

A new crate needs one of these reasons:

1. **Used alone:** a program outside this workspace can use it alone, or its
   types stand in the interface of such a crate.
2. **Target:** it has its own compile target or its own artefact, such as a
   binary.
3. **Licence:** its licence differs.
4. **Dependency:** it keeps a heavy dependency away from crates that do without
   it.
5. **Format:** it declares a format with its own release schedule.
6. **Development:** only tests or mise tasks use it.

## Crates

The workspace has 20 packages. Each declares one compile-target class under
`[package.metadata.actionlint]`, and `scripts/check-crate-boundaries.mjs` checks
what a class allows:

- `portable`: one source for `wasm32-unknown-unknown` and for the host, without
  access to files, processes, threads, the network, environment variables or the
  clock. Clippy refuses each such call and type with
  `scripts/clippy-for-portable-crates/clippy.toml`. The workspace crates it
  depends on are portable too.
- `native`: runs on the host.
- `wasip2-guest`: a plugin, or a library that a plugin links.
- `browser-artefact`: the WebAssembly library behind `pkg/`.
- `development`: serves tests and mise tasks.

The CLI enables the `native` feature of `actionlint-project-loading` for disk,
Git and HTTP access and the `stdio` feature of `actionlint-lsp` for worker
threads and standard streams. Both features are off by default. The browser
build uses the portable code in both packages.

The linter and its interfaces live in `crates/`. The libraries that model how
GitHub Actions reads YAML, workflows, expressions and glob patterns live in
`runner/`. The conformance suite, plugin probe and compiled plugin helpers
live in `tests/`. Each crate directory uses its package name.

| Crate                            | Class              | Holds                                                                                                         | Reason                 |
| -------------------------------- | ------------------ | ------------------------------------------------------------------------------------------------------------- | ---------------------- |
| `actionlint-yaml-syntax`         | `portable`         | YAML as GitHub reads it: tree with spans and comments, problems with GitHub's verdict                         | used alone             |
| `actionlint-glob`                | `portable`         | branch, tag and path filter patterns, runner label patterns                                                   | used alone             |
| `actionlint-actions-expressions` | `portable`         | the `${{ }}` language: parser, runner value rules, types, constants, taint                                    | used alone             |
| `actionlint-diagnostics`         | `portable`         | source locations, spans, column units, findings, fix planning, text edits, close spellings                    | used alone, format     |
| `actionlint-workflow-documents`  | `portable`         | `read_document`: one workflow or action manifest as a typed model, with queries on that model                 | used alone             |
| `actionlint-project-model`       | `portable`         | the resolved `Project`, call graph, step shells, typed expressions, runner support                            | used alone             |
| `actionlint-project-loading`     | `portable`         | host traits for files, Git and HTTP, the loading of a repository through them                                 | used alone             |
| `actionlint-analysis`            | `portable`         | `Rule`, subjects, `analyze`, external rule providers, rule enablement, suppression, script analysis           | used alone             |
| `actionlint-rules`               | `portable`         | the rules, their Go names, workflow command lines, runner file records                                        | used alone             |
| `actionlint`                     | `portable`         | the check pipeline, settings, configuration file and its edits, report formats, rule listing, editor features | used alone             |
| `actionlint-lsp`                 | `portable`         | the session over JSON-RPC messages, the caller-driven server                                                  | used alone, dependency |
| `actionlint-plugin-host`         | `native`           | the wasmtime host and the versions of the plugin interface                                                    | target, dependency     |
| `actionlint-cli`                 | `native`           | the commands, disk caches, the `actionlint` binary                                                            | target, dependency     |
| `actionlint-wasm`                | `browser-artefact` | the exports of `pkg/` and their TypeScript types                                                              | target                 |
| `actionlint-plugin-sdk`          | `wasip2-guest`     | `wit/plugin.wit`, guest bindings, `Plugin`, `Rule`, `export_plugin!`                                          | used alone, format     |
| `actionlint-plugin-rshellcheck`  | `wasip2-guest`     | ShellCheck findings on run scripts, in `plugins/rshellcheck`                                                  | licence, target        |
| `actionlint-step-name-required`  | `wasip2-guest`     | the plugin that an author copies, in `examples/actionlint-step-name-required`                                 | target                 |
| `actionlint-plugin-probe`        | `wasip2-guest`     | the plugin that fails on request, in `tests/actionlint-plugin-probe`                                          | development            |
| `actionlint-test-plugins`        | `development`      | paths and bytes of the compiled plugins                                                                       | development            |
| `actionlint-conformance`         | `development`      | comparisons with GitHub, YamlDotNet, the reference suites and Go, generators of recorded tables               | development            |

A crate is listed below with the crates it builds on. It can also import every
crate that those build on, and its `Cargo.toml` names each crate it imports.

```text
actionlint-diagnostics
actionlint-yaml-syntax                  -> diagnostics
actionlint-glob                         -> diagnostics
actionlint-actions-expressions          -> diagnostics
actionlint-workflow-documents           -> yaml-syntax, glob, actions-expressions
actionlint-project-model                -> workflow-documents, diagnostics
actionlint-project-loading              -> project-model
actionlint-analysis                     -> project-model
actionlint-rules                        -> analysis
actionlint                              -> rules, project-loading
actionlint-lsp                          -> actionlint
actionlint-plugin-host                  -> analysis
actionlint-cli                          -> lsp, project-loading, plugin-host
actionlint-wasm                         -> lsp
actionlint-conformance                  -> actionlint, plugin-host
actionlint-plugin-sdk
the three plugins                       -> plugin-sdk
actionlint-test-plugins
```

`actionlint-plugin-host` reads `wit/plugin.wit` of `actionlint-plugin-sdk` by
path and links no guest code. No crate re-exports an item of another workspace
crate. Tests of `actionlint`, `actionlint-lsp` and
`plugins/rshellcheck` also link native crates.

### Host traits

A portable crate declares the trait for each effect that it calls.

| Trait                                                                | Declared in                                    | Native implementation                |
| -------------------------------------------------------------------- | ---------------------------------------------- | ------------------------------------ |
| `FileSystem`, `GitRepository`, `HttpClient`, `RemoteRepositoryFiles` | `actionlint_project_loading::host_ports`       | `actionlint_project_loading::native` |
| `ExternalRuleProvider`, `ExternalRuleProviderLoader`                 | `actionlint_analysis::external_rule_providers` | `actionlint-plugin-host`             |
| `DownloadedDocumentCache`                                            | `actionlint`                                   | `actionlint-cli`                     |
| `RemoteDocumentFiles`                                                | `actionlint-lsp`                               | `actionlint_lsp::stdio`              |

The hosts without effects of the first row are in
`actionlint_project_loading::hosts_without_effects`.
`LoaderThatReportsEachPluginAsUnavailable` and `WithoutRemoteDocumentFiles`
stand beside their traits. `RemoteDataRetrievedByTheCaller` of
`actionlint::in_memory_check` answers from the data that the caller retrieved.
The date of a check is a value that the caller passes.

## Pipeline

```text
discover -> parse -> read templates -> lower -> resolve -> analyze -> apply policy -> render
 effects    pure     pure              pure     effects    pure       pure            pure
```

`actionlint-project-loading` reads files, Git and the network.
`ProjectBuilder` reads the text of each file with `read_document` and builds one
immutable `Project`. Rules and plugins read `&Project`. `actionlint` runs the
whole pipeline, and the command line, the language server and the browser
package call it.

## Model

- A `Document` is a file: a `Workflow` or an `ActionManifest`. An `Action` is
  the thing a `uses:` points at: a manifest, a directory with a `Dockerfile` or
  a container image.
- `read_document` gives the model and typed problems with spans. The rule that
  reports a problem writes its message.
- `loading` gives each document its `DocumentRole` from its path, or from the
  `uses:` that reaches it. `read_document` receives the `DocumentKind`, and
  rules read the role with `ProjectDocument::role`.
- `lower_step_uses` and `lower_job_uses` read a `uses:` into a `UsesReference`.
  A step reads `./path` as `Workspace`, a job reads it as `SelfRepository`, and
  both read `$/path` as `SelfRepository`.
- The project holds each file once. `UsesSiteId` names one `uses:` value and its
  invocation kind, and `UsesResolution` holds what that call reaches.
- Resolution turns each remote `owner/repository@ref` into a full commit id once
  per analysis and reads every file of that revision at that commit.
- `ProjectCallGraph` holds the calls between the files of a project. A step
  sequence or workflow has one invocation per distinct set of settings that its
  callers give it.
- `typed_expressions` types every expression with the contexts and event
  payloads of its place.
- `FileDialect` holds the syntax rules of each file kind. Each entry records its
  source, which is a runner source line, runner output or a measurement on
  GitHub, and the runner version or date.

## Diagnostics

A `Diagnostic` has a `RuleId`, a `DiagnosticCode`, one origin location and the
locations of the calls it was reported through. A finding on a `uses:` line
about the called file also holds the places of the problem there, as
`found_inside`. An incomplete analysis is a `Completeness`, a value of its own.

Suppression is evaluated at the origin, and then at each call the finding was
reported through. A directive or configured ignore at a call removes that call
from the finding. The finding is suppressed when no call of a project file is
left. A finding in a remote file is suppressed when none is left of the
`uses:` lines of the project that call into other repositories. A finding that
stands for one at each of several places splits when a suppression covers one of
those places.

A finding in a remote file whose code fails the run moves to each `uses:` line
of the project that calls into another repository, as one finding for each line,
called file and code. So does a finding of a code that declares a
`severity_on_the_calling_line`.
`findings_on_the_calling_line` of `actionlint-analysis` writes them after
suppression. Other findings in a remote file stay there and never block.

A failure blocks the check when the calls that reach it establish it.
`actionlint-project-model` computes the `EvaluationPoint` of the finding and the
outcome of its call chain. The inputs of a call and the operating system of its
runner decide the conditions in the files of other repositories, as far as they
are known before a run. For a finding in a project file, constants alone decide.

## Rules

```rust
pub trait Rule {
    type Subject: Subject;
    const METADATA: RuleMetadata;
    fn check<'project>(
        &self,
        subject: &SubjectView<'project, Self::Subject>,
        context: &RuleContext<'project, Self::Subject>,
        report: &mut Reporter,
    );
}
```

- A rule names one subject. The engine runs it once per invocation of every
  occurrence of that subject in the project. `SUBJECTS` in
  `subject_descriptions` lists the subjects.
- A `Subject` names the view that a rule receives and the types that its context
  returns. Its `occurrences` function finds the places in the project.
- `scope()` gives the document and the owner, `inherited()` the effective
  settings, `preceding()` the earlier steps or jobs, and `callee()` the resolved
  action or workflow of a call site.
- `RuleMetadata` declares every `RuleCode` with its default severity and, when
  GitHub rejects the text, its `GithubRejection`. A defect has one code in every
  file kind and place.
- A `RuleCodeFamily` declares the codes of a wrapped tool by their prefix, such
  as `rshellcheck/SC2086`.
- A report with an undeclared code becomes a `RuleDefect`.
- A rule reports a place it cannot evaluate with `report_unevaluated_place`.
- Rule enablement and suppression are policy over the findings. A disabled rule
  runs, and the policy leaves its findings out.
- `suppression` accepts Go rule names through a `LegacyRuleNames` value.
  `actionlint` passes `GO_RULE_NAMES` of `actionlint-rules`.

## Scripts

`step_shells` of `actionlint-project-model` reads the `shell:` command of a step
and holds no shell grammar. `string_alternatives` of
`actionlint-actions-expressions` lists the constant values of a `${{ }}`
in a script. `script_reader_choice` of `actionlint_analysis::scripts` picks the
reader for the shell of a step.

ShellCheck, Ruff, Shuck or another linter of scripts is a plugin on the
`run-script` subject.

## Plugins

A plugin is a WebAssembly component. `actionlint` reads its bytes through the
`FileSystem` of the check, `ExternalRuleProviderLoader` turns them into an
`ExternalRuleProvider`, and `actionlint` joins its findings with those of the
built-in rules. A check in the browser runs no plugin and uses
`LoaderThatReportsEachPluginAsUnavailable`.

- The host gives a component random numbers and clocks, and no files, network,
  environment variables or arguments. It limits the memory and the time of each
  call.
- A plugin rule has the id `<plugin name>:<rule id>`, or the plugin name alone
  when both names are equal. A plugin failure makes the analysis incomplete.
- `actionlint:plugin@0.0.0` changes in place until its first release. A release
  copies the text to
  `crates/actionlint-plugin-host/released_plugin_interfaces/<version>/plugin.wit`
  and adds its SHA-256 to `RELEASED_PLUGIN_INTERFACES` in `plugin_interface.rs`.
  A test fails when a released text changes. A later change needs a new version
  and a host adapter for each released one.
- `plugins/rshellcheck` is under GPL-3.0-or-later. Nothing outside it depends on
  `rshellcheck-core`.

## Decisions

- **Rule ids:** a rule keeps the id of the Go implementation when it performs
  the same check. A rule split out of a larger one gets its own id.
- **Messages:** written for this implementation.
- **JSON:** the JSON report, the notes of the language server and the browser
  package convert from `serialized_findings`. The caller chooses the column
  unit. SARIF follows its standard.
- **YAML:** `actionlint-yaml-syntax` has its own scanner and parser. Comments,
  exact spans and the file dialects depend on it.
- **Aliases:** a finding behind a YAML alias is reported once at the anchor,
  with each alias use as a reported-through location. A finding about one call,
  such as a missing input, stands at the `uses:` value of that call, or at the
  alias that repeats that value, its step, its list of steps or its job.
- **Alias budget:** a reader that replaces aliases by their anchored nodes
  stops when they add more nodes or source bytes than the maximums of
  `measure_alias_expansion`. A workflow or an action manifest past them has no
  model and an incomplete analysis, and a configuration gets one error.
- **Project root:** the root of an input path is the nearest directory, the
  input included, that holds `.git` or `.github`. All inputs of a root share one
  project and one configuration.
- **Remote data in the browser:** Rust makes no network request there. A check
  answers from the data that its caller retrieved and lists the requests without
  an answer. `actionlint::in_memory_check` defines the JSON of both, for
  `lintFiles` and for the method `actionlint/retrieveRemoteData`.
- **Compiled plugins:** a plugin host compiles each component once.
  `actionlint/compiled-plugin-components` under the user cache directory keeps
  the native code. wasmtime trusts that code, and a configured directory can sit
  inside the checked repository, so only the platform chooses the directory.
- **Language server:** the session hands out immutable snapshots, at most four
  at once, and drops the result of an older generation. The host runs the
  workers and passes its path convention. A diagnostic carries at most 100
  related locations, the diagnostics of one document carry at most 2000, and a
  diagnostic names the number of the locations it leaves out.

## Without code

- A provider of rules that runs an external command and reads its SARIF.
- A plugin registry: its protocol and index path.
- The commands `config migrate`, `config schema`, `plugin update`,
  `plugin validate`, `plugin test`, `plugin status`, `cache list`, `cache dir`,
  `cache warm`, `cache remove`, `cache prune`, `cache clean`, `doctor`,
  `completion` and `version`.

## Unresolved questions

- wasmtime enlarges the release binary and slows CI. Keep plugin hosting in the
  default build?
- Publish crates on crates.io under `actionlint-*`?
- Go repo after parity: archive or keep?
