# Language and execution coverage

The API describes source declarations, supplied facts and queries over those
facts. The tables identify where a producer puts each fact and which evidence
supports the interpretation. A source may represent a rejected construct. An
observed job may never reach a runner. A type's existence alone says nothing
about whether a particular GitHub installation supports the feature.

## Evidence and scope

| Mark   | Evidence                                                                                                                                                                                                                                                        |
| ------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Docs   | GitHub's [workflow syntax], [events], [action metadata], [contexts], [expressions], [variables], [commands], [runners], [environments] and [workflow reuse] references.                                                                                         |
| Schema | [Language services schema] at `8e5973b4`, runner [workflow parser] and [pipeline schema] at `55f52e57`, [SchemaStore] at `85c163f7`. A schema describes a particular reader.                                                                                    |
| Runner | [Worker source] at `55f52e57`. Filenames below refer to that directory unless qualified. Feature gates, runner releases and the service can change the outcome.                                                                                                 |
| Local  | [Reference implementation] at `8e125453`. Source paths in this inventory are relative to that checkout. Its lowering, rule and semantic tables supplied a language inventory. This library has no dependency on them.                                           |
| Probe  | [Recorded verdicts] in `tests/actionlint-conformance/tests/github_probes.rs`. Numbers following "Probe" are lines in that pinned file. The corresponding [inputs] and recorded run IDs document specific executions. No new hosted jobs ran for this inventory. |
| Open   | A model can retain the declaration or observation while its general service behavior remains uncertain.                                                                                                                                                         |

[workflow syntax]: https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax
[events]: https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows
[action metadata]: https://docs.github.com/en/actions/reference/workflows-and-actions/metadata-syntax
[contexts]: https://docs.github.com/en/actions/reference/workflows-and-actions/contexts
[expressions]: https://docs.github.com/en/actions/reference/workflows-and-actions/expressions
[variables]: https://docs.github.com/en/actions/reference/workflows-and-actions/variables
[commands]: https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-commands
[runners]: https://docs.github.com/en/actions/reference/runners/github-hosted-runners
[environments]: https://docs.github.com/en/actions/reference/workflows-and-actions/deployments-and-environments
[workflow reuse]: https://docs.github.com/en/actions/how-tos/reuse-automations/reuse-workflows
[Language services schema]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/workflow-v1.0.json
[workflow parser]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Sdk/WorkflowParser/workflow-v1.0.json
[pipeline schema]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Sdk/DTPipelines/workflow-v1.0.json
[SchemaStore]: https://github.com/SchemaStore/schemastore/blob/85c163f78181ed3b6c18c33d2840025073260b1f/src/schemas/json/github-workflow.json
[Worker source]: https://github.com/actions/runner/tree/55f52e57985ab40b2bce0e5747564787525abaae/src/Runner.Worker
[Reference implementation]: https://github.com/kjanat/actionlint-rs/tree/8e12545354bf9d6c6f42ed2fa64a31640cc08f70
[Recorded verdicts]: https://github.com/kjanat/actionlint-rs/blob/8e12545354bf9d6c6f42ed2fa64a31640cc08f70/tests/actionlint-conformance/tests/github_probes.rs
[inputs]: https://github.com/kjanat/actionlint-rs/tree/8e12545354bf9d6c6f42ed2fa64a31640cc08f70/tests/actionlint-conformance/probes/github

## Source, identity and navigation

- `File` owns a repository-relative path, `DocumentKind` and `FileOrigin`. Local
  files, checkouts and remote snapshots share the same `Source` interface.
  `RepositoryRef` retains the requested `RevisionRequest` and subpath.
  `Revision` identifies the repository and resolved `Commit`.
- `Source::size` reports bytes. `Source::span` accepts half-open UTF-8
  boundaries. `Span::line` counts from one and recognizes LF, CR and CRLF.
  `Span::bind` allocates a fresh typed
  occurrence. Cloning a `Source` or `Expression` shares identity.
  `Located::detached` creates a separate occurrence.
- `Declarations` indexes workflows, actions, jobs, steps, input and secret
  declarations, bindings, reads, expressions, owners and callers. `add_document`
  attaches supporting scripts. `Need` distinguishes a named dependency, missing
  target, ambiguous target and invalid syntax.
  `Declarations::add_execution` indexes workspace action resolutions for the
  selected job attempt. `Declarations::workflow_callers` lists lexical callers.
  `DataFlow::workflow_callers` selects callable attempts and excludes skipped
  jobs and jobs that failed before startup.
  `Declarations::link` checks the target context and owner. For a shared
  composite, `DataFlow` checks the actual caller path when selecting a binding.
- `Fragment` and `SyntaxProblem` keep malformed input alongside valid siblings.
  `RunsOn::Missing` keeps a job and its steps navigable during an edit.
  `StepKind::Invalid` retains its position in jobs, composites and parallel
  groups.
  `Workflow::validate`, `Trigger::validate`, `Step::validate` and
  `Concurrency::validate` check selected structural constraints. For example, an
  empty runner selector fails structural validation even though Probe 699
  records a job that queued until cancellation. Use `JobState` for the observed
  state.
- Source text retains layout, quoting, anchors, alias spellings and unsupported
  fields. Producers associate decoded nodes and source fragments with it. The
  API does no YAML expansion or schema admission. Probe 571–587 records extra
  event keys that GitHub accepted.

## Workflow language

Local sources include
`runner/actionlint-workflow/src/model/github_key_tables.rs` and
`model/triggers.rs`, `lowering/execution_settings.rs`, `lowering/steps.rs` and
`lowering/action_manifest.rs` in the same crate. The event names below describe
triggers. `Event` carries the initiating payload, actor, activity, actor
repository relationship, ref and commit. `Caller` records reusable invocation
separately.

| Written construct                                                                                                                                                 | Public representation                                                                                                                                                             | Evidence                                                                                                                                          |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| `name`, `description`, `run-name`, `on`, `jobs`                                                                                                                   | `Workflow` owns its source, ordered `Trigger` occurrences and `Job` declarations. `Text` distinguishes literals, expressions and interpolation.                                   | Local key tables, Docs                                                                                                                            |
| `push`                                                                                                                                                            | `Push` with branches, tags and paths. `Filter` distinguishes inclusion from ignore lists. `Pattern` retains ordered negations.                                                    | Docs                                                                                                                                              |
| `pull_request`, `pull_request_target`                                                                                                                             | Separate `Trigger` variants use `PullRequest` with activity, base branch and path filters.                                                                                        | Docs                                                                                                                                              |
| `merge_group`, `workflow_run`, `image_version`                                                                                                                    | Dedicated trigger variants retain activities and respectively branches, workflow names plus branches, or image names plus versions.                                               | Schema, Probe 590–608                                                                                                                             |
| `schedule`                                                                                                                                                        | Each `Schedule` pairs a cron string and optional timezone.                                                                                                                        | Docs, Schema. Probe 705 rejects an unknown timezone.                                                                                              |
| `workflow_dispatch`                                                                                                                                               | `Input<DispatchType>` carries identity, description, requiredness and a typed default. The options belong to `Choice`. Other forms cover environment, string, boolean and number. | Docs, Probe 686 also accepts options next to a string. Keep such extra syntax in the source.                                                      |
| `workflow_call`                                                                                                                                                   | `Contract` includes scalar `Input<InputType>` entries, `Secret` declarations and `OutputBinding` exports.                                                                         | Docs, Probe 1446–1458 distinguishes quoted defaults at startup.                                                                                   |
| `repository_dispatch`                                                                                                                                             | `Trigger::RepositoryDispatch` holds user-defined type names.                                                                                                                      | Docs                                                                                                                                              |
| `create`, `delete`, `deployment`, `deployment_status`, `fork`, `gollum`, `page_build`, `public`, `status`                                                         | `SimpleEvent`                                                                                                                                                                     | Schema                                                                                                                                            |
| `branch_protection_rule`, `check_run`, `check_suite`, `discussion`, `discussion_comment`, `issue_comment`, `issues`, `label`, `milestone`                         | `ActivityEvent` and `Activity`. `EventKind::accepts` checks the pairing.                                                                                                          | Schema. Language services line 575 adds `issues.status_changed` beyond the local table.                                                           |
| `project`, `project_card`, `project_column`, `pull_request_comment`, `pull_request_review`, `pull_request_review_comment`, `registry_package`, `release`, `watch` | The same activity vocabulary retains legacy event names.                                                                                                                          | Schema. Language services lines 901–912 direct new workflows to `issue_comment`.                                                                  |
| `env`, `defaults.run`, `permissions`, `concurrency`, `cache-mode`                                                                                                 | Workflow and job declarations retain local values. `Mapping` keeps `Entry::Set`, computed keys, `Insert` and `InsertMapping` in order.                                            | Docs, Probe 1475 accepts repeated insertions.                                                                                                     |
| `concurrency.group`, `cancel-in-progress`, `queue`                                                                                                                | `Concurrency` accepts short, configured and computed forms. `Queue` distinguishes `single` and `max`.                                                                             | Docs, Schema. Probe 596 rejected literal `max` with true cancellation at load. Probe 1744–1769 distinguishes computed true at startup from false. |
| `cache-mode`                                                                                                                                                      | `CacheMode` represents `none`, `read`, `write` (read and write) and `write-only`. `JobInstance::cache_grant` accounts for caller constraints.                                     | SchemaStore, Local, Probe 583–584 and 1697–1742. A run can finish even when a cache operation has no effect.                                      |

## Jobs, actions and cross-document calls

| Construct                                                                             | Public representation                                                                                                                                                                                                                                                                                                                 | Evidence                                                                                                                                                                                       |
| ------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Job ID, display name, `needs`, `if`, permissions, concurrency, cache policy, strategy | `Job` holds common declarations. `dependencies` and `dependents` traverse resolved edges. `Attempt::dependencies` carries observed results.                                                                                                                                                                                           | Docs, Local                                                                                                                                                                                    |
| `strategy.matrix`, `include`, `exclude`, `fail-fast`, `max-parallel`                  | `StrategyField` also accepts insertions. `Matrix::Axes` keeps original dimensions and separate `Combinations`. `MatrixRow` records a supplied result with unknown cells or inserted dimensions.                                                                                                                                       | Probe 3898–3921, 4272, 4700–4720 and 4800–4825 cover numeric limits, insertion and loose matching. Producers supply expanded rows.                                                             |
| `runs-on`                                                                             | `StepJob` holds `RunsOn` labels, labels-only mapping, group with optional labels or expression.                                                                                                                                                                                                                                       | Language services 1999–2015. The internal pipeline schema uses `pool` at 218. Public workflow acceptance of `pool` remains open.                                                               |
| `timeout-minutes`, `cancel-timeout-minutes` and `continue-on-error`                   | `StepJob` keeps both requested durations and error handling. `JobLimits` separates effective timeout and cancellation grace. `Attempt::timeouts` records per-operation limits.                                                                                                                                                        | Runner schemas at 67 and 1998 include cancellation grace. The workflow reference checked here omits it. Probe 695 accepted a negative fractional job timeout. Effective clamping remains open. |
| `environment.name`, `url` and `deployment: false`                                     | `Deployment`, `DeploymentRecord`, `DeploymentView`. `Protection` retains eligible users and teams, self-review policy, wait duration, protected branches, selected branch and tag patterns and custom checks. `GateDecision` retains approvals, bypass and rejection.                                                                 | Docs, Schema. Deployment creation and access to environment secrets are independent facts.                                                                                                     |
| `snapshot`                                                                            | `Snapshot` carries an image name or configured `image-name`, `if` and `version`.                                                                                                                                                                                                                                                      | Probe 3733–3759 and 4448–4468 loaded expressions then failed at startup on the personal repository. Actual image creation under these conditions remains open.                                 |
| Job `uses`, `with`, `secrets`                                                         | `JobKind::Call` carries `Call<Workflow>` and `Secrets::Pass` or `Inherit`. `JobInstance::invocation` binds the exact caller. `Caller::chain`, `input` and `secret` retain each hop.                                                                                                                                                   | Docs, Probe 839–898 and 938–968. Broken calls can fail before the caller's condition skips execution.                                                                                          |
| `run` with shell and working directory                                                | `StepKind::Run` retains script `Text` and `Defaults`. `StepOptions` holds condition, environment, timeout and background. Common step fields include ID, name and continue-on-error.                                                                                                                                                  | Docs, Schema                                                                                                                                                                                   |
| `uses` and `with`                                                                     | `StepKind::Uses` carries `Call<Action>`. `StepKind::Docker` retains a direct `docker://` image, arguments, entrypoint and inputs. Both action forms accept a literal input mapping or an expression for the whole mapping. `ArgumentSource` separates candidate entries from that expression. Reusable workflow calls take a mapping. | Docs, Local                                                                                                                                                                                    |
| Workspace, self-repository, remote and computed references                            | `ActionRef` separates workspace `./` and `.\` from `$/` at the workflow revision. `WorkflowRef` can refer to the caller repository. `RepositoryRef` carries host, owner, name, subdirectory and requested ref. `Host` covers default, self-hosted and explicit HTTP or HTTPS.                                                         | Local `lowering/uses_references.rs:19–125`. Probe 2160–2178 distinguished workspace lookup without checkout from `$/`. A dynamic reference alone does not establish service acceptance.        |
| Resolution and implementation                                                         | `Resolution` distinguishes unresolved, dynamic, missing or inaccessible repository, missing ref, revision only, missing file, unavailable transport, invalid syntax and a resolved target. `Attempt::actions` and `workflow` allow a different resolution per run.                                                                    | Local. The model requires a supplied lookup result.                                                                                                                                            |
| `action.yml` or `action.yaml`                                                         | `Action` owns name, description, author, branding, inputs, defaults and deprecation messages. `ActionKind` owns implementation-specific outputs.                                                                                                                                                                                      | Docs, Probe 3898–3921 accepts missing composite metadata in the recorded cases.                                                                                                                |
| `runs.using`, `main`, `pre`, `post`, `pre-if` and `post-if`                           | `JavaScript` uses `NodeRuntime` for Node 12, 16, 20 and 24, and `Hook` carries each auxiliary entrypoint and condition.                                                                                                                                                                                                               | Runner `ActionManifestManager.cs:443–518`. Recognition of a runtime key and the runtime installed on a runner can differ. Docs exclude local pre hooks.                                        |
| Dockerfile, image, `args`, `entrypoint`, `env`, pre and post entrypoints              | `ActionKind::Docker` with `DockerImage`, `Hook` and output declarations.                                                                                                                                                                                                                                                              | Docs, Runner                                                                                                                                                                                   |
| `runs.steps` and `runs.plugin`                                                        | `CompositeSteps` accepts executable children with required script shells. `ActionKind::Plugin` represents the runner's separate plugin form.                                                                                                                                                                                          | Runner `action_yaml.json` and `ActionManifestManager.cs`. Public availability of arbitrary internal plugins remains open.                                                                      |

## Steps, scheduling and visibility

The runner's [background coordinator] and [execution context] describe deferred
work. Local evidence includes
`crates/actionlint-linter/src/rules/parallel_steps.rs` and
`crates/actionlint-semantic/src/step_environments.rs`. The language services
schema at 2217–2301 covers synchronization, even though the runner's workflow
parser schema lacks these step forms.

[background coordinator]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Runner.Worker/BackgroundStepCoordinator.cs
[execution context]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Runner.Worker/ExecutionContext.cs

| Question                        | Representation and evidence                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Which execution?                | `WorkflowRunId` ties related scenarios together. `JobInstanceId` combines a job and expansion. `JobRunId` adds the attempt. `OperationId` adds the composite caller path, step and `Stage` (pre, main or post). `CommandRunId` adds the command.                                                                                                                                                                                                                                                                   |
| Which combinations?             | A `Scenario` borrows its event, matrix row and runner profile. It holds inputs, configuration, caller, path and shell resolutions, conditions and attempts. `Predicate` qualifies facts by OS, hosting, event, activity, fork, inputs, variables, dependency status, job, scenario, matrix, caller, action path, debug setting, command success and expression, including negation, conjunction and disjunction. `Match::Maybe` keeps an open alternative.                                                         |
| Has a job started?              | `WorkflowRunState` records startup failure for an entire run. `JobState` separates expansion, queuing, scheduling, failure before start, running, skipping, cancellation in queue, cancellation and finish. `QueueReason` includes needs, approval, capacity, concurrency and matrix limits. `Cancellation` distinguishes supersession, request, timeout and fail-fast from another attempt. The model accepts supplied scheduling facts. Probe 34–68 distinguishes loading, startup and step failure.             |
| Which operations overlap?       | `Execution::timeline` exposes ordered operations, hooks and group boundaries. `AtStep::dependencies`, `completed_before`, `pending`, `concurrent` and `pending_effects` inspect the ordering. `Attempt::observations` records queued, running, cancelling or finished progress at a specific observer. Unobserved progress remains distinct.                                                                                                                                                                       |
| Which steps run?                | `Site::guard` retains implicit success and explicit conditions. `Outcome` separates raw status and conclusion after error handling. `joins`, `propagated` and `background_result` carry observed barrier results. A skipped operation differs from a failed operation whose writes reached a runner file.                                                                                                                                                                                                          |
| `background`                    | `StepOptions::background` holds a literal boolean for run or uses steps. Probe 597 rejected an expression. `JobLimits::background_slots` retains the supplied limit. Runner coordinator lines 29–50 use a default of 10 in this revision.                                                                                                                                                                                                                                                                          |
| `wait` and `cancel`             | `WaitTargets::One` and `Many` preserve scalar, sequence and interpolated arguments. `StepKind::Cancel` has one target. `Attempt::targets` supplies evaluated IDs. Probe 602 and 685 ran literal substitutions. **Open** for general computed keys, computed arrays and their service context availability.                                                                                                                                                                                                         |
| `wait-all`                      | `WaitAll::Bare` or `True`. The schema allows a boolean. Probe 708 rejected false. Probe 4376–4398 rejected `if` on wait, wait-all and cancel. Control steps can carry ID, name and continue-on-error.                                                                                                                                                                                                                                                                                                              |
| `background-all`                | **Open**. No matching key appeared in the inspected documentation, schemas, local tables or recorded probes. Keep the token as a `Fragment`. There is no evidence for treating it as a spelling of `wait-all`.                                                                                                                                                                                                                                                                                                     |
| `parallel`                      | `ParallelGroup` preserves member order and malformed fragments. It returns disallowed control steps to the producer. `Target::ParallelMember` distinguishes an already grouped child. `Publication::GroupEnd` marks its barrier.                                                                                                                                                                                                                                                                                   |
| Which target?                   | `AtStep::synchronization` distinguishes an earlier background step, a synchronized, skipped, foreground, grouped or later step, wrong case, self, reserved or missing names, and computed expressions or templates. Running state belongs to `Pending`.                                                                                                                                                                                                                                                            |
| When does a write appear?       | `Publication` distinguishes completion, wait, cancel, wait-all, group end and implicit drain. `PublicationPath` carries conditions on alternative release points. `Visibility` separates job environment, step outputs, private state, shared workspace, services, summary, artifacts, log and external effects. A filesystem write can be visible before deferred runner maps. A skipped barrier leaves work pending. A later drain can establish completion even when the first release point remains uncertain. |
| Repeated control and composites | `Timeline` retains conditional releases, repeated publications, cancellation requests, launch state and writes internal to one invocation. **Open** for exact hosted timing of effects escaping a background composite, repeated wait publication across runner versions and service lowering of parallel groups. These model tests exercise the supplied interpretation.                                                                                                                                          |

Probe 4291–4398 records four particularly useful distinctions. Run
**49961001182** returned immediately for `wait: CHECKOUT` after `id: checkout`.
The exact spelling waited in **49961001161**. The mismatch for cancel left the
process running in **49961766113**, while the control cancelled in
**49961765982**. Runs **49962079822** and **49962079790** accepted control
targets inside an earlier parallel group and produced no further synchronization
or cancellation.

## Expressions and evaluation sites

`Expr` represents null, boolean, number and string literals, context reads,
property and index access, object filtering, negation, logical and comparison
operators, calls and invalid syntax. `Text` and `Part` retain interpolations.
`Expression::selection` preserves spelling or the dynamic index operand.
`Expression::builtin_property` identifies known fields. The field enums expose
`ALL`, `named`, `name` and `value_type`. A type describes a value when present.
It grants no access to the field.

| Context                            | Fixed fields and dynamic members                                                                                                                                                                                                                                                                                                                                                                                              |
| ---------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `github`                           | `GithubProperty` covers action identity and state, actors, API URLs, artifact files and quota, event and event path, job, refs and protection, repository IDs, visibility and owner, retention, run ID, number and attempt, secrets source, SHA, token, workflow identity and workspace. `Event::payload` and `ValueAt::EventField` preserve open event-specific paths. `run_number` is a string. `ref_protected` is boolean. |
| `runner`                           | `RunnerProperty` covers name, OS, architecture, temporary directory, tool cache, debug, environment and workspace. Runner `JobExtension.cs:215` sets `runner.workspace` beyond the local property table.                                                                                                                                                                                                                      |
| `job`                              | `JobProperty` covers status, numeric check-run ID, workflow file path, ref, repository, SHA, container and services. `ContainerProperty` and `ServiceProperty` represent ID and network. `ServicePort` selects a string from the service's ports object. Dynamic service selectors retain their expression.                                                                                                                   |
| `steps`, `needs` and `jobs`        | `StepProperty` covers outcome, conclusion and outputs. `ResultProperty` covers result and outputs. `Read` distinguishes step output reads, downstream dependency reads and callable workflow exports.                                                                                                                                                                                                                         |
| `strategy` and `matrix`            | `StrategyProperty` covers fail-fast, job-index, job-total and max-parallel. `Read::Matrix` and `ReadTarget::Matrix` refer to user dimensions.                                                                                                                                                                                                                                                                                 |
| `env`, `vars`, `inputs`, `secrets` | Reads and `ReadBinding` edges reference declarations, including conditioned resolutions of computed indexes. `SecretProperty` identifies the GitHub token and both debug settings. Values and access policy vary by invocation.                                                                                                                                                                                               |

Local baselines are
`runner/actionlint-expressions/src/{contexts,context_names,expression_sites,builtin_functions}.rs`,
`crates/actionlint-semantic/src/expressions/{contexts,occurrences}.rs` and
`crates/actionlint-linter/src/rules/context_availability.rs`. Compare the
language services [context providers] and the runner's `action_yaml.json`.
`EvaluationSite::availability` exposes the context and special function sets of
the local profile at each of these sites.

[context providers]: https://github.com/actions/languageservices/tree/8e5973b4c9a14ebd526a44799823ac168dbcd291/languageservice/src/context-providers

| Site group                  | Distinct `EvaluationSite` variants                                                                                                                                       |
| --------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Workflow                    | `RunName`, `WorkflowEnv`, `WorkflowConcurrency`, `WorkflowInputDefault`, `WorkflowOutput`                                                                                |
| Job scheduling              | `JobName`, `JobCondition`, `Strategy`, `RunsOn`, `Timeout`, `CancelTimeout`, `ContinueOnError`, `JobConcurrency`                                                         |
| Containers                  | `Container`, `ContainerEnv`, `ContainerCredentials`, `Services`, `ServiceEnv`, `ServiceCredentials`                                                                      |
| Job configuration and calls | `JobEnv`, `Deployment`, `DeploymentName`, `DeploymentUrl`, `JobOutput`, `RunDefaults`, `SnapshotImage`, `SnapshotCondition`, `WorkflowArgument`, `WorkflowSecret`        |
| Job steps                   | `StepName`, `StepCondition`, `StepContinueOnError`, `StepTimeout`, `Script`, `WorkingDirectory`, `StepEnv`, `ActionArgument`, `Wait`, `Cancel`                           |
| Manifest and lifecycle      | `ActionInputDefault`, `ActionOutput`, `DockerArgument`, `DockerEnv`, `LifecycleCondition`                                                                                |
| Composite steps             | `CompositeName`, `CompositeCondition`, `CompositeContinueOnError`, `CompositeScript`, `CompositeWorkingDirectory`, `CompositeShell`, `CompositeEnv`, `CompositeArgument` |

`accepts_call` records arity for `case`, `contains`, `endsWith`, `format`,
`join`, `startsWith`, `toJSON` and `fromJSON`. `hashFiles` and the status
functions `always`, `cancelled`, `failure` and `success` depend on the site. Job
conditions can name dependencies in failure and success calls. Probe 4400–4441
covers short circuiting and lazy branches.

`Evaluations::record_job` and `record_operation` store an `Evaluation` with the
evaluating service, runner, action or shell, site and alternatives.
`ExpressionResult` distinguishes known objects and scalars, typed runtime
causes, absence, unavailable contexts and invalid syntax. `ValueSource` retains
coercions, reads, expressions, bindings and commands. `AtStep::evaluation` and
`JobInstance::evaluation` select alternatives in context. A front end supplies
expression results and semantic links. An unknown property retains its original
source. Unresolved function calls use `Expr::UnresolvedCall` to preserve the
located spelling and typed arguments. Dependency edges remain possible. Use
`Expr::Invalid` when no recoverable tree exists.

## Runner, processes and resources

| Construct                            | Public representation and evidence                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Runner request and assigned host     | `Runner` carries OS, architecture, hosting and workspace separately from `RunsOn`. `RunnerProfile` supplies group, labels, distribution, image revision and manifest, runner version, temp directory, tool cache and container support. See Local `runner/actionlint-github/src/runners/{inventory,support}.rs`. An image label alone establishes no tool inventory.                                                                                                                                                                                                                        |
| Host limits                          | `ContainerSupport` distinguishes Docker, hooks and unavailable support. Docs describe `ubuntu-slim` as a container. Probe 984–1032 and 2420–2436 distinguish skipped Docker actions, failed steps and inability to start a job or service container.                                                                                                                                                                                                                                                                                                                                        |
| Containers, services and credentials | `Container` describes image, environment, options, ports, volumes and `RegistryCredentials`. Passwords are references. `Service` adds entrypoint and command. `ServiceEntry` supports insertion, dynamic mapping and named aliases. Language services lines 2786–2790, Runner `JobExtension.cs:237–294`.                                                                                                                                                                                                                                                                                    |
| Actual process                       | `AtStep::process` distinguishes runner, job container, Docker action and an undetermined host. An observed Docker container identifies the host even when the action manifest is unavailable. `ContainerImage` distinguishes a blank scalar that disables the container from a mapping with a missing or blank image. The attempt owns `Containers`. `ContainerRuntime` records image, tag, digest, entrypoint, arguments, working directory, namespace and mounts. `HostPath`, `ContainerPath`, `Volume` and `MountAccess` describe mappings. Runner `Container/ContainerInfo.cs:164–230`. |
| Connectivity and startup             | `ServiceId` identifies declared or dynamically introduced services. `ServiceView` retains conditions, startup, health and transitions. `PublishedPort` records protocol and host mapping. `Endpoint` distinguishes localhost from a network peer. Runner `ContainerOperationProvider.cs:93–145,268–320,432–450`.                                                                                                                                                                                                                                                                            |
| Paths, tools and files               | `Namespace` carries `PathStyle`, `CaseSensitivity`, directories, files, shell availability, tools, versions and search path. `FilePath` distinguishes workspace-relative, working-directory-relative, absolute and computed paths. `FileSystem::resolve` uses supplied per-operation and namespace translations. Producer and observer can refer to a shared mount. A mount only exposes paths under its translated destination. A shared named volume connects matching relative paths unless a deeper mount hides them.                                                                   |
| Filesystem effects                   | `Checkout` carries revision, destination and observed files. `Effect` covers checkout, writes, removal, install, cache restore, download and path additions. `FileHistory` retains initial presence, ordered or racing changes and current presence where established. `file_reads` joins commands and histories within the attempt. Within an operation, command dependencies establish ordering. Unordered competing changes leave the result uncertain. Probe 2130–2150 contrasts case behavior.                                                                                         |
| External resources                   | `Cache`, `Artifact`, `ArtifactContent` and `ExternalResource` describe paths, keys, file or image content and external effects. `Effect::Upload` and `SaveCache` publish outside a job. A consumer supplies any cross-job restore, download or provenance edge explicitly. No action name implies a checkout, installation or cache hit.                                                                                                                                                                                                                                                    |

## Shells and script knowledge

- `AtStep::run_defaults` selects job or workflow `defaults.run`. A job run
  mapping replaces the entire workflow run mapping. A bare `defaults: {}` has no
  run mapping. See Runner `JobExtension.cs:284` and Local
  `crates/actionlint-semantic/src/settings.rs:209–252`, including runs
  **51732678262**, **51735184956**, **51735185065** and **51735184849**.
- `effective_shell` combines the origin (`Shell` and `Level`) with
  `ShellResolution`. A selected template specifies how the runner would invoke a
  command. Its availability comes from the process namespace or a supplied
  invocation. Known missing executables, unresolved spelling, unsupported
  templates, unknown platforms, computed settings and ordered alternatives
  remain distinct.
- Runner `Handlers/ScriptHandler.cs:155–245` and
  `Handlers/ScriptHandlerHelpers.cs:13–65` distinguish Unix default Bash with
  `-e {0}` and fallback sh from explicit Bash with
  `--noprofile --norc -e -o pipefail {0}`. An explicit default and a direct
  declaration use the same argument template. Windows tries pwsh then Windows
  PowerShell. A job container defaults to sh. The runner looks up the requested
  spelling, folds case for templates and compares exact spellings for script
  edits. Custom arguments on a built-in shell retain its executable lookup and
  dialect. The template replaces the default options. Probe 4665 records failure
  for uppercase Bash on Linux.
- `ShellInvocation` records executable, dialect, template, arguments, enabled
  and disabled options, delivery, exit handling and script edits. The built-ins
  include Python, cmd, Bash, sh, pwsh and Windows PowerShell. Cmd prepends echo
  control. Lowercase PowerShell forms set stop-on-error and propagate the last
  native exit code. Observed custom invocations take precedence over defaults.
- Probe 4557–4670 distinguishes expression sites. A job step shell accepted a
  quoted literal expression and rejected a matrix lookup. A job run default or
  composite shell accepted computed values. A composite script must specify a
  shell. An empty shell selected the platform default on Linux
  (**51735184906**), Windows (**51735185094**) and in a job container
  (**51735184915**), independent of caller defaults. Probe 4624 records failure
  before steps for an empty computed job default. Producers can supply computed
  selections through `Scenario::shell_invocations`.
- `ScriptFacts` holds `Command` occurrences, control transfers and conditional
  `RenderedScript` segments. `Program`, `CommandArgument`, `Assignment`,
  `VariableScope`, `Accessed`, `Redirection`, `Stream` and `Termination`
  describe arguments, expansion, environment and file access, descriptors,
  here-documents, exit codes and signals. `Transfer` distinguishes sequencing,
  success, failure, pipes, forks, command substitution and loops.
  `Facts::validate_script` checks supplied links and source mappings.
  `AtStep::commands` and `command_effects` connect a command run to its changes.
  `Attempt::record_command` records each termination in execution order.
  `AtStep::command_observations` keeps repeated iterations. Conflicting
  outcomes leave a command success predicate uncertain.

## Environments, effects and data flow

| Fact                          | Public representation and evidence                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| ----------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Evaluation point              | `Phase::BeforeStepEnv` exposes the environment used for sibling values. `Phase::Expression` includes the step mapping. `Phase::Process` adds process-specific contributions. A control step or composite wrapper starts no script process. Runner `StepsRunner.cs:101–138`.                                                                                                                                                                                                                                                                                                                                           |
| Precedence                    | `Environment::layers` retains workflow and job mappings, earlier publications, caller overrides and the current step. Composite overrides reapply in caller order. `Origin::operation` identifies the supplying invocation, including input defaults, supplied inputs and action container environment entries. Reusable workflows have their own job state. Runner `Handlers/CompositeActionHandler.cs:262–298` and Docs on reuse.                                                                                                                                                                                   |
| Partial knowledge             | `Environment::get` exposes candidate values and shadowed declarations. `additional_sources` retains insertions, computed mappings, possible writes and unobserved operations. `Contribution` carries applicability, `Origin` and `EnvValue`. A possible overwrite leaves the original literal discoverable.                                                                                                                                                                                                                                                                                                           |
| Runtime                       | `RuntimeVariable` associates provider and predicate with a name. Supply host, image or container variables through `Namespace` and job observations through `Attempt::runtime`. Built-in contributions include runner settings, event-specific head and base refs, action paths, `INPUT_`, `STATE_`, file endpoints and conditional OIDC credentials. Runner `GitHubContext.cs:9–66` exports selected populated fields. `JobRunner.cs:162–176` and `Handlers/Handler.cs` add runner and input information. The API has no universal exhaustive environment list.                                                      |
| Name matching                 | Ordinary environment lookup depends on runner OS. Deferred maps fold case independently of OS. `DeferredBinding` records alternative first spellings and the last applicable value. `opaque_spellings` identifies earlier unknown keys that could have supplied the first spelling. Runner `ExecutionContext.cs:452–459,740–749`. Exact Unicode equivalence beyond ASCII needs caller evidence.                                                                                                                                                                                                                       |
| Command files                 | `RunnerFile` distinguishes `GITHUB_ENV`, `GITHUB_OUTPUT`, `GITHUB_PATH`, `GITHUB_STATE` and `GITHUB_STEP_SUMMARY`. `Effect` carries the resulting environment contribution, output, search path, action-private state or summary. Runner `ActionRunner.cs:276–283` processes files in cleanup. `FileCommandManager.cs:169–216` blocks `NODE_OPTIONS` from the environment file. A producer supplies the records that survived file parsing and conditional writes.                                                                                                                                                    |
| Artifact files                | `ArtifactFiles` qualifies `GITHUB_ARTIFACTS` and `GITHUB_ARTIFACTS_LIST`. `CreateArtifact` represents file or image subjects. `artifact_list` inspects visible declarations. Runner `CreateArtifactsFileCommand.cs` and `ArtifactsListFileCommand.cs` gate these capabilities separately from uploading artifact content.                                                                                                                                                                                                                                                                                             |
| Standard output commands      | `WorkflowCommand` covers annotations with levels, titles and external file coordinates, debug, masks, group boundaries, echo, stopping and resuming commands, repository path and matcher changes. `MatcherSelector` separates owner from file. `LegacyCommand` retains set-output, save-state, set-env and add-path, including permission for the latter two. Runner `ActionCommandManager.cs:204–811`.                                                                                                                                                                                                              |
| Changed state                 | `Change` ties an effect to source, optional command, predicate and trust. `Applied` adds the producer, stage and applicability. `Effect::Process` and `Service` describe lifecycle changes. `UnknownEnvironment` and `UnknownOutputs` preserve unbounded writes alongside known ones.                                                                                                                                                                                                                                                                                                                                 |
| Outputs                       | `StepOutputRef` and `JobOutputRef` bind names to producers. `OutputBinding` forwards values from composites or reusable workflows. `ReadTarget` handles indexed step, dependency and workflow job reads. `DataFlow` traverses selected invocation paths in both directions. Step lookup and flow use the same last-write selection. Conditional overwrites preserve earlier alternatives. A named composite export takes precedence over a missing or opaque wrapper summary. `Attempt::suppliers` identifies an observed matrix supplier. Docs describe a last successful nonempty result for reusable matrix calls. |
| Availability                  | `AvailabilityAtRead` separates available, possible, absent, pending, skipped, unobserved and withheld results. `Export` records publication or suppression because of empty content, masking or failed evaluation. Runner `JobExtension.cs:803–828` handles empty and masked job outputs.                                                                                                                                                                                                                                                                                                                             |
| Sensitive and external inputs | `ValueAt` identifies event fields, secrets, tokens, bindings, inputs, expressions, commands, outputs and effects. `Evidence` records `Sensitivity`, `Trust` and source. `Provenance::connect` permits many conditional derivations per destination. `DataFlow::trace` and `downstream` follow these edges alongside modeled reads.                                                                                                                                                                                                                                                                                    |

## Permissions, secrets and deployment

`Permissions` separates read-all, write-all and explicit `Grants`. An omitted
scope in an explicit mapping has no access. `Grants::set` checks each level.
Local `runner/actionlint-workflow/src/model/permission_scopes.rs` and Probe
1391–1404 cover the vocabulary.

| Explicit levels besides none | `Scope` names                                                                                                                                                                                      |
| ---------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Read or write                | actions, artifact-metadata, attestations, checks, code-quality, contents, deployments, discussions, drives, issues, packages, pages, pull-requests, repository-projects, security-events, statuses |
| Write only                   | copilot-requests, id-token                                                                                                                                                                         |
| Read only                    | models, vulnerability-alerts                                                                                                                                                                       |

`TokenPolicy` holds the effective default with its enterprise, organization or
repository sources. `Grant` retains selected requests, caller ceilings and
conditional restrictions. A `Restriction` can cap all scopes or an individual
scope for policy, event, fork, deployment, caller or Dependabot reasons.
`AccessDecision` distinguishes a grant, conditional ceiling, unknown default or
rejected escalation. Probe 822 records a startup failure through an intermediate
caller. Grant decisions use supplied policy.
`Grant::startup(scope)` reports whether each caller permits that scope.
A conditional ceiling can make startup uncertain even if a later request
reduces access. `Grant::effective(scope)` describes access assuming startup
succeeded on the other scopes. Each `CallerGrant` applies restrictions in the
caller's own scenario. An observed token, its permissions
and permission to request an OIDC token are separate facts on `Credentials`. Its
`actions_runtime` status controls runtime endpoints. A withheld credential
carries its reason through `Suppression::Credential`. See
the [OIDC reference].

`Secret` declares an interface. `SecretBinding` represents what the caller
passed. `ScopedSecret` records a secret identity and origin, including
environment, organization, repository, Dependabot, inheritance and explicit
passing. `CredentialStatus` describes availability or withholding. `SecretPhase`
distinguishes queue and job start. `DeploymentView` connects protection
decisions and environment secrets. Probe 3767–3774 shows that a read of an
undeclared name can run with or without inheritance. A successful run alone
cannot establish that the credential existed.

[OIDC reference]: https://docs.github.com/en/actions/how-tos/secure-your-work/security-harden-deployments/oidc-in-cloud-providers

## Public fixtures and limits

| Scenario                 | Runnable evidence                                                                                                                                                                                    |
| ------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A. Actual CI             | `examples/ci.rs` and `tests/model.rs` trace the Playwright key, pnpm store, file reads, checkouts, inserts, possible overrides, shell and permissions.                                               |
| B. Correlated matrix     | `examples/matrix.rs` and `tests/scenarios.rs` keep Linux with Node and Windows with Deno under two events.                                                                                           |
| C. Synchronization       | `tests/timeline.rs` and `tests/deferred.rs` cover control target casing, barriers, overlapping files, conditional publication, skipped and failed producers and cleanup.                             |
| D. Triage                | `tests/declarations.rs` and `tests/bindings.rs` trace inserted inputs and secrets. The triage fixture also checks timeout, cancellation grace, deployment and concurrency.                           |
| E. Cross-document calls  | `tests/flow.rs` and `tests/startup.rs` cover startup failures, per-attempt resolution, nested and indexed reads through repeated invocations, hooks, withheld exports and selected matrix suppliers. |
| F. Infrastructure        | `tests/host.rs`, `tests/selection.rs` and `tests/volumes.rs` cover processes, shared mounts, services, checkout, generated files, executable lookup with custom shell arguments and shell fallback.  |
| G. Partial knowledge     | `tests/scenarios.rs`, `tests/outputs.rs` and `tests/trust.rs` cover conditional writes, unknown cells and hosts, authorization and provenance.                                                       |
| H. Editing and integrity | `tests/recovery.rs`, `tests/bindings.rs`, `tests/knowledge.rs` and `tests/properties.rs` cover damaged constructs, shared source, foreign references, indexed access and typed fields.               |

The fixtures construct observations explicitly. Running them checks
representability and query behavior. Resolving repositories, admitting
workflows, expanding matrices, interpreting expressions, discovering command
effects and collecting live runner inventories require external producers. Event
payloads, custom command syntax and properties outside the fixed catalogs stay
open through values, expression nodes or source fragments. The library stores
source text as supplied, so callers decide how to handle sensitive material in
the original documents.
