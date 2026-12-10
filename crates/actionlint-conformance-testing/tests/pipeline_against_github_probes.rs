use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use actionlint::builtin_rules::GITHUB_PROBE_MEASUREMENTS;
use actionlint::diagnostic::Severity;
use actionlint::project_model::{ActionDeclaration, Project, UsesResolution};
use actionlint::source_text::SourceId;
use actionlint::{
    InMemoryFileSystem, InMemoryRemoteRepositoryFiles, builtin_rule_set, check_paths,
};
use actionlint_host_interfaces::{
    GitError, GitFileMode, GitIgnoreFileMatches, GitListedFile, GitRecordedMode, GitRepository,
    GitWorkingTreeListing,
};
use actionlint_rule_api::{GithubProbeOutcome, GithubRunEffect, RuleDeclaration};

struct GithubProbeRun {
    workflow_file: &'static str,
    github_run_id: u64,
    outcome: GithubProbeOutcome,
    evidence: &'static [(Severity, &'static str)],
}

impl GithubProbeRun {
    const fn new(
        workflow_file: &'static str,
        github_run_id: u64,
        outcome: GithubProbeOutcome,
    ) -> Self {
        Self {
            workflow_file,
            github_run_id,
            outcome,
            evidence: &[],
        }
    }

    const fn with_evidence(self, evidence: &'static [(Severity, &'static str)]) -> Self {
        Self { evidence, ..self }
    }
}

struct LoadedAndNotTriggered {
    workflow_file: &'static str,
    control_run: u64,
}

struct ProbeDirectory {
    name: &'static str,
    repository: &'static str,
    runs: &'static [GithubProbeRun],
    files_without_a_run: &'static [&'static str],
    loaded_and_not_triggered: &'static [LoadedAndNotTriggered],
    pushed_elsewhere: &'static [(&'static str, &'static str)],
    symbolic_links: &'static [(&'static str, &'static str)],
}

impl ProbeDirectory {
    const fn new(
        name: &'static str,
        repository: &'static str,
        runs: &'static [GithubProbeRun],
    ) -> Self {
        Self {
            name,
            repository,
            runs,
            files_without_a_run: &[],
            loaded_and_not_triggered: &[],
            pushed_elsewhere: &[],
            symbolic_links: &[],
        }
    }

    const fn with_files_without_a_run(self, files_without_a_run: &'static [&'static str]) -> Self {
        Self {
            files_without_a_run,
            ..self
        }
    }

    const fn with_loaded_and_not_triggered(
        self,
        loaded_and_not_triggered: &'static [LoadedAndNotTriggered],
    ) -> Self {
        Self {
            loaded_and_not_triggered,
            ..self
        }
    }

    const fn with_pushed_elsewhere(
        self,
        pushed_elsewhere: &'static [(&'static str, &'static str)],
    ) -> Self {
        Self {
            pushed_elsewhere,
            ..self
        }
    }

    const fn with_symbolic_links(
        self,
        symbolic_links: &'static [(&'static str, &'static str)],
    ) -> Self {
        Self {
            symbolic_links,
            ..self
        }
    }

    fn pushed_path(&self, file: &str) -> String {
        self.pushed_elsewhere
            .iter()
            .find(|(probe_file, _)| *probe_file == file)
            .map_or_else(
                || format!(".github/workflows/{file}"),
                |(_, repository_path)| (*repository_path).to_owned(),
            )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunVerdict {
    FailsAtLoadOrStartup,
    FailsWhenItsStepOrJobIsReached,
    Runs,
}

#[derive(Debug, PartialEq, Eq)]
struct ProbeVerdict {
    workflow_file: &'static str,
    github_run: String,
    run_verdict: RunVerdict,
    missing_evidence: Vec<(Severity, &'static str)>,
}

const PROBE_REPOSITORY: &str = "probe-repository";

const RUNS_WHERE_GITHUB_SKIPPED_THE_FAILING_STEP_OR_JOB: [u64; 3] =
    [48170482504, 48170482314, 48194714816];

/// GitHub said "Required runner group 'default' not found" ([run][runner-group-run]). The
/// repository of the probe has no runner group of that name.
///
/// [runner-group-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48080443594
const RUNS_THAT_FAILED_ON_A_RUNNER_GROUP_THE_PROBE_REPOSITORY_LACKS: [u64; 1] = [48080443594];

fn probe_files_below(directory: &Path, prefix: &str, files: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        let name = format!("{prefix}{}", entry.file_name().into_string().unwrap());
        if entry.file_type().unwrap().is_dir() {
            probe_files_below(&entry.path(), &format!("{name}/"), files);
        } else {
            files.push((name, std::fs::read_to_string(entry.path()).unwrap()));
        }
    }
}

fn files_of_probe_directory(name: &str) -> Vec<(String, String)> {
    let mut files = Vec::new();
    probe_files_below(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("probes/github")
            .join(name),
        "",
        &mut files,
    );
    files.sort();
    files
}

struct ProbeRepository {
    files: Vec<(String, GitFileMode)>,
}

impl GitRepository for ProbeRepository {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::Listed(
            self.files
                .iter()
                .map(|(path, mode)| GitListedFile {
                    path: path.clone(),
                    recorded_mode: GitRecordedMode::Tracked(*mode),
                })
                .collect(),
        ))
    }

    fn paths_matched_by_ignore_files(
        &self,
        _directory: &Path,
        _paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::Matched(BTreeSet::new()))
    }
}

fn documents_called_by(project: &Project) -> BTreeMap<SourceId, BTreeSet<SourceId>> {
    let mut called: BTreeMap<SourceId, BTreeSet<SourceId>> = BTreeMap::new();
    for site in project.uses_sites() {
        let callee = match project.uses_resolution(site.id) {
            Some(UsesResolution::ReusableWorkflow(document)) => Some(document),
            Some(UsesResolution::Action(action)) => {
                match project.action(action).map(|action| &action.declaration) {
                    Some(ActionDeclaration::ManifestFile { manifest }) => Some(*manifest),
                    Some(
                        ActionDeclaration::DockerfileWithoutManifest { .. }
                        | ActionDeclaration::ContainerImageInUses { .. },
                    )
                    | None => None,
                }
            }
            Some(
                UsesResolution::LocalWorkflowFileMissing | UsesResolution::DependsOnCallerCheckout,
            )
            | None => None,
        };
        if let Some(callee) = callee {
            called
                .entry(site.id.document.source())
                .or_default()
                .insert(callee.source());
        }
    }
    called
}

fn documents_each_run_reads(project: &Project) -> BTreeMap<SourceId, BTreeSet<SourceId>> {
    let called = documents_called_by(project);
    project
        .documents()
        .iter()
        .map(|document| {
            let start = document.source().id();
            let mut reached = BTreeSet::from([start]);
            let mut pending = vec![start];
            while let Some(source) = pending.pop() {
                for callee in called.get(&source).into_iter().flatten() {
                    if reached.insert(*callee) {
                        pending.push(*callee);
                    }
                }
            }
            (start, reached)
        })
        .collect()
}

fn findings_by_probe_file(
    directory: &ProbeDirectory,
) -> BTreeMap<String, BTreeSet<(Severity, String)>> {
    let files = files_of_probe_directory(directory.name);
    let mut pushed: Vec<(String, String, &str, GitFileMode)> = files
        .iter()
        .map(|(file, text)| {
            (
                file.clone(),
                directory.pushed_path(file),
                text.as_str(),
                GitFileMode::RegularFile,
            )
        })
        .collect();
    for (link, target) in directory.symbolic_links {
        let (_, text) = files.iter().find(|(file, _)| file == target).unwrap();
        pushed.push((
            (*link).to_owned(),
            directory.pushed_path(link),
            text.as_str(),
            GitFileMode::SymbolicLink,
        ));
    }
    let file_system = pushed.iter().fold(
        InMemoryFileSystem::new(),
        |file_system, (_, repository_path, text, _)| {
            file_system.with_file(&format!("{PROBE_REPOSITORY}/{repository_path}"), *text)
        },
    );
    let git = ProbeRepository {
        files: pushed
            .iter()
            .map(|(_, repository_path, _, mode)| (repository_path.clone(), *mode))
            .collect(),
    };
    let probe_file_of: BTreeMap<String, &str> = pushed
        .iter()
        .map(|(file, repository_path, _, _)| {
            (
                format!("{PROBE_REPOSITORY}/{repository_path}"),
                file.as_str(),
            )
        })
        .collect();
    let checked = check_paths(
        &file_system,
        &git,
        &InMemoryRemoteRepositoryFiles::new(),
        &[PathBuf::from(PROBE_REPOSITORY)],
    )
    .unwrap();
    let mut findings: BTreeMap<String, BTreeSet<(Severity, String)>> = BTreeMap::new();
    for checked in &checked {
        let documents_each_run_reads = documents_each_run_reads(&checked.project);
        for diagnostic in &checked.analysis.diagnostics {
            let sources: BTreeSet<SourceId> = std::iter::once(diagnostic.origin())
                .chain(diagnostic.reported_through().iter().copied())
                .map(|location| location.source)
                .collect();
            let files: BTreeSet<&str> = documents_each_run_reads
                .iter()
                .filter(|(_, reached)| !reached.is_disjoint(&sources))
                .filter_map(|(source, _)| checked.project.source(*source))
                .filter_map(|source| probe_file_of.get(source.name()).copied())
                .collect();
            for file in files {
                findings.entry(file.to_owned()).or_default().insert((
                    diagnostic.severity(),
                    format!("{}/{}", diagnostic.rule(), diagnostic.code()),
                ));
            }
        }
    }
    findings
}

fn declared_effect(declarations: &[RuleDeclaration], rule_and_code: &str) -> GithubRunEffect {
    let (rule, code) = rule_and_code.split_once('/').unwrap();
    declarations
        .iter()
        .find(|declaration| declaration.id().as_str() == rule)
        .and_then(|declaration| declaration.code_declaration(code))
        .map(|declared| declared.effect_on_github_run())
        .unwrap_or_else(|| panic!("{rule_and_code} is not declared"))
}

fn run_verdict_of_the_pipeline(
    reported: &BTreeSet<(Severity, String)>,
    declarations: &[RuleDeclaration],
) -> RunVerdict {
    let effects: Vec<GithubRunEffect> = reported
        .iter()
        .map(|(_, code)| declared_effect(declarations, code))
        .collect();
    if effects
        .iter()
        .any(|effect| matches!(effect, GithubRunEffect::RunFailsAtLoadOrStartup(_)))
    {
        RunVerdict::FailsAtLoadOrStartup
    } else if effects
        .iter()
        .any(|effect| matches!(effect, GithubRunEffect::StepOrJobFailsWhenReached(_)))
    {
        RunVerdict::FailsWhenItsStepOrJobIsReached
    } else {
        RunVerdict::Runs
    }
}

fn run_verdict_of_github(run: &GithubProbeRun) -> RunVerdict {
    if RUNS_WHERE_GITHUB_SKIPPED_THE_FAILING_STEP_OR_JOB.contains(&run.github_run_id) {
        return RunVerdict::FailsWhenItsStepOrJobIsReached;
    }
    if RUNS_THAT_FAILED_ON_A_RUNNER_GROUP_THE_PROBE_REPOSITORY_LACKS.contains(&run.github_run_id) {
        return RunVerdict::Runs;
    }
    match run.outcome {
        GithubProbeOutcome::WorkflowFileRejectedAtLoad
        | GithubProbeOutcome::RunFailedAtStartup
        | GithubProbeOutcome::RunFailedBeforeAnyJobRan => RunVerdict::FailsAtLoadOrStartup,
        GithubProbeOutcome::JobFailedBeforeItsSteps | GithubProbeOutcome::StepFailed => {
            RunVerdict::FailsWhenItsStepOrJobIsReached
        }
        GithubProbeOutcome::RunCancelledWhileItsJobWaitedForARunner
        | GithubProbeOutcome::WorkflowRan => RunVerdict::Runs,
    }
}

fn github_run_link(directory: &ProbeDirectory, run_id: u64) -> String {
    format!(
        "https://github.com/{}/actions/runs/{run_id}",
        directory.repository
    )
}

fn assert_the_pipeline_agrees_with_github(directory: &ProbeDirectory) {
    let findings = findings_by_probe_file(directory);
    let declarations = builtin_rule_set().unwrap().declarations();
    let nothing_reported = BTreeSet::new();
    let (actual, expected): (Vec<ProbeVerdict>, Vec<ProbeVerdict>) = directory
        .runs
        .iter()
        .map(|run| {
            let reported = findings.get(run.workflow_file).unwrap_or(&nothing_reported);
            let missing_evidence = run
                .evidence
                .iter()
                .filter(|(severity, code)| !reported.contains(&(*severity, (*code).to_owned())))
                .copied()
                .collect();
            (
                ProbeVerdict {
                    workflow_file: run.workflow_file,
                    github_run: github_run_link(directory, run.github_run_id),
                    run_verdict: run_verdict_of_the_pipeline(reported, &declarations),
                    missing_evidence,
                },
                ProbeVerdict {
                    workflow_file: run.workflow_file,
                    github_run: github_run_link(directory, run.github_run_id),
                    run_verdict: run_verdict_of_github(run),
                    missing_evidence: Vec::new(),
                },
            )
        })
        .chain(directory.loaded_and_not_triggered.iter().map(|loaded| {
            let reported = findings
                .get(loaded.workflow_file)
                .unwrap_or(&nothing_reported);
            let control_run = github_run_link(directory, loaded.control_run);
            (
                ProbeVerdict {
                    workflow_file: loaded.workflow_file,
                    github_run: control_run.clone(),
                    run_verdict: run_verdict_of_the_pipeline(reported, &declarations),
                    missing_evidence: Vec::new(),
                },
                ProbeVerdict {
                    workflow_file: loaded.workflow_file,
                    github_run: control_run,
                    run_verdict: RunVerdict::Runs,
                    missing_evidence: Vec::new(),
                },
            )
        }))
        .unzip();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

const INSERTED_MAPPING_IN_AN_ACTION_MANIFEST: &[(Severity, &str)] = &[(
    Severity::Error,
    "syntax-check/inserted-collection-not-expected-in-action-manifest",
)];

const CONTAINER_ACTION_ON_UBUNTU_SLIM: (Severity, &str) = (
    Severity::Error,
    "container-action-runner/container-action-on-runner-without-docker-daemon",
);

const CONTAINER_ON_UBUNTU_SLIM: (Severity, &str) = (
    Severity::Error,
    "container-runner/container-on-runner-without-docker-daemon",
);

const RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE: &[(&str, &str)] = &[(
    "probe-docker-step-action/action.yml",
    "probe-docker-step-action/action.yml",
)];
const ANCHORS_AND_EVENTS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-anchors-and-events",
    "kjanat/actionlint-rs",
    &[
        GithubProbeRun::new(
            "probe-filter-the-event-lacks.yml",
            48073734649,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-schedule-in-sequence-without-cron.yml",
            48073734843,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-activity-type-the-event-lacks.yml",
            48073734675,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-duplicate-anchor-name.yml",
            48073734549,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-unknown-event-name.yml",
            48073732124,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-undefined-alias.yml",
            48073730015,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-step-key-in-upper-case.yml",
            48073727467,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-schedule-entry-without-cron.yml",
            48073722991,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-schedule-with-null-value.yml",
            48073725270,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-recursive-alias.yml",
            48073720706,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-event-name-twice-ignoring-case.yml",
            48073717966,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-alias-to-scalar-where-mapping-is-expected.yml",
            48073715479,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
    ],
);

const EVENT_KEYS_AND_CACHE_MODE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-event-keys-and-cache-mode",
    "kjanat/actionlint-rs",
    &[
        GithubProbeRun::new(
            "probe-unknown-key-under-push.yml",
            48015369372,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-unknown-key-under-workflow-dispatch.yml",
            48015369417,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-null-workflow-dispatch-inputs.yml",
            48015369486,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-cache-mode-at-workflow-root.yml",
            48015369457,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-cache-mode-in-job.yml",
            48015369576,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-uses-with-spaces.yml",
            48015369409,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        ),
    ],
);

const GO_COMPARISON: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-go-comparison",
    "kjanat/actionlint-rs",
    &[
        GithubProbeRun::new(
            "probe-image-version-negation-only.yml",
            48078561793,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-empty-types-filter.yml",
            48078562202,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-concurrency-queue-max-with-cancel-in-progress.yml",
            48078557610,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-expression-in-background.yml",
            48078554717,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-event-name-in-upper-case-in-sequence.yml",
            48079100282,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-empty-include-next-to-a-vector.yml",
            48080443649,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-job-container-empty-string.yml",
            48080443371,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-image-version-empty-names-and-versions.yml",
            48080443627,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-expression-in-cancel.yml",
            48080443480,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-runner-group-with-empty-labels.yml",
            48080443594,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        ),
        GithubProbeRun::new(
            "probe-empty-schedule-sequence.yml",
            48080438051,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-empty-workflows-filter.yml",
            48080440478,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-empty-workflows-filter-under-push.yml",
            48082096724,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-job-uses-existing-workflow-outside-workflows-directory.yml",
            48080432404,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-snapshot-version-with-unclosed-class.yml",
            48080435116,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
    ],
)
.with_files_without_a_run(
    &["probe-called-workflow-outside-workflows-directory.yml"],
)
.with_pushed_elsewhere(
    &[(
        "probe-called-workflow-outside-workflows-directory.yml",
        "crates/actionlint-conformance-testing/probes/github/2026-12-08-go-comparison/probe-called-workflow-outside-workflows-directory.yml",
    )],
);

const INPUT_DEFAULT_ORDER: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-input-default-order",
    "kjanat/actionlint-rs",
    &[
        GithubProbeRun::new(
            "probe-input-default-reads-a-later-input.yml",
            48098935442,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-input-default-reads-itself.yml",
            48098935325,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-boolean-input-default-is-a-string-literal.yml",
            48099231572,
            GithubProbeOutcome::RunFailedAtStartup,
        ),
        GithubProbeRun::new(
            "probe-number-input-default-is-a-string-literal.yml",
            48099231498,
            GithubProbeOutcome::RunFailedAtStartup,
        ),
        GithubProbeRun::new(
            "probe-boolean-input-default-from-a-string-input.yml",
            48098935433,
            GithubProbeOutcome::RunFailedBeforeAnyJobRan,
        ),
    ],
)
.with_files_without_a_run(&[
    "probe-boolean-input-default-from-a-string-input-callee.yml",
    "probe-boolean-input-default-is-a-string-literal-callee.yml",
    "probe-input-default-reads-a-later-input-callee.yml",
    "probe-input-default-reads-itself-callee.yml",
    "probe-number-input-default-is-a-string-literal-callee.yml",
]);

const LOAD_TIME_RULES: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-load-time-rules",
    "kjanat/actionlint-rs",
    &[
        GithubProbeRun::new(
            "probe-quoted-true-default-on-boolean-dispatch-input.yml",
            48044199356,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-service-without-image.yml",
            48044195192,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-needs-unknown-job.yml",
            48044197129,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-job-id-of-100-characters.yml",
            48044193334,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-job-container-without-image.yml",
            48044191166,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-job-id-with-double-underscore-prefix.yml",
            48044188839,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-duplicate-step-id-ignoring-case.yml",
            48044186240,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
    ],
);

const LOAD_TIME_VALUES: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-load-time-values",
    "kjanat/actionlint-rs",
    &[
        GithubProbeRun::new(
            "probe-job-timeout-minutes-zero.yml",
            48074543199,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-empty-needs-sequence.yml",
            48074542911,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-container-credentials-with-username-only.yml",
            48074542895,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-wait-on-step-that-is-not-in-background.yml",
            48074543235,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-wait-with-expression.yml",
            48074542905,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-string-input-with-options.yml",
            48074542919,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-choice-input-with-empty-options.yml",
            48074543043,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-empty-branches-filter.yml",
            48074542904,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-paths-ignore-under-pull-request-review.yml",
            48074542918,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-job-timeout-minutes-negative-fraction.yml",
            48074543371,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-empty-runs-on-sequence.yml",
            48074542907,
            GithubProbeOutcome::RunCancelledWhileItsJobWaitedForARunner,
        ),
        GithubProbeRun::new(
            "probe-schedule-with-unknown-timezone.yml",
            48074538802,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-wait-all-false.yml",
            48074536101,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-job-permissions-write-string.yml",
            48074533405,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-matrix-vector-without-values.yml",
            48074527841,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-unknown-event-name-as-string.yml",
            48074525563,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-unknown-event-name-in-sequence.yml",
            48074522947,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-reusable-workflow-outside-workflows-directory.yml",
            48074520600,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-job-permissions-null.yml",
            48074518610,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-job-container-with-empty-image.yml",
            48074515582,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-matrix-with-empty-include-only.yml",
            48074511989,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
    ],
);

const REUSABLE_WORKFLOW_CALL_REQUIREMENTS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-reusable-workflow-call-requirements",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-push-only-callee.yml",
            48144513892,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-call-of-a-missing-workflow-file.yml",
            48144513722,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-call-of-a-push-only-workflow.yml",
            48144513713,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-boolean-input-given-expression-string-true.yml",
            48144514215,
            GithubProbeOutcome::RunFailedAtStartup,
        ),
        GithubProbeRun::new(
            "probe-boolean-input-given-quoted-true.yml",
            48144514075,
            GithubProbeOutcome::RunFailedAtStartup,
        ),
        GithubProbeRun::new(
            "probe-number-input-given-expression-string-five.yml",
            48144514152,
            GithubProbeOutcome::RunFailedAtStartup,
        ),
        GithubProbeRun::new(
            "probe-number-input-given-quoted-five.yml",
            48144514241,
            GithubProbeOutcome::RunFailedAtStartup,
        ),
        GithubProbeRun::new(
            "probe-boolean-input-given-expression-one.yml",
            48144514272,
            GithubProbeOutcome::RunFailedBeforeAnyJobRan,
        ),
        GithubProbeRun::new(
            "probe-number-input-given-a-formatted-word.yml",
            48144514285,
            GithubProbeOutcome::RunFailedBeforeAnyJobRan,
        ),
        GithubProbeRun::new(
            "probe-number-input-given-expression-true.yml",
            48144514122,
            GithubProbeOutcome::RunFailedBeforeAnyJobRan,
        ),
        GithubProbeRun::new(
            "probe-number-input-given-five-point-five.yml",
            48144514489,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-string-input-given-expression-five.yml",
            48144514188,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-string-input-given-expression-true.yml",
            48144514176,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-chain-of-ten-workflows.yml",
            48144514985,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-chain-of-eleven-workflows.yml",
            48144514975,
            GithubProbeOutcome::WorkflowRan,
        ),
    ],
)
.with_files_without_a_run(&[
    "probe-boolean-input-callee.yml",
    "probe-chain-of-eleven-level-02-callee.yml",
    "probe-chain-of-eleven-level-03-callee.yml",
    "probe-chain-of-eleven-level-04-callee.yml",
    "probe-chain-of-eleven-level-05-callee.yml",
    "probe-chain-of-eleven-level-06-callee.yml",
    "probe-chain-of-eleven-level-07-callee.yml",
    "probe-chain-of-eleven-level-08-callee.yml",
    "probe-chain-of-eleven-level-09-callee.yml",
    "probe-chain-of-eleven-level-10-callee.yml",
    "probe-chain-of-eleven-level-11-callee.yml",
    "probe-chain-of-ten-level-02-callee.yml",
    "probe-chain-of-ten-level-03-callee.yml",
    "probe-chain-of-ten-level-04-callee.yml",
    "probe-chain-of-ten-level-05-callee.yml",
    "probe-chain-of-ten-level-06-callee.yml",
    "probe-chain-of-ten-level-07-callee.yml",
    "probe-chain-of-ten-level-08-callee.yml",
    "probe-chain-of-ten-level-09-callee.yml",
    "probe-chain-of-ten-level-10-callee.yml",
    "probe-number-input-callee.yml",
    "probe-string-input-callee.yml",
]);

const REUSABLE_WORKFLOW_CALLS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-reusable-workflow-calls",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-call-cycle.yml",
            48126720990,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-number-input-given-a-word.yml",
            48126721576,
            GithubProbeOutcome::RunFailedAtStartup,
        ),
        GithubProbeRun::new(
            "probe-boolean-input-given-a-quoted-word.yml",
            48126721506,
            GithubProbeOutcome::RunFailedAtStartup,
        ),
        GithubProbeRun::new(
            "probe-null-value-for-number-input.yml",
            48126721104,
            GithubProbeOutcome::RunFailedAtStartup,
        ),
        GithubProbeRun::new(
            "probe-null-value-for-boolean-input.yml",
            48126721605,
            GithubProbeOutcome::RunFailedAtStartup,
        ),
        GithubProbeRun::new(
            "probe-permissions-through-intermediate.yml",
            48126721520,
            GithubProbeOutcome::RunFailedAtStartup,
        ),
        GithubProbeRun::new(
            "probe-null-value-for-string-input.yml",
            48126721106,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-null-literal-for-string-input.yml",
            48126721239,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-tilde-for-string-input.yml",
            48126721445,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-boolean-input-given-yes.yml",
            48126721185,
            GithubProbeOutcome::RunFailedAtStartup,
        ),
    ],
)
.with_files_without_a_run(&[
    "probe-boolean-input-given-yes-callee.yml",
    "probe-call-cycle-callee.yml",
    "probe-null-value-for-string-input-callee.yml",
    "probe-number-input-given-a-word-callee.yml",
    "probe-permissions-through-intermediate-middle-callee.yml",
    "probe-permissions-through-intermediate-writer-callee.yml",
]);

const REUSABLE_WORKFLOW_CHAIN_DEPTH: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-reusable-workflow-chain-depth",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-chain-of-twelve-workflows.yml",
            48144891352,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-chain-of-twenty-workflows.yml",
            48144891077,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-chain-of-fifty-workflows.yml",
            48144891064,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
    ],
)
.with_files_without_a_run(&[
    "probe-chain-of-fifty-level-02-callee.yml",
    "probe-chain-of-fifty-level-03-callee.yml",
    "probe-chain-of-fifty-level-04-callee.yml",
    "probe-chain-of-fifty-level-05-callee.yml",
    "probe-chain-of-fifty-level-06-callee.yml",
    "probe-chain-of-fifty-level-07-callee.yml",
    "probe-chain-of-fifty-level-08-callee.yml",
    "probe-chain-of-fifty-level-09-callee.yml",
    "probe-chain-of-fifty-level-10-callee.yml",
    "probe-chain-of-fifty-level-11-callee.yml",
    "probe-chain-of-fifty-level-12-callee.yml",
    "probe-chain-of-fifty-level-13-callee.yml",
    "probe-chain-of-fifty-level-14-callee.yml",
    "probe-chain-of-fifty-level-15-callee.yml",
    "probe-chain-of-fifty-level-16-callee.yml",
    "probe-chain-of-fifty-level-17-callee.yml",
    "probe-chain-of-fifty-level-18-callee.yml",
    "probe-chain-of-fifty-level-19-callee.yml",
    "probe-chain-of-fifty-level-20-callee.yml",
    "probe-chain-of-fifty-level-21-callee.yml",
    "probe-chain-of-fifty-level-22-callee.yml",
    "probe-chain-of-fifty-level-23-callee.yml",
    "probe-chain-of-fifty-level-24-callee.yml",
    "probe-chain-of-fifty-level-25-callee.yml",
    "probe-chain-of-fifty-level-26-callee.yml",
    "probe-chain-of-fifty-level-27-callee.yml",
    "probe-chain-of-fifty-level-28-callee.yml",
    "probe-chain-of-fifty-level-29-callee.yml",
    "probe-chain-of-fifty-level-30-callee.yml",
    "probe-chain-of-fifty-level-31-callee.yml",
    "probe-chain-of-fifty-level-32-callee.yml",
    "probe-chain-of-fifty-level-33-callee.yml",
    "probe-chain-of-fifty-level-34-callee.yml",
    "probe-chain-of-fifty-level-35-callee.yml",
    "probe-chain-of-fifty-level-36-callee.yml",
    "probe-chain-of-fifty-level-37-callee.yml",
    "probe-chain-of-fifty-level-38-callee.yml",
    "probe-chain-of-fifty-level-39-callee.yml",
    "probe-chain-of-fifty-level-40-callee.yml",
    "probe-chain-of-fifty-level-41-callee.yml",
    "probe-chain-of-fifty-level-42-callee.yml",
    "probe-chain-of-fifty-level-43-callee.yml",
    "probe-chain-of-fifty-level-44-callee.yml",
    "probe-chain-of-fifty-level-45-callee.yml",
    "probe-chain-of-fifty-level-46-callee.yml",
    "probe-chain-of-fifty-level-47-callee.yml",
    "probe-chain-of-fifty-level-48-callee.yml",
    "probe-chain-of-fifty-level-49-callee.yml",
    "probe-chain-of-fifty-level-50-callee.yml",
    "probe-chain-of-twelve-level-02-callee.yml",
    "probe-chain-of-twelve-level-03-callee.yml",
    "probe-chain-of-twelve-level-04-callee.yml",
    "probe-chain-of-twelve-level-05-callee.yml",
    "probe-chain-of-twelve-level-06-callee.yml",
    "probe-chain-of-twelve-level-07-callee.yml",
    "probe-chain-of-twelve-level-08-callee.yml",
    "probe-chain-of-twelve-level-09-callee.yml",
    "probe-chain-of-twelve-level-10-callee.yml",
    "probe-chain-of-twelve-level-11-callee.yml",
    "probe-chain-of-twelve-level-12-callee.yml",
    "probe-chain-of-twenty-level-02-callee.yml",
    "probe-chain-of-twenty-level-03-callee.yml",
    "probe-chain-of-twenty-level-04-callee.yml",
    "probe-chain-of-twenty-level-05-callee.yml",
    "probe-chain-of-twenty-level-06-callee.yml",
    "probe-chain-of-twenty-level-07-callee.yml",
    "probe-chain-of-twenty-level-08-callee.yml",
    "probe-chain-of-twenty-level-09-callee.yml",
    "probe-chain-of-twenty-level-10-callee.yml",
    "probe-chain-of-twenty-level-11-callee.yml",
    "probe-chain-of-twenty-level-12-callee.yml",
    "probe-chain-of-twenty-level-13-callee.yml",
    "probe-chain-of-twenty-level-14-callee.yml",
    "probe-chain-of-twenty-level-15-callee.yml",
    "probe-chain-of-twenty-level-16-callee.yml",
    "probe-chain-of-twenty-level-17-callee.yml",
    "probe-chain-of-twenty-level-18-callee.yml",
    "probe-chain-of-twenty-level-19-callee.yml",
    "probe-chain-of-twenty-level-20-callee.yml",
]);

const REUSABLE_WORKFLOW_CONTEXT_STRING_FOR_NUMBER_INPUT: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-reusable-workflow-context-string-for-number-input",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-number-input-given-github-run-number.yml",
            48147929962,
            GithubProbeOutcome::RunFailedBeforeAnyJobRan,
        ),
        GithubProbeRun::new(
            "probe-number-input-given-from-json-of-github-run-number.yml",
            48147929923,
            GithubProbeOutcome::WorkflowRan,
        ),
    ],
)
.with_files_without_a_run(&["probe-context-string-number-input-callee.yml"]);

const REUSABLE_WORKFLOW_NESTED_DIRECTORY: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-reusable-workflow-nested-directory",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-control-inside-workflows-directory.yml",
            48116202845,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-dot-nested-directory.yml",
            48116197570,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-dollar-nested-directory.yml",
            48116199801,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
    ],
)
.with_files_without_a_run(&["nested/probe-nested-callee.yml", "probe-inner.yml"]);

const REUSABLE_WORKFLOW_REFERENCE_PREFIX: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-reusable-workflow-reference-prefix",
    "kjanat/actionlint-rs",
    &[
        GithubProbeRun::new(
            "probe-dollar-inside.yml",
            48115337569,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-dot-outside.yml",
            48115334632,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-dollar-outside.yml",
            48115331376,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-job-uses-dollar-slash-workflow-outside-workflows-directory.yml",
            48115394330,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
    ],
)
.with_files_without_a_run(&["probe-control-callee.yml"]);

const RUN_EFFECT_EVIDENCE_ACTION: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effect-evidence",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-empty-action-manifest.yml",
            48170481751,
            GithubProbeOutcome::StepFailed,
        ),
        GithubProbeRun::new(
            "probe-execution-file-missing.yml",
            48170481885,
            GithubProbeOutcome::StepFailed,
        ),
        GithubProbeRun::new(
            "probe-script-without-executable-bit.yml",
            48170482060,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(
            Severity::Error,
            "executable-bit/script-without-executable-bit",
        )]),
    ],
)
.with_files_without_a_run(&[
    "probe-docker-step-action/action.yml",
    "probe-empty-action-manifest-action/action.yml",
    "probe-execution-file-missing-action/action.yml",
    "probe-input-not-declared-by-workflow-callee.yml",
    "probe-invalid-container-image-action/action.yml",
    "probe-required-input-not-supplied-callee.yml",
    "probe-required-secret-not-supplied-callee.yml",
    "probe-reusable-workflow-not-a-yaml-file-callee.txt",
    "probe-script-without-executable-bit.sh",
    "probe-secret-not-declared-by-workflow-callee.yml",
    "probe-wrong-input-type-callee.yml",
])
.with_pushed_elsewhere(RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE);

const RUN_EFFECT_EVIDENCE_CALL: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effect-evidence",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-input-not-declared-by-workflow.yml",
            48170482531,
            GithubProbeOutcome::RunFailedAtStartup,
        )
        .with_evidence(&[(
            Severity::Error,
            "workflow-call/input-not-declared-by-workflow",
        )]),
        GithubProbeRun::new(
            "probe-required-input-not-supplied.yml",
            48170482094,
            GithubProbeOutcome::RunFailedAtStartup,
        )
        .with_evidence(&[(Severity::Error, "workflow-call/required-input-not-supplied")]),
        GithubProbeRun::new(
            "probe-required-secret-not-supplied.yml",
            48170482082,
            GithubProbeOutcome::RunFailedAtStartup,
        )
        .with_evidence(&[(
            Severity::Error,
            "workflow-call/required-secret-not-supplied",
        )]),
        GithubProbeRun::new(
            "probe-reusable-workflow-not-a-yaml-file.yml",
            48170455595,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(
            Severity::Error,
            "reusable-workflow-path/reusable-workflow-not-a-yaml-file",
        )]),
        GithubProbeRun::new(
            "probe-secret-not-declared-by-workflow.yml",
            48170481765,
            GithubProbeOutcome::RunFailedAtStartup,
        )
        .with_evidence(&[(
            Severity::Error,
            "workflow-call/secret-not-declared-by-workflow",
        )]),
        GithubProbeRun::new(
            "probe-wrong-input-type-call-in-skipped-job.yml",
            48170481755,
            GithubProbeOutcome::RunFailedAtStartup,
        )
        .with_evidence(&[(
            Severity::Error,
            "workflow-call/input-value-does-not-match-input-type",
        )]),
        GithubProbeRun::new(
            "probe-wrong-input-type-call.yml",
            48170481886,
            GithubProbeOutcome::RunFailedAtStartup,
        )
        .with_evidence(&[(
            Severity::Error,
            "workflow-call/input-value-does-not-match-input-type",
        )]),
    ],
)
.with_pushed_elsewhere(RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE);

const RUN_EFFECT_EVIDENCE_CONTAINER: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effect-evidence",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-docker-action-call-in-skipped-job.yml",
            48170482504,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )]),
        GithubProbeRun::new(
            "probe-docker-action-call-in-skipped-step.yml",
            48170482314,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )]),
        GithubProbeRun::new(
            "probe-docker-action-call-on-ubuntu-slim.yml",
            48170481891,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-docker-daemon",
        )]),
        GithubProbeRun::new(
            "probe-docker-action-call-on-windows.yml",
            48170482662,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )]),
        GithubProbeRun::new(
            "probe-docker-action-call-with-job-continue-on-error.yml",
            48170481459,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )]),
        GithubProbeRun::new(
            "probe-docker-action-call-with-step-continue-on-error.yml",
            48170485757,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )]),
        GithubProbeRun::new(
            "probe-docker-step-on-macos.yml",
            48170481700,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )]),
        GithubProbeRun::new(
            "probe-docker-step-on-windows.yml",
            48170482143,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )]),
        GithubProbeRun::new(
            "probe-invalid-container-image.yml",
            48170481954,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-job-container-on-macos.yml",
            48170481907,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        )
        .with_evidence(&[(
            Severity::Error,
            "container-runner/container-on-runner-without-linux",
        )]),
        GithubProbeRun::new(
            "probe-job-container-on-windows.yml",
            48170482065,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        )
        .with_evidence(&[(
            Severity::Error,
            "container-runner/container-on-runner-without-linux",
        )]),
        GithubProbeRun::new(
            "probe-service-container-on-windows.yml",
            48170482072,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        )
        .with_evidence(&[(
            Severity::Error,
            "container-runner/container-on-runner-without-linux",
        )]),
    ],
)
.with_pushed_elsewhere(RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE);

const RUN_EFFECT_EVIDENCE_CRON: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effect-evidence",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-cron-empty-list-item.yml",
            48170481771,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-cron-minute-out-of-range.yml",
            48170432262,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "cron-schedule/invalid-cron-expression")]),
        GithubProbeRun::new(
            "probe-cron-range-starts-after-end.yml",
            48170458367,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "cron-schedule/invalid-cron-expression")]),
        GithubProbeRun::new(
            "probe-cron-step-size-zero.yml",
            48170413174,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "cron-schedule/invalid-cron-expression")]),
        GithubProbeRun::new(
            "probe-cron-unknown-month-name.yml",
            48170435222,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "cron-schedule/invalid-cron-expression")]),
        GithubProbeRun::new(
            "probe-cron-with-four-fields.yml",
            48170461049,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "cron-schedule/invalid-cron-expression")]),
        GithubProbeRun::new(
            "probe-cron-with-six-fields.yml",
            48170426153,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "cron-schedule/invalid-cron-expression")]),
    ],
)
.with_pushed_elsewhere(RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE);

const RUN_EFFECT_EVIDENCE_EXPRESSION: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effect-evidence",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-format-placeholder-without-closing-brace.yml",
            48170482015,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(Severity::Error, "expression-call/format-placeholder")]),
        GithubProbeRun::new(
            "probe-invalid-json-argument.yml",
            48170482751,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(Severity::Error, "expression-call/invalid-json")]),
        GithubProbeRun::new(
            "probe-unavailable-context.yml",
            48170446520,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "context-availability/unavailable-context")]),
        GithubProbeRun::new(
            "probe-unavailable-function.yml",
            48170422742,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "context-availability/unavailable-function")]),
        GithubProbeRun::new(
            "probe-unknown-variable.yml",
            48170468823,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "expression-reference/unknown-variable")]),
    ],
)
.with_pushed_elsewhere(RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE);

const RUN_EFFECT_EVIDENCE_GLOB: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effect-evidence",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-filter-pattern-at-brace-in-tag.yml",
            48170482133,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-component-ending-with-lock-in-tag.yml",
            48170482261,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-component-starting-with-dot-in-tag.yml",
            48170481814,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-consecutive-dots-in-tag.yml",
            48170482340,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-consecutive-slashes-in-path.yml",
            48170482074,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-consecutive-slashes-in-tag.yml",
            48170481549,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-control-character-in-tag.yml",
            48170482031,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-dot-segment-in-path.yml",
            48170481725,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-empty-character-class.yml",
            48170403479,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "glob/invalid-filter-pattern")]),
        GithubProbeRun::new(
            "probe-filter-pattern-escaped-backslash-in-tag.yml",
            48170481910,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-leading-slash-in-path.yml",
            48170481791,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-leading-slash-in-tag.yml",
            48170482410,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-leading-space-in-path.yml",
            48170482057,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-filter-pattern-line-break.yml",
            48170481746,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-nothing-after-negation.yml",
            48170481781,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-only-plus.yml",
            48170482091,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-plus-after-wildcard.yml",
            48170415284,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "glob/invalid-filter-pattern")]),
        GithubProbeRun::new(
            "probe-filter-pattern-question-mark-after-wildcard.yml",
            48170463521,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "glob/invalid-filter-pattern")]),
        GithubProbeRun::new(
            "probe-filter-pattern-range-of-letter-and-digit.yml",
            48170471011,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "glob/invalid-filter-pattern")]),
        GithubProbeRun::new(
            "probe-filter-pattern-range-without-end.yml",
            48170449408,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "glob/invalid-filter-pattern")]),
        GithubProbeRun::new(
            "probe-filter-pattern-reversed-range.yml",
            48170473061,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "glob/invalid-filter-pattern")]),
        GithubProbeRun::new(
            "probe-filter-pattern-single-character-class.yml",
            48170482151,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-filter-pattern-tilde-in-tag.yml",
            48170482039,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-trailing-dot-in-tag.yml",
            48170481815,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-trailing-slash-in-path.yml",
            48170482404,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-trailing-slash-in-tag.yml",
            48170482302,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-underscore-in-character-class.yml",
            48170417284,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "glob/invalid-filter-pattern")]),
        GithubProbeRun::new(
            "probe-filter-pattern-unescaped-backslash-in-tag.yml",
            48170482537,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        GithubProbeRun::new(
            "probe-filter-pattern-unterminated-character-class.yml",
            48170395248,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "glob/invalid-filter-pattern")]),
    ],
)
.with_pushed_elsewhere(RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE);

const RUN_EFFECT_EVIDENCE_PARALLEL: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effect-evidence",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-background-inside-parallel-group.yml",
            48170481975,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Information,
            "parallel-steps/background-inside-parallel-group",
        )]),
        GithubProbeRun::new(
            "probe-cancel-inside-parallel-group.yml",
            48170429597,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(
            Severity::Error,
            "parallel-steps/wait-or-cancel-inside-parallel-group",
        )]),
        GithubProbeRun::new(
            "probe-nested-parallel-group.yml",
            48170419720,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "parallel-steps/nested-parallel-group")]),
        GithubProbeRun::new(
            "probe-wait-inside-parallel-group.yml",
            48170398020,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(
            Severity::Error,
            "parallel-steps/wait-or-cancel-inside-parallel-group",
        )]),
        GithubProbeRun::new(
            "probe-wait-on-itself.yml",
            48170408150,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "parallel-steps/step-references-itself")]),
        GithubProbeRun::new(
            "probe-wait-on-reserved-step-id.yml",
            48170441885,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(
            Severity::Error,
            "parallel-steps/reference-to-reserved-step-id",
        )]),
        GithubProbeRun::new(
            "probe-wait-on-unknown-step.yml",
            48170400918,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "parallel-steps/reference-to-unknown-step")]),
    ],
)
.with_pushed_elsewhere(RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE);

const RUN_EFFECT_EVIDENCE_PERMISSION: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effect-evidence",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-models-permission-write.yml",
            48170477815,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "permissions/invalid-permission-level")]),
        GithubProbeRun::new(
            "probe-permission-level-admin.yml",
            48170452539,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "permissions/invalid-permission-level")]),
        GithubProbeRun::new(
            "probe-unknown-permission-scope.yml",
            48170443958,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "permissions/unknown-permission-scope")]),
    ],
)
.with_pushed_elsewhere(RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE);

const RUN_EFFECT_EVIDENCE_SHAPE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effect-evidence",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-job-with-empty-steps.yml",
            48170466501,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "empty-job/job-without-steps")]),
        GithubProbeRun::new(
            "probe-job-without-steps-key.yml",
            48170475412,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "empty-job/job-without-steps")]),
        GithubProbeRun::new(
            "probe-runner-group-with-unknown-prefix.yml",
            48170437825,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "runner-label/invalid-runner-group-name")]),
        GithubProbeRun::new(
            "probe-runner-group-without-name.yml",
            48170439944,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "runner-label/invalid-runner-group-name")]),
        GithubProbeRun::new(
            "probe-step-with-run-and-uses.yml",
            48170406023,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "syntax-check/ambiguous-step-kind")]),
        GithubProbeRun::new(
            "probe-step-without-run-or-uses.yml",
            48170410915,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "syntax-check/missing-one-of-keys")]),
    ],
)
.with_pushed_elsewhere(RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE);

const WORKFLOW_CALL_QUOTED_DEFAULT: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-workflow-call-quoted-default",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-boolean-input-default-is-a-quoted-true.yml",
            48149228053,
            GithubProbeOutcome::RunFailedAtStartup,
        ),
        GithubProbeRun::new(
            "probe-number-input-default-is-a-quoted-five.yml",
            48149228044,
            GithubProbeOutcome::RunFailedAtStartup,
        ),
    ],
)
.with_files_without_a_run(&[
    "probe-boolean-input-default-is-a-quoted-true-callee.yml",
    "probe-number-input-default-is-a-quoted-five-callee.yml",
]);

const YAML_EXPRESSION_SYNTAX: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-yaml-expression-syntax",
    "kjanat/actionlint-rs",
    &[
        GithubProbeRun::new(
            "probe-flow-sequence-unquoted-expression.yml",
            47998208936,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-flow-sequence-quoted-expression.yml",
            47998212886,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-plain-scalar-colon-space-in-expression-string.yml",
            47998210709,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-repeated-insert-key.yml",
            47998212725,
            GithubProbeOutcome::WorkflowRan,
        ),
    ],
);

const YAML_SECOND_DOCUMENT: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-yaml-second-document",
    "kjanat/actionlint-rs",
    &[GithubProbeRun::new(
        "probe-second-document-after-workflow.yml",
        48116403953,
        GithubProbeOutcome::WorkflowRan,
    )],
);

const YAML_SERVICE_PARSER: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-yaml-service-parser",
    "kjanat/actionlint-rs",
    &[
        GithubProbeRun::new(
            "probe-hash-directly-after-flow-sequence.yml",
            48019676923,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-colon-space-in-flow-plain-scalar.yml",
            48019676829,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-bare-exclamation-tag.yml",
            48019676893,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-flow-implicit-key-spanning-lines.yml",
            48019672422,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-question-mark-in-flow-plain-scalar.yml",
            48019674535,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-block-scalar-indentation-zero.yml",
            48019670677,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-yaml-version-1-2-directive.yml",
            48019668652,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-unknown-key-at-workflow-root.yml",
            48019666809,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-leading-document-end-marker.yml",
            48019664823,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-escaped-slash-in-double-quotes.yml",
            48019662883,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-anchor-name-with-dot.yml",
            48019660485,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-colon-at-flow-plain-scalar-start.yml",
            48019658362,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-unknown-directive.yml",
            48019653240,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-value-indicator-without-key.yml",
            48019656116,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-tab-before-comment-line.yml",
            48019651497,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-tab-after-sequence-dash.yml",
            48019649927,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
    ],
);

const ACTION_MANIFEST_NESTING_DEPTH: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-action-manifest-nesting-depth",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-action-manifest-nested-6-levels.yml",
            48323976074,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(INSERTED_MAPPING_IN_AN_ACTION_MANIFEST),
        GithubProbeRun::new(
            "probe-action-manifest-nested-99-levels.yml",
            48323975987,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(INSERTED_MAPPING_IN_AN_ACTION_MANIFEST),
        GithubProbeRun::new(
            "probe-action-manifest-nested-100-levels.yml",
            48323975955,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(INSERTED_MAPPING_IN_AN_ACTION_MANIFEST),
        GithubProbeRun::new(
            "probe-action-manifest-nested-101-levels.yml",
            48323976711,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[
            (
                Severity::Error,
                "syntax-check/inserted-collection-not-expected-in-action-manifest",
            ),
            (
                Severity::Error,
                "syntax-check/template-limit-exceeded-in-action-manifest",
            ),
        ]),
    ],
)
.with_files_without_a_run(&[
    "probe-action-manifest-nested-100-levels-action/action.yml",
    "probe-action-manifest-nested-101-levels-action/action.yml",
    "probe-action-manifest-nested-6-levels-action/action.yml",
    "probe-action-manifest-nested-99-levels-action/action.yml",
]);

const ACTION_MANIFEST_NESTING_DEPTH_UNDER_AN_UNKNOWN_KEY: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-action-manifest-nesting-depth-under-an-unknown-key",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-unknown-key-nested-6-levels.yml",
            48324322895,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(Severity::Warning, "syntax-check/ignored-unknown-key")]),
        GithubProbeRun::new(
            "probe-unknown-key-nested-99-levels.yml",
            48324322780,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(Severity::Warning, "syntax-check/ignored-unknown-key")]),
        GithubProbeRun::new(
            "probe-unknown-key-nested-100-levels.yml",
            48324322961,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(Severity::Warning, "syntax-check/ignored-unknown-key")]),
        GithubProbeRun::new(
            "probe-unknown-key-nested-101-levels.yml",
            48324323085,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[
            (
                Severity::Error,
                "syntax-check/template-limit-exceeded-in-action-manifest",
            ),
            (Severity::Warning, "syntax-check/ignored-unknown-key"),
        ]),
    ],
)
.with_files_without_a_run(&[
    "probe-unknown-key-nested-100-levels-action/action.yml",
    "probe-unknown-key-nested-101-levels-action/action.yml",
    "probe-unknown-key-nested-6-levels-action/action.yml",
    "probe-unknown-key-nested-99-levels-action/action.yml",
]);

const ANNOTATION_COLUMNS_ON_SEVERAL_LINES: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-annotation-columns-on-several-lines",
    "kjanat/action-ref-lab",
    &[GithubProbeRun::new(
        "probe-annotation-columns-on-several-lines.yml",
        48191367214,
        GithubProbeOutcome::WorkflowRan,
    )],
);

const ANNOTATION_COUNT_LIMITS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-annotation-count-limits",
    "kjanat/action-ref-lab",
    &[GithubProbeRun::new(
        "probe-annotation-count-limits.yml",
        48278826144,
        GithubProbeOutcome::WorkflowRan,
    )],
);

const ANNOTATION_FROM_THE_GITHUB_FORMAT: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-annotation-from-the-github-format",
    "kjanat/action-ref-lab",
    &[GithubProbeRun::new(
        "probe-annotation-from-the-github-format.yml",
        48194714816,
        GithubProbeOutcome::WorkflowRan,
    )],
)
.with_files_without_a_run(&["probe-annotation-from-the-github-format.txt"]);

const ANNOTATION_WORDING: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-annotation-wording",
    "kjanat/action-ref-lab",
    &[GithubProbeRun::new(
        "probe-annotation-wording.yml",
        48191886103,
        GithubProbeOutcome::WorkflowRan,
    )],
)
.with_files_without_a_run(&["probe-annotation-wording.txt"]);

const ANNOTATION_WORDING_IN_ONE_PARAGRAPH: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-annotation-wording-in-one-paragraph",
    "kjanat/action-ref-lab",
    &[GithubProbeRun::new(
        "probe-annotation-wording-in-one-paragraph.yml",
        48192964751,
        GithubProbeOutcome::WorkflowRan,
    )],
)
.with_files_without_a_run(&["probe-annotation-wording-in-one-paragraph.txt"]);

const CACHE_MODE_OPERATIONS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-cache-mode-operations",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-cache-save-without-cache-mode.yml",
            48326279506,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-cache-save-under-read-cache-mode.yml",
            48326279161,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "cache-operation/cache-operation-blocked-by-cache-mode",
        )]),
        GithubProbeRun::new(
            "probe-cache-restore-under-write-only-cache-mode.yml",
            48326279487,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "cache-operation/cache-operation-blocked-by-cache-mode",
        )]),
        GithubProbeRun::new(
            "probe-cache-under-none-cache-mode.yml",
            48326279226,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(
            Severity::Warning,
            "cache-operation/cache-operation-blocked-by-cache-mode",
        )]),
        GithubProbeRun::new(
            "probe-caller-read-cache-mode-calls-a-saving-workflow.yml",
            48326279522,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-caller-read-cache-mode-calls-a-write-cache-mode-job.yml",
            48326279366,
            GithubProbeOutcome::RunFailedAtStartup,
        )
        .with_evidence(&[(
            Severity::Error,
            "workflow-call/called-workflow-requests-more-cache-access",
        )]),
        GithubProbeRun::new(
            "probe-caller-read-cache-mode-calls-a-job-calling-a-write-cache-mode-job.yml",
            48326279348,
            GithubProbeOutcome::RunFailedAtStartup,
        ),
    ],
)
.with_files_without_a_run(&[
    "reusable-cache-save-without-cache-mode.yml",
    "reusable-calling-a-write-cache-mode-job.yml",
    "reusable-write-cache-mode-job.yml",
]);

const CONCURRENCY_QUEUE_MAX_WITH_CANCEL_IN_PROGRESS_FROM_AN_EXPRESSION: ProbeDirectory =
    ProbeDirectory::new(
        "2026-12-09-concurrency-queue-max-with-cancel-in-progress-from-an-expression",
        "kjanat/action-ref-lab",
        &[
            GithubProbeRun::new(
                "probe-cancel-in-progress-true-from-an-expression-with-queue-max.yml",
                48323965210,
                GithubProbeOutcome::RunFailedAtStartup,
            )
            .with_evidence(&[(
                Severity::Error,
                "concurrency-group/queue-maximum-with-cancel-in-progress-in-expression",
            )]),
            GithubProbeRun::new(
                "probe-control-cancel-in-progress-false-from-an-expression-with-queue-max.yml",
                48323965177,
                GithubProbeOutcome::WorkflowRan,
            ),
            GithubProbeRun::new(
                "probe-whole-concurrency-expression-with-queue-max-and-cancel-in-progress-true.yml",
                48323965175,
                GithubProbeOutcome::RunFailedAtStartup,
            )
            .with_evidence(&[(
                Severity::Error,
                "concurrency-group/queue-maximum-with-cancel-in-progress-in-expression",
            )]),
        ],
    );

const DOCKER_IMAGE_REFERENCE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-docker-image-reference",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-control.yml",
            48326236496,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-empty-tag.yml",
            48326236515,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        )
        .with_evidence(&[(Severity::Error, "uses-reference/empty-docker-image-tag")]),
        GithubProbeRun::new(
            "probe-percent-in-image-name.yml",
            48326236505,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        )
        .with_evidence(&[(
            Severity::Error,
            "uses-reference/character-not-allowed-in-docker-image",
        )]),
    ],
);

const EMPTY_INSERTED_KEY_OUTSIDE_THE_WORKFLOW_ENV: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-empty-inserted-key-outside-the-workflow-env",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-control.yml",
            48326232650,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-empty-inserted-key-in-job-env.yml",
            48326233042,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        )
        .with_evidence(&[(
            Severity::Error,
            "inserted-mapping/empty-key-in-inserted-mapping",
        )]),
        GithubProbeRun::new(
            "probe-empty-inserted-key-in-step-env.yml",
            48326233111,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(
            Severity::Error,
            "inserted-mapping/empty-key-in-inserted-mapping",
        )]),
    ],
);

const EXPRESSION_IN_STRUCTURAL_POSITION: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-expression-in-structural-position",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-expression-as-defaults.yml",
            48312775335,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-expression-as-event-configuration.yml",
            48312757284,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-expression-as-job-outputs.yml",
            48312760541,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-expression-as-job.yml",
            48312763471,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-expression-as-schedule-entry.yml",
            48312765860,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-expression-as-step.yml",
            48312768009,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-expression-as-workflow-dispatch-input.yml",
            48312770602,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-string-as-event-configuration.yml",
            48312773149,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
    ],
);

const GO_SYNTAX_FINDINGS_WITHOUT_A_RUST_COUNTERPART: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-go-syntax-findings-without-a-rust-counterpart",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-control.yml",
            48311707743,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-empty-run-name.yml",
            48311706949,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-empty-strategy.yml",
            48311699471,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-flow-mapping-key-with-colon-and-no-value.yml",
            48311699240,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-needs-repeating-a-job-in-other-case.yml",
            48311699174,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-timeout-minutes-infinity.yml",
            48311699330,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-insert-with-empty-key.yml",
            48311699329,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        ),
        GithubProbeRun::new(
            "probe-max-parallel-above-32-bits.yml",
            48311689649,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-max-parallel-hexadecimal-above-32-bits.yml",
            48311692154,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-max-parallel-infinity.yml",
            48311694364,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-insert-repeating-a-literal-key.yml",
            48311696500,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
    ],
);

const INSERT_EXPRESSION_UNDER_CALL_WITH: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-insert-expression-under-call-with",
    "kjanat/action-ref-lab",
    &[GithubProbeRun::new(
        "probe-insert-expression-under-call-with.yml",
        48335243017,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    )
    .with_evidence(&[(Severity::Error, "syntax-check/expression-not-allowed")])],
)
.with_files_without_a_run(&["reusable-greeting.yml"]);

const INSERT_REPEATING_A_LITERAL_KEY_WHERE_A_MAPPING_IS_ALLOWED: ProbeDirectory =
    ProbeDirectory::new(
        "2026-12-09-insert-repeating-a-literal-key-where-a-mapping-is-allowed",
        "kjanat/action-ref-lab",
        &[
            GithubProbeRun::new(
                "probe-control-insert-a-new-with-key.yml",
                48330164755,
                GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            )
            .with_evidence(&[(Severity::Error, "syntax-check/expression-not-allowed")]),
            GithubProbeRun::new(
                "probe-insert-repeating-a-literal-with-key.yml",
                48330161331,
                GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            )
            .with_evidence(&[(Severity::Error, "syntax-check/expression-not-allowed")]),
        ],
    )
    .with_files_without_a_run(&["reusable-greeting.yml"]);

const INSERT_REPEATING_A_LITERAL_KEY_WHERE_THE_VALUE_IS_ANY: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-insert-repeating-a-literal-key-where-the-value-is-any",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-matrix-insert-a-new-axis.yml",
            48331007198,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-matrix-insert-repeating-an-axis.yml",
            48331007202,
            GithubProbeOutcome::RunFailedAtStartup,
        )
        .with_evidence(&[(Severity::Error, "syntax-check/inserted-key-repeats-a-key")]),
        GithubProbeRun::new(
            "probe-strategy-insert-max-parallel.yml",
            48331006818,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-strategy-insert-repeating-fail-fast.yml",
            48331007052,
            GithubProbeOutcome::RunFailedAtStartup,
        )
        .with_evidence(&[(Severity::Error, "syntax-check/inserted-key-repeats-a-key")]),
    ],
);

const INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-insert-with-a-mapping-value-in-container-env",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-insert-expression-in-container-action-env.yml",
            48330753229,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[CONTAINER_ACTION_ON_UBUNTU_SLIM]),
        GithubProbeRun::new(
            "probe-insert-expression-in-job-container-env.yml",
            48330753680,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        )
        .with_evidence(&[CONTAINER_ON_UBUNTU_SLIM]),
        GithubProbeRun::new(
            "probe-insert-mapping-in-container-action-env.yml",
            48330753408,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[
            CONTAINER_ACTION_ON_UBUNTU_SLIM,
            (
                Severity::Error,
                "syntax-check/inserted-collection-not-expected-in-action-manifest",
            ),
        ]),
        GithubProbeRun::new(
            "probe-insert-mapping-in-job-container-env.yml",
            48330744547,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[
            (
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            ),
            CONTAINER_ON_UBUNTU_SLIM,
        ]),
        GithubProbeRun::new(
            "probe-insert-mapping-in-service-env.yml",
            48330748685,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[
            (
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            ),
            CONTAINER_ON_UBUNTU_SLIM,
        ]),
    ],
)
.with_files_without_a_run(&[
    "probe-insert-expression-in-container-action-env-action/action.yml",
    "probe-insert-mapping-in-container-action-env-action/action.yml",
]);

const INSERT_WITH_A_MAPPING_VALUE_IN_ENV: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-insert-with-a-mapping-value-in-env",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-insert-expression-in-action-step-env.yml",
            48326967661,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-insert-mapping-in-action-step-with.yml",
            48326967721,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(INSERTED_MAPPING_IN_AN_ACTION_MANIFEST),
        GithubProbeRun::new(
            "probe-insert-mapping-in-job-env.yml",
            48326959648,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(
            Severity::Error,
            "syntax-check/inserted-collection-not-expected",
        )]),
        GithubProbeRun::new(
            "probe-insert-mapping-in-workflow-step-env.yml",
            48326963030,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(
            Severity::Error,
            "syntax-check/inserted-collection-not-expected",
        )]),
    ],
)
.with_files_without_a_run(&[
    "probe-insert-expression-in-action-step-env-action/action.yml",
    "probe-insert-mapping-in-action-step-with-action/action.yml",
]);

const INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH: ProbeDirectory =
    ProbeDirectory::new(
        "2026-12-09-insert-with-a-mapping-value-in-workflow-env-and-step-with",
        "kjanat/action-ref-lab",
        &[
            GithubProbeRun::new(
                "probe-insert-expression-in-workflow-env.yml",
                48333675181,
                GithubProbeOutcome::WorkflowRan,
            ),
            GithubProbeRun::new(
                "probe-insert-expression-in-workflow-step-with.yml",
                48333675223,
                GithubProbeOutcome::WorkflowRan,
            ),
            GithubProbeRun::new(
                "probe-insert-mapping-in-workflow-env.yml",
                48333671664,
                GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            )
            .with_evidence(&[(
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            )]),
            GithubProbeRun::new(
                "probe-insert-mapping-in-workflow-step-with.yml",
                48333668132,
                GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            )
            .with_evidence(&[(
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            )]),
        ],
    );

const INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-insert-with-a-sequence-value-in-env",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-control-insert-expression-in-action-step-env.yml",
            48334686414,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-control-insert-expression-in-workflow-step-env.yml",
            48334686527,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-insert-sequence-in-action-step-env.yml",
            48334686377,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(
            Severity::Error,
            "syntax-check/inserted-collection-not-expected-in-action-manifest",
        )]),
        GithubProbeRun::new(
            "probe-insert-sequence-in-workflow-step-env.yml",
            48334683746,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(
            Severity::Error,
            "syntax-check/inserted-collection-not-expected",
        )]),
    ],
)
.with_files_without_a_run(&[
    "probe-control-insert-expression-in-action-step-env-action/action.yml",
    "probe-insert-sequence-in-action-step-env-action/action.yml",
]);

const INVALID_SHELL_OPTION: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-invalid-shell-option",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-bash-long-option-after-short-option.yml",
            48307322249,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(
            Severity::Error,
            "shell-name/long-shell-option-after-short-option",
        )]),
        GithubProbeRun::new(
            "probe-bash-set-option-value-with-dash-in-defaults.yml",
            48307322343,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(Severity::Error, "shell-name/invalid-shell-option-value")]),
        GithubProbeRun::new(
            "probe-bash-set-option-value-with-dash.yml",
            48307322294,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(Severity::Error, "shell-name/invalid-shell-option-value")]),
        GithubProbeRun::new(
            "probe-bash-unknown-long-option.yml",
            48307322201,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(Severity::Error, "shell-name/unknown-shell-option")]),
        GithubProbeRun::new(
            "probe-bash-unknown-shopt-option.yml",
            48307322276,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(Severity::Error, "shell-name/invalid-shell-option-value")]),
        GithubProbeRun::new(
            "probe-bash-unknown-short-option.yml",
            48307322284,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(Severity::Error, "shell-name/unknown-shell-option")]),
        GithubProbeRun::new(
            "probe-bash-valid-options.yml",
            48307322250,
            GithubProbeOutcome::WorkflowRan,
        ),
    ],
);

const JOB_USES_FORMS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-job-uses-forms",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-job-uses-builtin-name.yml",
            48312818464,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-job-uses-container-image.yml",
            48312820591,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-job-uses-whitespace-in-repository-path.yml",
            48312822488,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
    ],
);

const LOCAL_ACTION_PATH_CASE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-local-action-path-case",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-local-action-case-differs-on-ubuntu.yml",
            48324342250,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(
            Severity::Error,
            "missing-local-action/local-action-directory-case-differs",
        )]),
        GithubProbeRun::new(
            "probe-local-action-case-differs-on-windows.yml",
            48324341975,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-local-action-case-matches-on-ubuntu.yml",
            48324342242,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-local-action-case-matches-on-windows.yml",
            48324342254,
            GithubProbeOutcome::WorkflowRan,
        ),
    ],
)
.with_files_without_a_run(&["README.md", "probe-case-action/action.yml"])
.with_pushed_elsewhere(&[(
    "probe-case-action/action.yml",
    "probe-case-action/action.yml",
)]);

const MAX_PARALLEL_RANGE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-max-parallel-range",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-control.yml",
            48326249637,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-max-parallel-above-31-bits.yml",
            48326243455,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "numeric-values/max-parallel-out-of-range")]),
        GithubProbeRun::new(
            "probe-max-parallel-largest-32-bit-value.yml",
            48326246574,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "numeric-values/max-parallel-out-of-range")]),
        GithubProbeRun::new(
            "probe-max-parallel-negative-above-32-bits.yml",
            48326234283,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "numeric-values/max-parallel-out-of-range")]),
        GithubProbeRun::new(
            "probe-max-parallel-negative-infinity.yml",
            48326237300,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "numeric-values/max-parallel-out-of-range")]),
        GithubProbeRun::new(
            "probe-max-parallel-not-a-number.yml",
            48326240551,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "numeric-values/max-parallel-out-of-range")]),
    ],
);

const SHELL_OPTION_WITHOUT_ITS_VALUE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-shell-option-without-its-value",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-bash-script-path-as-set-option-value.yml",
            48315174975,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(Severity::Error, "shell-name/invalid-shell-option-value")]),
        GithubProbeRun::new(
            "probe-bash-set-option-after-the-script-path.yml",
            48315174988,
            GithubProbeOutcome::WorkflowRan,
        )
        .with_evidence(&[(Severity::Error, "shell-name/missing-shell-option-value")]),
    ],
);

const SYMBOLIC_LINK_IN_THE_WORKFLOWS_DIRECTORY: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-symbolic-link-in-the-workflows-directory",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-control.yml",
            48313705999,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-symbolic-link.yml",
            48313702754,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(
            Severity::Error,
            "symbolic-link-workflow/workflow-file-is-symbolic-link",
        )]),
    ],
)
.with_files_without_a_run(&["README.md", "target-of-the-symbolic-link.yml"])
.with_pushed_elsewhere(&[(
    "target-of-the-symbolic-link.yml",
    "workflow-sources/target-of-the-symbolic-link.yml",
)])
.with_symbolic_links(&[("probe-symbolic-link.yml", "target-of-the-symbolic-link.yml")]);

const UNRESOLVABLE_REPOSITORY_REFERENCES: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-unresolvable-repository-references",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-step-uses-builtin-name-with-ref.yml",
            48312792227,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        )
        .with_evidence(&[(
            Severity::Error,
            "uses-reference/unresolvable-repository-reference",
        )]),
        GithubProbeRun::new(
            "probe-step-uses-builtin-name.yml",
            48312788730,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "syntax-check/invalid-uses-reference")]),
        GithubProbeRun::new(
            "probe-step-uses-path-leaving-the-repository.yml",
            48312792283,
            GithubProbeOutcome::StepFailed,
        )
        .with_evidence(&[(
            Severity::Error,
            "missing-local-action/local-action-before-checkout",
        )]),
        GithubProbeRun::new(
            "probe-uses-colon-in-repository-path.yml",
            48312792220,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        )
        .with_evidence(&[(
            Severity::Error,
            "uses-reference/unresolvable-repository-reference",
        )]),
        GithubProbeRun::new(
            "probe-uses-dot-segment-in-repository-path.yml",
            48312792372,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        )
        .with_evidence(&[(
            Severity::Error,
            "uses-reference/unresolvable-repository-reference",
        )]),
        GithubProbeRun::new(
            "probe-uses-whitespace-in-git-ref.yml",
            48312792196,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        )
        .with_evidence(&[(
            Severity::Error,
            "uses-reference/unresolvable-repository-reference",
        )]),
    ],
);

const WORKFLOW_ENV_IN_A_CALLED_WORKFLOW: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-workflow-env-in-a-called-workflow",
    "kjanat/action-ref-lab",
    &[GithubProbeRun::new(
        "probe-workflow-env-in-a-called-workflow.yml",
        48316837617,
        GithubProbeOutcome::WorkflowRan,
    )],
)
.with_files_without_a_run(&["probe-workflow-env-in-a-called-workflow-callee.yml"]);

const WORKFLOW_NAME_FROM_A_LITERAL_EXPRESSION: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-workflow-name-from-a-literal-expression",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-control.yml",
            48326958169,
            GithubProbeOutcome::WorkflowRan,
        ),
        GithubProbeRun::new(
            "probe-workflow-name-from-a-literal-expression.yml",
            48326958374,
            GithubProbeOutcome::WorkflowRan,
        ),
    ],
);

const YAML_ANCHOR_PLUS_AND_BYTE_ORDER_MARK: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-yaml-anchor-plus-and-byte-order-mark",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-anchor-name-with-plus.yml",
            48310606447,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        ),
        GithubProbeRun::new(
            "probe-byte-order-mark-before-the-first-key.yml",
            48310609151,
            GithubProbeOutcome::WorkflowRan,
        ),
    ],
);

const SARIF_HELP_TEXT_PLACEMENT: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-sarif-help-text-placement",
    "kjanat/action-ref-lab",
    &[],
)
.with_files_without_a_run(&["sarif-help-text-placement.sarif"]);

const CONTAINERS_ON_UBUNTU_SLIM: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-containers-on-ubuntu-slim",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-job-container-on-ubuntu-slim.yml",
            48386243872,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        )
        .with_evidence(&[CONTAINER_ON_UBUNTU_SLIM]),
        GithubProbeRun::new(
            "probe-service-container-on-ubuntu-slim.yml",
            48386243919,
            GithubProbeOutcome::JobFailedBeforeItsSteps,
        )
        .with_evidence(&[CONTAINER_ON_UBUNTU_SLIM]),
    ],
);

const FILTER_PATTERN_BACKSLASH_BEFORE_LETTER: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-filter-pattern-backslash-before-letter",
    "kjanat/action-ref-lab",
    &[GithubProbeRun::new(
        "probe-branch-filter-backslash-before-letter-control.yml",
        48386278180,
        GithubProbeOutcome::WorkflowRan,
    )],
)
.with_loaded_and_not_triggered(&[LoadedAndNotTriggered {
    workflow_file: "probe-branch-filter-backslash-before-letter.yml",
    control_run: 48386278180,
}]);

const WORKFLOW_FILE_WITHOUT_A_YAML_DOCUMENT: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-workflow-file-without-a-yaml-document",
    "kjanat/action-ref-lab",
    &[
        GithubProbeRun::new(
            "probe-empty-workflow-file.yml",
            48389530051,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "syntax-check/no-yaml-document")]),
        GithubProbeRun::new(
            "probe-workflow-file-with-only-a-comment.yml",
            48389526706,
            GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        )
        .with_evidence(&[(Severity::Error, "syntax-check/no-yaml-document")]),
        GithubProbeRun::new(
            "probe-workflow-file-without-a-yaml-document-control.yml",
            48389534019,
            GithubProbeOutcome::WorkflowRan,
        ),
    ],
);

const PROBE_DIRECTORIES: [&ProbeDirectory; 59] = [
    &ANCHORS_AND_EVENTS,
    &EVENT_KEYS_AND_CACHE_MODE,
    &GO_COMPARISON,
    &INPUT_DEFAULT_ORDER,
    &LOAD_TIME_RULES,
    &LOAD_TIME_VALUES,
    &REUSABLE_WORKFLOW_CALL_REQUIREMENTS,
    &REUSABLE_WORKFLOW_CALLS,
    &REUSABLE_WORKFLOW_CHAIN_DEPTH,
    &REUSABLE_WORKFLOW_CONTEXT_STRING_FOR_NUMBER_INPUT,
    &REUSABLE_WORKFLOW_NESTED_DIRECTORY,
    &REUSABLE_WORKFLOW_REFERENCE_PREFIX,
    &RUN_EFFECT_EVIDENCE_ACTION,
    &RUN_EFFECT_EVIDENCE_CALL,
    &RUN_EFFECT_EVIDENCE_CONTAINER,
    &RUN_EFFECT_EVIDENCE_CRON,
    &RUN_EFFECT_EVIDENCE_EXPRESSION,
    &RUN_EFFECT_EVIDENCE_GLOB,
    &RUN_EFFECT_EVIDENCE_PARALLEL,
    &RUN_EFFECT_EVIDENCE_PERMISSION,
    &RUN_EFFECT_EVIDENCE_SHAPE,
    &WORKFLOW_CALL_QUOTED_DEFAULT,
    &YAML_EXPRESSION_SYNTAX,
    &YAML_SECOND_DOCUMENT,
    &YAML_SERVICE_PARSER,
    &ACTION_MANIFEST_NESTING_DEPTH,
    &ACTION_MANIFEST_NESTING_DEPTH_UNDER_AN_UNKNOWN_KEY,
    &ANNOTATION_COLUMNS_ON_SEVERAL_LINES,
    &ANNOTATION_COUNT_LIMITS,
    &ANNOTATION_FROM_THE_GITHUB_FORMAT,
    &ANNOTATION_WORDING,
    &ANNOTATION_WORDING_IN_ONE_PARAGRAPH,
    &CACHE_MODE_OPERATIONS,
    &CONCURRENCY_QUEUE_MAX_WITH_CANCEL_IN_PROGRESS_FROM_AN_EXPRESSION,
    &DOCKER_IMAGE_REFERENCE,
    &EMPTY_INSERTED_KEY_OUTSIDE_THE_WORKFLOW_ENV,
    &EXPRESSION_IN_STRUCTURAL_POSITION,
    &GO_SYNTAX_FINDINGS_WITHOUT_A_RUST_COUNTERPART,
    &INSERT_EXPRESSION_UNDER_CALL_WITH,
    &INSERT_REPEATING_A_LITERAL_KEY_WHERE_A_MAPPING_IS_ALLOWED,
    &INSERT_REPEATING_A_LITERAL_KEY_WHERE_THE_VALUE_IS_ANY,
    &INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV,
    &INSERT_WITH_A_MAPPING_VALUE_IN_ENV,
    &INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH,
    &INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV,
    &INVALID_SHELL_OPTION,
    &JOB_USES_FORMS,
    &LOCAL_ACTION_PATH_CASE,
    &MAX_PARALLEL_RANGE,
    &SHELL_OPTION_WITHOUT_ITS_VALUE,
    &SYMBOLIC_LINK_IN_THE_WORKFLOWS_DIRECTORY,
    &UNRESOLVABLE_REPOSITORY_REFERENCES,
    &WORKFLOW_ENV_IN_A_CALLED_WORKFLOW,
    &WORKFLOW_NAME_FROM_A_LITERAL_EXPRESSION,
    &YAML_ANCHOR_PLUS_AND_BYTE_ORDER_MARK,
    &SARIF_HELP_TEXT_PLACEMENT,
    &CONTAINERS_ON_UBUNTU_SLIM,
    &FILTER_PATTERN_BACKSLASH_BEFORE_LETTER,
    &WORKFLOW_FILE_WITHOUT_A_YAML_DOCUMENT,
];

#[test]
fn every_github_probe_measurement_of_the_builtin_rules_names_the_file_and_outcome_of_its_probe_run()
{
    let probe_runs: BTreeMap<u64, (String, GithubProbeOutcome)> = PROBE_DIRECTORIES
        .iter()
        .flat_map(|directory| directory.runs)
        .map(|run| {
            (
                run.github_run_id,
                (
                    format!(".github/workflows/{}", run.workflow_file),
                    run.outcome,
                ),
            )
        })
        .collect();
    let (actual, expected): (Vec<_>, Vec<_>) = GITHUB_PROBE_MEASUREMENTS
        .iter()
        .map(|measurement| {
            (
                (
                    measurement.run_link(),
                    probe_runs.get(&measurement.run).cloned(),
                ),
                (
                    measurement.run_link(),
                    Some((measurement.workflow_file.to_owned(), measurement.outcome)),
                ),
            )
        })
        .unzip();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

fn probe_files_on_disk() -> BTreeSet<String> {
    let probes = Path::new(env!("CARGO_MANIFEST_DIR")).join("probes/github");
    std::fs::read_dir(&probes)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .flat_map(|directory| {
            files_of_probe_directory(&directory)
                .into_iter()
                .map(move |(file, _)| format!("{directory}/{file}"))
        })
        .collect()
}

fn probe_files_in_the_tables() -> BTreeSet<String> {
    PROBE_DIRECTORIES
        .iter()
        .flat_map(|directory| {
            directory
                .runs
                .iter()
                .map(|run| run.workflow_file)
                .filter(|file| {
                    !directory
                        .symbolic_links
                        .iter()
                        .any(|(link, _)| link == file)
                })
                .chain(directory.files_without_a_run.iter().copied())
                .chain(
                    directory
                        .loaded_and_not_triggered
                        .iter()
                        .map(|loaded| loaded.workflow_file),
                )
                .map(|file| format!("{}/{file}", directory.name))
        })
        .collect()
}

#[test]
fn every_probe_file_is_a_probe_run_or_a_file_of_a_probe_directory() {
    let on_disk = probe_files_on_disk();
    let in_the_tables = probe_files_in_the_tables();
    similar_asserts::assert_eq!(
        actual: (
            on_disk.difference(&in_the_tables).cloned().collect::<Vec<_>>(),
            in_the_tables.difference(&on_disk).cloned().collect::<Vec<_>>(),
        ),
        expected: (Vec::<String>::new(), Vec::<String>::new()),
    );
}

#[test]
fn every_probe_workflow_with_a_probe_push_trigger_names_its_github_run() {
    let unrecorded: Vec<String> = PROBE_DIRECTORIES
        .iter()
        .flat_map(|directory| {
            let files = files_of_probe_directory(directory.name);
            directory
                .files_without_a_run
                .iter()
                .filter(|file| {
                    directory
                        .pushed_path(file)
                        .starts_with(".github/workflows/")
                })
                .filter_map(move |file| {
                    let (_, text) = files.iter().find(|(name, _)| name == file)?;
                    text.contains("branches: ['probe/**']")
                        .then(|| format!("{}/{file}", directory.name))
                })
        })
        .collect();
    similar_asserts::assert_eq!(actual: unrecorded, expected: Vec::<String>::new());
}

#[test]
fn the_pipeline_loads_and_rejects_the_anchors_and_event_names_github_did() {
    assert_the_pipeline_agrees_with_github(&ANCHORS_AND_EVENTS);
}

#[test]
fn the_pipeline_loads_the_unknown_event_keys_and_cache_modes_github_loaded() {
    assert_the_pipeline_agrees_with_github(&EVENT_KEYS_AND_CACHE_MODE);
}

#[test]
fn the_pipeline_agrees_with_github_where_github_disagrees_with_the_go_implementation() {
    assert_the_pipeline_agrees_with_github(&GO_COMPARISON);
}

#[test]
fn the_pipeline_fails_the_input_defaults_that_failed_the_run_on_github() {
    assert_the_pipeline_agrees_with_github(&INPUT_DEFAULT_ORDER);
}

#[test]
fn the_pipeline_rejects_the_ids_needs_and_images_github_rejected_at_load() {
    assert_the_pipeline_agrees_with_github(&LOAD_TIME_RULES);
}

#[test]
fn the_pipeline_loads_and_rejects_the_values_github_did() {
    assert_the_pipeline_agrees_with_github(&LOAD_TIME_VALUES);
}

#[test]
fn the_pipeline_fails_the_input_types_callees_and_call_depths_github_failed() {
    assert_the_pipeline_agrees_with_github(&REUSABLE_WORKFLOW_CALL_REQUIREMENTS);
}

#[test]
fn the_pipeline_fails_the_reusable_workflow_calls_github_did() {
    assert_the_pipeline_agrees_with_github(&REUSABLE_WORKFLOW_CALLS);
}

#[test]
fn the_pipeline_rejects_the_call_chains_github_rejected() {
    assert_the_pipeline_agrees_with_github(&REUSABLE_WORKFLOW_CHAIN_DEPTH);
}

#[test]
fn the_pipeline_fails_a_context_string_for_a_number_input_as_github_did() {
    assert_the_pipeline_agrees_with_github(&REUSABLE_WORKFLOW_CONTEXT_STRING_FOR_NUMBER_INPUT);
}

#[test]
fn the_pipeline_rejects_a_called_workflow_in_a_subdirectory_as_github_did() {
    assert_the_pipeline_agrees_with_github(&REUSABLE_WORKFLOW_NESTED_DIRECTORY);
}

#[test]
fn the_pipeline_rejects_a_called_workflow_outside_the_workflows_directory_as_github_did() {
    assert_the_pipeline_agrees_with_github(&REUSABLE_WORKFLOW_REFERENCE_PREFIX);
}

#[test]
fn the_pipeline_fails_the_steps_whose_action_github_could_not_run() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECT_EVIDENCE_ACTION);
}

#[test]
fn the_pipeline_fails_the_calls_that_failed_the_run_on_github() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECT_EVIDENCE_CALL);
}

#[test]
fn the_pipeline_fails_the_containers_github_could_not_start() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECT_EVIDENCE_CONTAINER);
}

#[test]
fn the_pipeline_rejects_the_cron_expressions_github_rejected() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECT_EVIDENCE_CRON);
}

#[test]
fn the_pipeline_rejects_the_expressions_github_rejected() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECT_EVIDENCE_EXPRESSION);
}

#[test]
fn the_pipeline_rejects_the_filter_patterns_github_rejected() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECT_EVIDENCE_GLOB);
}

#[test]
fn the_pipeline_rejects_the_parallel_step_groups_github_rejected() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECT_EVIDENCE_PARALLEL);
}

#[test]
fn the_pipeline_rejects_the_permissions_github_rejected() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECT_EVIDENCE_PERMISSION);
}

#[test]
fn the_pipeline_rejects_the_jobs_and_steps_github_rejected() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECT_EVIDENCE_SHAPE);
}

#[test]
fn the_pipeline_fails_a_quoted_default_of_a_number_or_boolean_input_as_github_did() {
    assert_the_pipeline_agrees_with_github(&WORKFLOW_CALL_QUOTED_DEFAULT);
}

#[test]
fn the_pipeline_rejects_the_expression_syntax_github_rejected_in_yaml() {
    assert_the_pipeline_agrees_with_github(&YAML_EXPRESSION_SYNTAX);
}

#[test]
fn the_pipeline_loads_a_workflow_with_a_second_yaml_document_as_github_did() {
    assert_the_pipeline_agrees_with_github(&YAML_SECOND_DOCUMENT);
}

#[test]
fn the_pipeline_loads_and_rejects_the_yaml_github_did() {
    assert_the_pipeline_agrees_with_github(&YAML_SERVICE_PARSER);
}

#[test]
fn the_pipeline_fails_an_action_manifest_past_one_hundred_levels_as_github_did() {
    assert_the_pipeline_agrees_with_github(&ACTION_MANIFEST_NESTING_DEPTH);
    assert_the_pipeline_agrees_with_github(&ACTION_MANIFEST_NESTING_DEPTH_UNDER_AN_UNKNOWN_KEY);
}

#[test]
fn the_pipeline_runs_the_annotation_probes_as_github_did() {
    assert_the_pipeline_agrees_with_github(&ANNOTATION_COLUMNS_ON_SEVERAL_LINES);
    assert_the_pipeline_agrees_with_github(&ANNOTATION_COUNT_LIMITS);
    assert_the_pipeline_agrees_with_github(&ANNOTATION_FROM_THE_GITHUB_FORMAT);
    assert_the_pipeline_agrees_with_github(&ANNOTATION_WORDING);
    assert_the_pipeline_agrees_with_github(&ANNOTATION_WORDING_IN_ONE_PARAGRAPH);
}

#[test]
fn the_pipeline_reports_the_cache_modes_github_measured() {
    assert_the_pipeline_agrees_with_github(&CACHE_MODE_OPERATIONS);
}

#[test]
fn the_pipeline_reports_the_concurrency_expressions_that_failed_the_run_on_github() {
    assert_the_pipeline_agrees_with_github(
        &CONCURRENCY_QUEUE_MAX_WITH_CANCEL_IN_PROGRESS_FROM_AN_EXPRESSION,
    );
}

#[test]
fn the_pipeline_reports_the_docker_images_that_failed_the_job_on_github() {
    assert_the_pipeline_agrees_with_github(&DOCKER_IMAGE_REFERENCE);
}

#[test]
fn the_pipeline_reports_the_empty_inserted_keys_that_failed_on_github() {
    assert_the_pipeline_agrees_with_github(&EMPTY_INSERTED_KEY_OUTSIDE_THE_WORKFLOW_ENV);
}

#[test]
fn the_pipeline_rejects_an_expression_in_a_structural_position_as_github_did() {
    assert_the_pipeline_agrees_with_github(&EXPRESSION_IN_STRUCTURAL_POSITION);
}

#[test]
fn the_pipeline_loads_and_rejects_the_syntax_findings_of_the_go_implementation_as_github_did() {
    assert_the_pipeline_agrees_with_github(&GO_SYNTAX_FINDINGS_WITHOUT_A_RUST_COUNTERPART);
}

#[test]
fn the_pipeline_rejects_an_expression_under_insert_in_the_with_of_a_call_as_github_did() {
    assert_the_pipeline_agrees_with_github(&INSERT_EXPRESSION_UNDER_CALL_WITH);
}

#[test]
fn the_pipeline_rejects_insert_under_the_with_of_a_reusable_workflow_call_as_github_did() {
    assert_the_pipeline_agrees_with_github(
        &INSERT_REPEATING_A_LITERAL_KEY_WHERE_A_MAPPING_IS_ALLOWED,
    );
}

#[test]
fn the_pipeline_reports_the_inserted_keys_that_failed_the_run_at_startup_on_github() {
    assert_the_pipeline_agrees_with_github(&INSERT_REPEATING_A_LITERAL_KEY_WHERE_THE_VALUE_IS_ANY);
}

#[test]
fn the_pipeline_fails_a_mapping_under_insert_in_a_container_env_as_github_did() {
    assert_the_pipeline_agrees_with_github(&INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV);
}

#[test]
fn the_pipeline_fails_a_mapping_under_insert_in_a_mapping_of_strings_as_github_did() {
    assert_the_pipeline_agrees_with_github(&INSERT_WITH_A_MAPPING_VALUE_IN_ENV);
}

#[test]
fn the_pipeline_fails_a_mapping_under_insert_in_the_workflow_env_and_a_step_with_as_github_did() {
    assert_the_pipeline_agrees_with_github(
        &INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH,
    );
}

#[test]
fn the_pipeline_fails_a_sequence_under_insert_in_a_step_env_as_github_did() {
    assert_the_pipeline_agrees_with_github(&INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV);
}

#[test]
fn the_pipeline_reports_the_shell_options_that_stopped_bash_on_github() {
    assert_the_pipeline_agrees_with_github(&INVALID_SHELL_OPTION);
}

#[test]
fn the_pipeline_rejects_the_job_uses_forms_github_rejected() {
    assert_the_pipeline_agrees_with_github(&JOB_USES_FORMS);
}

#[test]
fn the_pipeline_reports_the_local_action_case_that_failed_the_step_on_github() {
    assert_the_pipeline_agrees_with_github(&LOCAL_ACTION_PATH_CASE);
}

#[test]
fn the_pipeline_rejects_the_max_parallel_values_github_rejected() {
    assert_the_pipeline_agrees_with_github(&MAX_PARALLEL_RANGE);
}

#[test]
fn the_pipeline_reports_the_shell_options_that_left_bash_without_its_script_on_github() {
    assert_the_pipeline_agrees_with_github(&SHELL_OPTION_WITHOUT_ITS_VALUE);
}

#[test]
fn the_pipeline_reports_the_symbolic_link_github_rejected_in_the_workflows_directory() {
    assert_the_pipeline_agrees_with_github(&SYMBOLIC_LINK_IN_THE_WORKFLOWS_DIRECTORY);
}

#[test]
fn the_pipeline_reports_the_references_github_could_not_resolve() {
    assert_the_pipeline_agrees_with_github(&UNRESOLVABLE_REPOSITORY_REFERENCES);
}

#[test]
fn the_pipeline_runs_the_call_that_shows_a_called_workflow_without_the_caller_env() {
    assert_the_pipeline_agrees_with_github(&WORKFLOW_ENV_IN_A_CALLED_WORKFLOW);
}

#[test]
fn the_pipeline_loads_a_workflow_named_by_a_literal_expression_as_github_did() {
    assert_the_pipeline_agrees_with_github(&WORKFLOW_NAME_FROM_A_LITERAL_EXPRESSION);
}

#[test]
fn the_pipeline_rejects_an_anchor_name_with_plus_and_loads_a_byte_order_mark_as_github_did() {
    assert_the_pipeline_agrees_with_github(&YAML_ANCHOR_PLUS_AND_BYTE_ORDER_MARK);
}

#[test]
fn the_pipeline_fails_the_job_and_service_containers_github_could_not_start_on_ubuntu_slim() {
    assert_the_pipeline_agrees_with_github(&CONTAINERS_ON_UBUNTU_SLIM);
}

#[test]
fn the_pipeline_loads_a_branch_filter_with_a_backslash_before_a_letter_as_github_did() {
    assert_the_pipeline_agrees_with_github(&FILTER_PATTERN_BACKSLASH_BEFORE_LETTER);
}

#[test]
fn the_pipeline_rejects_a_workflow_file_without_a_yaml_document_as_github_did() {
    assert_the_pipeline_agrees_with_github(&WORKFLOW_FILE_WITHOUT_A_YAML_DOCUMENT);
}
