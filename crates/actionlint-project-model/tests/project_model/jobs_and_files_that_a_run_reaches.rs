use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_project_model::Action;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::ActionIdentity;
use actionlint_project_model::CallChainOutcome;
use actionlint_project_model::CallChains;
use actionlint_project_model::DocumentId;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::EvaluationPoint;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::UsesSite;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::step_sequences_of;
use actionlint_workflow_documents::model::steps_in_sequence;

use crate::file_on_github;

const RUNS: CallChainOutcome = CallChainOutcome::EveryCallInTheChainRuns;
const SKIPPED: CallChainOutcome = CallChainOutcome::CallSkippedByConstantCondition;
const UNKNOWN: CallChainOutcome = CallChainOutcome::CallDependsOnConditionDecidedAtRuntime;
const TOLERATED: CallChainOutcome = CallChainOutcome::FailureToleratedByContinueOnErrorOfStep;
const TOLERATED_BY_THE_JOB: CallChainOutcome =
    CallChainOutcome::FailureToleratedByContinueOnErrorOfJob;

const ACTION_OF_ANOTHER_REPOSITORY: &str = "octo/setup@v1";

struct ProjectWithAnActionOfAnotherRepository {
    project: Project,
    action_of_another_repository: DocumentId,
}

impl ProjectWithAnActionOfAnotherRepository {
    /// Each file with its path. A `uses` of `./` and the path, or its directory, reaches it.
    fn new(files: &[(&str, &str)]) -> Self {
        let mut builder = ProjectBuilder::new();
        let mut resolutions = Vec::new();
        for (path, text) in files {
            match path.strip_suffix("/action.yml") {
                Some(directory) => {
                    let manifest = builder
                        .add_document(
                            *path,
                            *text,
                            DocumentKind::ActionManifest,
                            DocumentRole::ActionReferencedByUses,
                        )
                        .unwrap();
                    let action = builder
                        .add_action(Action {
                            identity: ActionIdentity::DirectoryInProject {
                                path: directory.to_owned(),
                            },
                            declaration: ActionDeclaration::ManifestFile { manifest },
                        })
                        .unwrap();
                    resolutions.push((format!("./{directory}"), UsesResolution::Action(action)));
                }
                None => {
                    let workflow = builder
                        .add_document(
                            *path,
                            *text,
                            DocumentKind::Workflow,
                            DocumentRole::WorkflowInWorkflowsDirectory,
                        )
                        .unwrap();
                    resolutions.push((
                        format!("./{path}"),
                        UsesResolution::ReusableWorkflow(workflow),
                    ));
                }
            }
        }
        let action_of_another_repository = builder
            .add_remote_document(
                &file_on_github("octo/setup", "action.yml", "v1"),
                include_str!("fixtures/composite-action-with-one-script-action.yml"),
                DocumentKind::ActionManifest,
                DocumentRole::ActionReferencedByUses,
            )
            .unwrap();
        let action = builder
            .add_action(Action {
                identity: ActionIdentity::DirectoryInProject {
                    path: "setup".to_owned(),
                },
                declaration: ActionDeclaration::ManifestFile {
                    manifest: action_of_another_repository,
                },
            })
            .unwrap();
        resolutions.push((
            ACTION_OF_ANOTHER_REPOSITORY.to_owned(),
            UsesResolution::Action(action),
        ));
        let resolved: Vec<_> = builder
            .uses_sites()
            .iter()
            .filter_map(|site| {
                resolutions
                    .iter()
                    .find(|(uses, _)| *uses == site.specification.text.value)
                    .map(|(_, resolution)| (site.id, *resolution))
            })
            .collect();
        for (site, resolution) in resolved {
            builder.resolve_uses(site, resolution).unwrap();
        }
        Self {
            project: builder.build(),
            action_of_another_repository,
        }
    }

    fn outcome_of_reaching(&self, file: DocumentId, named: &[Location]) -> CallChainOutcome {
        let call_chains = CallChains::new(&self.project);
        let place = Location {
            source: self.action_of_another_repository.source(),
            span: Span::empty_at(ByteOffset::new(0)),
        };
        let finding = call_chains.finding_behind_calls(
            self.action_of_another_repository,
            place,
            EvaluationPoint::StepRun,
            named,
        );
        call_chains.outcome_of_reaching_a_project_file(file, &finding)
    }

    /// Each call of the action of another repository, with the name of its job or of its file.
    fn calls_named(
        &self,
        name: fn(&Project, &UsesSite<'_>) -> String,
    ) -> Vec<(String, UsesSite<'_>)> {
        self.project
            .uses_sites()
            .into_iter()
            .filter(|site| site.specification.text.value == ACTION_OF_ANOTHER_REPOSITORY)
            .map(|site| (name(&self.project, &site), site))
            .collect()
    }
}

fn name_of_the_calling_job(project: &Project, call: &UsesSite<'_>) -> String {
    let document = project.document(call.id.document).unwrap();
    step_sequences_of(document.model().unwrap())
        .into_iter()
        .find_map(|sequence| {
            let StepSequenceOwner::Job { job, .. } = sequence.owner else {
                return None;
            };
            steps_in_sequence(sequence.items)
                .into_iter()
                .any(|step| {
                    matches!(
                        &step.execution,
                        StepExecution::UsesAction(uses)
                            if uses.uses.as_ref().is_some_and(|uses| std::ptr::eq(uses, call.specification))
                    )
                })
                .then(|| job.id.value.clone())
        })
        .unwrap()
}

fn name_of_the_calling_file(project: &Project, call: &UsesSite<'_>) -> String {
    project
        .document(call.id.document)
        .unwrap()
        .source()
        .name()
        .to_owned()
}

/// Run [51732406241] skipped a job after a skipped need, with `success()` and without an `if`. The
/// probe is `probe-success-call-in-a-job-after-a-skipped-need.yml` of the probes
/// `2026-12-25-constant-conditions`.
///
/// [51732406241]: https://github.com/kjanat/action-ref-lab/actions/runs/51732406241
#[test]
fn a_job_runs_as_its_needs_allow_unless_its_if_asks_for_the_state_of_the_run() {
    let files = ProjectWithAnActionOfAnotherRepository::new(&[
        (
            ".github/workflows/ci.yml",
            include_str!("fixtures/jobs-that-need-other-jobs-workflow.yml"),
        ),
        (
            ".github/workflows/runs-its-job.yml",
            include_str!("fixtures/workflow-that-runs-its-job-workflow.yml"),
        ),
        (
            ".github/workflows/can-skip-its-job.yml",
            include_str!("fixtures/workflow-that-can-skip-its-job-workflow.yml"),
        ),
    ]);
    let outcomes: Vec<(String, CallChainOutcome)> = files
        .calls_named(name_of_the_calling_job)
        .into_iter()
        .map(|(job, call)| {
            let outcome = CallChains::new(&files.project).call_chain_outcome(
                &call,
                files.action_of_another_repository,
                EvaluationPoint::StepRun,
            );
            (job, outcome.unwrap())
        })
        .collect();
    let expected = [
        ("after-a-job-that-runs", RUNS),
        ("after-a-skipped-job", SKIPPED),
        ("after-a-skipped-job-with-success", SKIPPED),
        ("after-a-skipped-job-with-always", RUNS),
        ("after-a-skipped-job-with-failure", UNKNOWN),
        ("after-a-skipped-job-with-cancelled", UNKNOWN),
        ("after-a-skipped-job-with-text-around-always", RUNS),
        ("after-a-job-after-a-skipped-job", SKIPPED),
        ("after-a-job-that-runs-after-a-skipped-job", UNKNOWN),
        ("after-a-possibly-skipped-job", UNKNOWN),
        ("after-a-possibly-skipped-and-a-skipped-job", SKIPPED),
        ("after-a-job-that-the-workflow-lacks", UNKNOWN),
        ("after-a-workflow-that-runs-its-job", RUNS),
        ("after-a-workflow-that-can-skip-its-job", UNKNOWN),
        ("after-an-unknown-workflow", UNKNOWN),
    ]
    .map(|(job, outcome)| (job.to_owned(), outcome));
    similar_asserts::assert_eq!(actual: outcomes, expected: expected);
}

#[test]
fn the_job_that_repeats_a_step_through_an_alias_decides_whether_that_call_runs() {
    let files = ProjectWithAnActionOfAnotherRepository::new(&[(
        ".github/workflows/ci.yml",
        include_str!("fixtures/steps-and-lists-of-steps-behind-aliases-workflow.yml"),
    )]);
    let outcomes: Vec<(String, CallChainOutcome)> = files
        .calls_named(name_of_the_calling_job)
        .into_iter()
        .map(|(job, call)| {
            let outcome = CallChains::new(&files.project).call_chain_outcome(
                &call,
                files.action_of_another_repository,
                EvaluationPoint::StepRun,
            );
            (job, outcome.unwrap())
        })
        .collect();
    let expected = [
        ("skipped", SKIPPED),
        ("runs-the-step-of-the-skipped-job", RUNS),
        ("runs-the-step-on-a-tag", UNKNOWN),
        ("tolerates-its-steps", TOLERATED_BY_THE_JOB),
        ("runs-the-steps-of-the-tolerant-job", RUNS),
        ("skips-the-steps-of-the-tolerant-job", SKIPPED),
    ]
    .map(|(job, outcome)| (job.to_owned(), outcome));
    similar_asserts::assert_eq!(actual: outcomes, expected: expected);
}

/// The workflow calls the own action once in every run and once on a tag.
#[test]
fn only_the_calls_that_a_finding_names_decide_how_a_run_reaches_the_file_of_a_call() {
    let files = ProjectWithAnActionOfAnotherRepository::new(&[
        (
            ".github/workflows/ci.yml",
            include_str!("fixtures/callers-of-own-files-workflow.yml"),
        ),
        (
            "tools/always-called/action.yml",
            include_str!("fixtures/own-composite-action-that-calls-another-action.yml"),
        ),
    ]);
    let sites = files.project.uses_sites();
    let callers: Vec<Location> = sites
        .iter()
        .filter(|site| site.specification.text.value == "./tools/always-called")
        .map(|site| Location {
            source: site.location.document.source(),
            span: site.location.span,
        })
        .collect();
    let own_action = files.calls_named(name_of_the_calling_file)[0].1.id.document;
    let outcome = |named: &[Location]| files.outcome_of_reaching(own_action, named);
    similar_asserts::assert_eq!(
        actual: [outcome(&[]), outcome(&callers[..1]), outcome(&callers[1..]), outcome(&callers)],
        expected: [RUNS, RUNS, UNKNOWN, RUNS]
    );
}

#[test]
fn the_best_call_in_the_project_decides_how_a_run_reaches_a_file_without_an_event_of_its_own() {
    let own_action = include_str!("fixtures/own-composite-action-that-calls-another-action.yml");
    let files = ProjectWithAnActionOfAnotherRepository::new(&[
        (
            ".github/workflows/ci.yml",
            include_str!("fixtures/callers-of-own-files-workflow.yml"),
        ),
        (
            ".github/workflows/tag.yml",
            include_str!("fixtures/caller-on-a-tag-of-a-workflow-with-its-own-event-workflow.yml"),
        ),
        (
            ".github/workflows/called.yml",
            include_str!("fixtures/own-called-workflow-that-calls-an-action-workflow.yml"),
        ),
        (
            ".github/workflows/push-and-call.yml",
            include_str!("fixtures/own-workflow-with-an-event-and-a-call-trigger-workflow.yml"),
        ),
        ("tools/always-called/action.yml", own_action),
        ("tools/called-on-a-tag/action.yml", own_action),
        ("tools/called-with-tolerance/action.yml", own_action),
        ("tools/never-called/action.yml", own_action),
    ]);
    let outcomes: Vec<(String, CallChainOutcome)> = files
        .calls_named(name_of_the_calling_file)
        .into_iter()
        .map(|(file, call)| (file, files.outcome_of_reaching(call.id.document, &[])))
        .collect();
    let expected = [
        (".github/workflows/called.yml", UNKNOWN),
        (".github/workflows/push-and-call.yml", RUNS),
        ("tools/always-called/action.yml", RUNS),
        ("tools/called-on-a-tag/action.yml", UNKNOWN),
        ("tools/called-with-tolerance/action.yml", TOLERATED),
        ("tools/never-called/action.yml", RUNS),
    ]
    .map(|(file, outcome)| (file.to_owned(), outcome));
    similar_asserts::assert_eq!(actual: outcomes, expected: expected);
}
