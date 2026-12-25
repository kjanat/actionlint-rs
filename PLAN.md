# Plan

actionlint-rs becomes the Rust implementation of actionlint: a linter for GitHub
Actions workflows and actions, with a command line, a language server, a browser
build and plugins. The binary is named `actionlint`.

## Current state

Every crate in the table below exists under `crates/<crate name>` and holds
code. Steps 1 to 9 of the order of work have code on `master`.

- `actionlint check`, `fix`, `config`, `rules`, `plugin` and `lsp` run the
  pipeline below.
- `pkg/` runs the same pipeline in the browser through the `actionlint` facade.
- `crates/actionlint-conformance-testing` holds four oracles:
  - 79 workflows that GitHub loaded or rejected, each with GitHub's verdict.
  - The verdict of YamlDotNet.Signed 5.3.0 on 763 YAML inputs.
  - 632 fixtures of `actions/languageservices`, `actions/runner` and the YAML
    Test Suite, with an assessment per difference.
  - The findings of the Go implementation on 355 inputs, with an assessment per
    difference. 188 inputs report the same findings.

## What comes from the Go implementation

The Go implementation at `upstream/actionlint` is a source of GitHub behaviour.
Each ported item arrives with the test data or the cited source that proves it.

| Ported with its source                                                    | Where the source lives in `upstream/actionlint`                 |
| ------------------------------------------------------------------------- | --------------------------------------------------------------- |
| Branch, tag and path filter glob matching                                 | the `glob` rule and its tests                                   |
| Expression evaluation, coercion, number parsing, `fromJSON`               | `docs/expression-behavior.md`, `tests/conformance/expressions`  |
| .NET ordinal comparison and JSON member collisions                        | `internal/languages/runnerjson`, issue 615                      |
| YAML scalar source positions                                              | `tests/conformance/yaml`                                        |
| `uses:` reference forms                                                   | `internal/model/calls/callreferences`, `docs/remote-actions.md` |
| Action invocation inputs and container builtin inputs                     | `tests/conformance/testdata/action-invocation`                  |
| Output behaviour of real shells                                           | `tests/conformance/scripts`                                     |
| Context availability per key, event payloads, runner labels, runtime ages | the generated tables                                            |
| File dialect rules                                                        | issue 338 (anchors in `action.yml`)                             |

Document kinds, parsing flow, model shapes, rule declaration, rule registration,
rule applicability, suppression, configuration scoping and the plugin protocol
are designed in this document.

When a behaviour question comes up, the answer is what GitHub does. A rule runs
wherever its subject exists.

## Pipeline

<!-- rumdl-disable line-length -->

```text
discover -> parse -> read templates -> lower -> resolve -> analyze -> apply policy -> render
 effects    pure     pure              pure     effects    pure       pure            pure
```

All file, Git and network access happens in `discover` and `resolve`. They
produce one immutable `Project`. Analysis reads `&Project`.

## Model

A document is a file. An action is the thing a `uses:` points at.

```rust
pub enum Document {
    WorkflowFile(Workflow),
    ActionManifestFile(ActionManifest),
}

pub enum DocumentRole {
    WorkflowInWorkflowsDirectory,
    ActionManifestByFileName,
    ActionReferencedByUses,
    ReusableWorkflowReferencedByUses,
    DeclaredByCaller(DocumentKind),
}

pub struct Action {
    pub identity: ActionIdentity,
    pub declaration: ActionDeclaration,
    pub execution: ActionExecution,
}

pub enum ActionDeclaration {
    ManifestFile { manifest: SourceId },
    DockerfileWithoutManifest { dockerfile: SourceId },
    ContainerImageInUses { image: ContainerImageReference },
}

pub enum ActionExecution {
    Composite {
        steps: Vec<Step>,
    },
    JavaScript {
        runtime: NodeRuntime,
        main: Scalar,
        pre: Option<Hook>,
        post: Option<Hook>,
    },
    Container {
        image: ContainerImageSource,
        entrypoint: Option<Scalar>,
        arguments: Vec<Scalar>,
    },
}

pub enum ContainerImageSource {
    DockerfileInActionDirectory { path: PathInsideAction },
    RegistryImage(ContainerImageReference),
}

pub enum UsesReference {
    Repository {
        host: ActionHost,
        owner: Owner,
        repository: RepositoryName,
        subpath: Subpath,
        git_ref: GitRef,
    },
    UnresolvableRepository {
        path: String,
        git_ref: GitRef,
        defect: RepositoryReferenceDefect,
    },
    Workspace {
        path: WorkspacePath,
    },
    SelfRepository {
        path: RepositoryPath,
    },
    ContainerImage(ContainerImageReference),
    Builtin(BuiltinName),
    Unknown,
}

pub enum StepSequenceOwner<'p> {
    Job {
        workflow: &'p Workflow,
        job: &'p Job,
    },
    CompositeAction {
        action: &'p Action,
    },
}

pub struct StepSequence<'p> {
    pub owner: StepSequenceOwner<'p>,
    pub steps: &'p [Step],
}
```

- The modules `document_classification` and `loading` of
  `actionlint-project-model` choose the `DocumentRole` of each document in a
  project.
- A project file has the role its path gives, whether discovery or resolution
  loads it. `ActionReferencedByUses` and `ReusableWorkflowReferencedByUses` mark
  a remote file.
- A local job call resolves when its path names a `.yml` or `.yaml` file
  directly in `.github/workflows`. Any other local path stays unresolved, and
  `reusable-workflow-path` reports the call. GitHub runs 49587866553 and
  49590188473 rejected a workflow file with such a call.
- The project holds each file once. A resolution is keyed by `UsesSiteId`: the
  declaring document, the span of the `uses:` value and the invocation kind. A
  step and a job that read one anchored `uses:` resolve separately.
- A job call resolves to a workflow document, to `LocalWorkflowFileMissing`, or
  to an unavailable reference.
- Resolution resolves each remote `owner/repository@ref` to a full commit id
  once per analysis and reads every file of that revision at that commit. The
  cache keeps the commit of a named ref under the named-reference freshness and
  a found file at a commit forever. Offline mode reads the recorded commit.
- `lower_workflow` and `lower_action_manifest` are separate functions with
  separate return types.
- `lower_step_uses` reads `./path` as `Workspace`. `lower_job_uses` reads
  `./path` as `SelfRepository`. `$/path` is `SelfRepository` in both.
- `Workspace` inside an action from another repository resolves to
  `DependsOnCallerCheckout`.
- `UnresolvableRepository` holds a reference that GitHub loads and that names no
  repository, such as `org with space/repo with space@v2`. GitHub run
  48015369409 loaded that workflow and failed in "Set up job".
- Lowering reports an unknown key under an event as ignored by GitHub, and as
  rejected under `workflow_call`. GitHub runs 48015369372 and 48015369417 ran
  workflows with an unknown key under `push` and under `workflow_dispatch`.
- `cache-mode` is a key of the workflow root and of a job. GitHub runs
  48015369457 and 48015369576 ran workflows with it.
- Resolution builds an `Action` from `action.yml`, then `action.yaml`, then
  `Dockerfile`.
- A reusable workflow with a `workflow_call` trigger projects to
  `CallableInterface { inputs, secrets, outputs }` with typed inputs for
  call-site checks.

### File dialects

Syntax differences between file kinds live in one table in the module
`file_dialects` of `actionlint-workflow-documents`.

```rust
pub struct FileDialect {
    pub anchors_and_aliases: YamlFeatureSupport,
    pub(crate) key_case: KeyCaseRule,
}
```

Each entry records the runner version it was observed on. Lowering reports a
dialect violation as a syntax diagnostic with its own code.

## Diagnostics

`actionlint-diagnostic` defines the one `Diagnostic` type. Its constructor
requires a `RuleId` and a `Code`. A diagnostic has one origin location and a
list of locations it was reported through. Suppression is evaluated at the
origin.

A syntax diagnostic and an incomplete analysis are separate values, a
`Diagnostic` and a `Completeness`.

A diagnostic in a remote document lists the calls in project files that reach
the document as reported-through locations. A diagnostic of an invocation lists
the calls of that invocation only. The policy blocks the check on a remote
diagnostic whose code fails the run, when a call chain establishes the
failure. A load or startup failure of a remote workflow blocks through every
call. Any other failure blocks through a chain whose calls all run, with no
constant false condition, runtime condition
or `continue-on-error` on the way. A directive on a `uses:` line suppresses the
remote diagnostic for that call. The policy reports every other remote
diagnostic without blocking. A remote document that fails to parse makes the
analysis incomplete at each call that names it.

A project workflow file that resolution loads for a call, and that no requested
path names, reports the findings that the call causes, such as an operation
that the cache mode of the caller forbids. The engine runs the rules a second
time with each such workflow invoked as when its file is checked alone, and
withholds the findings both runs report. The suppression policy counts a
withheld finding as a match of its directives and configured ignores, and
reports no directive of such a file. `workflow-call` reports at the `uses` of
the caller a called file that GitHub fails to load. An action manifest that a
step reaches keeps its findings.

## Rules

```rust
pub trait Subject: 'static {
    type View<'p>;
    type Inherited<'p>;
    type Preceding<'p>: Copy;
    type Callee<'p>: Copy;
    const NAME: &'static str;
    fn occurrences<'p>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'p>,
    ) -> Vec<Occurrence<'p, Self>>;
}

pub trait Rule {
    type Subject: Subject;
    const METADATA: RuleMetadata;
    fn check<'p>(
        &self,
        subject: &SubjectView<'p, Self::Subject>,
        context: &RuleContext<'p, Self::Subject>,
        report: &mut Reporter,
    );
}

impl<'p, S: Subject> RuleContext<'p, S> {
    pub fn project(&self) -> &'p Project;
    pub fn scope(&self) -> &Scope<'p>;
    pub fn inherited(&self) -> &S::Inherited<'p>;
    pub fn preceding(&self) -> S::Preceding<'p>;
    pub fn callee(&self) -> S::Callee<'p>;
}
```

- A subject names the view a rule receives and the types its four context views
  return. A subject outside a call site sets `Callee` to `NotACallSite`.
- `RuleMetadata` lists the rule id and its codes. Each `RuleCode` carries its
  default severity and may declare a GitHub rejection: GitHub rejects the text
  when it loads the file, or where it evaluates the place. A code without one
  names text that GitHub accepts. A defect has one code in every file kind and
  place. A finding of a code that GitHub rejects in one place and ignores in
  another carries its own reading: rejected, an error, or accepted and
  ignored, a warning on faded text.
- The project model computes the evaluation point of a rejected finding from
  its file kind and span: workflow load, action load at the step that uses the
  action, job set-up, a step `env` or `if`, or the step run. Its function
  `call_chain_outcome` tells whether the calls that reach the finding run, are
  skipped, tolerate its failure or depend on a condition decided at runtime.
  The suppression policy combines the evaluation point with that outcome into
  the blocking of the finding. A plugin finding carries no GitHub rejection.
- A rule that wraps a tool declares a `RuleCodeFamily` next to its codes: a
  prefix of capital letters, possibly empty. A code of
  the family is the prefix, then capital letters, then digits, such as
  `rshellcheck/SC2086`. Each finding of a family code carries the tool's
  severity. Configuration, suppression and `rules list` accept and show family
  codes like declared codes.
- `Reporter` takes a declared `RuleCode`, or a declared `RuleCodeFamily` with
  the code text and the severity. A report with an undeclared code becomes a
  `RuleDefect` in the analysis report.
- A rule that cannot analyse part of its subject reports an unevaluated place: a
  span and the rule's explanation. The check prints each explanation once per
  project file as an incompleteness note, and the suppression policy treats a
  suppression of that rule in the enclosing step or job as used.
- A rule names one subject. The engine runs the rule on every occurrence of that
  subject in the project.
- The model defines each subject type and the places it occurs.
  `actionlint rules list` prints that.
- `scope()` gives the owner, the available contexts, the typing of `inputs` and
  the shell requirement.
- `inherited()` gives the effective shell, environment, permissions, runner,
  matrix and cache mode.
- `preceding()` gives earlier steps in the sequence, or the jobs reachable
  through `needs`.
- `callee()` exists for call-site subjects and gives the resolved action or
  reusable workflow.
- A `ReusableWorkflowCall` rule whose metadata reads the load rejections that
  other rules report runs after every other rule. It reads the first finding
  that GitHub rejects at load in a called file through
  `first_load_rejection_that_another_rule_reports_in()`.
- A rule that behaves differently per owner matches on `scope().owner`.
- Every rule owns the code that produces its diagnostics.

Subjects: `DocumentFile`, `WorkflowFile`, `Trigger`, `ScheduleTrigger`,
`TriggerFilter`, `WorkflowCallInterface`, `WorkflowDispatchInput`,
`PermissionsBlock`, `ConcurrencyBlock`, `EnvironmentBlock`, `DefaultsBlock`,
`Job`, `JobNeeds`, `RunsOn`, `MatrixStrategy`, `ContainerOrService`,
`ReusableWorkflowCall`, `Step`, `RunStep`, `UsesStep`, `UsesReference`,
`StepWith`, `ShellSelection`, `Expression`, `Condition`, `RunScript`,
`ActionManifestFile`, `ActionInputDeclaration`, `ActionOutputDeclaration`,
`ActionExecution`, `ActionBranding`, `CacheModeDeclaration`.

What a rule reads beyond its subject lives with the data it is computed from:

- `actionlint-workflow-documents` computes what one workflow or job determines
  on its own: the job graph, matrix domains, the runner of a job and constant
  conditions.
- `actionlint-github-actions-expressions` types an expression, evaluates
  constants, decides the truth of a constant condition and traces untrusted
  inputs.
- `actionlint-project-model` holds `ProjectCallGraph`, the calls between the
  files of a project, and the shell, working directory, environment and
  checkout of each step. Its module `typed_expressions` holds
  `TypedProjectExpressions`, every expression of the project typed with the
  contexts and event payloads available where it stands.

`actionlint-rule-analysis` passes `CallGraphAndTypedExpressions` to
`Subject::occurrences`.

The call graph holds every edge from a calling step to an action manifest and
from a calling job to a reusable workflow. A step sequence of a composite action
has one invocation per distinct set of settings its callers give it: runner,
environment and workspace. A reusable workflow has one invocation per distinct
granted permissions, and one with undetermined permissions when an event starts
it. A cycle adds no invocation. The engine runs a rule once per invocation of
its subject. A diagnostic of a rule that read `inherited()` or `preceding()`
lists the calls of its invocation as reported-through locations, and the engine
merges equal diagnostics at one origin.

The module `suppression` of `actionlint-rule-analysis` runs after analysis. It
reads `SuppressionDirective` and `ConfiguredIgnore`, and it reports invalid,
unused and forbidden suppressions. A selector can name a rule or a code by its
Go name. `actionlint` passes those names from the module `go_rule_names` of
`actionlint-builtin-rules`.

## Scripts

The module `step_shells` of `actionlint-project-model` reads the `shell:`
command of a step: its language, and for a command such as `bash -e {0}` its
interpreter and options. Its function `shell_outcomes` lists the commands that
the shell of a step can be, or says why the language of the script is unknown.
It holds no shell grammar. The module
`string_alternatives` of `actionlint-github-actions-expressions` lists the
constant values of a `${{ }}` template in a script.

`actionlint-run-script-reading` reads a script in each language with a reader:
the environment variables it reads and sets, the literal text it prints, the
literal text it writes to the files of the runner, and the reads of names it
cannot list. `script_reader_choice` picks the reader from the shell of a step.
The crate parses a bash or sh script once with the shuck crates, a Python
script with `ruff_python_parser`, a JavaScript or TypeScript script with
`oxc_parser`, and a Rust script with `syn`.
`invalid-output-file`, `workflow-command-syntax` and the rename in the language
server use that reading. A script in a language without a reader, and a Python,
JavaScript or Rust script that fails to parse, is a place these rules leave
unevaluated.

The modules `workflow_command_lines` and `runner_file_records` of
`actionlint-builtin-rules` parse the workflow command lines that the runner
reads from the output of a step and the records of the environment files such
as `GITHUB_OUTPUT`.

A rule that parses a script, such as ShellCheck, Ruff or Shuck, is a plugin on
the `run-script` subject. The host owns the rule, the diagnostic and the
suppression.

## Plugins

Three kinds of provider give rules:

1. Rust crates compiled into the binary.
2. WebAssembly components run by wasmtime. `actionlint-plugin-sdk` holds one
   WIT package with one world and optional exports in `wit/plugin.wit`, and
   `actionlint-plugin-host` generates its bindings from that file. The host
   compiles each component from its WebAssembly bytes and sets a memory limit
   and a deadline per call. It links a WASI context with random numbers and
   clocks, and without files, network, environment variables and arguments.
   Script linters live in `plugins/`: `plugins/rshellcheck` runs ShellCheck.
3. An external command that prints SARIF.

The module `external_rule_providers` of `actionlint-rule-analysis` declares two
traits for the providers outside the binary. An `ExternalRuleProvider` names
itself, declares its rules and runs them on a `Project`. An
`ExternalRuleProviderLoader` turns the component of each configured plugin into
a provider, or answers that this host runs no plugin. `CheckEnvironment` carries
the loader. `actionlint` reads each component file through the `FileSystem` of
the check and joins the findings of the providers with those of the built-in
rules. `actionlint-plugin-host` implements both traits with wasmtime.

A plugin rule declares `code-families` next to its `codes`. A `report` of a
family code carries the `severity` of the finding, and a `report` of a declared
code carries none. The host fails the plugin call on a report that breaks this.

A rule, built in or from a plugin, declares its `default-state`: enabled by
default, or disabled until the configuration enables it. The configuration
starts from the default states of every declared rule.

The `run-script` subject is one occurrence per invocation of a `run:` step and
language of its shell: the decoded script, the segments that map its bytes to
the document, each `${{ }}` with its literal alternatives, the language, the
shell command, the runner platform and the environment names. `check` receives
the options of the plugin entry as JSON text and returns reports, skipped
analyses and an optional failure. The host keeps the reports of a failed call.

A rule on the `run-script` subject declares the script languages it reads. The
host sends a script to every rule that reads its language. A shell name that
the runner knows gives the language: `bash`, `sh`, `pwsh`, `powershell`,
`python` or `cmd`. The `shells` table of the configuration gives the language of
any other command. A shell expression gives one occurrence for each literal
value it can take. When a loaded rule reads run scripts, the host notes each
script that no rule reads, such as `"pwsh": not checked (no plugin)`. The
check drops that note where an error is shown at its place. It drops a
unevaluated-span note of a plugin rule where an error of the same plugin is
shown inside its place.

The WIT package is `actionlint:plugin@0.0.0` until the first release, and it
changes in place. `actionlint-plugin-host` names the package, its version and
its released versions. A release copies the text to
`crates/actionlint-plugin-host/released_plugin_interfaces/<version>/plugin.wit`
and adds an entry with its SHA-256 to `RELEASED_PLUGIN_INTERFACES`. A test fails
when a released text changes. After a release, a change to the interface needs a
new version and a host adapter for each released version. The host reads the
version a component exports before it instantiates it, and an unknown version
fails to load with the versions the host supports.

## Command line

`actionlint-command-line` declares the command tree with
[fujo](https://github.com/kjanat/fujo), following the prototype in
`../actionlint-cli`:

`check` (default), `fix`, `config init|show|validate|migrate|schema`,
`rules list|explain`,
`plugin list|install|remove|update|inspect|validate|test|status`,
`cache list|dir|warm|remove|prune|clean`, `doctor`, `lsp`, `version`,
`completion`.

Each handler calls one library function and renders its result. Report formats:
`pretty`, `text`, `oneline`, `gcc`, `json`, `jsonl`, `sarif`, `github`.

## Crates

A crate depends only on crates in its own layer or a lower one. Each crate
records its layer and its compile-target class in
`[package.metadata.actionlint]`. The class is `portable`, `native`,
`wasip2-guest`, `browser-artefact` or `development`. A `portable` crate builds
for `wasm32-unknown-unknown` and for the host from one source. Every crate of
layer 1 and layer 2 is `portable`, and so is every crate of layer 3 and layer 4
that `actionlint-webassembly-bindings` depends on.
`scripts/check-crate-layers.mjs` checks the layers and the classes in
`mise run lint`, and CI runs it.

An example in `actionlint-yaml-syntax`, `actionlint-glob-matching`,
`actionlint-github-actions-expressions` and `actionlint-workflow-documents`
shows the main calls that a program outside this workspace makes to that crate.
It has one built-in input, prints the result, and imports only the crate and its
normal dependencies.

| Layer | Crate                                             | Holds                                                                  |
| ----- | ------------------------------------------------- | ---------------------------------------------------------------------- |
| 1     | `actionlint-source-text`                          | source ids, spans, line index, column conversions                      |
| 1     | `actionlint-diagnostic`                           | `Diagnostic`, `Completeness`, their JSON form, fix plans, text edits   |
| 1     | `actionlint-yaml-syntax`                          | lossless YAML tree with anchors, aliases and tags                      |
| 1     | `actionlint-github-actions-expressions`           | expression parser, .NET value rules, types, constants, taint tracing   |
| 1     | `actionlint-glob-matching`                        | syntax and matching of filter patterns and runner label patterns       |
| 1     | `actionlint-workflow-documents`                   | `read_document`, template tree, model and queries, lowering, dialects  |
| 2     | `actionlint-project-model`                        | host traits, loading, `Project`, call graph, shells, typed expressions |
| 2     | `actionlint-rule-analysis`                        | `Rule`, `analyze`, external rule providers, enablement, suppression    |
| 2     | `actionlint-builtin-rules`                        | the rules, their Go names, workflow command lines, runner file records |
| 2     | `actionlint-run-script-reading`                   | environment variables, output lines and runner file writes of a script |
| 3     | `actionlint-native-host-implementations`          | native file system, Git, HTTPS, the remote file cache on disk          |
| 3     | `actionlint-plugin-host`                          | wasmtime host, the versions of the plugin interface                    |
| 3     | `actionlint-compiled-plugin-components-for-tests` | paths and bytes of the compiled plugins that tests load                |
| 3     | `actionlint-plugin-sdk`                           | the WIT package, guest bindings for plugin authors                     |
| 4     | `actionlint`                                      | check pipeline, settings, configuration file and edits, report formats |
| 4     | `actionlint-language-server`                      | session over JSON-RPC messages, caller-driven server, editor features  |
| 4     | `actionlint-command-line`                         | commands, stdio language server, disk adapters, `actionlint` binary    |
| 4     | `actionlint-webassembly-bindings`                 | the browser package                                                    |
| 5     | `actionlint-conformance-testing`                  | differential runs against `upstream/actionlint` and GitHub test data   |

## Order of work

Each step ends when its exit condition holds in CI.

1. **Workspace and harness.** Create the layer 1 crates as empty members. Move
   the harness into `actionlint-conformance-testing`. Exit: the harness runs the
   Go binary and the Rust binary over the corpus and writes a report.
2. **Syntax.** `actionlint-source-text`, `actionlint-yaml-syntax`,
   `actionlint-github-actions-expressions`, `actionlint-glob-matching`. Exit:
   the ported conformance data for expressions, YAML scalars and globs passes.
3. **Model and lowering.** Both document kinds, the dialect table,
   `UsesReference`. Exit: every workflow and action manifest in the corpus
   lowers, and round-trips its source spans.
4. **Engine and first rules.** `actionlint-rule-analysis`, plus
   `unpinned-reference`, `cron syntax`, `shell-name`, `unknown-input` and
   `executable-bit`. Exit: each rule runs on job steps and composite steps from
   one implementation.
5. **Check command.** `actionlint-command-line` with `check` and the JSON and
   pretty formats. Exit: `actionlint check` lints this repository.
6. **Discovery, resolution, scripts.** Local actions, reusable workflows, remote
   metadata with a cache, shell script analysis. Exit: call-site rules pass
   their conformance data offline from a warm cache.
7. **Remaining rules and policy.** Exit: every subject in the list has its
   rules, and suppression directives work in workflows and manifests.
8. **Plugins.** Interface, host, registry, SDK, one example plugin. Exit: the
   example plugin reports a diagnostic through `check`.
9. **Language server, fixes, configuration commands, browser package.** Exit:
   the playground runs the browser package.

## Decisions

- **Plugins:** compiled-in crates, WebAssembly components and an external
  command that prints SARIF.
- **Rule ids:** a rule keeps the id it has in the Go implementation when it
  performs the same check. A rule split out of a larger one gets its own id.
- **Messages:** written for this implementation.
- **JSON report:** `actionlint_diagnostic::serialized_findings` defines the JSON
  of a finding, a location, a fix and an incompleteness note, and reads it back.
  The caller chooses the column unit. The JSON report, the analysis notes of the
  language server and the browser package convert from these types.
  SARIF follows the standard.
- **Plugin registry:** the protocol and the index path are designed in step 8.
- **Ruff:** runs as a WebAssembly component or an external command.
- **YAML:** `actionlint-yaml-syntax` contains its own scanner and parser.
  Comments, exact spans and the file dialects depend on it.
- **Oracles:** probes on github.com, then the `actions/runner` source, then
  GitHub's schemas and published test data from the `upstream/` checkouts, then
  the Go implementation. A test records each disagreement with an assessment.
- **Probes:** a probe is one workflow file under
  `crates/actionlint-conformance-testing/probes/github/<date>-<topic>/` that
  varies one thing and triggers on `push` to `probe/**`. GitHub's verdict goes
  into `tests/pipeline_against_github_probes.rs`.
- **Browser build:** every `portable` crate builds for
  `wasm32-unknown-unknown`. Native HTTP, Git and file system code lives in
  `actionlint-native-host-implementations`, and plugin hosting in
  `actionlint-plugin-host`. The browser package passes the loader that reports
  each configured plugin as unavailable.
- **Remote data in the browser:** Rust makes no network request there. A check
  answers from the remote data that its caller retrieved and lists the requests
  that have no answer. `actionlint::in_memory_check` defines the JSON of a
  request and of its answer. `lintFiles` returns the open requests, and
  `CallerDrivenLanguageServer` of `actionlint-language-server` sends them to the
  client with the method `actionlint/retrieveRemoteData`.
- **Project root:** the root of an input path is the nearest directory, the
  input included, that holds `.git` or `.github`. The Go implementation looks
  for `.git` alone. Every input of that root shares one project and one
  configuration, and the path limits which documents are checked. An absolute
  spelling, a relative spelling and a spelling through a symbolic link name one
  root, and a document named twice is checked once.
- **Compiled plugins:** a plugin host compiles each component once and keeps it
  in memory under the SHA-256 of its bytes. The language server keeps one host
  for its whole session. wasmtime's compilation cache stores compiled code in
  `actionlint/compiled-plugin-components` under the user cache directory, and
  only the platform chooses that directory. wasmtime runs cached code as trusted
  native code, and a configured cache directory can sit inside the checked
  repository. A host that cannot create the directory compiles in memory.
- **Language server:** analysis runs on a worker over a snapshot with a
  generation number. The session hands out at most four snapshots at once, and
  of the later ones the newest waits. The host passes the session its path
  convention. `actionlint lsp` runs the workers and writes the remote documents
  that an editor opens. The server drops a result of an older generation and
  every result after `shutdown`. A newer generation and `shutdown` cancel the
  running analysis, and discovery, resolution and the rule engine stop before
  their next document, `uses:` site or subject. A published finding and its
  fixes stay in use while a recheck runs. An edit moves their ranges when the
  text under them is unchanged. An edit withholds them until the recheck when it
  touches their text, a file their document reaches through a call, a caller
  they are reported through, the configuration, or another file a fix modifies.
- **Plugin rule ids:** `<plugin name>:<rule id>`, and the plugin name alone for
  a rule named like its plugin. A plugin failure makes the analysis incomplete
  and exits 2.
- **ShellCheck:** the plugin `plugins/rshellcheck`, under GPL-3.0-or-later.
  It reports a syntax error of a script as one finding in its own words, at the
  opening or the token that breaks the script, and no other finding of that
  script.
  Nothing outside `plugins/rshellcheck` depends on `rshellcheck-core`. The rules
  that parse bash and sh scripts live in that plugin.
- **Rule enablement:** policy over the rule set in the modules `rule_enablement`
  and `suppression` of `actionlint-rule-analysis`. The rule runs, and the policy
  decides what the report shows.
- **Aliases:** a finding behind a YAML alias is reported once at the anchor,
  with each alias use as a reported-through location.
- **Language server:** re-analyzes the changed documents against the immutable
  `Project`.

## Unresolved questions

- wasmtime doubles the release binary to 15.1 MB and CI to about 7 minutes. Keep
  plugin hosting in the default build?
- Publish crates on crates.io under `actionlint-*`?
- Go repo after parity: archive or keep?
