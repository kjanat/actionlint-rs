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
const ANCHORS_AND_EVENTS: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-anchors-and-events",
    repository: "kjanat/actionlint-rs",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-filter-the-event-lacks.yml",
            github_run_id: 48073734649,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-schedule-in-sequence-without-cron.yml",
            github_run_id: 48073734843,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-activity-type-the-event-lacks.yml",
            github_run_id: 48073734675,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-duplicate-anchor-name.yml",
            github_run_id: 48073734549,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-unknown-event-name.yml",
            github_run_id: 48073732124,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-undefined-alias.yml",
            github_run_id: 48073730015,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-step-key-in-upper-case.yml",
            github_run_id: 48073727467,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-schedule-entry-without-cron.yml",
            github_run_id: 48073722991,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-schedule-with-null-value.yml",
            github_run_id: 48073725270,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-recursive-alias.yml",
            github_run_id: 48073720706,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-event-name-twice-ignoring-case.yml",
            github_run_id: 48073717966,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-alias-to-scalar-where-mapping-is-expected.yml",
            github_run_id: 48073715479,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const EVENT_KEYS_AND_CACHE_MODE: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-event-keys-and-cache-mode",
    repository: "kjanat/actionlint-rs",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-unknown-key-under-push.yml",
            github_run_id: 48015369372,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-unknown-key-under-workflow-dispatch.yml",
            github_run_id: 48015369417,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-null-workflow-dispatch-inputs.yml",
            github_run_id: 48015369486,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-cache-mode-at-workflow-root.yml",
            github_run_id: 48015369457,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-cache-mode-in-job.yml",
            github_run_id: 48015369576,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-uses-with-spaces.yml",
            github_run_id: 48015369409,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const GO_COMPARISON: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-go-comparison",
    repository: "kjanat/actionlint-rs",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-image-version-negation-only.yml",
            github_run_id: 48078561793,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-empty-types-filter.yml",
            github_run_id: 48078562202,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-concurrency-queue-max-with-cancel-in-progress.yml",
            github_run_id: 48078557610,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-expression-in-background.yml",
            github_run_id: 48078554717,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-event-name-in-upper-case-in-sequence.yml",
            github_run_id: 48079100282,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-empty-include-next-to-a-vector.yml",
            github_run_id: 48080443649,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-job-container-empty-string.yml",
            github_run_id: 48080443371,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-image-version-empty-names-and-versions.yml",
            github_run_id: 48080443627,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-expression-in-cancel.yml",
            github_run_id: 48080443480,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-runner-group-with-empty-labels.yml",
            github_run_id: 48080443594,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-empty-schedule-sequence.yml",
            github_run_id: 48080438051,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-empty-workflows-filter.yml",
            github_run_id: 48080440478,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-empty-workflows-filter-under-push.yml",
            github_run_id: 48082096724,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-job-uses-existing-workflow-outside-workflows-directory.yml",
            github_run_id: 48080432404,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-snapshot-version-with-unclosed-class.yml",
            github_run_id: 48080435116,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
    ],
    files_without_a_run: &["probe-called-workflow-outside-workflows-directory.yml"],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[(
        "probe-called-workflow-outside-workflows-directory.yml",
        "crates/actionlint-conformance-testing/probes/github/2026-12-08-go-comparison/probe-called-workflow-outside-workflows-directory.yml",
    )],
    symbolic_links: &[],
};

const INPUT_DEFAULT_ORDER: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-input-default-order",
    repository: "kjanat/actionlint-rs",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-input-default-reads-a-later-input.yml",
            github_run_id: 48098935442,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-input-default-reads-itself.yml",
            github_run_id: 48098935325,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-boolean-input-default-is-a-string-literal.yml",
            github_run_id: 48099231572,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-number-input-default-is-a-string-literal.yml",
            github_run_id: 48099231498,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-boolean-input-default-from-a-string-input.yml",
            github_run_id: 48098935433,
            outcome: GithubProbeOutcome::RunFailedBeforeAnyJobRan,
            evidence: &[],
        },
    ],
    files_without_a_run: &[
        "probe-boolean-input-default-from-a-string-input-callee.yml",
        "probe-boolean-input-default-is-a-string-literal-callee.yml",
        "probe-input-default-reads-a-later-input-callee.yml",
        "probe-input-default-reads-itself-callee.yml",
        "probe-number-input-default-is-a-string-literal-callee.yml",
    ],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const LOAD_TIME_RULES: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-load-time-rules",
    repository: "kjanat/actionlint-rs",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-quoted-true-default-on-boolean-dispatch-input.yml",
            github_run_id: 48044199356,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-service-without-image.yml",
            github_run_id: 48044195192,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-needs-unknown-job.yml",
            github_run_id: 48044197129,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-job-id-of-100-characters.yml",
            github_run_id: 48044193334,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-job-container-without-image.yml",
            github_run_id: 48044191166,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-job-id-with-double-underscore-prefix.yml",
            github_run_id: 48044188839,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-duplicate-step-id-ignoring-case.yml",
            github_run_id: 48044186240,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const LOAD_TIME_VALUES: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-load-time-values",
    repository: "kjanat/actionlint-rs",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-job-timeout-minutes-zero.yml",
            github_run_id: 48074543199,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-empty-needs-sequence.yml",
            github_run_id: 48074542911,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-container-credentials-with-username-only.yml",
            github_run_id: 48074542895,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-wait-on-step-that-is-not-in-background.yml",
            github_run_id: 48074543235,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-wait-with-expression.yml",
            github_run_id: 48074542905,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-string-input-with-options.yml",
            github_run_id: 48074542919,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-choice-input-with-empty-options.yml",
            github_run_id: 48074543043,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-empty-branches-filter.yml",
            github_run_id: 48074542904,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-paths-ignore-under-pull-request-review.yml",
            github_run_id: 48074542918,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-job-timeout-minutes-negative-fraction.yml",
            github_run_id: 48074543371,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-empty-runs-on-sequence.yml",
            github_run_id: 48074542907,
            outcome: GithubProbeOutcome::RunCancelledWhileItsJobWaitedForARunner,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-schedule-with-unknown-timezone.yml",
            github_run_id: 48074538802,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-wait-all-false.yml",
            github_run_id: 48074536101,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-job-permissions-write-string.yml",
            github_run_id: 48074533405,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-matrix-vector-without-values.yml",
            github_run_id: 48074527841,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-unknown-event-name-as-string.yml",
            github_run_id: 48074525563,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-unknown-event-name-in-sequence.yml",
            github_run_id: 48074522947,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-reusable-workflow-outside-workflows-directory.yml",
            github_run_id: 48074520600,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-job-permissions-null.yml",
            github_run_id: 48074518610,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-job-container-with-empty-image.yml",
            github_run_id: 48074515582,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-matrix-with-empty-include-only.yml",
            github_run_id: 48074511989,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const REUSABLE_WORKFLOW_CALL_CONTRACTS: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-reusable-workflow-call-contracts",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-push-only-callee.yml",
            github_run_id: 48144513892,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-call-of-a-missing-workflow-file.yml",
            github_run_id: 48144513722,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-call-of-a-push-only-workflow.yml",
            github_run_id: 48144513713,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-boolean-input-given-expression-string-true.yml",
            github_run_id: 48144514215,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-boolean-input-given-quoted-true.yml",
            github_run_id: 48144514075,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-number-input-given-expression-string-five.yml",
            github_run_id: 48144514152,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-number-input-given-quoted-five.yml",
            github_run_id: 48144514241,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-boolean-input-given-expression-one.yml",
            github_run_id: 48144514272,
            outcome: GithubProbeOutcome::RunFailedBeforeAnyJobRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-number-input-given-a-formatted-word.yml",
            github_run_id: 48144514285,
            outcome: GithubProbeOutcome::RunFailedBeforeAnyJobRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-number-input-given-expression-true.yml",
            github_run_id: 48144514122,
            outcome: GithubProbeOutcome::RunFailedBeforeAnyJobRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-number-input-given-five-point-five.yml",
            github_run_id: 48144514489,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-string-input-given-expression-five.yml",
            github_run_id: 48144514188,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-string-input-given-expression-true.yml",
            github_run_id: 48144514176,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-chain-of-ten-workflows.yml",
            github_run_id: 48144514985,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-chain-of-eleven-workflows.yml",
            github_run_id: 48144514975,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
    ],
    files_without_a_run: &[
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
    ],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const REUSABLE_WORKFLOW_CALLS: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-reusable-workflow-calls",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-call-cycle.yml",
            github_run_id: 48126720990,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-number-input-given-a-word.yml",
            github_run_id: 48126721576,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-boolean-input-given-a-quoted-word.yml",
            github_run_id: 48126721506,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-null-value-for-number-input.yml",
            github_run_id: 48126721104,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-null-value-for-boolean-input.yml",
            github_run_id: 48126721605,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-permissions-through-intermediate.yml",
            github_run_id: 48126721520,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-null-value-for-string-input.yml",
            github_run_id: 48126721106,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-null-literal-for-string-input.yml",
            github_run_id: 48126721239,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-tilde-for-string-input.yml",
            github_run_id: 48126721445,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-boolean-input-given-yes.yml",
            github_run_id: 48126721185,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[],
        },
    ],
    files_without_a_run: &[
        "probe-boolean-input-given-yes-callee.yml",
        "probe-call-cycle-callee.yml",
        "probe-null-value-for-string-input-callee.yml",
        "probe-number-input-given-a-word-callee.yml",
        "probe-permissions-through-intermediate-middle-callee.yml",
        "probe-permissions-through-intermediate-writer-callee.yml",
    ],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const REUSABLE_WORKFLOW_CHAIN_DEPTH: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-reusable-workflow-chain-depth",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-chain-of-twelve-workflows.yml",
            github_run_id: 48144891352,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-chain-of-twenty-workflows.yml",
            github_run_id: 48144891077,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-chain-of-fifty-workflows.yml",
            github_run_id: 48144891064,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
    ],
    files_without_a_run: &[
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
    ],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const REUSABLE_WORKFLOW_CONTEXT_STRING_FOR_NUMBER_INPUT: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-reusable-workflow-context-string-for-number-input",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-number-input-given-github-run-number.yml",
            github_run_id: 48147929962,
            outcome: GithubProbeOutcome::RunFailedBeforeAnyJobRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-number-input-given-from-json-of-github-run-number.yml",
            github_run_id: 48147929923,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
    ],
    files_without_a_run: &["probe-context-string-number-input-callee.yml"],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const REUSABLE_WORKFLOW_NESTED_DIRECTORY: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-reusable-workflow-nested-directory",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-control-inside-workflows-directory.yml",
            github_run_id: 48116202845,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-dot-nested-directory.yml",
            github_run_id: 48116197570,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-dollar-nested-directory.yml",
            github_run_id: 48116199801,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
    ],
    files_without_a_run: &["nested/probe-nested-callee.yml", "probe-inner.yml"],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const REUSABLE_WORKFLOW_REFERENCE_PREFIX: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-reusable-workflow-reference-prefix",
    repository: "kjanat/actionlint-rs",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-dollar-inside.yml",
            github_run_id: 48115337569,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-dot-outside.yml",
            github_run_id: 48115334632,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-dollar-outside.yml",
            github_run_id: 48115331376,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-job-uses-dollar-slash-workflow-outside-workflows-directory.yml",
            github_run_id: 48115394330,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
    ],
    files_without_a_run: &["probe-control-callee.yml"],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const RUN_EFFECT_EVIDENCE_ACTION: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-run-effect-evidence",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-empty-action-manifest.yml",
            github_run_id: 48170481751,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-execution-file-missing.yml",
            github_run_id: 48170481885,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-script-without-executable-bit.yml",
            github_run_id: 48170482060,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(
                Severity::Error,
                "executable-bit/script-without-executable-bit",
            )],
        },
    ],
    files_without_a_run: &[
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
    ],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE,
    symbolic_links: &[],
};

const RUN_EFFECT_EVIDENCE_CALL: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-run-effect-evidence",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-input-not-declared-by-workflow.yml",
            github_run_id: 48170482531,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[(
                Severity::Error,
                "workflow-call/input-not-declared-by-workflow",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-required-input-not-supplied.yml",
            github_run_id: 48170482094,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[(Severity::Error, "workflow-call/required-input-not-supplied")],
        },
        GithubProbeRun {
            workflow_file: "probe-required-secret-not-supplied.yml",
            github_run_id: 48170482082,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[(
                Severity::Error,
                "workflow-call/required-secret-not-supplied",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-reusable-workflow-not-a-yaml-file.yml",
            github_run_id: 48170455595,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(
                Severity::Error,
                "reusable-workflow-path/reusable-workflow-not-a-yaml-file",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-secret-not-declared-by-workflow.yml",
            github_run_id: 48170481765,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[(
                Severity::Error,
                "workflow-call/secret-not-declared-by-workflow",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-wrong-input-type-call-in-skipped-job.yml",
            github_run_id: 48170481755,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[(
                Severity::Error,
                "workflow-call/input-value-does-not-match-input-type",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-wrong-input-type-call.yml",
            github_run_id: 48170481886,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[(
                Severity::Error,
                "workflow-call/input-value-does-not-match-input-type",
            )],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE,
    symbolic_links: &[],
};

const RUN_EFFECT_EVIDENCE_CONTAINER: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-run-effect-evidence",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-docker-action-call-in-skipped-job.yml",
            github_run_id: 48170482504,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Error,
                "container-action-runner/container-action-on-runner-without-linux",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-docker-action-call-in-skipped-step.yml",
            github_run_id: 48170482314,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Error,
                "container-action-runner/container-action-on-runner-without-linux",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-docker-action-call-on-ubuntu-slim.yml",
            github_run_id: 48170481891,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(
                Severity::Error,
                "container-action-runner/container-action-on-runner-without-docker-daemon",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-docker-action-call-on-windows.yml",
            github_run_id: 48170482662,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(
                Severity::Error,
                "container-action-runner/container-action-on-runner-without-linux",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-docker-action-call-with-job-continue-on-error.yml",
            github_run_id: 48170481459,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(
                Severity::Error,
                "container-action-runner/container-action-on-runner-without-linux",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-docker-action-call-with-step-continue-on-error.yml",
            github_run_id: 48170485757,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(
                Severity::Error,
                "container-action-runner/container-action-on-runner-without-linux",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-docker-step-on-macos.yml",
            github_run_id: 48170481700,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(
                Severity::Error,
                "container-action-runner/container-action-on-runner-without-linux",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-docker-step-on-windows.yml",
            github_run_id: 48170482143,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(
                Severity::Error,
                "container-action-runner/container-action-on-runner-without-linux",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-invalid-container-image.yml",
            github_run_id: 48170481954,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-job-container-on-macos.yml",
            github_run_id: 48170481907,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[(
                Severity::Error,
                "container-runner/container-on-runner-without-linux",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-job-container-on-windows.yml",
            github_run_id: 48170482065,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[(
                Severity::Error,
                "container-runner/container-on-runner-without-linux",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-service-container-on-windows.yml",
            github_run_id: 48170482072,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[(
                Severity::Error,
                "container-runner/container-on-runner-without-linux",
            )],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE,
    symbolic_links: &[],
};

const RUN_EFFECT_EVIDENCE_CRON: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-run-effect-evidence",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-cron-empty-list-item.yml",
            github_run_id: 48170481771,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-cron-minute-out-of-range.yml",
            github_run_id: 48170432262,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "cron-schedule/invalid-cron-expression")],
        },
        GithubProbeRun {
            workflow_file: "probe-cron-range-starts-after-end.yml",
            github_run_id: 48170458367,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "cron-schedule/invalid-cron-expression")],
        },
        GithubProbeRun {
            workflow_file: "probe-cron-step-size-zero.yml",
            github_run_id: 48170413174,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "cron-schedule/invalid-cron-expression")],
        },
        GithubProbeRun {
            workflow_file: "probe-cron-unknown-month-name.yml",
            github_run_id: 48170435222,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "cron-schedule/invalid-cron-expression")],
        },
        GithubProbeRun {
            workflow_file: "probe-cron-with-four-fields.yml",
            github_run_id: 48170461049,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "cron-schedule/invalid-cron-expression")],
        },
        GithubProbeRun {
            workflow_file: "probe-cron-with-six-fields.yml",
            github_run_id: 48170426153,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "cron-schedule/invalid-cron-expression")],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE,
    symbolic_links: &[],
};

const RUN_EFFECT_EVIDENCE_EXPRESSION: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-run-effect-evidence",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-format-placeholder-without-closing-brace.yml",
            github_run_id: 48170482015,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(Severity::Error, "expression-call/format-placeholder")],
        },
        GithubProbeRun {
            workflow_file: "probe-invalid-json-argument.yml",
            github_run_id: 48170482751,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(Severity::Error, "expression-call/invalid-json")],
        },
        GithubProbeRun {
            workflow_file: "probe-unavailable-context.yml",
            github_run_id: 48170446520,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "context-availability/unavailable-context")],
        },
        GithubProbeRun {
            workflow_file: "probe-unavailable-function.yml",
            github_run_id: 48170422742,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "context-availability/unavailable-function")],
        },
        GithubProbeRun {
            workflow_file: "probe-unknown-variable.yml",
            github_run_id: 48170468823,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "expression-reference/unknown-variable")],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE,
    symbolic_links: &[],
};

const RUN_EFFECT_EVIDENCE_GLOB: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-run-effect-evidence",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-at-brace-in-tag.yml",
            github_run_id: 48170482133,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-component-ending-with-lock-in-tag.yml",
            github_run_id: 48170482261,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-component-starting-with-dot-in-tag.yml",
            github_run_id: 48170481814,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-consecutive-dots-in-tag.yml",
            github_run_id: 48170482340,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-consecutive-slashes-in-path.yml",
            github_run_id: 48170482074,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-consecutive-slashes-in-tag.yml",
            github_run_id: 48170481549,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-control-character-in-tag.yml",
            github_run_id: 48170482031,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-dot-segment-in-path.yml",
            github_run_id: 48170481725,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-empty-character-class.yml",
            github_run_id: 48170403479,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "glob/invalid-filter-pattern")],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-escaped-backslash-in-tag.yml",
            github_run_id: 48170481910,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-leading-slash-in-path.yml",
            github_run_id: 48170481791,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-leading-slash-in-tag.yml",
            github_run_id: 48170482410,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-leading-space-in-path.yml",
            github_run_id: 48170482057,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-line-break.yml",
            github_run_id: 48170481746,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-nothing-after-negation.yml",
            github_run_id: 48170481781,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-only-plus.yml",
            github_run_id: 48170482091,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-plus-after-wildcard.yml",
            github_run_id: 48170415284,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "glob/invalid-filter-pattern")],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-question-mark-after-wildcard.yml",
            github_run_id: 48170463521,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "glob/invalid-filter-pattern")],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-range-of-letter-and-digit.yml",
            github_run_id: 48170471011,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "glob/invalid-filter-pattern")],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-range-without-end.yml",
            github_run_id: 48170449408,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "glob/invalid-filter-pattern")],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-reversed-range.yml",
            github_run_id: 48170473061,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "glob/invalid-filter-pattern")],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-single-character-class.yml",
            github_run_id: 48170482151,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-tilde-in-tag.yml",
            github_run_id: 48170482039,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-trailing-dot-in-tag.yml",
            github_run_id: 48170481815,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-trailing-slash-in-path.yml",
            github_run_id: 48170482404,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-trailing-slash-in-tag.yml",
            github_run_id: 48170482302,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-underscore-in-character-class.yml",
            github_run_id: 48170417284,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "glob/invalid-filter-pattern")],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-unescaped-backslash-in-tag.yml",
            github_run_id: 48170482537,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-filter-pattern-unterminated-character-class.yml",
            github_run_id: 48170395248,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "glob/invalid-filter-pattern")],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE,
    symbolic_links: &[],
};

const RUN_EFFECT_EVIDENCE_PARALLEL: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-run-effect-evidence",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-background-inside-parallel-group.yml",
            github_run_id: 48170481975,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Information,
                "parallel-steps/background-inside-parallel-group",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-cancel-inside-parallel-group.yml",
            github_run_id: 48170429597,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(
                Severity::Error,
                "parallel-steps/wait-or-cancel-inside-parallel-group",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-nested-parallel-group.yml",
            github_run_id: 48170419720,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "parallel-steps/nested-parallel-group")],
        },
        GithubProbeRun {
            workflow_file: "probe-wait-inside-parallel-group.yml",
            github_run_id: 48170398020,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(
                Severity::Error,
                "parallel-steps/wait-or-cancel-inside-parallel-group",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-wait-on-itself.yml",
            github_run_id: 48170408150,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "parallel-steps/step-references-itself")],
        },
        GithubProbeRun {
            workflow_file: "probe-wait-on-reserved-step-id.yml",
            github_run_id: 48170441885,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(
                Severity::Error,
                "parallel-steps/reference-to-reserved-step-id",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-wait-on-unknown-step.yml",
            github_run_id: 48170400918,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "parallel-steps/reference-to-unknown-step")],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE,
    symbolic_links: &[],
};

const RUN_EFFECT_EVIDENCE_PERMISSION: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-run-effect-evidence",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-models-permission-write.yml",
            github_run_id: 48170477815,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "permissions/invalid-permission-level")],
        },
        GithubProbeRun {
            workflow_file: "probe-permission-level-admin.yml",
            github_run_id: 48170452539,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "permissions/invalid-permission-level")],
        },
        GithubProbeRun {
            workflow_file: "probe-unknown-permission-scope.yml",
            github_run_id: 48170443958,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "permissions/unknown-permission-scope")],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE,
    symbolic_links: &[],
};

const RUN_EFFECT_EVIDENCE_SHAPE: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-run-effect-evidence",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-job-with-empty-steps.yml",
            github_run_id: 48170466501,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "empty-job/job-without-steps")],
        },
        GithubProbeRun {
            workflow_file: "probe-job-without-steps-key.yml",
            github_run_id: 48170475412,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "empty-job/job-without-steps")],
        },
        GithubProbeRun {
            workflow_file: "probe-runner-group-with-unknown-prefix.yml",
            github_run_id: 48170437825,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "runner-label/invalid-runner-group-name")],
        },
        GithubProbeRun {
            workflow_file: "probe-runner-group-without-name.yml",
            github_run_id: 48170439944,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "runner-label/invalid-runner-group-name")],
        },
        GithubProbeRun {
            workflow_file: "probe-step-with-run-and-uses.yml",
            github_run_id: 48170406023,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "syntax-check/ambiguous-step-kind")],
        },
        GithubProbeRun {
            workflow_file: "probe-step-without-run-or-uses.yml",
            github_run_id: 48170410915,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "syntax-check/missing-one-of-keys")],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: RUN_EFFECT_EVIDENCE_PUSHED_ELSEWHERE,
    symbolic_links: &[],
};

const WORKFLOW_CALL_QUOTED_DEFAULT: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-workflow-call-quoted-default",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-boolean-input-default-is-a-quoted-true.yml",
            github_run_id: 48149228053,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-number-input-default-is-a-quoted-five.yml",
            github_run_id: 48149228044,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[],
        },
    ],
    files_without_a_run: &[
        "probe-boolean-input-default-is-a-quoted-true-callee.yml",
        "probe-number-input-default-is-a-quoted-five-callee.yml",
    ],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const YAML_EXPRESSION_SYNTAX: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-yaml-expression-syntax",
    repository: "kjanat/actionlint-rs",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-flow-sequence-unquoted-expression.yml",
            github_run_id: 47998208936,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-flow-sequence-quoted-expression.yml",
            github_run_id: 47998212886,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-plain-scalar-colon-space-in-expression-string.yml",
            github_run_id: 47998210709,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-repeated-insert-key.yml",
            github_run_id: 47998212725,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const YAML_SECOND_DOCUMENT: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-yaml-second-document",
    repository: "kjanat/actionlint-rs",
    runs: &[GithubProbeRun {
        workflow_file: "probe-second-document-after-workflow.yml",
        github_run_id: 48116403953,
        outcome: GithubProbeOutcome::WorkflowRan,
        evidence: &[],
    }],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const YAML_SERVICE_PARSER: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-yaml-service-parser",
    repository: "kjanat/actionlint-rs",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-hash-directly-after-flow-sequence.yml",
            github_run_id: 48019676923,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-colon-space-in-flow-plain-scalar.yml",
            github_run_id: 48019676829,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-bare-exclamation-tag.yml",
            github_run_id: 48019676893,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-flow-implicit-key-spanning-lines.yml",
            github_run_id: 48019672422,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-question-mark-in-flow-plain-scalar.yml",
            github_run_id: 48019674535,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-block-scalar-indentation-zero.yml",
            github_run_id: 48019670677,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-yaml-version-1-2-directive.yml",
            github_run_id: 48019668652,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-unknown-key-at-workflow-root.yml",
            github_run_id: 48019666809,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-leading-document-end-marker.yml",
            github_run_id: 48019664823,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-escaped-slash-in-double-quotes.yml",
            github_run_id: 48019662883,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-anchor-name-with-dot.yml",
            github_run_id: 48019660485,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-colon-at-flow-plain-scalar-start.yml",
            github_run_id: 48019658362,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-unknown-directive.yml",
            github_run_id: 48019653240,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-value-indicator-without-key.yml",
            github_run_id: 48019656116,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-tab-before-comment-line.yml",
            github_run_id: 48019651497,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-tab-after-sequence-dash.yml",
            github_run_id: 48019649927,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const ACTION_MANIFEST_NESTING_DEPTH: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-action-manifest-nesting-depth",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-action-manifest-nested-6-levels.yml",
            github_run_id: 48323976074,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: INSERTED_MAPPING_IN_AN_ACTION_MANIFEST,
        },
        GithubProbeRun {
            workflow_file: "probe-action-manifest-nested-99-levels.yml",
            github_run_id: 48323975987,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: INSERTED_MAPPING_IN_AN_ACTION_MANIFEST,
        },
        GithubProbeRun {
            workflow_file: "probe-action-manifest-nested-100-levels.yml",
            github_run_id: 48323975955,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: INSERTED_MAPPING_IN_AN_ACTION_MANIFEST,
        },
        GithubProbeRun {
            workflow_file: "probe-action-manifest-nested-101-levels.yml",
            github_run_id: 48323976711,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[
                (
                    Severity::Error,
                    "syntax-check/inserted-collection-not-expected-in-action-manifest",
                ),
                (
                    Severity::Error,
                    "syntax-check/template-limit-exceeded-in-action-manifest",
                ),
            ],
        },
    ],
    files_without_a_run: &[
        "probe-action-manifest-nested-100-levels-action/action.yml",
        "probe-action-manifest-nested-101-levels-action/action.yml",
        "probe-action-manifest-nested-6-levels-action/action.yml",
        "probe-action-manifest-nested-99-levels-action/action.yml",
    ],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const ACTION_MANIFEST_NESTING_DEPTH_UNDER_AN_UNKNOWN_KEY: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-action-manifest-nesting-depth-under-an-unknown-key",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-unknown-key-nested-6-levels.yml",
            github_run_id: 48324322895,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(Severity::Warning, "syntax-check/ignored-unknown-key")],
        },
        GithubProbeRun {
            workflow_file: "probe-unknown-key-nested-99-levels.yml",
            github_run_id: 48324322780,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(Severity::Warning, "syntax-check/ignored-unknown-key")],
        },
        GithubProbeRun {
            workflow_file: "probe-unknown-key-nested-100-levels.yml",
            github_run_id: 48324322961,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(Severity::Warning, "syntax-check/ignored-unknown-key")],
        },
        GithubProbeRun {
            workflow_file: "probe-unknown-key-nested-101-levels.yml",
            github_run_id: 48324323085,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[
                (
                    Severity::Error,
                    "syntax-check/template-limit-exceeded-in-action-manifest",
                ),
                (Severity::Warning, "syntax-check/ignored-unknown-key"),
            ],
        },
    ],
    files_without_a_run: &[
        "probe-unknown-key-nested-100-levels-action/action.yml",
        "probe-unknown-key-nested-101-levels-action/action.yml",
        "probe-unknown-key-nested-6-levels-action/action.yml",
        "probe-unknown-key-nested-99-levels-action/action.yml",
    ],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const ANNOTATION_COLUMNS_ON_SEVERAL_LINES: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-annotation-columns-on-several-lines",
    repository: "kjanat/action-ref-lab",
    runs: &[GithubProbeRun {
        workflow_file: "probe-annotation-columns-on-several-lines.yml",
        github_run_id: 48191367214,
        outcome: GithubProbeOutcome::WorkflowRan,
        evidence: &[],
    }],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const ANNOTATION_COUNT_LIMITS: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-annotation-count-limits",
    repository: "kjanat/action-ref-lab",
    runs: &[GithubProbeRun {
        workflow_file: "probe-annotation-count-limits.yml",
        github_run_id: 48278826144,
        outcome: GithubProbeOutcome::WorkflowRan,
        evidence: &[],
    }],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const ANNOTATION_FROM_THE_GITHUB_FORMAT: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-annotation-from-the-github-format",
    repository: "kjanat/action-ref-lab",
    runs: &[GithubProbeRun {
        workflow_file: "probe-annotation-from-the-github-format.yml",
        github_run_id: 48194714816,
        outcome: GithubProbeOutcome::WorkflowRan,
        evidence: &[],
    }],
    files_without_a_run: &["probe-annotation-from-the-github-format.txt"],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const ANNOTATION_WORDING: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-annotation-wording",
    repository: "kjanat/action-ref-lab",
    runs: &[GithubProbeRun {
        workflow_file: "probe-annotation-wording.yml",
        github_run_id: 48191886103,
        outcome: GithubProbeOutcome::WorkflowRan,
        evidence: &[],
    }],
    files_without_a_run: &["probe-annotation-wording.txt"],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const ANNOTATION_WORDING_IN_ONE_PARAGRAPH: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-annotation-wording-in-one-paragraph",
    repository: "kjanat/action-ref-lab",
    runs: &[GithubProbeRun {
        workflow_file: "probe-annotation-wording-in-one-paragraph.yml",
        github_run_id: 48192964751,
        outcome: GithubProbeOutcome::WorkflowRan,
        evidence: &[],
    }],
    files_without_a_run: &["probe-annotation-wording-in-one-paragraph.txt"],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const CACHE_MODE_OPERATIONS: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-cache-mode-operations",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-cache-save-without-cache-mode.yml",
            github_run_id: 48326279506,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-cache-save-under-read-cache-mode.yml",
            github_run_id: 48326279161,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "cache-operation/cache-operation-blocked-by-cache-mode",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-cache-restore-under-write-only-cache-mode.yml",
            github_run_id: 48326279487,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "cache-operation/cache-operation-blocked-by-cache-mode",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-cache-under-none-cache-mode.yml",
            github_run_id: 48326279226,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(
                Severity::Warning,
                "cache-operation/cache-operation-blocked-by-cache-mode",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-caller-read-cache-mode-calls-a-saving-workflow.yml",
            github_run_id: 48326279522,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-caller-read-cache-mode-calls-a-write-cache-mode-job.yml",
            github_run_id: 48326279366,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[(
                Severity::Error,
                "workflow-call/called-workflow-requests-more-cache-access",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-caller-read-cache-mode-calls-a-job-calling-a-write-cache-mode-job.yml",
            github_run_id: 48326279348,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[],
        },
    ],
    files_without_a_run: &[
        "reusable-cache-save-without-cache-mode.yml",
        "reusable-calling-a-write-cache-mode-job.yml",
        "reusable-write-cache-mode-job.yml",
    ],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const CONCURRENCY_QUEUE_MAX_WITH_CANCEL_IN_PROGRESS_FROM_AN_EXPRESSION: ProbeDirectory =
    ProbeDirectory {
        name: "2026-12-09-concurrency-queue-max-with-cancel-in-progress-from-an-expression",
        repository: "kjanat/action-ref-lab",
        runs: &[
            GithubProbeRun {
                workflow_file: "probe-cancel-in-progress-true-from-an-expression-with-queue-max.yml",
                github_run_id: 48323965210,
                outcome: GithubProbeOutcome::RunFailedAtStartup,
                evidence: &[(
                    Severity::Error,
                    "concurrency-group/queue-maximum-with-cancel-in-progress-in-expression",
                )],
            },
            GithubProbeRun {
                workflow_file: "probe-control-cancel-in-progress-false-from-an-expression-with-queue-max.yml",
                github_run_id: 48323965177,
                outcome: GithubProbeOutcome::WorkflowRan,
                evidence: &[],
            },
            GithubProbeRun {
                workflow_file: "probe-whole-concurrency-expression-with-queue-max-and-cancel-in-progress-true.yml",
                github_run_id: 48323965175,
                outcome: GithubProbeOutcome::RunFailedAtStartup,
                evidence: &[(
                    Severity::Error,
                    "concurrency-group/queue-maximum-with-cancel-in-progress-in-expression",
                )],
            },
        ],
        files_without_a_run: &[],
        loaded_and_not_triggered: &[],
        pushed_elsewhere: &[],
        symbolic_links: &[],
    };

const DOCKER_IMAGE_REFERENCE: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-docker-image-reference",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-control.yml",
            github_run_id: 48326236496,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-empty-tag.yml",
            github_run_id: 48326236515,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[(Severity::Error, "uses-reference/empty-docker-image-tag")],
        },
        GithubProbeRun {
            workflow_file: "probe-percent-in-image-name.yml",
            github_run_id: 48326236505,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[(
                Severity::Error,
                "uses-reference/character-not-allowed-in-docker-image",
            )],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const EMPTY_INSERTED_KEY_OUTSIDE_THE_WORKFLOW_ENV: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-empty-inserted-key-outside-the-workflow-env",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-control.yml",
            github_run_id: 48326232650,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-empty-inserted-key-in-job-env.yml",
            github_run_id: 48326233042,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[(
                Severity::Error,
                "inserted-mapping/empty-key-in-inserted-mapping",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-empty-inserted-key-in-step-env.yml",
            github_run_id: 48326233111,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(
                Severity::Error,
                "inserted-mapping/empty-key-in-inserted-mapping",
            )],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const EXPRESSION_IN_STRUCTURAL_POSITION: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-expression-in-structural-position",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-expression-as-defaults.yml",
            github_run_id: 48312775335,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-expression-as-event-configuration.yml",
            github_run_id: 48312757284,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-expression-as-job-outputs.yml",
            github_run_id: 48312760541,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-expression-as-job.yml",
            github_run_id: 48312763471,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-expression-as-schedule-entry.yml",
            github_run_id: 48312765860,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-expression-as-step.yml",
            github_run_id: 48312768009,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-expression-as-workflow-dispatch-input.yml",
            github_run_id: 48312770602,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-string-as-event-configuration.yml",
            github_run_id: 48312773149,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const GO_SYNTAX_FINDINGS_WITHOUT_A_RUST_COUNTERPART: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-go-syntax-findings-without-a-rust-counterpart",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-control.yml",
            github_run_id: 48311707743,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-empty-run-name.yml",
            github_run_id: 48311706949,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-empty-strategy.yml",
            github_run_id: 48311699471,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-flow-mapping-key-with-colon-and-no-value.yml",
            github_run_id: 48311699240,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-needs-repeating-a-job-in-other-case.yml",
            github_run_id: 48311699174,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-timeout-minutes-infinity.yml",
            github_run_id: 48311699330,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-insert-with-empty-key.yml",
            github_run_id: 48311699329,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-max-parallel-above-32-bits.yml",
            github_run_id: 48311689649,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-max-parallel-hexadecimal-above-32-bits.yml",
            github_run_id: 48311692154,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-max-parallel-infinity.yml",
            github_run_id: 48311694364,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-insert-repeating-a-literal-key.yml",
            github_run_id: 48311696500,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const INSERT_EXPRESSION_UNDER_CALL_WITH: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-insert-expression-under-call-with",
    repository: "kjanat/action-ref-lab",
    runs: &[GithubProbeRun {
        workflow_file: "probe-insert-expression-under-call-with.yml",
        github_run_id: 48335243017,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        evidence: &[(Severity::Error, "syntax-check/expression-not-allowed")],
    }],
    files_without_a_run: &["reusable-greeting.yml"],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const INSERT_REPEATING_A_LITERAL_KEY_WHERE_A_MAPPING_IS_ALLOWED: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-insert-repeating-a-literal-key-where-a-mapping-is-allowed",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-control-insert-a-new-with-key.yml",
            github_run_id: 48330164755,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "syntax-check/expression-not-allowed")],
        },
        GithubProbeRun {
            workflow_file: "probe-insert-repeating-a-literal-with-key.yml",
            github_run_id: 48330161331,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "syntax-check/expression-not-allowed")],
        },
    ],
    files_without_a_run: &["reusable-greeting.yml"],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const INSERT_REPEATING_A_LITERAL_KEY_WHERE_THE_VALUE_IS_ANY: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-insert-repeating-a-literal-key-where-the-value-is-any",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-matrix-insert-a-new-axis.yml",
            github_run_id: 48331007198,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-matrix-insert-repeating-an-axis.yml",
            github_run_id: 48331007202,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[(Severity::Error, "syntax-check/inserted-key-repeats-a-key")],
        },
        GithubProbeRun {
            workflow_file: "probe-strategy-insert-max-parallel.yml",
            github_run_id: 48331006818,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-strategy-insert-repeating-fail-fast.yml",
            github_run_id: 48331007052,
            outcome: GithubProbeOutcome::RunFailedAtStartup,
            evidence: &[(Severity::Error, "syntax-check/inserted-key-repeats-a-key")],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-insert-with-a-mapping-value-in-container-env",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-insert-expression-in-container-action-env.yml",
            github_run_id: 48330753229,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[CONTAINER_ACTION_ON_UBUNTU_SLIM],
        },
        GithubProbeRun {
            workflow_file: "probe-insert-expression-in-job-container-env.yml",
            github_run_id: 48330753680,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[CONTAINER_ON_UBUNTU_SLIM],
        },
        GithubProbeRun {
            workflow_file: "probe-insert-mapping-in-container-action-env.yml",
            github_run_id: 48330753408,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[
                CONTAINER_ACTION_ON_UBUNTU_SLIM,
                (
                    Severity::Error,
                    "syntax-check/inserted-collection-not-expected-in-action-manifest",
                ),
            ],
        },
        GithubProbeRun {
            workflow_file: "probe-insert-mapping-in-job-container-env.yml",
            github_run_id: 48330744547,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[
                (
                    Severity::Error,
                    "syntax-check/inserted-collection-not-expected",
                ),
                CONTAINER_ON_UBUNTU_SLIM,
            ],
        },
        GithubProbeRun {
            workflow_file: "probe-insert-mapping-in-service-env.yml",
            github_run_id: 48330748685,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[
                (
                    Severity::Error,
                    "syntax-check/inserted-collection-not-expected",
                ),
                CONTAINER_ON_UBUNTU_SLIM,
            ],
        },
    ],
    files_without_a_run: &[
        "probe-insert-expression-in-container-action-env-action/action.yml",
        "probe-insert-mapping-in-container-action-env-action/action.yml",
    ],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const INSERT_WITH_A_MAPPING_VALUE_IN_ENV: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-insert-with-a-mapping-value-in-env",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-insert-expression-in-action-step-env.yml",
            github_run_id: 48326967661,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-insert-mapping-in-action-step-with.yml",
            github_run_id: 48326967721,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: INSERTED_MAPPING_IN_AN_ACTION_MANIFEST,
        },
        GithubProbeRun {
            workflow_file: "probe-insert-mapping-in-job-env.yml",
            github_run_id: 48326959648,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-insert-mapping-in-workflow-step-env.yml",
            github_run_id: 48326963030,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            )],
        },
    ],
    files_without_a_run: &[
        "probe-insert-expression-in-action-step-env-action/action.yml",
        "probe-insert-mapping-in-action-step-with-action/action.yml",
    ],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-insert-with-a-mapping-value-in-workflow-env-and-step-with",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-insert-expression-in-workflow-env.yml",
            github_run_id: 48333675181,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-insert-expression-in-workflow-step-with.yml",
            github_run_id: 48333675223,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-insert-mapping-in-workflow-env.yml",
            github_run_id: 48333671664,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-insert-mapping-in-workflow-step-with.yml",
            github_run_id: 48333668132,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            )],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-insert-with-a-sequence-value-in-env",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-control-insert-expression-in-action-step-env.yml",
            github_run_id: 48334686414,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-control-insert-expression-in-workflow-step-env.yml",
            github_run_id: 48334686527,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-insert-sequence-in-action-step-env.yml",
            github_run_id: 48334686377,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(
                Severity::Error,
                "syntax-check/inserted-collection-not-expected-in-action-manifest",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-insert-sequence-in-workflow-step-env.yml",
            github_run_id: 48334683746,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            )],
        },
    ],
    files_without_a_run: &[
        "probe-control-insert-expression-in-action-step-env-action/action.yml",
        "probe-insert-sequence-in-action-step-env-action/action.yml",
    ],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const INVALID_SHELL_OPTION: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-invalid-shell-option",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-bash-long-option-after-short-option.yml",
            github_run_id: 48307322249,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(
                Severity::Error,
                "shell-name/long-shell-option-after-short-option",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-bash-set-option-value-with-dash-in-defaults.yml",
            github_run_id: 48307322343,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(Severity::Error, "shell-name/invalid-shell-option-value")],
        },
        GithubProbeRun {
            workflow_file: "probe-bash-set-option-value-with-dash.yml",
            github_run_id: 48307322294,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(Severity::Error, "shell-name/invalid-shell-option-value")],
        },
        GithubProbeRun {
            workflow_file: "probe-bash-unknown-long-option.yml",
            github_run_id: 48307322201,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(Severity::Error, "shell-name/unknown-shell-option")],
        },
        GithubProbeRun {
            workflow_file: "probe-bash-unknown-shopt-option.yml",
            github_run_id: 48307322276,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(Severity::Error, "shell-name/invalid-shell-option-value")],
        },
        GithubProbeRun {
            workflow_file: "probe-bash-unknown-short-option.yml",
            github_run_id: 48307322284,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(Severity::Error, "shell-name/unknown-shell-option")],
        },
        GithubProbeRun {
            workflow_file: "probe-bash-valid-options.yml",
            github_run_id: 48307322250,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const JOB_USES_FORMS: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-job-uses-forms",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-job-uses-builtin-name.yml",
            github_run_id: 48312818464,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-job-uses-container-image.yml",
            github_run_id: 48312820591,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-job-uses-whitespace-in-repository-path.yml",
            github_run_id: 48312822488,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const LOCAL_ACTION_PATH_CASE: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-local-action-path-case",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-local-action-case-differs-on-ubuntu.yml",
            github_run_id: 48324342250,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(
                Severity::Error,
                "missing-local-action/local-action-directory-case-differs",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-local-action-case-differs-on-windows.yml",
            github_run_id: 48324341975,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-local-action-case-matches-on-ubuntu.yml",
            github_run_id: 48324342242,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-local-action-case-matches-on-windows.yml",
            github_run_id: 48324342254,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
    ],
    files_without_a_run: &["README.md", "probe-case-action/action.yml"],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[(
        "probe-case-action/action.yml",
        "probe-case-action/action.yml",
    )],
    symbolic_links: &[],
};

const MAX_PARALLEL_RANGE: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-max-parallel-range",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-control.yml",
            github_run_id: 48326249637,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-max-parallel-above-31-bits.yml",
            github_run_id: 48326243455,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "numeric-values/max-parallel-out-of-range")],
        },
        GithubProbeRun {
            workflow_file: "probe-max-parallel-largest-32-bit-value.yml",
            github_run_id: 48326246574,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "numeric-values/max-parallel-out-of-range")],
        },
        GithubProbeRun {
            workflow_file: "probe-max-parallel-negative-above-32-bits.yml",
            github_run_id: 48326234283,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "numeric-values/max-parallel-out-of-range")],
        },
        GithubProbeRun {
            workflow_file: "probe-max-parallel-negative-infinity.yml",
            github_run_id: 48326237300,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "numeric-values/max-parallel-out-of-range")],
        },
        GithubProbeRun {
            workflow_file: "probe-max-parallel-not-a-number.yml",
            github_run_id: 48326240551,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "numeric-values/max-parallel-out-of-range")],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const SHELL_OPTION_WITHOUT_ITS_VALUE: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-shell-option-without-its-value",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-bash-script-path-as-set-option-value.yml",
            github_run_id: 48315174975,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(Severity::Error, "shell-name/invalid-shell-option-value")],
        },
        GithubProbeRun {
            workflow_file: "probe-bash-set-option-after-the-script-path.yml",
            github_run_id: 48315174988,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[(Severity::Error, "shell-name/missing-shell-option-value")],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const SYMBOLIC_LINK_IN_THE_WORKFLOWS_DIRECTORY: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-symbolic-link-in-the-workflows-directory",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-control.yml",
            github_run_id: 48313705999,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-symbolic-link.yml",
            github_run_id: 48313702754,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(
                Severity::Error,
                "symbolic-link-workflow/workflow-file-is-symbolic-link",
            )],
        },
    ],
    files_without_a_run: &["README.md", "target-of-the-symbolic-link.yml"],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[(
        "target-of-the-symbolic-link.yml",
        "workflow-sources/target-of-the-symbolic-link.yml",
    )],
    symbolic_links: &[("probe-symbolic-link.yml", "target-of-the-symbolic-link.yml")],
};

const UNRESOLVABLE_REPOSITORY_REFERENCES: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-unresolvable-repository-references",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-step-uses-builtin-name-with-ref.yml",
            github_run_id: 48312792227,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[(
                Severity::Error,
                "uses-reference/unresolvable-repository-reference",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-step-uses-builtin-name.yml",
            github_run_id: 48312788730,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "syntax-check/invalid-uses-reference")],
        },
        GithubProbeRun {
            workflow_file: "probe-step-uses-path-leaving-the-repository.yml",
            github_run_id: 48312792283,
            outcome: GithubProbeOutcome::StepFailed,
            evidence: &[(
                Severity::Error,
                "missing-local-action/local-action-before-checkout",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-uses-colon-in-repository-path.yml",
            github_run_id: 48312792220,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[(
                Severity::Error,
                "uses-reference/unresolvable-repository-reference",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-uses-dot-segment-in-repository-path.yml",
            github_run_id: 48312792372,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[(
                Severity::Error,
                "uses-reference/unresolvable-repository-reference",
            )],
        },
        GithubProbeRun {
            workflow_file: "probe-uses-whitespace-in-git-ref.yml",
            github_run_id: 48312792196,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[(
                Severity::Error,
                "uses-reference/unresolvable-repository-reference",
            )],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const WORKFLOW_ENV_IN_A_CALLED_WORKFLOW: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-workflow-env-in-a-called-workflow",
    repository: "kjanat/action-ref-lab",
    runs: &[GithubProbeRun {
        workflow_file: "probe-workflow-env-in-a-called-workflow.yml",
        github_run_id: 48316837617,
        outcome: GithubProbeOutcome::WorkflowRan,
        evidence: &[],
    }],
    files_without_a_run: &["probe-workflow-env-in-a-called-workflow-callee.yml"],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const WORKFLOW_NAME_FROM_A_LITERAL_EXPRESSION: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-workflow-name-from-a-literal-expression",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-control.yml",
            github_run_id: 48326958169,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-workflow-name-from-a-literal-expression.yml",
            github_run_id: 48326958374,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const YAML_ANCHOR_PLUS_AND_BYTE_ORDER_MARK: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-yaml-anchor-plus-and-byte-order-mark",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-anchor-name-with-plus.yml",
            github_run_id: 48310606447,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[],
        },
        GithubProbeRun {
            workflow_file: "probe-byte-order-mark-before-the-first-key.yml",
            github_run_id: 48310609151,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const SARIF_HELP_TEXT_PLACEMENT: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-sarif-help-text-placement",
    repository: "kjanat/action-ref-lab",
    runs: &[],
    files_without_a_run: &["sarif-help-text-placement.sarif"],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const CONTAINERS_ON_UBUNTU_SLIM: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-containers-on-ubuntu-slim",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-job-container-on-ubuntu-slim.yml",
            github_run_id: 48386243872,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[CONTAINER_ON_UBUNTU_SLIM],
        },
        GithubProbeRun {
            workflow_file: "probe-service-container-on-ubuntu-slim.yml",
            github_run_id: 48386243919,
            outcome: GithubProbeOutcome::JobFailedBeforeItsSteps,
            evidence: &[CONTAINER_ON_UBUNTU_SLIM],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const FILTER_PATTERN_BACKSLASH_BEFORE_LETTER: ProbeDirectory = ProbeDirectory {
    name: "2026-12-08-filter-pattern-backslash-before-letter",
    repository: "kjanat/action-ref-lab",
    runs: &[GithubProbeRun {
        workflow_file: "probe-branch-filter-backslash-before-letter-control.yml",
        github_run_id: 48386278180,
        outcome: GithubProbeOutcome::WorkflowRan,
        evidence: &[],
    }],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[LoadedAndNotTriggered {
        workflow_file: "probe-branch-filter-backslash-before-letter.yml",
        control_run: 48386278180,
    }],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const WORKFLOW_FILE_WITHOUT_A_YAML_DOCUMENT: ProbeDirectory = ProbeDirectory {
    name: "2026-12-09-workflow-file-without-a-yaml-document",
    repository: "kjanat/action-ref-lab",
    runs: &[
        GithubProbeRun {
            workflow_file: "probe-empty-workflow-file.yml",
            github_run_id: 48389530051,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "syntax-check/no-yaml-document")],
        },
        GithubProbeRun {
            workflow_file: "probe-workflow-file-with-only-a-comment.yml",
            github_run_id: 48389526706,
            outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
            evidence: &[(Severity::Error, "syntax-check/no-yaml-document")],
        },
        GithubProbeRun {
            workflow_file: "probe-workflow-file-without-a-yaml-document-control.yml",
            github_run_id: 48389534019,
            outcome: GithubProbeOutcome::WorkflowRan,
            evidence: &[],
        },
    ],
    files_without_a_run: &[],
    loaded_and_not_triggered: &[],
    pushed_elsewhere: &[],
    symbolic_links: &[],
};

const PROBE_DIRECTORIES: [&ProbeDirectory; 59] = [
    &ANCHORS_AND_EVENTS,
    &EVENT_KEYS_AND_CACHE_MODE,
    &GO_COMPARISON,
    &INPUT_DEFAULT_ORDER,
    &LOAD_TIME_RULES,
    &LOAD_TIME_VALUES,
    &REUSABLE_WORKFLOW_CALL_CONTRACTS,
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
fn the_pipeline_fails_the_call_contracts_github_did() {
    assert_the_pipeline_agrees_with_github(&REUSABLE_WORKFLOW_CALL_CONTRACTS);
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
