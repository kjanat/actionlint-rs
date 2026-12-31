# actionlint-model

Use this crate to inspect a workflow as written and as it can run. Supply
declarations, resolutions and observations through Rust values. The crate reads
no files, evaluates no expressions and launches no processes.

## Inspect a step

```rust
use actionlint_model::*;

let file = Source::local(DocumentKind::Workflow, "ci.yml",
    "on: push\njobs:\n  check:\n    runs-on: ubuntu-latest\n    steps:\n      - run: pwd\n");
let at = |s: &str| {
    let i = file.text().find(s).unwrap();
    file.span(i..i + s.len()).unwrap()
};
let mut workflow = Workflow::new(file.clone());
workflow.triggers.push(at("push").bind(Trigger::Push(Push::default())));
let step = Step::run(at("pwd").bind("pwd".into()));
let step_id = step.key();
let labels = RunsOn::Labels(vec!["ubuntu-latest".into()]);
let body = StepJob::new(at("ubuntu-latest").bind(labels), vec![step]);
workflow.jobs.push(Job::new(at("check").bind("check".into()), JobKind::Steps(Box::new(body))));
workflow.validate().unwrap();

let facts = Facts::default();
let mut host = RunnerProfile::default();
host.namespace.shells.insert(Interpreter::Bash, AvailabilityOnPath::Available);
let scenario = Scenario {
    runner: Runner { os: Some(Os::Linux), profile: Some(&host), ..Runner::default() },
    ..Scenario::default()
};
let job = workflow.execution("check", &facts, &scenario).unwrap();
let step = job.timeline().instances(step_id).next().unwrap();
let shell = step.effective_shell().unwrap();
assert!(matches!(shell.origin, Shell::UnixDefault));
assert!(matches!(shell.resolution, ShellResolution::Selected(s) if s.template == "-e {0}"));
let os = step.environment(Phase::Process).get("RUNNER_OS");
assert!(os.candidates[0].value == EnvValue::Runtime("Linux"));
```

## Where to start

| Question                            | Entry point                                                                                                                                                                                     |
| ----------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Who declared this step?             | `Declarations::from_workflow` indexes owners, dependencies and resolved callers. `StepOwner` distinguishes a job from a composite.                                                              |
| What did this expression read?      | `Expression::walk` retains the tree. `builtin_property` identifies fixed fields. `Declarations::link` attaches conditional targets to dynamic reads.                                            |
| Which calls share this declaration? | `Workflow::instances` selects job expansions. `Timeline::instances` selects operations in an attempt. `Site::callers` retains the enclosing steps.                                              |
| What can a process observe?         | `AtStep` exposes its process, effective shell, credentials, environment, filesystem, commands, services and earlier effects.                                                                    |
| Who could still change that value?  | `pending`, `concurrent` and `publication_paths` distinguish work in progress from released results. `Environment::get` preserves possible overrides, fallback values and shadowed declarations. |
| Where did this value come from?     | `DataFlow::with_declarations` includes supplied links. `trace` walks producers and `downstream` finds consumers. `Provenance` adds explicit derivations and trust evidence.                     |

## Ownership and uncertainty

An immutable `Source` shares its text and file identity across spans. A
`Workflow` owns jobs, and a `Call` can share its target through an `Arc`.
Declaration IDs survive moves. Constructing another declaration at the same span
allocates another ID. A `Declarations` index borrows the snapshots.

Use one `Scenario` per correlated row. Several rows can share a root run,
declarations, host profiles and `Facts`. Predicates qualify individual changes
without forcing every combination of branches into a separate row. Use
`Scenario::attempt_mut` to supply a job's observed state and `Scenario::retry`
to start a new attempt. Operation IDs include the attempt, caller path, step and
lifecycle stage.

Use `WorkflowRunState::FailedAtStartup` for a run that failed before any job
started. Use `JobState::FailedBeforeStart` for a single job. In either case
`JobInstance::can_start` rules out an execution while the declarations and
resolution evidence stay available.

Use `Execution::needs` to inspect a dependency in the same row.
`Dependency::instance` selects the revision for that attempt.
`JobInstance::output_candidates` keeps computed keys and insertions that
could supply the requested output. For a matrix, pass the participating
runs to `DataFlow` and record observed suppliers in `Attempt::suppliers`.

For an action call, supply `Setting::Literal(entries)` for a `with` mapping
or `Setting::Expression(expr)` for a computed map. `Argument::is_absent`
distinguishes a missing argument from one the expression could supply.
For a reusable workflow, set `Call<Workflow>::inputs` to the mapping directly.

If an action resolves only during an execution, call
`Declarations::add_execution` before linking its reads to the caller's
environment or matrix. Use `Declarations::link` to supply a conditional
resolution for an indexed read. Pass the index to
`DataFlow::with_declarations`. Follow `trace` from
the expression in a particular operation. `ValueAt::OperationBinding`
identifies an environment entry in one invocation. `ValueAt::ActionBinding`
identifies its action arguments and exports. Inspect each edge's `delivery`
to distinguish possible, skipped and withheld values.

A missing effect summary leaves an unobserved source. An explicitly empty
summary records that the producer has no effects. Add
`Effect::UnknownEnvironment` or `Effect::UnknownOutputs` alongside known writes
when the summary describes only part of the behavior.

## Type boundaries

An action step takes an action call. A reusable workflow belongs in a job.

```compile_fail
use actionlint_model::*;
fn invalid(call: Call<Workflow>) { Step::uses(call); }
```

A job output reference cannot select a step output.

```compile_fail
use actionlint_model::*;
fn invalid(step: &AtStep<'_>, output: &JobOutputRef) { step.output(output); }
```

## Runnable examples

`cargo run -p actionlint-model --example ci` follows both CI cache inputs to
conditional script writes. `cargo run -p actionlint-model --example matrix`
contrasts Linux and Windows rows on push and fork pull requests. The coverage
inventory in `COVERAGE.md` maps the language to the public API, including
differences between the schemas, runner implementation and recorded hosted runs.
