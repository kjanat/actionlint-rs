use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

use actionlint::CheckEnvironment;
use actionlint::CheckSettings;
use actionlint::check_paths;
use actionlint::host::GitError;
use actionlint::host::GitFileMode;
use actionlint::host::GitIgnoreFileMatches;
use actionlint::host::GitListedFile;
use actionlint::host::GitRecordedMode;
use actionlint::host::GitRepository;
use actionlint::host::GitWorkingTreeListing;
use actionlint::memory::InMemoryFileSystem;
use actionlint::memory::InMemoryRemoteRepositoryFiles;
use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_linter::completion::evaluation_point_of;
use actionlint_linter::external::LoaderThatReportsEachPluginAsUnavailable;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::EvaluationPoint;
use actionlint_project_model::Project;
use actionlint_project_model::RemoteFileLocation;
use actionlint_project_model::RemoteRepository;
use actionlint_project_model::RemoteRepositoryHost;
use actionlint_project_model::RemoteRevision;
use actionlint_project_model::RepositoryFileScope;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::cancellation::AnalysisCancellation;

/// What GitHub did with a probe file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GithubVerdict {
    RejectedAtLoad,
    RunFailedAtStartup,
    RunFailedBeforeAnyJobRan,
    JobFailedBeforeItsSteps,
    StepFailed,
    RunCancelledWhileItsJobWaitedForARunner,
    /// The job never started, and GitHub cancelled it when it passed its time limit.
    RunCancelledWhileItsJobNeverStarted,
    /// `if: ${{ false }}` skipped the only job, and the run ended as skipped.
    LoadedAndSkippedItsOnlyJob,
    /// `if: ${{ false }}` skipped the first job, GitHub skipped the jobs that need it, and the run
    /// ended as skipped.
    LoadedAndSkippedEveryJob,
    /// A step of the probe runs `exit 1` to fail.
    StepFailedOnItsOwnExitCommand,
    Ran,
    /// The run succeeded because `if: ${{ false }}` skipped the job or step that fails.
    RanAndSkippedTheFailingStepOrJob,
    /// GitHub said "Required runner group 'default' not found". The repository of the probe has no
    /// runner group of that name.
    JobFailedOnARunnerGroupTheProbeRepositoryLacks,
    /// GitHub loaded the file, and its trigger started no run.
    LoadedWithoutARun,
    /// GitHub loaded the file and failed the run at startup with "`snapshot` is not supported for
    /// personal repositories.". The probe repository belongs to a person.
    RunFailedAtStartupOnASnapshotThePersonalProbeRepositoryCannotTake,
    /// GitHub loaded the file, and its job still waits in the queue for a runner.
    RunQueuedWhileItsJobWaitsForARunner,
    /// GitHub ran the script, and the script failed on its own check of the shell that ran it.
    ScriptFailedItsOwnCheckOfItsShell,
}

/// A probe file and what GitHub did with it.
struct ProbeFile {
    file: &'static str,
    github_verdict: GithubVerdict,
    required_findings: &'static [(Severity, &'static str)],
    findings_github_contradicts: &'static [(Severity, &'static str)],
}

impl ProbeFile {
    const fn new(file: &'static str, github_verdict: GithubVerdict) -> Self {
        Self {
            file,
            github_verdict,
            required_findings: &[],
            findings_github_contradicts: &[],
        }
    }

    const fn with_findings_github_contradicts(
        self,
        findings_github_contradicts: &'static [(Severity, &'static str)],
    ) -> Self {
        Self {
            findings_github_contradicts,
            ..self
        }
    }

    const fn with_required_findings(
        self,
        required_findings: &'static [(Severity, &'static str)],
    ) -> Self {
        Self {
            required_findings,
            ..self
        }
    }
}

struct ProbeDirectory {
    name: &'static str,
    probe_files: &'static [ProbeFile],
    files_outside_the_workflows_directory: &'static [(&'static str, &'static str)],
    symbolic_links: &'static [(&'static str, &'static str)],
    branch_on_github: Option<&'static str>,
}

impl ProbeDirectory {
    const fn new(name: &'static str, probe_files: &'static [ProbeFile]) -> Self {
        Self {
            name,
            probe_files,
            files_outside_the_workflows_directory: &[],
            symbolic_links: &[],
            branch_on_github: None,
        }
    }

    /// Each pair names a file of the directory and its path in the repository on GitHub.
    const fn with_files_outside_the_workflows_directory(
        self,
        files_outside_the_workflows_directory: &'static [(&'static str, &'static str)],
    ) -> Self {
        Self {
            files_outside_the_workflows_directory,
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

    /// A probe that names the probe repository on GitHub with this branch reads the files of the
    /// directory.
    const fn with_branch_on_github(self, branch: &'static str) -> Self {
        Self {
            branch_on_github: Some(branch),
            ..self
        }
    }

    fn repository_path(&self, file: &str) -> String {
        self.files_outside_the_workflows_directory
            .iter()
            .find(|(probe_file, _)| *probe_file == file)
            .map_or_else(
                || format!(".github/workflows/{file}"),
                |(_, repository_path)| (*repository_path).to_owned(),
            )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum RunVerdict {
    FailsAtLoad,
    FailsAtStartup,
    FailsWhenItsStepOrJobIsReached,
    Runs,
}

#[derive(Debug, PartialEq, Eq)]
struct ComparedVerdict {
    file: &'static str,
    run_verdict: RunVerdict,
    missing_findings: Vec<(Severity, &'static str)>,
    findings_github_contradicts: Vec<(Severity, &'static str)>,
}

const PROBE_REPOSITORY: &str = "probe-repository";

const PROBE_REPOSITORY_ON_GITHUB: (&str, &str) = ("kjanat", "action-ref-lab");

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

/// A finding that the pipeline reported for a probe file, and where GitHub reads its place when
/// it rejects it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ReportedFinding {
    severity: Severity,
    code: String,
    github_rejection: Option<GithubRejection>,
    evaluation_point: Option<EvaluationPoint>,
}

fn findings_by_probe_file(
    directory: &ProbeDirectory,
) -> BTreeMap<String, BTreeSet<ReportedFinding>> {
    let files = files_of_probe_directory(directory.name);
    let mut pushed: Vec<(String, String, &str, GitFileMode)> = files
        .iter()
        .map(|(file, text)| {
            (
                file.clone(),
                directory.repository_path(file),
                text.as_str(),
                GitFileMode::RegularFile,
            )
        })
        .collect();
    for (link, target) in directory.symbolic_links {
        let (_, text) = files.iter().find(|(file, _)| file == target).unwrap();
        pushed.push((
            (*link).to_owned(),
            directory.repository_path(link),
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
    let remote =
        directory
            .branch_on_github
            .map_or_else(InMemoryRemoteRepositoryFiles::new, |branch| {
                let (owner, name) = PROBE_REPOSITORY_ON_GITHUB;
                let revision = RemoteRevision {
                    repository: RemoteRepository {
                        host: RemoteRepositoryHost::GitHubDotCom,
                        owner: owner.to_owned(),
                        name: name.to_owned(),
                    },
                    git_ref: branch.to_owned(),
                };
                pushed.iter().fold(
                    InMemoryRemoteRepositoryFiles::new(),
                    |remote, (_, repository_path, text, _)| {
                        remote.with_file(
                            &RemoteFileLocation {
                                revision: revision.clone(),
                                path: repository_path.clone(),
                            },
                            *text,
                        )
                    },
                )
            });
    let environment = CheckEnvironment {
        file_system: &file_system,
        git: &git,
        platform_cache_directory: Some(PathBuf::from("/cache")),
        remote_files: &|_, _| Box::new(remote.clone()),
        external_rule_provider_loader: &LoaderThatReportsEachPluginAsUnavailable,
        repository_file_scope: RepositoryFileScope::WholeRepository,
    };
    let checked = check_paths(
        &environment,
        &[PathBuf::from(PROBE_REPOSITORY)],
        &CheckSettings::default(),
        &AnalysisCancellation::never_cancelled(),
    )
    .unwrap();
    let mut findings: BTreeMap<String, BTreeSet<ReportedFinding>> = BTreeMap::new();
    for checked in &checked {
        let documents_each_run_reads = documents_each_run_reads(&checked.project);
        for diagnostic in &checked.analysis.diagnostics {
            let sources: BTreeSet<SourceId> = match diagnostic.reported_through() {
                [] => BTreeSet::from([diagnostic.origin().source]),
                calls => calls.iter().map(|call| call.source).collect(),
            };
            let files: BTreeSet<&str> = documents_each_run_reads
                .iter()
                .filter(|(_, reached)| !reached.is_disjoint(&sources))
                .filter_map(|(source, _)| checked.project.source(*source))
                .filter_map(|source| probe_file_of.get(source.name()).copied())
                .collect();
            for file in files {
                findings
                    .entry(file.to_owned())
                    .or_default()
                    .insert(ReportedFinding {
                        severity: diagnostic.severity(),
                        code: format!("{}/{}", diagnostic.rule(), diagnostic.code()),
                        github_rejection: diagnostic.github_rejection(),
                        evaluation_point: evaluation_point_of(&checked.project, diagnostic),
                    });
            }
        }
    }
    findings
}

fn run_verdict_of_a_finding(finding: &ReportedFinding) -> RunVerdict {
    match finding.evaluation_point {
        Some(EvaluationPoint::WorkflowLoad) => match finding.github_rejection {
            Some(GithubRejection::WhenGithubLoadsTheFile) => RunVerdict::FailsAtLoad,
            Some(GithubRejection::WhereGithubEvaluatesThePlace) | None => {
                RunVerdict::FailsAtStartup
            }
        },
        Some(
            EvaluationPoint::ActionLoadAtTheUsingStep
            | EvaluationPoint::JobSetUp
            | EvaluationPoint::StepEnvironmentOrCondition
            | EvaluationPoint::StepRun,
        ) => RunVerdict::FailsWhenItsStepOrJobIsReached,
        None => RunVerdict::Runs,
    }
}

fn run_verdict_of_the_pipeline(reported: &BTreeSet<ReportedFinding>) -> RunVerdict {
    reported
        .iter()
        .map(run_verdict_of_a_finding)
        .min()
        .unwrap_or(RunVerdict::Runs)
}

fn run_verdict_of_github(verdict: GithubVerdict) -> RunVerdict {
    match verdict {
        GithubVerdict::RejectedAtLoad => RunVerdict::FailsAtLoad,
        GithubVerdict::RunFailedAtStartup | GithubVerdict::RunFailedBeforeAnyJobRan => {
            RunVerdict::FailsAtStartup
        }
        GithubVerdict::JobFailedBeforeItsSteps | GithubVerdict::StepFailed => {
            RunVerdict::FailsWhenItsStepOrJobIsReached
        }
        GithubVerdict::RanAndSkippedTheFailingStepOrJob
        | GithubVerdict::RunCancelledWhileItsJobWaitedForARunner
        | GithubVerdict::RunCancelledWhileItsJobNeverStarted
        | GithubVerdict::LoadedAndSkippedItsOnlyJob
        | GithubVerdict::LoadedAndSkippedEveryJob
        | GithubVerdict::StepFailedOnItsOwnExitCommand
        | GithubVerdict::Ran
        | GithubVerdict::JobFailedOnARunnerGroupTheProbeRepositoryLacks
        | GithubVerdict::LoadedWithoutARun
        | GithubVerdict::RunFailedAtStartupOnASnapshotThePersonalProbeRepositoryCannotTake
        | GithubVerdict::RunQueuedWhileItsJobWaitsForARunner
        | GithubVerdict::ScriptFailedItsOwnCheckOfItsShell => RunVerdict::Runs,
    }
}

fn assert_the_pipeline_agrees_with_github(directory: &ProbeDirectory) {
    let findings = findings_by_probe_file(directory);
    let nothing_reported = BTreeSet::new();
    let (actual, expected): (Vec<ComparedVerdict>, Vec<ComparedVerdict>) = directory
        .probe_files
        .iter()
        .map(|probe| {
            let reported = findings.get(probe.file).unwrap_or(&nothing_reported);
            let missing_findings = probe
                .required_findings
                .iter()
                .filter(|(severity, code)| {
                    !reported
                        .iter()
                        .any(|finding| finding.severity == *severity && finding.code == *code)
                })
                .copied()
                .collect();
            let findings_github_contradicts = probe
                .findings_github_contradicts
                .iter()
                .filter(|(severity, code)| {
                    reported
                        .iter()
                        .any(|finding| finding.severity == *severity && finding.code == *code)
                })
                .copied()
                .collect();
            (
                ComparedVerdict {
                    file: probe.file,
                    run_verdict: run_verdict_of_the_pipeline(reported),
                    missing_findings,
                    findings_github_contradicts,
                },
                ComparedVerdict {
                    file: probe.file,
                    run_verdict: run_verdict_of_github(probe.github_verdict),
                    missing_findings: Vec::new(),
                    findings_github_contradicts: Vec::new(),
                },
            )
        })
        .unzip();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

const INSERTED_MAPPING_IN_AN_ACTION_MANIFEST: &[(Severity, &str)] = &[(
    Severity::Error,
    "syntax-check/inserted-collection-not-expected",
)];

const CONTAINER_ACTION_ON_UBUNTU_SLIM: (Severity, &str) = (
    Severity::Error,
    "container-action-runner/container-action-on-runner-without-docker-daemon",
);

const CONTAINER_ON_UBUNTU_SLIM: (Severity, &str) = (
    Severity::Error,
    "container-runner/container-on-runner-without-docker-daemon",
);

const RUN_EFFECTS_FILES_OUTSIDE_THE_WORKFLOWS_DIRECTORY: &[(&str, &str)] = &[(
    "probe-docker-step-action/action.yml",
    "probe-docker-step-action/action.yml",
)];
const ANCHORS_AND_EVENTS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-anchors-and-events",
    &[
        ProbeFile::new("probe-filter-the-event-lacks.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-schedule-in-sequence-without-cron.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-activity-type-the-event-lacks.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-duplicate-anchor-name.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-unknown-event-name.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new("probe-undefined-alias.yml", GithubVerdict::RejectedAtLoad),
        ProbeFile::new(
            "probe-step-key-in-upper-case.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-schedule-entry-without-cron.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-schedule-with-null-value.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new("probe-recursive-alias.yml", GithubVerdict::RejectedAtLoad),
        ProbeFile::new(
            "probe-event-name-twice-ignoring-case.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-alias-to-scalar-where-mapping-is-expected.yml",
            GithubVerdict::RejectedAtLoad,
        ),
    ],
);

const EVENT_KEYS_AND_CACHE_MODE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-event-keys-and-cache-mode",
    &[
        ProbeFile::new("probe-unknown-key-under-push.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-unknown-key-under-workflow-dispatch.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-null-workflow-dispatch-inputs.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-cache-mode-at-workflow-root.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-cache-mode-in-job.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-uses-with-spaces.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        ),
    ],
);

const GO_COMPARISON: ProbeDirectory = ProbeDirectory::new("2026-12-08-go-comparison",
    &[
        ProbeFile::new("probe-image-version-negation-only.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-empty-types-filter.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-concurrency-queue-max-with-cancel-in-progress.yml", GithubVerdict::RejectedAtLoad),
        ProbeFile::new("probe-expression-in-background.yml", GithubVerdict::RejectedAtLoad),
        ProbeFile::new("probe-event-name-in-upper-case-in-sequence.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-empty-include-next-to-a-vector.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-job-container-empty-string.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-image-version-empty-names-and-versions.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-expression-in-cancel.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-runner-group-with-empty-labels.yml", GithubVerdict::JobFailedOnARunnerGroupTheProbeRepositoryLacks),
        ProbeFile::new("probe-empty-schedule-sequence.yml", GithubVerdict::RejectedAtLoad),
        ProbeFile::new("probe-empty-workflows-filter.yml", GithubVerdict::RejectedAtLoad),
        ProbeFile::new("probe-empty-workflows-filter-under-push.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-job-uses-existing-workflow-outside-workflows-directory.yml", GithubVerdict::RejectedAtLoad),
        ProbeFile::new("probe-snapshot-version-with-unclosed-class.yml", GithubVerdict::RejectedAtLoad),
    ],
)
.with_files_outside_the_workflows_directory(
    &[(
        "probe-called-workflow-outside-workflows-directory.yml",
        "crates/actionlint-conformance-testing/probes/github/2026-12-08-go-comparison/probe-called-workflow-outside-workflows-directory.yml",
    )],
);

const INPUT_DEFAULT_ORDER: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-input-default-order",
    &[
        ProbeFile::new(
            "probe-input-default-reads-a-later-input.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-input-default-reads-itself.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-boolean-input-default-is-a-string-literal.yml",
            GithubVerdict::RunFailedAtStartup,
        ),
        ProbeFile::new(
            "probe-number-input-default-is-a-string-literal.yml",
            GithubVerdict::RunFailedAtStartup,
        ),
        ProbeFile::new(
            "probe-boolean-input-default-from-a-string-input.yml",
            GithubVerdict::RunFailedBeforeAnyJobRan,
        ),
    ],
);

const LOAD_TIME_RULES: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-load-time-rules",
    &[
        ProbeFile::new(
            "probe-quoted-true-default-on-boolean-dispatch-input.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-service-without-image.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new("probe-needs-unknown-job.yml", GithubVerdict::RejectedAtLoad),
        ProbeFile::new(
            "probe-job-id-of-100-characters.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-job-container-without-image.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-job-id-with-double-underscore-prefix.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-duplicate-step-id-ignoring-case.yml",
            GithubVerdict::RejectedAtLoad,
        ),
    ],
);

const LOAD_TIME_VALUES: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-load-time-values",
    &[
        ProbeFile::new("probe-job-timeout-minutes-zero.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-empty-needs-sequence.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-container-credentials-with-username-only.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-wait-on-step-that-is-not-in-background.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-wait-with-expression.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-string-input-with-options.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-choice-input-with-empty-options.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-empty-branches-filter.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-paths-ignore-under-pull-request-review.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-job-timeout-minutes-negative-fraction.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-empty-runs-on-sequence.yml",
            GithubVerdict::RunCancelledWhileItsJobWaitedForARunner,
        ),
        ProbeFile::new(
            "probe-schedule-with-unknown-timezone.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new("probe-wait-all-false.yml", GithubVerdict::RejectedAtLoad),
        ProbeFile::new(
            "probe-job-permissions-write-string.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-matrix-vector-without-values.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-unknown-event-name-as-string.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-unknown-event-name-in-sequence.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-reusable-workflow-outside-workflows-directory.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-job-permissions-null.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-job-container-with-empty-image.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-matrix-with-empty-include-only.yml",
            GithubVerdict::RejectedAtLoad,
        ),
    ],
);

const REUSABLE_WORKFLOW_CALL_REQUIREMENTS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-reusable-workflow-call-requirements",
    &[
        ProbeFile::new("probe-push-only-callee.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-call-of-a-missing-workflow-file.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-call-of-a-push-only-workflow.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-boolean-input-given-expression-string-true.yml",
            GithubVerdict::RunFailedAtStartup,
        ),
        ProbeFile::new(
            "probe-boolean-input-given-quoted-true.yml",
            GithubVerdict::RunFailedAtStartup,
        ),
        ProbeFile::new(
            "probe-number-input-given-expression-string-five.yml",
            GithubVerdict::RunFailedAtStartup,
        ),
        ProbeFile::new(
            "probe-number-input-given-quoted-five.yml",
            GithubVerdict::RunFailedAtStartup,
        ),
        ProbeFile::new(
            "probe-boolean-input-given-expression-one.yml",
            GithubVerdict::RunFailedBeforeAnyJobRan,
        ),
        ProbeFile::new(
            "probe-number-input-given-a-formatted-word.yml",
            GithubVerdict::RunFailedBeforeAnyJobRan,
        ),
        ProbeFile::new(
            "probe-number-input-given-expression-true.yml",
            GithubVerdict::RunFailedBeforeAnyJobRan,
        ),
        ProbeFile::new(
            "probe-number-input-given-five-point-five.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-string-input-given-expression-five.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-string-input-given-expression-true.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-chain-of-ten-workflows.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-chain-of-eleven-workflows.yml", GithubVerdict::Ran),
    ],
);

const REUSABLE_WORKFLOW_CALLS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-reusable-workflow-calls",
    &[
        ProbeFile::new("probe-call-cycle.yml", GithubVerdict::RejectedAtLoad),
        ProbeFile::new(
            "probe-number-input-given-a-word.yml",
            GithubVerdict::RunFailedAtStartup,
        ),
        ProbeFile::new(
            "probe-boolean-input-given-a-quoted-word.yml",
            GithubVerdict::RunFailedAtStartup,
        ),
        ProbeFile::new(
            "probe-null-value-for-number-input.yml",
            GithubVerdict::RunFailedAtStartup,
        ),
        ProbeFile::new(
            "probe-null-value-for-boolean-input.yml",
            GithubVerdict::RunFailedAtStartup,
        ),
        ProbeFile::new(
            "probe-permissions-through-intermediate.yml",
            GithubVerdict::RunFailedAtStartup,
        ),
        ProbeFile::new("probe-null-value-for-string-input.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-null-literal-for-string-input.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-tilde-for-string-input.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-boolean-input-given-yes.yml",
            GithubVerdict::RunFailedAtStartup,
        ),
    ],
);

const REUSABLE_WORKFLOW_CHAIN_DEPTH: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-reusable-workflow-chain-depth",
    &[
        ProbeFile::new(
            "probe-chain-of-twelve-workflows.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-chain-of-twenty-workflows.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-chain-of-fifty-workflows.yml",
            GithubVerdict::RejectedAtLoad,
        ),
    ],
);

const REUSABLE_WORKFLOW_CONTEXT_STRING_FOR_NUMBER_INPUT: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-reusable-workflow-context-string-for-number-input",
    &[
        ProbeFile::new(
            "probe-number-input-given-github-run-number.yml",
            GithubVerdict::RunFailedBeforeAnyJobRan,
        ),
        ProbeFile::new(
            "probe-number-input-given-from-json-of-github-run-number.yml",
            GithubVerdict::Ran,
        ),
    ],
);

const REUSABLE_WORKFLOW_NESTED_DIRECTORY: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-reusable-workflow-nested-directory",
    &[
        ProbeFile::new(
            "probe-control-inside-workflows-directory.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-dot-nested-directory.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-dollar-nested-directory.yml",
            GithubVerdict::RejectedAtLoad,
        ),
    ],
);

const REUSABLE_WORKFLOW_REFERENCE_PREFIX: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-reusable-workflow-reference-prefix",
    &[
        ProbeFile::new("probe-dollar-inside.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-dot-outside.yml", GithubVerdict::RejectedAtLoad),
        ProbeFile::new("probe-dollar-outside.yml", GithubVerdict::RejectedAtLoad),
        ProbeFile::new(
            "probe-job-uses-dollar-slash-workflow-outside-workflows-directory.yml",
            GithubVerdict::RejectedAtLoad,
        ),
    ],
);

const RUN_EFFECTS_ACTION: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effects",
    &[
        ProbeFile::new("probe-empty-action-manifest.yml", GithubVerdict::StepFailed),
        ProbeFile::new(
            "probe-execution-file-missing.yml",
            GithubVerdict::StepFailed,
        ),
        ProbeFile::new(
            "probe-script-without-executable-bit.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "executable-bit/script-without-executable-bit",
        )]),
    ],
)
.with_files_outside_the_workflows_directory(RUN_EFFECTS_FILES_OUTSIDE_THE_WORKFLOWS_DIRECTORY);

const RUN_EFFECTS_CALL: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effects",
    &[
        ProbeFile::new(
            "probe-input-not-declared-by-workflow.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(&[(
            Severity::Error,
            "workflow-call/input-not-declared-by-workflow",
        )]),
        ProbeFile::new(
            "probe-required-input-not-supplied.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(&[(Severity::Error, "workflow-call/required-input-not-supplied")]),
        ProbeFile::new(
            "probe-required-secret-not-supplied.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(&[(
            Severity::Error,
            "workflow-call/required-secret-not-supplied",
        )]),
        ProbeFile::new(
            "probe-reusable-workflow-not-a-yaml-file.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "reusable-workflow-path/reusable-workflow-not-a-yaml-file",
        )]),
        ProbeFile::new(
            "probe-secret-not-declared-by-workflow.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(&[(
            Severity::Error,
            "workflow-call/secret-not-declared-by-workflow",
        )]),
        ProbeFile::new(
            "probe-wrong-input-type-call-in-skipped-job.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(&[(
            Severity::Error,
            "workflow-call/input-value-does-not-match-input-type",
        )]),
        ProbeFile::new(
            "probe-wrong-input-type-call.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(&[(
            Severity::Error,
            "workflow-call/input-value-does-not-match-input-type",
        )]),
    ],
)
.with_files_outside_the_workflows_directory(RUN_EFFECTS_FILES_OUTSIDE_THE_WORKFLOWS_DIRECTORY);

const RUN_EFFECTS_CONTAINER: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effects",
    &[
        ProbeFile::new(
            "probe-docker-action-call-in-skipped-job.yml",
            GithubVerdict::RanAndSkippedTheFailingStepOrJob,
        )
        .with_findings_github_contradicts(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )]),
        ProbeFile::new(
            "probe-docker-action-call-in-skipped-step.yml",
            GithubVerdict::RanAndSkippedTheFailingStepOrJob,
        )
        .with_findings_github_contradicts(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )]),
        ProbeFile::new(
            "probe-docker-action-call-on-ubuntu-slim.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-docker-daemon",
        )]),
        ProbeFile::new(
            "probe-docker-action-call-on-windows.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )]),
        ProbeFile::new(
            "probe-docker-action-call-with-job-continue-on-error.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )]),
        ProbeFile::new(
            "probe-docker-action-call-with-step-continue-on-error.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )]),
        ProbeFile::new("probe-docker-step-on-macos.yml", GithubVerdict::StepFailed)
            .with_required_findings(&[(
                Severity::Error,
                "container-action-runner/container-action-on-runner-without-linux",
            )]),
        ProbeFile::new(
            "probe-docker-step-on-windows.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-linux",
        )]),
        ProbeFile::new("probe-invalid-container-image.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-job-container-on-macos.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[(
            Severity::Error,
            "container-runner/container-on-runner-without-linux",
        )]),
        ProbeFile::new(
            "probe-job-container-on-windows.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[(
            Severity::Error,
            "container-runner/container-on-runner-without-linux",
        )]),
        ProbeFile::new(
            "probe-service-container-on-windows.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[(
            Severity::Error,
            "container-runner/container-on-runner-without-linux",
        )]),
    ],
)
.with_files_outside_the_workflows_directory(RUN_EFFECTS_FILES_OUTSIDE_THE_WORKFLOWS_DIRECTORY);

const RUN_EFFECTS_CRON: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effects",
    &[
        ProbeFile::new("probe-cron-empty-list-item.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-cron-minute-out-of-range.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "cron-schedule/invalid-cron-expression")]),
        ProbeFile::new(
            "probe-cron-range-starts-after-end.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "cron-schedule/invalid-cron-expression")]),
        ProbeFile::new(
            "probe-cron-step-size-zero.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "cron-schedule/invalid-cron-expression")]),
        ProbeFile::new(
            "probe-cron-unknown-month-name.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "cron-schedule/invalid-cron-expression")]),
        ProbeFile::new(
            "probe-cron-with-four-fields.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "cron-schedule/invalid-cron-expression")]),
        ProbeFile::new(
            "probe-cron-with-six-fields.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "cron-schedule/invalid-cron-expression")]),
    ],
)
.with_files_outside_the_workflows_directory(RUN_EFFECTS_FILES_OUTSIDE_THE_WORKFLOWS_DIRECTORY);

const RUN_EFFECTS_EXPRESSION: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effects",
    &[
        ProbeFile::new(
            "probe-format-placeholder-without-closing-brace.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "expression-call/format-placeholder")]),
        ProbeFile::new("probe-invalid-json-argument.yml", GithubVerdict::StepFailed)
            .with_required_findings(&[(Severity::Error, "expression-call/invalid-json")]),
        ProbeFile::new(
            "probe-unavailable-context.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "context-availability/unavailable-context")]),
        ProbeFile::new(
            "probe-unavailable-function.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "context-availability/unavailable-function")]),
        ProbeFile::new("probe-unknown-variable.yml", GithubVerdict::RejectedAtLoad)
            .with_required_findings(&[(Severity::Error, "expression-reference/unknown-variable")]),
    ],
)
.with_files_outside_the_workflows_directory(RUN_EFFECTS_FILES_OUTSIDE_THE_WORKFLOWS_DIRECTORY);

const RUN_EFFECTS_GLOB: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effects",
    &[
        ProbeFile::new(
            "probe-filter-pattern-at-brace-in-tag.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new(
            "probe-filter-pattern-component-ending-with-lock-in-tag.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new(
            "probe-filter-pattern-component-starting-with-dot-in-tag.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new(
            "probe-filter-pattern-consecutive-dots-in-tag.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new(
            "probe-filter-pattern-consecutive-slashes-in-path.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new(
            "probe-filter-pattern-consecutive-slashes-in-tag.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new(
            "probe-filter-pattern-control-character-in-tag.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new(
            "probe-filter-pattern-dot-segment-in-path.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new(
            "probe-filter-pattern-empty-character-class.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "glob/invalid-filter-pattern")]),
        ProbeFile::new(
            "probe-filter-pattern-escaped-backslash-in-tag.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new(
            "probe-filter-pattern-leading-slash-in-path.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new(
            "probe-filter-pattern-leading-slash-in-tag.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new(
            "probe-filter-pattern-leading-space-in-path.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-filter-pattern-line-break.yml", GithubVerdict::Ran)
            .with_required_findings(&[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )]),
        ProbeFile::new(
            "probe-filter-pattern-nothing-after-negation.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new("probe-filter-pattern-only-plus.yml", GithubVerdict::Ran)
            .with_required_findings(&[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )]),
        ProbeFile::new(
            "probe-filter-pattern-plus-after-wildcard.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "glob/invalid-filter-pattern")]),
        ProbeFile::new(
            "probe-filter-pattern-question-mark-after-wildcard.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "glob/invalid-filter-pattern")]),
        ProbeFile::new(
            "probe-filter-pattern-range-of-letter-and-digit.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "glob/invalid-filter-pattern")]),
        ProbeFile::new(
            "probe-filter-pattern-range-without-end.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "glob/invalid-filter-pattern")]),
        ProbeFile::new(
            "probe-filter-pattern-reversed-range.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "glob/invalid-filter-pattern")]),
        ProbeFile::new(
            "probe-filter-pattern-single-character-class.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-filter-pattern-tilde-in-tag.yml", GithubVerdict::Ran)
            .with_required_findings(&[(
                Severity::Warning,
                "glob/filter-pattern-that-matches-nothing",
            )]),
        ProbeFile::new(
            "probe-filter-pattern-trailing-dot-in-tag.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new(
            "probe-filter-pattern-trailing-slash-in-path.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new(
            "probe-filter-pattern-trailing-slash-in-tag.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new(
            "probe-filter-pattern-underscore-in-character-class.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "glob/invalid-filter-pattern")]),
        ProbeFile::new(
            "probe-filter-pattern-unescaped-backslash-in-tag.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "glob/filter-pattern-that-matches-nothing",
        )]),
        ProbeFile::new(
            "probe-filter-pattern-unterminated-character-class.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "glob/invalid-filter-pattern")]),
    ],
)
.with_files_outside_the_workflows_directory(RUN_EFFECTS_FILES_OUTSIDE_THE_WORKFLOWS_DIRECTORY);

const RUN_EFFECTS_PARALLEL: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effects",
    &[
        ProbeFile::new(
            "probe-background-inside-parallel-group.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Information,
            "parallel-steps/background-inside-parallel-group",
        )]),
        ProbeFile::new(
            "probe-cancel-inside-parallel-group.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "parallel-steps/wait-or-cancel-inside-parallel-group",
        )]),
        ProbeFile::new(
            "probe-nested-parallel-group.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "parallel-steps/nested-parallel-group")]),
        ProbeFile::new(
            "probe-wait-inside-parallel-group.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "parallel-steps/wait-or-cancel-inside-parallel-group",
        )]),
        ProbeFile::new("probe-wait-on-itself.yml", GithubVerdict::RejectedAtLoad)
            .with_required_findings(&[(Severity::Error, "parallel-steps/step-references-itself")]),
        ProbeFile::new(
            "probe-wait-on-reserved-step-id.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "parallel-steps/reference-to-reserved-step-id",
        )]),
        ProbeFile::new(
            "probe-wait-on-unknown-step.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "parallel-steps/reference-to-unknown-step")]),
    ],
)
.with_files_outside_the_workflows_directory(RUN_EFFECTS_FILES_OUTSIDE_THE_WORKFLOWS_DIRECTORY);

const RUN_EFFECTS_PERMISSION: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effects",
    &[
        ProbeFile::new(
            "probe-models-permission-write.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "permissions/invalid-permission-level")]),
        ProbeFile::new(
            "probe-permission-level-admin.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "permissions/invalid-permission-level")]),
        ProbeFile::new(
            "probe-unknown-permission-scope.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "permissions/unknown-permission-scope")]),
    ],
)
.with_files_outside_the_workflows_directory(RUN_EFFECTS_FILES_OUTSIDE_THE_WORKFLOWS_DIRECTORY);

const RUN_EFFECTS_SHAPE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-run-effects",
    &[
        ProbeFile::new(
            "probe-job-with-empty-steps.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "empty-job/job-without-steps")]),
        ProbeFile::new(
            "probe-job-without-steps-key.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "empty-job/job-without-steps")]),
        ProbeFile::new(
            "probe-runner-group-with-unknown-prefix.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "runner-label/invalid-runner-group-name")]),
        ProbeFile::new(
            "probe-runner-group-without-name.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "runner-label/invalid-runner-group-name")]),
        ProbeFile::new(
            "probe-step-with-run-and-uses.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/ambiguous-step-kind")]),
        ProbeFile::new(
            "probe-step-without-run-or-uses.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/missing-one-of-keys")]),
    ],
)
.with_files_outside_the_workflows_directory(RUN_EFFECTS_FILES_OUTSIDE_THE_WORKFLOWS_DIRECTORY);

const WORKFLOW_CALL_QUOTED_DEFAULT: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-workflow-call-quoted-default",
    &[
        ProbeFile::new(
            "probe-boolean-input-default-is-a-quoted-true.yml",
            GithubVerdict::RunFailedAtStartup,
        ),
        ProbeFile::new(
            "probe-number-input-default-is-a-quoted-five.yml",
            GithubVerdict::RunFailedAtStartup,
        ),
    ],
);

const YAML_EXPRESSION_SYNTAX: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-yaml-expression-syntax",
    &[
        ProbeFile::new(
            "probe-flow-sequence-unquoted-expression.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-flow-sequence-quoted-expression.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-plain-scalar-colon-space-in-expression-string.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new("probe-repeated-insert-key.yml", GithubVerdict::Ran),
    ],
);

const YAML_SECOND_DOCUMENT: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-yaml-second-document",
    &[ProbeFile::new(
        "probe-second-document-after-workflow.yml",
        GithubVerdict::Ran,
    )],
);

/// GitHub reads the first document of a workflow file and ignores the later ones.
///
/// ```yaml
/// jobs:
///   probe:
///     runs-on: ubuntu-slim
///     steps:
///       - run: echo ok
/// ---
/// foo: [unclosed  # the run started; inside the first document GitHub rejected the file at load
/// ```
const YAML_ERROR_IN_A_LATER_DOCUMENT: ProbeDirectory = ProbeDirectory::new(
    "2026-12-16-yaml-error-in-a-later-document",
    &[
        ProbeFile::new(
            "probe-yaml-error-in-the-second-document.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-yaml-error-in-the-first-document.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unterminated-flow-collection")]),
    ],
);

/// GitHub rejects a workflow that calls a workflow with an expression that another rule rejects at
/// load.
///
/// ```yaml
/// on:
///   workflow_call:
///     outputs:
///       version:
///         value: ${{ outputs.version }}  # the caller failed at load; jobs.test.outputs ran
/// ```
const CALL_OF_A_WORKFLOW_ANOTHER_RULE_REJECTS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-16-call-of-a-workflow-another-rule-rejects",
    &[
        ProbeFile::new(
            "probe-callee-output-from-an-unknown-context.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-reference/unknown-variable")]),
        ProbeFile::new(
            "probe-callee-output-from-the-jobs-context.yml",
            GithubVerdict::Ran,
        ),
    ],
);

const YAML_SERVICE_PARSER: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-yaml-service-parser",
    &[
        ProbeFile::new(
            "probe-hash-directly-after-flow-sequence.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-colon-space-in-flow-plain-scalar.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-bare-exclamation-tag.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-flow-implicit-key-spanning-lines.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-question-mark-in-flow-plain-scalar.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-block-scalar-indentation-zero.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-yaml-version-1-2-directive.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-unknown-key-at-workflow-root.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-leading-document-end-marker.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-escaped-slash-in-double-quotes.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-anchor-name-with-dot.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-colon-at-flow-plain-scalar-start.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new("probe-unknown-directive.yml", GithubVerdict::RejectedAtLoad),
        ProbeFile::new(
            "probe-value-indicator-without-key.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-tab-before-comment-line.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-tab-after-sequence-dash.yml",
            GithubVerdict::RejectedAtLoad,
        ),
    ],
);

const ACTION_MANIFEST_NESTING_DEPTH: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-action-manifest-nesting-depth",
    &[
        ProbeFile::new(
            "probe-action-manifest-nested-6-levels.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(INSERTED_MAPPING_IN_AN_ACTION_MANIFEST),
        ProbeFile::new(
            "probe-action-manifest-nested-99-levels.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(INSERTED_MAPPING_IN_AN_ACTION_MANIFEST),
        ProbeFile::new(
            "probe-action-manifest-nested-100-levels.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(INSERTED_MAPPING_IN_AN_ACTION_MANIFEST),
        ProbeFile::new(
            "probe-action-manifest-nested-101-levels.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[
            (
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            ),
            (Severity::Error, "syntax-check/template-limit-exceeded"),
        ]),
    ],
);

const ACTION_MANIFEST_NESTING_DEPTH_UNDER_AN_UNKNOWN_KEY: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-action-manifest-nesting-depth-under-an-unknown-key",
    &[
        ProbeFile::new("probe-unknown-key-nested-6-levels.yml", GithubVerdict::Ran)
            .with_required_findings(&[(Severity::Information, "syntax-check/extra-key")]),
        ProbeFile::new("probe-unknown-key-nested-99-levels.yml", GithubVerdict::Ran)
            .with_required_findings(&[(Severity::Information, "syntax-check/extra-key")]),
        ProbeFile::new(
            "probe-unknown-key-nested-100-levels.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Information, "syntax-check/extra-key")]),
        ProbeFile::new(
            "probe-unknown-key-nested-101-levels.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[
            (Severity::Error, "syntax-check/template-limit-exceeded"),
            (Severity::Information, "syntax-check/extra-key"),
        ]),
    ],
);

const ANNOTATION_COLUMNS_ON_SEVERAL_LINES: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-annotation-columns-on-several-lines",
    &[ProbeFile::new(
        "probe-annotation-columns-on-several-lines.yml",
        GithubVerdict::Ran,
    )],
);

const ANNOTATION_COUNT_LIMITS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-annotation-count-limits",
    &[ProbeFile::new(
        "probe-annotation-count-limits.yml",
        GithubVerdict::Ran,
    )],
);

const ANNOTATION_FROM_THE_GITHUB_FORMAT: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-annotation-from-the-github-format",
    &[ProbeFile::new(
        "probe-annotation-from-the-github-format.yml",
        GithubVerdict::RanAndSkippedTheFailingStepOrJob,
    )],
);

const ANNOTATION_WORDING: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-annotation-wording",
    &[ProbeFile::new(
        "probe-annotation-wording.yml",
        GithubVerdict::Ran,
    )],
);

const ANNOTATION_WORDING_IN_ONE_PARAGRAPH: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-annotation-wording-in-one-paragraph",
    &[ProbeFile::new(
        "probe-annotation-wording-in-one-paragraph.yml",
        GithubVerdict::Ran,
    )],
);

const CACHE_MODE_OPERATIONS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-cache-mode-operations",
    &[
        ProbeFile::new(
            "probe-cache-save-without-cache-mode.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-cache-save-under-read-cache-mode.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "cache-operation/cache-operation-blocked-by-cache-mode",
        )]),
        ProbeFile::new(
            "probe-cache-restore-under-write-only-cache-mode.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "cache-operation/cache-operation-blocked-by-cache-mode",
        )]),
        ProbeFile::new("probe-cache-under-none-cache-mode.yml", GithubVerdict::Ran)
            .with_required_findings(&[(
                Severity::Warning,
                "cache-operation/cache-operation-blocked-by-cache-mode",
            )]),
        ProbeFile::new(
            "probe-caller-read-cache-mode-calls-a-saving-workflow.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-caller-read-cache-mode-calls-a-write-cache-mode-job.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(&[(
            Severity::Error,
            "workflow-call/called-workflow-requests-more-cache-access",
        )]),
        ProbeFile::new(
            "probe-caller-read-cache-mode-calls-a-job-calling-a-write-cache-mode-job.yml",
            GithubVerdict::RunFailedAtStartup,
        ),
    ],
);

const CONCURRENCY_QUEUE_MAX_WITH_CANCEL_IN_PROGRESS_FROM_AN_EXPRESSION: ProbeDirectory =
    ProbeDirectory::new(
        "2026-12-09-concurrency-queue-max-with-cancel-in-progress-from-an-expression",
        &[
            ProbeFile::new(
                "probe-cancel-in-progress-true-from-an-expression-with-queue-max.yml",
                GithubVerdict::RunFailedAtStartup,
            )
            .with_required_findings(&[(
                Severity::Error,
                "concurrency-group/queue-maximum-with-cancel-in-progress",
            )]),
            ProbeFile::new(
                "probe-control-cancel-in-progress-false-from-an-expression-with-queue-max.yml",
                GithubVerdict::Ran,
            ),
            ProbeFile::new(
                "probe-whole-concurrency-expression-with-queue-max-and-cancel-in-progress-true.yml",
                GithubVerdict::RunFailedAtStartup,
            )
            .with_required_findings(&[(
                Severity::Error,
                "concurrency-group/queue-maximum-with-cancel-in-progress",
            )]),
        ],
    );

const DOCKER_IMAGE_REFERENCE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-docker-image-reference",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-empty-tag.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[(Severity::Error, "uses-reference/empty-docker-image-tag")]),
        ProbeFile::new(
            "probe-percent-in-image-name.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[(
            Severity::Error,
            "uses-reference/character-not-allowed-in-docker-image",
        )]),
    ],
);

const EMPTY_INSERTED_KEY_OUTSIDE_THE_WORKFLOW_ENV: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-empty-inserted-key-outside-the-workflow-env",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-empty-inserted-key-in-job-env.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[(
            Severity::Error,
            "inserted-mapping/empty-key-in-inserted-mapping",
        )]),
        ProbeFile::new(
            "probe-empty-inserted-key-in-step-env.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "inserted-mapping/empty-key-in-inserted-mapping",
        )]),
    ],
);

const EXPRESSION_IN_STRUCTURAL_POSITION: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-expression-in-structural-position",
    &[
        ProbeFile::new(
            "probe-expression-as-defaults.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-expression-as-event-configuration.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-expression-as-job-outputs.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new("probe-expression-as-job.yml", GithubVerdict::RejectedAtLoad),
        ProbeFile::new(
            "probe-expression-as-schedule-entry.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-expression-as-step.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-expression-as-workflow-dispatch-input.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-string-as-event-configuration.yml",
            GithubVerdict::RejectedAtLoad,
        ),
    ],
);

const GO_SYNTAX_FINDINGS_WITHOUT_A_RUST_COUNTERPART: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-go-syntax-findings-without-a-rust-counterpart",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-empty-run-name.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-empty-strategy.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-flow-mapping-key-with-colon-and-no-value.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-needs-repeating-a-job-in-other-case.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-timeout-minutes-infinity.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-insert-with-empty-key.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        ),
        ProbeFile::new(
            "probe-max-parallel-above-32-bits.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-max-parallel-hexadecimal-above-32-bits.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-max-parallel-infinity.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-insert-repeating-a-literal-key.yml",
            GithubVerdict::RejectedAtLoad,
        ),
    ],
);

const INSERT_EXPRESSION_UNDER_CALL_WITH: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-insert-expression-under-call-with",
    &[ProbeFile::new(
        "probe-insert-expression-under-call-with.yml",
        GithubVerdict::RejectedAtLoad,
    )
    .with_required_findings(&[(Severity::Error, "syntax-check/expression-not-allowed")])],
);

const INSERT_REPEATING_A_LITERAL_KEY_WHERE_A_MAPPING_IS_ALLOWED: ProbeDirectory =
    ProbeDirectory::new(
        "2026-12-09-insert-repeating-a-literal-key-where-a-mapping-is-allowed",
        &[
            ProbeFile::new(
                "probe-control-insert-a-new-with-key.yml",
                GithubVerdict::RejectedAtLoad,
            )
            .with_required_findings(&[(Severity::Error, "syntax-check/expression-not-allowed")]),
            ProbeFile::new(
                "probe-insert-repeating-a-literal-with-key.yml",
                GithubVerdict::RejectedAtLoad,
            )
            .with_required_findings(&[(Severity::Error, "syntax-check/expression-not-allowed")]),
        ],
    );

const INSERT_REPEATING_A_LITERAL_KEY_WHERE_THE_VALUE_IS_ANY: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-insert-repeating-a-literal-key-where-the-value-is-any",
    &[
        ProbeFile::new("probe-matrix-insert-a-new-axis.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-matrix-insert-repeating-an-axis.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/inserted-key-repeats-a-key")]),
        ProbeFile::new("probe-strategy-insert-max-parallel.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-strategy-insert-repeating-fail-fast.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/inserted-key-repeats-a-key")]),
    ],
);

const INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-insert-with-a-mapping-value-in-container-env",
    &[
        ProbeFile::new(
            "probe-insert-expression-in-container-action-env.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[CONTAINER_ACTION_ON_UBUNTU_SLIM]),
        ProbeFile::new(
            "probe-insert-expression-in-job-container-env.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[CONTAINER_ON_UBUNTU_SLIM]),
        ProbeFile::new(
            "probe-insert-mapping-in-container-action-env.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[
            CONTAINER_ACTION_ON_UBUNTU_SLIM,
            (
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            ),
        ]),
        ProbeFile::new(
            "probe-insert-mapping-in-job-container-env.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[
            (
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            ),
            CONTAINER_ON_UBUNTU_SLIM,
        ]),
        ProbeFile::new(
            "probe-insert-mapping-in-service-env.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[
            (
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            ),
            CONTAINER_ON_UBUNTU_SLIM,
        ]),
    ],
);

const INSERT_WITH_A_MAPPING_VALUE_IN_ENV: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-insert-with-a-mapping-value-in-env",
    &[
        ProbeFile::new(
            "probe-insert-expression-in-action-step-env.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-insert-mapping-in-action-step-with.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(INSERTED_MAPPING_IN_AN_ACTION_MANIFEST),
        ProbeFile::new(
            "probe-insert-mapping-in-job-env.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "syntax-check/inserted-collection-not-expected",
        )]),
        ProbeFile::new(
            "probe-insert-mapping-in-workflow-step-env.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "syntax-check/inserted-collection-not-expected",
        )]),
    ],
);

const INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH: ProbeDirectory =
    ProbeDirectory::new(
        "2026-12-09-insert-with-a-mapping-value-in-workflow-env-and-step-with",
        &[
            ProbeFile::new(
                "probe-insert-expression-in-workflow-env.yml",
                GithubVerdict::Ran,
            ),
            ProbeFile::new(
                "probe-insert-expression-in-workflow-step-with.yml",
                GithubVerdict::Ran,
            ),
            ProbeFile::new(
                "probe-insert-mapping-in-workflow-env.yml",
                GithubVerdict::RejectedAtLoad,
            )
            .with_required_findings(&[(
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            )]),
            ProbeFile::new(
                "probe-insert-mapping-in-workflow-step-with.yml",
                GithubVerdict::RejectedAtLoad,
            )
            .with_required_findings(&[(
                Severity::Error,
                "syntax-check/inserted-collection-not-expected",
            )]),
        ],
    );

const INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-insert-with-a-sequence-value-in-env",
    &[
        ProbeFile::new(
            "probe-control-insert-expression-in-action-step-env.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-control-insert-expression-in-workflow-step-env.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-insert-sequence-in-action-step-env.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "syntax-check/inserted-collection-not-expected",
        )]),
        ProbeFile::new(
            "probe-insert-sequence-in-workflow-step-env.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "syntax-check/inserted-collection-not-expected",
        )]),
    ],
);

const INVALID_SHELL_OPTION: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-invalid-shell-option",
    &[
        ProbeFile::new(
            "probe-bash-long-option-after-short-option.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "shell-name/long-shell-option-after-short-option",
        )]),
        ProbeFile::new(
            "probe-bash-set-option-value-with-dash-in-defaults.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "shell-name/invalid-shell-option-value")]),
        ProbeFile::new(
            "probe-bash-set-option-value-with-dash.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "shell-name/invalid-shell-option-value")]),
        ProbeFile::new(
            "probe-bash-unknown-long-option.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "shell-name/unknown-shell-option")]),
        ProbeFile::new(
            "probe-bash-unknown-shopt-option.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "shell-name/invalid-shell-option-value")]),
        ProbeFile::new(
            "probe-bash-unknown-short-option.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "shell-name/unknown-shell-option")]),
        ProbeFile::new("probe-bash-valid-options.yml", GithubVerdict::Ran),
    ],
);

const JOB_USES_FORMS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-job-uses-forms",
    &[
        ProbeFile::new(
            "probe-job-uses-builtin-name.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-job-uses-container-image.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-job-uses-whitespace-in-repository-path.yml",
            GithubVerdict::RejectedAtLoad,
        ),
    ],
);

const LOCAL_ACTION_PATH_CASE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-local-action-path-case",
    &[
        ProbeFile::new(
            "probe-local-action-case-differs-on-ubuntu.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "missing-local-action/local-action-directory-case-differs",
        )]),
        ProbeFile::new(
            "probe-local-action-case-differs-on-windows.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-local-action-case-matches-on-ubuntu.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-local-action-case-matches-on-windows.yml",
            GithubVerdict::Ran,
        ),
    ],
)
.with_files_outside_the_workflows_directory(&[(
    "probe-case-action/action.yml",
    "probe-case-action/action.yml",
)]);

const SELF_REPOSITORY_ACTION_REFERENCES: ProbeDirectory = ProbeDirectory::new(
    "2026-12-11-self-repository-action-references",
    &[
        ProbeFile::new("probe-dollar-step-without-checkout.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-dollar-step-and-dollar-in-composite-without-checkout.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-dollar-step-and-workspace-path-in-composite-without-checkout.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "missing-local-action/local-action-before-checkout",
        )]),
    ],
)
.with_files_outside_the_workflows_directory(&[
    (
        "probe-self-repository-inner/action.yml",
        "probe-self-repository-inner/action.yml",
    ),
    (
        "probe-self-repository-outer-dollar/action.yml",
        "probe-self-repository-outer-dollar/action.yml",
    ),
    (
        "probe-self-repository-outer-dot/action.yml",
        "probe-self-repository-outer-dot/action.yml",
    ),
]);

const EXTRA_KEY_IN_AN_ACTION_MANIFEST: &[(Severity, &str)] =
    &[(Severity::Information, "syntax-check/extra-key")];

const UNKNOWN_KEY_IN_AN_ACTION_MANIFEST: &[(Severity, &str)] =
    &[(Severity::Error, "syntax-check/unknown-key")];

const EXTRA_KEYS_IN_ACTION_MANIFESTS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-11-extra-keys-in-action-manifests",
    &[
        ProbeFile::new("probe-extra-key-in-root.yml", GithubVerdict::Ran)
            .with_required_findings(EXTRA_KEY_IN_AN_ACTION_MANIFEST),
        ProbeFile::new("probe-extra-key-in-input.yml", GithubVerdict::Ran)
            .with_required_findings(EXTRA_KEY_IN_AN_ACTION_MANIFEST),
        ProbeFile::new("probe-extra-key-in-branding.yml", GithubVerdict::Ran)
            .with_required_findings(EXTRA_KEY_IN_AN_ACTION_MANIFEST),
        ProbeFile::new(
            "probe-extra-key-in-output.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(UNKNOWN_KEY_IN_AN_ACTION_MANIFEST),
        ProbeFile::new(
            "probe-extra-key-in-runs.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(UNKNOWN_KEY_IN_AN_ACTION_MANIFEST),
        ProbeFile::new(
            "probe-extra-key-in-run-step.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(UNKNOWN_KEY_IN_AN_ACTION_MANIFEST),
        ProbeFile::new(
            "probe-extra-key-in-uses-step.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(UNKNOWN_KEY_IN_AN_ACTION_MANIFEST),
    ],
)
.with_files_outside_the_workflows_directory(&[
    (
        "probe-extra-key-root/action.yml",
        "probe-extra-key-root/action.yml",
    ),
    (
        "probe-extra-key-input/action.yml",
        "probe-extra-key-input/action.yml",
    ),
    (
        "probe-extra-key-branding/action.yml",
        "probe-extra-key-branding/action.yml",
    ),
    (
        "probe-extra-key-output/action.yml",
        "probe-extra-key-output/action.yml",
    ),
    (
        "probe-extra-key-runs/action.yml",
        "probe-extra-key-runs/action.yml",
    ),
    (
        "probe-extra-key-run-step/action.yml",
        "probe-extra-key-run-step/action.yml",
    ),
    (
        "probe-extra-key-uses-step/action.yml",
        "probe-extra-key-uses-step/action.yml",
    ),
    (
        "probe-extra-key-inner/action.yml",
        "probe-extra-key-inner/action.yml",
    ),
]);

const MISSING_REQUIRED_KEY: &[(Severity, &str)] =
    &[(Severity::Error, "syntax-check/missing-required-key")];

const FILTER_WITH_ITS_IGNORE_FILTER: &[(Severity, &str)] =
    &[(Severity::Error, "events/filter-with-its-ignore-filter")];

const MAX_PARALLEL_RANGE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-max-parallel-range",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-max-parallel-above-31-bits.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "numeric-values/max-parallel-out-of-range")]),
        ProbeFile::new(
            "probe-max-parallel-largest-32-bit-value.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "numeric-values/max-parallel-out-of-range")]),
        ProbeFile::new(
            "probe-max-parallel-negative-above-32-bits.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "numeric-values/max-parallel-out-of-range")]),
        ProbeFile::new(
            "probe-max-parallel-negative-infinity.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "numeric-values/max-parallel-out-of-range")]),
        ProbeFile::new(
            "probe-max-parallel-not-a-number.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "numeric-values/max-parallel-out-of-range")]),
    ],
);

const SHELL_OPTION_WITHOUT_ITS_VALUE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-shell-option-without-its-value",
    &[
        ProbeFile::new(
            "probe-bash-script-path-as-set-option-value.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "shell-name/invalid-shell-option-value")]),
        ProbeFile::new(
            "probe-bash-set-option-after-the-script-path.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Error, "shell-name/missing-shell-option-value")]),
    ],
);

const SYMBOLIC_LINK_IN_THE_WORKFLOWS_DIRECTORY: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-symbolic-link-in-the-workflows-directory",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-symbolic-link.yml", GithubVerdict::RejectedAtLoad)
            .with_required_findings(&[(
                Severity::Error,
                "symbolic-link-workflow/workflow-file-is-symbolic-link",
            )]),
    ],
)
.with_files_outside_the_workflows_directory(&[(
    "target-of-the-symbolic-link.yml",
    "workflow-sources/target-of-the-symbolic-link.yml",
)])
.with_symbolic_links(&[("probe-symbolic-link.yml", "target-of-the-symbolic-link.yml")]);

const UNRESOLVABLE_REPOSITORY_REFERENCES: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-unresolvable-repository-references",
    &[
        ProbeFile::new(
            "probe-step-uses-builtin-name-with-ref.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[(
            Severity::Error,
            "uses-reference/unresolvable-repository-reference",
        )]),
        ProbeFile::new(
            "probe-step-uses-builtin-name.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/invalid-uses-reference")]),
        ProbeFile::new(
            "probe-step-uses-path-leaving-the-repository.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "missing-local-action/local-action-before-checkout",
        )]),
        ProbeFile::new(
            "probe-uses-colon-in-repository-path.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[(
            Severity::Error,
            "uses-reference/unresolvable-repository-reference",
        )]),
        ProbeFile::new(
            "probe-uses-dot-segment-in-repository-path.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[(
            Severity::Error,
            "uses-reference/unresolvable-repository-reference",
        )]),
        ProbeFile::new(
            "probe-uses-whitespace-in-git-ref.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[(
            Severity::Error,
            "uses-reference/unresolvable-repository-reference",
        )]),
    ],
);

const WORKFLOW_ENV_IN_A_CALLED_WORKFLOW: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-workflow-env-in-a-called-workflow",
    &[ProbeFile::new(
        "probe-workflow-env-in-a-called-workflow.yml",
        GithubVerdict::Ran,
    )],
);

const WORKFLOW_NAME_FROM_A_LITERAL_EXPRESSION: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-workflow-name-from-a-literal-expression",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-workflow-name-from-a-literal-expression.yml",
            GithubVerdict::Ran,
        ),
    ],
);

const YAML_ANCHOR_PLUS_AND_BYTE_ORDER_MARK: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-yaml-anchor-plus-and-byte-order-mark",
    &[
        ProbeFile::new(
            "probe-anchor-name-with-plus.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-byte-order-mark-before-the-first-key.yml",
            GithubVerdict::Ran,
        ),
    ],
);

const CONTAINERS_ON_UBUNTU_SLIM: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-containers-on-ubuntu-slim",
    &[
        ProbeFile::new(
            "probe-job-container-on-ubuntu-slim.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[CONTAINER_ON_UBUNTU_SLIM]),
        ProbeFile::new(
            "probe-service-container-on-ubuntu-slim.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[CONTAINER_ON_UBUNTU_SLIM]),
    ],
);

const FILTER_PATTERN_BACKSLASH_BEFORE_LETTER: ProbeDirectory = ProbeDirectory::new(
    "2026-12-08-filter-pattern-backslash-before-letter",
    &[
        ProbeFile::new(
            "probe-branch-filter-backslash-before-letter-control.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-branch-filter-backslash-before-letter.yml",
            GithubVerdict::LoadedWithoutARun,
        ),
    ],
);

const WORKFLOW_FILE_WITHOUT_A_YAML_DOCUMENT: ProbeDirectory = ProbeDirectory::new(
    "2026-12-09-workflow-file-without-a-yaml-document",
    &[
        ProbeFile::new(
            "probe-empty-workflow-file.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/no-yaml-document")]),
        ProbeFile::new(
            "probe-workflow-file-with-only-a-comment.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/no-yaml-document")]),
        ProbeFile::new(
            "probe-workflow-file-without-a-yaml-document-control.yml",
            GithubVerdict::Ran,
        ),
    ],
);

const DIALECT_VIOLATION_IN_AN_ACTION_MANIFEST: &[(Severity, &str)] =
    &[(Severity::Error, "syntax-check/file-dialect-violation")];

const RESULT_TYPE_THAT_GITHUB_REJECTS: &[(Severity, &str)] =
    &[(Severity::Error, "expression-type/result-type")];

const RESULT_TYPE_THAT_THE_RUNNER_IGNORES: &[(Severity, &str)] =
    &[(Severity::Warning, "expression-type/result-type")];

const ACTION_MANIFEST_YAML_DIALECT: ProbeDirectory = ProbeDirectory::new(
    "2026-12-10-action-manifest-yaml-dialect",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-action-anchor.yml", GithubVerdict::StepFailed)
            .with_required_findings(DIALECT_VIOLATION_IN_AN_ACTION_MANIFEST),
        ProbeFile::new(
            "probe-action-anchor-and-alias.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(DIALECT_VIOLATION_IN_AN_ACTION_MANIFEST),
        ProbeFile::new("probe-action-merge-key.yml", GithubVerdict::StepFailed)
            .with_required_findings(DIALECT_VIOLATION_IN_AN_ACTION_MANIFEST),
        ProbeFile::new(
            "probe-action-second-document.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/additional-yaml-document")]),
        ProbeFile::new(
            "probe-action-non-specific-tag.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/non-specific-tag")]),
        ProbeFile::new(
            "probe-action-colon-in-flow-plain-scalar.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "syntax-check/colon-inside-flow-plain-scalar",
        )]),
        ProbeFile::new(
            "probe-workflow-colon-in-flow-plain-scalar.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-workflow-non-specific-tag.yml", GithubVerdict::Ran),
    ],
)
.with_files_outside_the_workflows_directory(&[
    (
        "probe-anchor/action.yml",
        ".github/actions/probe-anchor/action.yml",
    ),
    (
        "probe-anchor-and-alias/action.yml",
        ".github/actions/probe-anchor-and-alias/action.yml",
    ),
    (
        "probe-colon-in-flow-plain-scalar/action.yml",
        ".github/actions/probe-colon-in-flow-plain-scalar/action.yml",
    ),
    (
        "probe-control/action.yml",
        ".github/actions/probe-control/action.yml",
    ),
    (
        "probe-merge-key/action.yml",
        ".github/actions/probe-merge-key/action.yml",
    ),
    (
        "probe-non-specific-tag/action.yml",
        ".github/actions/probe-non-specific-tag/action.yml",
    ),
    (
        "probe-second-document/action.yml",
        ".github/actions/probe-second-document/action.yml",
    ),
]);

const EXPRESSION_ARGUMENT_COUNTS_AND_CASE_ARITY: ProbeDirectory = ProbeDirectory::new(
    "2026-12-10-expression-argument-counts-and-case-arity",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-argument-count-case-three-arguments-control.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-argument-count-case-four-arguments.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-call/argument-count")]),
        ProbeFile::new(
            "probe-argument-count-contains-three-arguments.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-call/argument-count")]),
        ProbeFile::new(
            "probe-argument-count-success-one-argument.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "context-availability/unavailable-function")]),
        ProbeFile::new(
            "probe-argument-count-tojson-two-arguments.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-call/argument-count")]),
    ],
);

const EXPRESSION_SYNTAX_CALLS_AND_LENGTH: ProbeDirectory = ProbeDirectory::new(
    "2026-12-10-expression-syntax-calls-and-length",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-expression-of-21000-characters-control.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-expression-of-21001-characters.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "expression-syntax/expression-exceeds-maximum-length",
        )]),
        ProbeFile::new(
            "probe-text-of-21000-characters-around-an-expression.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "expression-syntax/expression-exceeds-maximum-length",
        )]),
        ProbeFile::new(
            "probe-argument-count-case-even.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-call/argument-count")]),
        ProbeFile::new(
            "probe-argument-count-contains-one-argument.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-call/argument-count")]),
        ProbeFile::new(
            "probe-argument-count-format-no-argument.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-call/argument-count")]),
        ProbeFile::new(
            "probe-argument-count-hashfiles-no-argument.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-call/argument-count")]),
        ProbeFile::new(
            "probe-invalid-syntax-empty-expression.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-syntax/invalid-syntax")]),
        ProbeFile::new(
            "probe-invalid-syntax-missing-operand.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-syntax/invalid-syntax")]),
        ProbeFile::new(
            "probe-invalid-syntax-plus-operator.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-syntax/invalid-syntax")]),
        ProbeFile::new(
            "probe-invalid-syntax-unterminated-string.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/invalid-template")]),
        ProbeFile::new(
            "probe-missing-call-in-interpolation.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-call/missing-call")]),
        ProbeFile::new(
            "probe-missing-call-in-step-if.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-call/missing-call")]),
        ProbeFile::new("probe-unknown-function.yml", GithubVerdict::RejectedAtLoad)
            .with_required_findings(&[(Severity::Error, "expression-reference/unknown-function")]),
    ],
);

const NEEDS_MATRIX_AND_ENTRY_JOB: ProbeDirectory = ProbeDirectory::new(
    "2026-12-10-needs-matrix-and-entry-job",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-control-matrix-include-and-exclude.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-empty-jobs-mapping.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "workflow-entry-job/no-job-without-needs")]),
        ProbeFile::new(
            "probe-matrix-exclude-empty-entry.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "matrix/empty-matrix-exclude-entry")]),
        ProbeFile::new(
            "probe-matrix-exclude-unknown-key.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "matrix/unknown-matrix-exclude-key")]),
        ProbeFile::new(
            "probe-matrix-include-empty-entry.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "matrix/empty-matrix-include-entry")]),
        ProbeFile::new(
            "probe-needs-dependency-cycle.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "job-needs/needs-dependency-cycle")]),
        ProbeFile::new(
            "probe-needs-job-that-never-starts-after-cycle.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "job-needs/needs-dependency-cycle")]),
        ProbeFile::new(
            "probe-needs-job-that-never-starts-after-unknown-job.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "job-needs/needs-unknown-job")]),
        ProbeFile::new("probe-needs-unknown-job.yml", GithubVerdict::RejectedAtLoad)
            .with_required_findings(&[(Severity::Error, "job-needs/needs-unknown-job")]),
        ProbeFile::new(
            "probe-no-job-without-needs-self-need.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "workflow-entry-job/no-job-without-needs")]),
        ProbeFile::new(
            "probe-no-job-without-needs-two-jobs.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "workflow-entry-job/no-job-without-needs")]),
    ],
);

const RESULT_TYPES_OF_JOB_AND_MATRIX_FIELDS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-10-result-types-of-job-and-matrix-fields",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-job-continue-on-error-string.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(RESULT_TYPE_THAT_GITHUB_REJECTS),
        ProbeFile::new(
            "probe-job-timeout-minutes-string.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(RESULT_TYPE_THAT_GITHUB_REJECTS),
        ProbeFile::new(
            "probe-matrix-axis-string.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(RESULT_TYPE_THAT_GITHUB_REJECTS),
        ProbeFile::new(
            "probe-matrix-expression-string.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(RESULT_TYPE_THAT_GITHUB_REJECTS),
        ProbeFile::new(
            "probe-matrix-include-item-number.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(RESULT_TYPE_THAT_GITHUB_REJECTS),
        ProbeFile::new(
            "probe-matrix-include-string.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(RESULT_TYPE_THAT_GITHUB_REJECTS),
        ProbeFile::new(
            "probe-step-continue-on-error-string.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(RESULT_TYPE_THAT_THE_RUNNER_IGNORES),
        ProbeFile::new("probe-step-timeout-minutes-string.yml", GithubVerdict::Ran)
            .with_required_findings(RESULT_TYPE_THAT_THE_RUNNER_IGNORES),
    ],
);

const RESULT_TYPES_OF_OTHER_FIELDS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-10-result-types-of-other-fields",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-concurrency-group-array.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(RESULT_TYPE_THAT_GITHUB_REJECTS),
        ProbeFile::new(
            "probe-job-environment-array.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(RESULT_TYPE_THAT_GITHUB_REJECTS),
        ProbeFile::new(
            "probe-runs-on-object-unknown-property.yml",
            GithubVerdict::RunFailedAtStartup,
        )
        .with_required_findings(RESULT_TYPE_THAT_GITHUB_REJECTS),
        ProbeFile::new(
            "probe-job-container-ports-array-control-on-ubuntu-latest.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-job-container-ports-string-on-ubuntu-latest.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(RESULT_TYPE_THAT_GITHUB_REJECTS),
        ProbeFile::new(
            "probe-job-defaults-run-string.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(RESULT_TYPE_THAT_GITHUB_REJECTS),
        ProbeFile::new(
            "probe-job-defaults-run-unknown-property.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(RESULT_TYPE_THAT_GITHUB_REJECTS),
        ProbeFile::new(
            "probe-job-env-empty-property-name.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(RESULT_TYPE_THAT_GITHUB_REJECTS),
        ProbeFile::new(
            "probe-job-env-value-object.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[(Severity::Error, "expression-type/result-type")]),
    ],
);

const STEP_IDS_AND_CONCURRENCY_GROUP: ProbeDirectory = ProbeDirectory::new(
    "2026-12-10-step-ids-and-concurrency-group",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-concurrency-group-empty.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "concurrency-group/missing-concurrency-group",
        )]),
        ProbeFile::new(
            "probe-concurrency-group-of-400-characters-control.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-concurrency-group-of-401-characters.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "concurrency-group/concurrency-group-too-long",
        )]),
        ProbeFile::new(
            "probe-step-id-of-99-characters-control.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-step-id-of-100-characters.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "step-id/invalid-step-id")]),
        ProbeFile::new(
            "probe-step-id-starting-with-digit.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "step-id/invalid-step-id")]),
        ProbeFile::new(
            "probe-step-id-with-reserved-prefix.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "step-id/reserved-step-id-prefix")]),
        ProbeFile::new(
            "probe-step-id-with-space.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "step-id/invalid-step-id")]),
    ],
);

const USES_SHELL_AND_CONTAINER_REFERENCES: ProbeDirectory = ProbeDirectory::new(
    "2026-12-10-uses-shell-and-container-references",
    &[
        ProbeFile::new("probe-control-local-action.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-control-shell-with-placeholder.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-job-container-empty-image-after-docker-prefix.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "container-image/empty-image-after-docker-prefix",
        )]),
        ProbeFile::new(
            "probe-service-container-empty-image-after-docker-prefix.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "container-image/empty-image-after-docker-prefix",
        )]),
        ProbeFile::new(
            "probe-local-action-before-checkout.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "missing-local-action/local-action-before-checkout",
        )]),
        ProbeFile::new(
            "probe-local-action-not-found.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "missing-local-action/local-action-not-found",
        )]),
        ProbeFile::new(
            "probe-remote-action-image-without-docker-prefix-on-ubuntu-latest.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[(
            Severity::Error,
            "syntax-check/container-image-without-docker-prefix",
        )]),
        ProbeFile::new(
            "probe-repository-url-in-uses-github.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[(Severity::Error, "vendor-lock-in/repository-url-in-uses")]),
        ProbeFile::new(
            "probe-repository-url-in-uses-other-host.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(&[(Severity::Error, "vendor-lock-in/repository-url-in-uses")]),
        ProbeFile::new(
            "probe-shell-arguments-without-placeholder.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "shell-name/shell-arguments-without-script-placeholder",
        )]),
        ProbeFile::new(
            "probe-shell-option-without-file-name.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "shell-name/shell-option-without-its-file-name",
        )]),
        ProbeFile::new(
            "probe-shell-unknown-name-existing-command.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "shell-name/unknown-shell-name")]),
        ProbeFile::new(
            "probe-shell-unknown-name-nonexistent-command.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "shell-name/unknown-shell-name")]),
        ProbeFile::new(
            "probe-step-uses-names-a-workflow-file.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "uses-reference/step-uses-names-a-workflow-file",
        )]),
    ],
)
.with_files_outside_the_workflows_directory(&[
    (
        "probe-image-registry/action.yml",
        ".github/actions/probe-image-registry/action.yml",
    ),
    (
        "probe-present/action.yml",
        ".github/actions/probe-present/action.yml",
    ),
])
.with_branch_on_github("probe/2026-12-10-uses-shell-and-container-references");

const YAML_ROOT_SCALAR_DOCUMENTS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-10-yaml-root-scalar-documents",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-control-root-scalar.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/wrong-value-shape")]),
        ProbeFile::new(
            "probe-content-after-document-root-in-first-document.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/wrong-value-shape")]),
    ],
);

const YAML_SCALAR_TAGS_MERGE_KEYS_AND_TEMPLATE_LIMITS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-10-yaml-scalar-tags-merge-keys-and-template-limits",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-control-defaults-run.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-alias-expansion-under-50000-events-control.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-alias-expansion-over-50000-events.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/template-limit-exceeded")]),
        ProbeFile::new(
            "probe-boolean-tag-on-yes.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/invalid-scalar-tag")]),
        ProbeFile::new(
            "probe-integer-tag-on-quoted-scalar.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/invalid-scalar-tag")]),
        ProbeFile::new(
            "probe-integer-tag-on-word.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/invalid-scalar-tag")]),
        ProbeFile::new(
            "probe-unsupported-scalar-tag.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/invalid-scalar-tag")]),
        ProbeFile::new(
            "probe-merge-key-in-defaults-run.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/file-dialect-violation")]),
        ProbeFile::new(
            "probe-nesting-30-levels-control.yml",
            GithubVerdict::RunCancelledWhileItsJobNeverStarted,
        ),
        ProbeFile::new("probe-nesting-60-levels.yml", GithubVerdict::RejectedAtLoad)
            .with_required_findings(&[(Severity::Error, "syntax-check/template-limit-exceeded")]),
    ],
);

const YAML_SCALAR_TAGS_MERGE_KEYS_AND_TEMPLATE_LIMITS_SECOND_RUN: ProbeDirectory =
    ProbeDirectory::new(
        "2026-12-10-yaml-scalar-tags-merge-keys-and-template-limits-2",
        &[
            ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
            ProbeFile::new("probe-nesting-10-levels-control.yml", GithubVerdict::Ran),
            ProbeFile::new(
                "probe-nesting-30-levels-control.yml",
                GithubVerdict::RunCancelledWhileItsJobNeverStarted,
            ),
            ProbeFile::new(
                "probe-nesting-30-levels-in-skipped-job-control.yml",
                GithubVerdict::LoadedAndSkippedItsOnlyJob,
            ),
            ProbeFile::new(
                "probe-nesting-60-levels-in-skipped-job.yml",
                GithubVerdict::RejectedAtLoad,
            )
            .with_required_findings(&[(Severity::Error, "syntax-check/template-limit-exceeded")]),
        ],
    );

const YAML_SCANNER_AND_TAG_ERRORS_IN_WORKFLOWS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-10-yaml-scanner-and-tag-errors-in-workflows",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-bad-indentation.yml", GithubVerdict::RejectedAtLoad)
            .with_required_findings(&[(Severity::Error, "syntax-check/bad-indentation")]),
        ProbeFile::new("probe-empty-alias-name.yml", GithubVerdict::RejectedAtLoad)
            .with_required_findings(&[(Severity::Error, "syntax-check/empty-alias-name")]),
        ProbeFile::new("probe-empty-anchor-name.yml", GithubVerdict::RejectedAtLoad)
            .with_required_findings(&[(Severity::Error, "syntax-check/empty-anchor-name")]),
        ProbeFile::new("probe-invalid-directive.yml", GithubVerdict::RejectedAtLoad)
            .with_required_findings(&[(Severity::Error, "syntax-check/invalid-directive")]),
        ProbeFile::new("probe-invalid-tag.yml", GithubVerdict::RejectedAtLoad)
            .with_required_findings(&[(Severity::Error, "syntax-check/invalid-tag")]),
        ProbeFile::new(
            "probe-mismatched-flow-collection-end.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "syntax-check/mismatched-flow-collection-end",
        )]),
        ProbeFile::new(
            "probe-missing-mapping-value-indicator.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "syntax-check/missing-mapping-value-indicator",
        )]),
        ProbeFile::new(
            "probe-unterminated-verbatim-tag.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unterminated-verbatim-tag")]),
    ],
);

const YAML_SCANNER_ERRORS_IN_WORKFLOWS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-10-yaml-scanner-errors-in-workflows",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-mapping-key-not-allowed.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/mapping-key-not-allowed")]),
        ProbeFile::new(
            "probe-mapping-value-not-allowed.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/mapping-value-not-allowed")]),
        ProbeFile::new(
            "probe-sequence-entry-not-allowed.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/sequence-entry-not-allowed")]),
        ProbeFile::new(
            "probe-unexpected-character.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unexpected-character")]),
        ProbeFile::new(
            "probe-unmatched-flow-collection-end.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "syntax-check/unmatched-flow-collection-end",
        )]),
        ProbeFile::new(
            "probe-unterminated-flow-collection.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unterminated-flow-collection")]),
        ProbeFile::new(
            "probe-unterminated-quoted-scalar.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unterminated-quoted-scalar")]),
    ],
);

const YAML_STRUCTURE_ERRORS_IN_WORKFLOWS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-10-yaml-structure-errors-in-workflows",
    &[
        ProbeFile::new("probe-control.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-control-second-document.yml", GithubVerdict::Ran)
            .with_required_findings(&[(
                Severity::Warning,
                "syntax-check/additional-yaml-document",
            )]),
        ProbeFile::new("probe-control-yaml-directive.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-content-after-document-root.yml", GithubVerdict::Ran)
            .with_required_findings(&[(
                Severity::Warning,
                "syntax-check/additional-yaml-document",
            )]),
        ProbeFile::new(
            "probe-missing-document-start-marker.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Warning, "syntax-check/additional-yaml-document")]),
        ProbeFile::new(
            "probe-alias-with-properties.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/alias-with-properties")]),
        ProbeFile::new(
            "probe-directive-without-document-start.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "syntax-check/directive-without-document-start",
        )]),
        ProbeFile::new(
            "probe-duplicate-anchor-on-one-node.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/duplicate-node-property")]),
        ProbeFile::new(
            "probe-duplicate-tag-directive.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/duplicate-tag-directive")]),
        ProbeFile::new(
            "probe-duplicate-tag-on-one-node.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/duplicate-node-property")]),
        ProbeFile::new(
            "probe-duplicate-yaml-directive.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/duplicate-yaml-directive")]),
        ProbeFile::new(
            "probe-missing-sequence-entry-indicator.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "syntax-check/missing-sequence-entry-indicator",
        )]),
        ProbeFile::new(
            "probe-undefined-tag-handle.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/undefined-tag-handle")]),
        ProbeFile::new("probe-unexpected-token.yml", GithubVerdict::RejectedAtLoad)
            .with_required_findings(&[(Severity::Error, "syntax-check/unexpected-token")]),
    ],
);

/// A step condition written as one string literal holds the text of the condition.
///
/// ```yaml
/// - if: ${{ 'success()' }}  # the step ran
/// - if: ${{ '' }}           # the step ran
/// - if: ${{ 'false' }}      # GitHub skipped the step
/// - uses: ./missing-action  # the step failed
/// - if: ${{ 'always()' }}   # the step ran after the failed step
/// ```
const STRING_LITERAL_CONDITIONS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-16-string-literal-conditions",
    &[
        ProbeFile::new(
            "probe-success-call-in-a-string-literal-condition.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-empty-string-literal-condition.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-false-in-a-string-literal-condition.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-always-call-in-a-string-literal-condition-after-a-failing-step.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "missing-local-action/local-action-before-checkout",
        )]),
    ],
);

/// GitHub reads a blank condition as an absent one, and the text in a condition of one string
/// literal as the condition. `success()` ran or skipped a step or job together with one without a
/// condition. Text around an expression makes a condition true.
///
/// ```yaml
/// if: ''                # run 51732406193 ran the step
/// if: ${{ '' }}         # runs 51732406270 and 51732406325 ran the job and the composite step
/// if: false             # run 51732406276 skipped the step
/// if: 0                 # run 51732406379 skipped the step
/// if: ${{ false }}      # run 51732406238 skipped the step
/// if: ${{ 'false' }}    # runs 51732406224 and 51732406146 skipped the job and the composite step
/// if: ${{ '0' }}        # run 51732406119 skipped the step
/// if: ${{ 'text' }}     # run 51732396033: "Unrecognized named-value: 'text'" at load, and run
///                       # 51732406305 failed the step that uses the composite action
/// if: x ${{ false }}    # runs 51732406286, 51732406278 and 51732406232 ran the step, the job and
///                       # the composite step
/// if: "${{ false }} "   # run 51732406199 skipped the step
/// if: success()         # ran in the first step, run 51732406240
///                       # ran after a tolerated step failure, runs 51732406258 and 51732406317
///                       # ran in a job without needs, run 51732406410
///                       # ran after a need that continue-on-error tolerates, run 51732406235
///                       # ran in an action after a failed step of the job, run 51732406406
///                       # skipped after a failed step, run 51732406228
///                       # skipped after a failed need, run 51732406065
///                       # skipped after a skipped need, run 51732406241
/// ```
const CONSTANT_CONDITIONS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-25-constant-conditions",
    &[
        ProbeFile::new(
            "probe-control-empty-quoted-step-condition.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-empty-string-literal-job-condition.yml",
            GithubVerdict::Ran,
        )
        .with_findings_github_contradicts(&[(
            Severity::Warning,
            "if-cond/constant-false-condition",
        )]),
        ProbeFile::new(
            "probe-action-composite-step-with-empty-string-literal-condition.yml",
            GithubVerdict::Ran,
        )
        .with_findings_github_contradicts(&[(
            Severity::Warning,
            "if-cond/constant-false-condition",
        )]),
        ProbeFile::new(
            "probe-control-plain-false-step-condition.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Warning, "if-cond/constant-false-condition")]),
        ProbeFile::new("probe-plain-zero-step-condition.yml", GithubVerdict::Ran)
            .with_required_findings(&[(Severity::Warning, "if-cond/constant-false-condition")]),
        ProbeFile::new(
            "probe-false-in-a-string-literal-job-condition.yml",
            GithubVerdict::LoadedAndSkippedItsOnlyJob,
        )
        .with_required_findings(&[(Severity::Warning, "if-cond/constant-false-condition")])
        .with_findings_github_contradicts(&[(
            Severity::Warning,
            "if-cond/constant-true-condition",
        )]),
        ProbeFile::new(
            "probe-action-composite-step-with-false-in-a-string-literal-condition.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Warning, "if-cond/constant-false-condition")])
        .with_findings_github_contradicts(&[(
            Severity::Warning,
            "if-cond/constant-true-condition",
        )]),
        ProbeFile::new(
            "probe-zero-in-a-string-literal-step-condition.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Warning, "if-cond/constant-false-condition")])
        .with_findings_github_contradicts(&[(
            Severity::Warning,
            "if-cond/constant-true-condition",
        )]),
        ProbeFile::new(
            "probe-word-in-a-string-literal-step-condition.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-reference/unknown-variable")])
        .with_findings_github_contradicts(&[(
            Severity::Warning,
            "if-cond/constant-true-condition",
        )]),
        ProbeFile::new(
            "probe-action-composite-step-with-word-in-a-string-literal-condition.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "expression-reference/unknown-variable")])
        .with_findings_github_contradicts(&[(
            Severity::Warning,
            "if-cond/constant-true-condition",
        )]),
        ProbeFile::new(
            "probe-control-success-call-in-the-first-step.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-success-call-after-a-step-failure-that-continue-on-error-tolerates.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-success-call-after-a-failed-step.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "missing-local-action/local-action-before-checkout",
        )]),
        ProbeFile::new(
            "probe-success-call-in-a-job-without-needs.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-success-call-in-a-job-after-a-failed-need.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "missing-local-action/local-action-before-checkout",
        )]),
        ProbeFile::new(
            "probe-success-call-in-a-job-after-a-skipped-need.yml",
            GithubVerdict::LoadedAndSkippedEveryJob,
        ),
        ProbeFile::new(
            "probe-success-call-in-a-job-after-a-failed-need-with-continue-on-error.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-action-composite-first-step-with-success-call-after-a-failed-job-step.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "missing-local-action/local-action-not-found",
        )]),
        ProbeFile::new(
            "probe-action-composite-step-with-success-call-after-a-tolerated-step-failure.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-control-false-expression-step-condition.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Warning, "if-cond/constant-false-condition")]),
        ProbeFile::new(
            "probe-text-before-a-false-expression-in-a-step-condition.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Error, "if-cond/text-around-expression")]),
        ProbeFile::new(
            "probe-text-before-a-false-expression-in-a-job-condition.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Error, "if-cond/text-around-expression")]),
        ProbeFile::new(
            "probe-action-composite-step-with-text-before-a-false-expression-in-its-condition.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Error, "if-cond/text-around-expression")]),
        ProbeFile::new(
            "probe-space-after-a-false-expression-in-a-step-condition.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Warning, "if-cond/constant-false-condition")])
        .with_findings_github_contradicts(&[(Severity::Error, "if-cond/text-around-expression")]),
    ],
)
.with_files_outside_the_workflows_directory(&[
    (
        "probe-composite-first-step-with-success-call/action.yml",
        ".github/actions/probe-composite-first-step-with-success-call/action.yml",
    ),
    (
        "probe-composite-step-with-empty-string-literal-condition/action.yml",
        ".github/actions/probe-composite-step-with-empty-string-literal-condition/action.yml",
    ),
    (
        "probe-composite-step-with-false-in-a-string-literal-condition/action.yml",
        ".github/actions/probe-composite-step-with-false-in-a-string-literal-condition/action.yml",
    ),
    (
        "probe-composite-step-with-success-call-after-a-tolerated-step-failure/action.yml",
        concat!(
            ".github/actions/",
            "probe-composite-step-with-success-call-after-a-tolerated-step-failure/action.yml"
        ),
    ),
    (
        "probe-composite-step-with-text-before-a-false-expression-in-its-condition/action.yml",
        concat!(
            ".github/actions/",
            "probe-composite-step-with-text-before-a-false-expression-in-its-condition/action.yml"
        ),
    ),
    (
        "probe-composite-step-with-word-in-a-string-literal-condition/action.yml",
        ".github/actions/probe-composite-step-with-word-in-a-string-literal-condition/action.yml",
    ),
]);

/// GitHub ignores whitespace at the two ends of a condition of a workflow job or step. In a
/// composite step the same whitespace is text.
///
/// ```yaml
/// env: { PROBED: "${{ false }} " }  # run 51735185001 printed "[false ]"
/// if: "${{ true }} "               # run 51735185473 ran the step
/// if: " ${{ false }}"              # run 51735185057 skipped the step
/// if: |                            # run 51735185138 skipped the step
///   ${{ false }}
/// if: "${{ false }} "              # run 51735184960 skipped the job, and run 51735185167 ran the
///                                  # composite step
/// if: "${{ false }} ${{ false }}"  # run 51735185095 ran the step
/// if: x ${{ false }}               # run 51735185097 skipped the step after a failed step
/// if: x ${{ always() }}            # run 51735184941 ran the step after a failed step
/// if: ${{ ' ' }}                   # run 51735184886 ran the step
/// if: ${{ 'null' }}                # run 51735184994 skipped the step
/// if: ${{ 'always' }}              # run 51735180355: "Unrecognized named-value: 'always'" at load
/// if: ${{ 'text' }}                # run 51735183167: "Unrecognized named-value: 'text'" at load,
///                                  # on a job
/// if: success()                    # run 51735184820 skipped the composite step after a failed
///                                  # one, together with one without a condition
/// if: always()                     # run 51735184820 ran the composite step after a failed one,
///                                  # and run 51735185269 ran the job after a failed need
/// ```
///
/// Runs 51735185167 and 51735184820 fetched the commit with a `git fetch` step where the files
/// here use `actions/checkout`.
const CONDITION_FOLLOW_UPS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-25-condition-follow-ups",
    &[
        ProbeFile::new(
            "probe-control-space-after-a-false-expression-in-an-env-value.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-control-space-after-a-true-expression-in-a-step-condition.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Warning, "if-cond/constant-true-condition")])
        .with_findings_github_contradicts(&[(Severity::Error, "if-cond/text-around-expression")]),
        ProbeFile::new(
            "probe-space-before-a-false-expression-in-a-step-condition.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Warning, "if-cond/constant-false-condition")])
        .with_findings_github_contradicts(&[(Severity::Error, "if-cond/text-around-expression")]),
        ProbeFile::new(
            "probe-line-break-after-a-false-expression-in-a-step-condition.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Warning, "if-cond/constant-false-condition")])
        .with_findings_github_contradicts(&[(Severity::Error, "if-cond/text-around-expression")]),
        ProbeFile::new(
            "probe-space-after-a-false-expression-in-a-job-condition.yml",
            GithubVerdict::LoadedAndSkippedItsOnlyJob,
        )
        .with_required_findings(&[(Severity::Warning, "if-cond/constant-false-condition")])
        .with_findings_github_contradicts(&[(Severity::Error, "if-cond/text-around-expression")]),
        ProbeFile::new(
            "probe-action-composite-step-with-space-after-a-false-expression-in-its-condition.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Error, "if-cond/text-around-expression")]),
        ProbeFile::new(
            "probe-space-between-two-false-expressions-in-a-step-condition.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Error, "if-cond/text-around-expression")]),
        ProbeFile::new(
            "probe-text-before-a-false-expression-in-a-step-condition-after-a-failed-step.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[
            (
                Severity::Error,
                "missing-local-action/local-action-before-checkout",
            ),
            (Severity::Error, "if-cond/text-around-expression"),
        ]),
        ProbeFile::new(
            "probe-text-before-an-always-call-in-a-step-condition-after-a-failed-step.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[
            (
                Severity::Error,
                "missing-local-action/local-action-before-checkout",
            ),
            (Severity::Error, "if-cond/text-around-expression"),
        ]),
        ProbeFile::new(
            "probe-blank-string-literal-step-condition.yml",
            GithubVerdict::Ran,
        )
        .with_findings_github_contradicts(&[(
            Severity::Warning,
            "if-cond/constant-true-condition",
        )]),
        ProbeFile::new(
            "probe-null-in-a-string-literal-step-condition.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Warning, "if-cond/constant-false-condition")])
        .with_findings_github_contradicts(&[(
            Severity::Warning,
            "if-cond/constant-true-condition",
        )]),
        ProbeFile::new(
            "probe-always-word-in-a-string-literal-step-condition.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-call/missing-call")])
        .with_findings_github_contradicts(&[(
            Severity::Warning,
            "if-cond/constant-true-condition",
        )]),
        ProbeFile::new(
            "probe-word-in-a-string-literal-job-condition.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-reference/unknown-variable")])
        .with_findings_github_contradicts(&[(
            Severity::Warning,
            "if-cond/constant-true-condition",
        )]),
        ProbeFile::new(
            "probe-action-composite-step-with-success-call-after-a-failed-composite-step.yml",
            GithubVerdict::StepFailedOnItsOwnExitCommand,
        ),
        ProbeFile::new(
            "probe-always-call-in-a-job-after-a-failed-need.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "missing-local-action/local-action-before-checkout",
        )]),
    ],
)
.with_files_outside_the_workflows_directory(&[
    (
        "probe-composite-step-with-space-after-a-false-expression-in-its-condition/action.yml",
        concat!(
            ".github/actions/",
            "probe-composite-step-with-space-after-a-false-expression-in-its-condition/action.yml"
        ),
    ),
    (
        "probe-composite-step-with-success-call-after-a-failed-composite-step/action.yml",
        concat!(
            ".github/actions/",
            "probe-composite-step-with-success-call-after-a-failed-composite-step/action.yml"
        ),
    ),
]);

const GO_DIFFERENCES_PROBE_DIRECTORY: &str = "2026-12-15-go-differences";

const GO_DIFFERENCES_FILES_OUTSIDE_THE_WORKFLOWS_DIRECTORY: &[(&str, &str)] = &[
    (
        "probe-branding-color-unknown/action.yml",
        ".github/actions/probe-branding-color-unknown/action.yml",
    ),
    (
        "probe-composite-step-uses-empty/action.yml",
        ".github/actions/probe-composite-step-uses-empty/action.yml",
    ),
    (
        "probe-composite-step-uses-workflow-file/action.yml",
        ".github/actions/probe-composite-step-uses-workflow-file/action.yml",
    ),
    (
        "probe-image-dockerfile-with-suffix/Dockerfile.dev",
        ".github/actions/probe-image-dockerfile-with-suffix/Dockerfile.dev",
    ),
    (
        "probe-image-dockerfile-with-suffix/action.yml",
        ".github/actions/probe-image-dockerfile-with-suffix/action.yml",
    ),
    (
        "probe-image-named-containerfile/Containerfile",
        ".github/actions/probe-image-named-containerfile/Containerfile",
    ),
    (
        "probe-image-named-containerfile/action.yml",
        ".github/actions/probe-image-named-containerfile/action.yml",
    ),
    (
        "probe-image-with-dockerfile-suffix-name/action.yml",
        ".github/actions/probe-image-with-dockerfile-suffix-name/action.yml",
    ),
    (
        "probe-image-with-dockerfile-suffix-name/build.Dockerfile",
        ".github/actions/probe-image-with-dockerfile-suffix-name/build.Dockerfile",
    ),
    (
        "probe-input-null/action.yml",
        ".github/actions/probe-input-null/action.yml",
    ),
    (
        "probe-insert-mapping-in-step-env/action.yml",
        ".github/actions/probe-insert-mapping-in-step-env/action.yml",
    ),
    (
        "probe-nested-100-collections-through-sequences/action.yml",
        ".github/actions/probe-nested-100-collections-through-sequences/action.yml",
    ),
    (
        "probe-nested-101-collections-through-sequences/action.yml",
        ".github/actions/probe-nested-101-collections-through-sequences/action.yml",
    ),
    (
        "probe-post-if-without-post/action.yml",
        ".github/actions/probe-post-if-without-post/action.yml",
    ),
    (
        "probe-post-if-without-post/index.js",
        ".github/actions/probe-post-if-without-post/index.js",
    ),
    (
        "probe-pre-if-without-pre/action.yml",
        ".github/actions/probe-pre-if-without-pre/action.yml",
    ),
    (
        "probe-pre-if-without-pre/index.js",
        ".github/actions/probe-pre-if-without-pre/index.js",
    ),
    (
        "probe-runtime-python3/action.yml",
        ".github/actions/probe-runtime-python3/action.yml",
    ),
    (
        "probe-with-name-and-description/action.yml",
        ".github/actions/probe-with-name-and-description/action.yml",
    ),
    (
        "probe-without-description/action.yml",
        ".github/actions/probe-without-description/action.yml",
    ),
    (
        "probe-without-name/action.yml",
        ".github/actions/probe-without-name/action.yml",
    ),
    (
        "probe-go-differences-callee-at-repository-root.yml",
        "probe-go-differences-callee-at-repository-root.yml",
    ),
];

const GO_DIFFERENCES_GAPS: ProbeDirectory = ProbeDirectory::new(
    GO_DIFFERENCES_PROBE_DIRECTORY,
    &[
        ProbeFile::new(
            "probe-upper-case-event-name-as-a-mapping-key.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-upper-case-schedule-event-with-null-value.yml",
            GithubVerdict::Ran,
        )
        .with_findings_github_contradicts(&[(Severity::Error, "syntax-check/wrong-value-shape")]),
        ProbeFile::new(
            "probe-upper-case-schedule-event-with-a-cron-entry.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/wrong-value-shape")]),
        ProbeFile::new(
            "probe-call-of-repository-workflow-at-repository-root.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "reusable-workflow-path/reusable-workflow-outside-workflows-directory",
        )]),
        ProbeFile::new(
            "probe-control-call-of-repository-workflow-in-workflows-directory.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-env-context-in-snapshot-if.yml",
            GithubVerdict::RunFailedAtStartupOnASnapshotThePersonalProbeRepositoryCannotTake,
        )
        .with_findings_github_contradicts(&[(
            Severity::Error,
            "context-availability/unavailable-context",
        )]),
        ProbeFile::new(
            "probe-runner-context-in-snapshot-if.yml",
            GithubVerdict::RunFailedAtStartupOnASnapshotThePersonalProbeRepositoryCannotTake,
        )
        .with_findings_github_contradicts(&[(
            Severity::Error,
            "context-availability/unavailable-context",
        )]),
        ProbeFile::new(
            "probe-control-github-context-in-snapshot-if.yml",
            GithubVerdict::RunFailedAtStartupOnASnapshotThePersonalProbeRepositoryCannotTake,
        ),
        ProbeFile::new(
            "probe-empty-types-under-repository-dispatch.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-empty-types-under-push.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-runs-on-mapping-with-empty-labels-and-no-group.yml",
            GithubVerdict::RunQueuedWhileItsJobWaitsForARunner,
        ),
        ProbeFile::new(
            "probe-paths-and-paths-ignore-under-pull-request-review.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(FILTER_WITH_ITS_IGNORE_FILTER),
        ProbeFile::new(
            "probe-undeclared-secret-in-called-workflow-with-secrets-inherit.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-undeclared-secret-in-called-workflow-without-secrets.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-trailing-space-in-path-pattern.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-line-break-in-path-pattern.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-image-version-versions-with-unclosed-class.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-control-image-version-versions-plain.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-job-container-null.yml", GithubVerdict::Ran)
            .with_findings_github_contradicts(&[(
                Severity::Error,
                "container-runner/container-on-runner-without-docker-daemon",
            )]),
        ProbeFile::new("probe-step-timeout-minutes-zero.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-step-timeout-minutes-negative-fraction.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-matrix-include-with-plain-null-key.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/empty-string")]),
        ProbeFile::new(
            "probe-control-matrix-include-with-quoted-null-key.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-workflow-defaults-empty-mapping.yml",
            GithubVerdict::Ran,
        )
        .with_findings_github_contradicts(&[(
            Severity::Warning,
            "empty-defaults/defaults-without-setting",
        )]),
        ProbeFile::new(
            "probe-workflow-defaults-null.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/wrong-value-shape")]),
        ProbeFile::new(
            "probe-object-index-with-boolean-key.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-object-index-with-number-key.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-object-index-with-null-key.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-array-index-with-numeric-string.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-array-index-with-word-string.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-env-index-with-number.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-workflow-call-secrets-null.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/wrong-value-shape")]),
        ProbeFile::new(
            "probe-schedule-as-the-only-event-in-string-form.yml",
            GithubVerdict::LoadedWithoutARun,
        ),
        ProbeFile::new(
            "probe-schedule-as-the-only-event-in-sequence-form.yml",
            GithubVerdict::LoadedWithoutARun,
        ),
        ProbeFile::new(
            "probe-call-of-workflow-with-null-output-value.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-float-literal-above-double-range.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-syntax/invalid-syntax")]),
        ProbeFile::new(
            "probe-integer-literal-above-int32-range.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-object-filter-over-runner-context.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-object-filter-over-env-context.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-container-action-image-named-containerfile.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-docker-daemon",
        )]),
        ProbeFile::new(
            "probe-container-action-image-dockerfile-with-suffix.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-docker-daemon",
        )]),
        ProbeFile::new(
            "probe-container-action-image-with-dockerfile-suffix-name.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "container-action-runner/container-action-on-runner-without-docker-daemon",
        )]),
        ProbeFile::new(
            "probe-node-action-pre-if-without-pre.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-node-action-post-if-without-post.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-composite-action-without-name.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-composite-action-without-description.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-control-composite-action-with-name-and-description.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-max-parallel-fraction-from-expression.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-max-parallel-zero-from-expression.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-max-parallel-fraction-literal.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-max-parallel-zero-literal.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-action-manifest-nested-100-collections-through-sequences.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-action-manifest-nested-101-collections-through-sequences.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/template-limit-exceeded")]),
        ProbeFile::new(
            "probe-insert-mapping-in-composite-step-env.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "syntax-check/inserted-collection-not-expected",
        )]),
        ProbeFile::new(
            "probe-control-invalid-file-without-push-trigger.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "workflow-entry-job/no-job-without-needs")]),
    ],
)
.with_files_outside_the_workflows_directory(GO_DIFFERENCES_FILES_OUTSIDE_THE_WORKFLOWS_DIRECTORY);

const GO_DIFFERENCES_LINTS: ProbeDirectory = ProbeDirectory::new(
    GO_DIFFERENCES_PROBE_DIRECTORY,
    &[
        ProbeFile::new(
            "probe-unknown-key-under-defaults-run.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unknown-key")])
        .with_findings_github_contradicts(&[(
            Severity::Warning,
            "empty-defaults/defaults-without-setting",
        )]),
        ProbeFile::new(
            "probe-object-as-first-argument-of-contains.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-object-as-first-argument-of-startswith.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-expression-in-workflow-run-workflows-filter.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/empty-string")]),
        ProbeFile::new(
            "probe-array-compared-with-string-in-step-if.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Warning, "if-cond/constant-false-condition")]),
        ProbeFile::new(
            "probe-call-of-workflow-with-yaml-error.yml",
            GithubVerdict::RejectedAtLoad,
        ),
        ProbeFile::new(
            "probe-call-of-empty-workflow-file.yml",
            GithubVerdict::RejectedAtLoad,
        ),
    ],
)
.with_files_outside_the_workflows_directory(GO_DIFFERENCES_FILES_OUTSIDE_THE_WORKFLOWS_DIRECTORY);

const GO_DIFFERENCES_POSITIONS: ProbeDirectory = ProbeDirectory::new(
    GO_DIFFERENCES_PROBE_DIRECTORY,
    &[
        ProbeFile::new(
            "probe-job-container-mapping-without-image.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "container-image/container-without-image")]),
        ProbeFile::new(
            "probe-service-without-image.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "container-image/container-without-image")]),
        ProbeFile::new(
            "probe-job-container-with-upper-case-image-key.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unknown-key")]),
        ProbeFile::new(
            "probe-concurrency-queue-max-with-cancel-in-progress-position.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(
            Severity::Error,
            "concurrency-group/queue-maximum-with-cancel-in-progress",
        )]),
        ProbeFile::new(
            "probe-expression-in-workflow-defaults-run-shell.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/expression-not-allowed")]),
        ProbeFile::new("probe-on-null.yml", GithubVerdict::RejectedAtLoad)
            .with_required_findings(&[(Severity::Error, "syntax-check/empty-string")]),
        ProbeFile::new(
            "probe-empty-schedule-sequence-position.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "events/schedule-without-entries")]),
        ProbeFile::new(
            "probe-branches-ignore-after-branches.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(FILTER_WITH_ITS_IGNORE_FILTER),
        ProbeFile::new(
            "probe-branches-ignore-before-branches.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(FILTER_WITH_ITS_IGNORE_FILTER),
        ProbeFile::new(
            "probe-concurrency-without-group.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(MISSING_REQUIRED_KEY),
        ProbeFile::new(
            "probe-snapshot-without-image-name.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(MISSING_REQUIRED_KEY),
        ProbeFile::new(
            "probe-job-without-runs-on.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(MISSING_REQUIRED_KEY),
        ProbeFile::new(
            "probe-environment-without-name.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(MISSING_REQUIRED_KEY),
        ProbeFile::new(
            "probe-needs-cycle-position.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "job-needs/needs-dependency-cycle")]),
        ProbeFile::new(
            "probe-needs-unknown-job-position.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "job-needs/needs-unknown-job")]),
        ProbeFile::new(
            "probe-workflow-without-entry-job.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "workflow-entry-job/no-job-without-needs")]),
        ProbeFile::new(
            "probe-workflow-call-input-without-type.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(MISSING_REQUIRED_KEY),
        ProbeFile::new(
            "probe-workflow-call-input-null.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/wrong-value-shape")]),
        ProbeFile::new(
            "probe-workflow-call-output-null.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/wrong-value-shape")]),
        ProbeFile::new(
            "probe-wait-and-wait-all-in-one-step.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/ambiguous-step-kind")]),
        ProbeFile::new(
            "probe-workflow-dispatch-with-26-inputs.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "events/too-many-workflow-dispatch-inputs")]),
        ProbeFile::new(
            "probe-action-branding-color-unknown.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(Severity::Warning, "action-branding/unknown-branding-color")])
        .with_findings_github_contradicts(&[(Severity::Error, "syntax-check/disallowed-value")]),
        ProbeFile::new(
            "probe-action-runtime-python3.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/disallowed-value")]),
        ProbeFile::new("probe-on-empty-mapping.yml", GithubVerdict::RejectedAtLoad)
            .with_required_findings(&[(
                Severity::Error,
                "empty-triggers/workflow-without-triggers",
            )]),
        ProbeFile::new(
            "probe-expression-syntax-error-position.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-syntax/invalid-syntax")]),
        ProbeFile::new(
            "probe-unclosed-expression-position.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/invalid-template")]),
        ProbeFile::new(
            "probe-expression-in-workflow-name-position.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/expression-not-allowed")]),
        ProbeFile::new(
            "probe-action-composite-step-uses-empty.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/invalid-uses-reference")]),
        ProbeFile::new(
            "probe-matrix-exclude-empty-entry-position.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "matrix/empty-matrix-exclude-entry")]),
        ProbeFile::new(
            "probe-matrix-exclude-unknown-key-position.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "matrix/unknown-matrix-exclude-key")]),
        ProbeFile::new(
            "probe-unknown-key-at-workflow-root-position.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unknown-key")]),
        ProbeFile::new(
            "probe-duplicate-key-position.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/duplicate-key")]),
        ProbeFile::new(
            "probe-wrong-value-shape-position.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/wrong-value-shape")]),
        ProbeFile::new("probe-action-input-null.yml", GithubVerdict::StepFailed)
            .with_required_findings(&[(Severity::Error, "syntax-check/wrong-value-shape")]),
        ProbeFile::new(
            "probe-action-composite-step-uses-workflow-file.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(
            Severity::Error,
            "uses-reference/step-uses-names-a-workflow-file",
        )]),
    ],
)
.with_files_outside_the_workflows_directory(GO_DIFFERENCES_FILES_OUTSIDE_THE_WORKFLOWS_DIRECTORY);

/// GitHub reads the configuration of `workflow_call` only under the exact key, and reads a flow
/// key with a colon and no value as an event name with the colon. GitHub rejects a file whose
/// aliases expand to more than 50000 YAML events with "Maximum YAML nodes exceeded" and no
/// position.
///
/// ```yaml
/// on:
///   Workflow_Call:          # the run ran
///     inputs: {x: {type: notatype}}
/// on: {push: {}, pull_request:}  # GitHub rejected the file at 2:38
/// ```
const EVENT_KEY_MEASUREMENTS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-16-g1-g99",
    &[
        ProbeFile::new("probe-g1-upper-valid.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-g1-upper-notatype.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-g1-lower-valid.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-g1-lower-notatype.yml", GithubVerdict::RejectedAtLoad),
        ProbeFile::new(
            "probe-g99-flow-pull-request-colon.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unknown-event")]),
        ProbeFile::new(
            "probe-g99-flow-dispatch-first.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unknown-event")]),
        ProbeFile::new(
            "probe-yaml-excessive-aliasing.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/template-limit-exceeded")]),
    ],
);

/// GitHub reads a plain flow key that a `:` and a flow indicator follow as a name that ends in
/// `:`, and compares that name with the other keys of the mapping.
///
/// ```yaml
/// on: {push: {}, push:}     # run 49801510444: only "Unexpected value 'push:'"
/// on: {push:, push: {}}     # run 49801504373: rejected
/// on: {"push:": {}, push:}  # run 49801507783: unexpected 'push:', 'push:' is already defined
/// ```
const FLOW_EVENT_KEYS_WITH_A_COLON: ProbeDirectory = ProbeDirectory::new(
    "2026-12-16-flow-event-keys-with-a-colon",
    &[
        ProbeFile::new("probe-push-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-push-then-push-with-a-colon.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unknown-event")])
        .with_findings_github_contradicts(&[(Severity::Error, "syntax-check/duplicate-key")]),
        ProbeFile::new(
            "probe-push-with-a-colon-then-push.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unknown-event")])
        .with_findings_github_contradicts(&[(Severity::Error, "syntax-check/duplicate-key")]),
        ProbeFile::new(
            "probe-quoted-push-with-a-colon-then-push-with-a-colon.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[
            (Severity::Error, "syntax-check/unknown-event"),
            (Severity::Error, "syntax-check/duplicate-key"),
        ]),
    ],
);

/// GitHub rejects a workflow whose call path reaches a workflow that it rejects at load.
///
/// ```yaml
/// bogus: 1                                # behind a wrapper: run 49801519527 rejected the entry
/// on: {workflow_call: {}, pull_request:}  # run 49801519262 rejected the caller
/// ```
///
/// The entry that calls a valid callee through a wrapper ran: run 49801519941.
const CALL_CHAIN_TO_A_WORKFLOW_GITHUB_REJECTS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-16-call-chain-to-a-workflow-github-rejects",
    &[
        ProbeFile::new(
            "probe-entry-through-a-wrapper-to-an-unknown-root-key.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unknown-key")]),
        ProbeFile::new(
            "probe-call-of-a-workflow-with-a-flow-event-key-with-a-colon.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unknown-event")]),
        ProbeFile::new(
            "probe-entry-through-a-wrapper-control.yml",
            GithubVerdict::Ran,
        ),
    ],
);

/// GitHub ran a workflow that inserts `max-parallel` into `strategy`: run 48331006818 of
/// kjanat/action-ref-lab at commit b6b5ad2ec5a3bcf9afb2426f7f8531035c0daf18.
///
/// ```yaml
/// strategy:
///   fail-fast: true
///   ${{ insert }}:
///     max-parallel: 2
///   matrix:
///     os: [literal]
/// ```
const STRATEGY_INSERT_MAX_PARALLEL: ProbeDirectory = ProbeDirectory::new(
    "2026-12-17-strategy-insert-max-parallel",
    &[ProbeFile::new(
        "probe-strategy-insert-max-parallel.yml",
        GithubVerdict::Ran,
    )],
);

/// GitHub compares a `wait` target with the step IDs with their case. Run 49961001182 loaded
/// `wait: CHECKOUT` after `id: checkout`, and the wait returned at once. The control, run
/// 49961001161, waited.
const WAIT_ID_CASE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-17-wait-id-case",
    &[
        ProbeFile::new(
            "probe-wait-for-a-background-step-control.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-wait-for-a-background-step-in-other-case.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "parallel-steps/reference-to-step-not-in-background",
        )])
        .with_findings_github_contradicts(&[(
            Severity::Error,
            "parallel-steps/reference-to-unknown-step",
        )]),
    ],
);

/// GitHub compares a `cancel` target with the step IDs with their case. Run 49961766113 loaded
/// `cancel: CHECKOUT` after the background step `id: checkout`, cancelled nothing, and the step
/// ran its `sleep 20` to success. The control, run 49961765982, cancelled the step.
const CANCEL_ID_CASE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-17-cancel-id-case",
    &[
        ProbeFile::new(
            "probe-cancel-a-background-step-control.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-cancel-a-background-step-in-other-case.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "parallel-steps/reference-to-step-not-in-background",
        )])
        .with_findings_github_contradicts(&[(
            Severity::Error,
            "parallel-steps/reference-to-unknown-step",
        )]),
    ],
);

/// GitHub loads a `wait` or `cancel` that names a child of an earlier parallel group, and the step
/// does nothing. Run 49962079822 ran `wait: inner` after the group had ended, and it returned at
/// once. Run 49962079790 ran `cancel: inner`, and the child ran its `sleep 10` to success. The
/// control is run 49962079891.
const PARALLEL_CHILD_TARGET: ProbeDirectory = ProbeDirectory::new(
    "2026-12-17-parallel-child-target",
    &[
        ProbeFile::new("probe-parallel-group-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-wait-for-a-parallel-group-child.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "parallel-steps/reference-to-step-not-in-background",
        )])
        .with_findings_github_contradicts(&[(
            Severity::Error,
            "parallel-steps/reference-to-unknown-step",
        )]),
        ProbeFile::new(
            "probe-cancel-for-a-parallel-group-child.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(&[(
            Severity::Warning,
            "parallel-steps/reference-to-step-not-in-background",
        )])
        .with_findings_github_contradicts(&[(
            Severity::Error,
            "parallel-steps/reference-to-unknown-step",
        )]),
    ],
);

/// GitHub rejects `if` on a `wait`, `wait-all` or `cancel` step at load with "Unexpected value
/// 'if'": runs 49972622037, 49972620468 and 49972623494. The control, run 49972625179, ran.
const WAIT_STEP_IF: ProbeDirectory = ProbeDirectory::new(
    "2026-12-17-wait-step-if",
    &[
        ProbeFile::new("probe-wait-step-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-wait-step-with-if-false.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unknown-key")]),
        ProbeFile::new(
            "probe-wait-all-step-with-if-false.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unknown-key")]),
        ProbeFile::new(
            "probe-cancel-step-with-if-false.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/unknown-key")]),
    ],
);

/// The runner stops at the first falsy operand of `&&` and the first truthy operand of `||`.
///
/// ```yaml
/// if: ${{ false && fromJSON('bad') }}  # run 49976527338 skipped the step
/// if: ${{ true || fromJSON('bad') }}   # run 49976527299 ran the step
/// if: ${{ fromJSON('bad') && false }}  # run 49976527321 failed the step in fromJSON
/// if: ${{ false }}                     # run 49976527326 skipped the step
/// ```
const SHORT_CIRCUIT_RUN_TIME_FAILURE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-17-short-circuit-run-time-failure",
    &[
        ProbeFile::new("probe-false-control.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-false-and-failing-call.yml", GithubVerdict::Ran)
            .with_findings_github_contradicts(&[(Severity::Error, "expression-call/invalid-json")]),
        ProbeFile::new("probe-true-or-failing-call.yml", GithubVerdict::Ran)
            .with_findings_github_contradicts(&[(Severity::Error, "expression-call/invalid-json")]),
        ProbeFile::new(
            "probe-failing-call-and-false.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "expression-call/invalid-json")]),
    ],
);

/// `case()` evaluates its predicates in order, and only the chosen value.
///
/// ```yaml
/// if: ${{ case(true, 'a', fromJSON('bad')) == 'a' }}   # run 49977279261 ran the step
/// if: ${{ case(false, fromJSON('bad'), 'b') == 'b' }}  # run 49977279374 ran the step
/// if: ${{ case(fromJSON('bad'), 'a', 'b') == 'a' }}    # run 49977280446 failed the step
/// if: ${{ case(true, 'a', 'b') == 'a' }}               # run 49977279456 ran the step
/// ```
const CASE_BRANCH_EVALUATION: ProbeDirectory = ProbeDirectory::new(
    "2026-12-17-case-branch-evaluation",
    &[
        ProbeFile::new("probe-case-control.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-case-unchosen-default.yml", GithubVerdict::Ran)
            .with_findings_github_contradicts(&[(Severity::Error, "expression-call/invalid-json")]),
        ProbeFile::new("probe-case-unchosen-value.yml", GithubVerdict::Ran)
            .with_findings_github_contradicts(&[(Severity::Error, "expression-call/invalid-json")]),
        ProbeFile::new(
            "probe-case-failing-predicate.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "expression-call/invalid-json")]),
    ],
);

/// GitHub loaded each file and failed its run at startup with "`snapshot` is not supported for
/// personal repositories.": runs 50133171182, 50133173682 and 50134008124.
///
/// ```yaml
/// snapshot:
///   image-name: ${{ github.event_name }}
/// ```
const SNAPSHOT_IMAGE_NAME_EXPRESSION: ProbeDirectory = ProbeDirectory::new(
    "2026-12-17-snapshot-image-name-expression",
    &[
        ProbeFile::new(
            "probe-snapshot-image-name-literal-control.yml",
            GithubVerdict::RunFailedAtStartupOnASnapshotThePersonalProbeRepositoryCannotTake,
        ),
        ProbeFile::new(
            "probe-snapshot-image-name-expression.yml",
            GithubVerdict::RunFailedAtStartupOnASnapshotThePersonalProbeRepositoryCannotTake,
        ),
        ProbeFile::new(
            "probe-snapshot-image-name-context-expression.yml",
            GithubVerdict::RunFailedAtStartupOnASnapshotThePersonalProbeRepositoryCannotTake,
        ),
    ],
);

/// GitHub reads an infinity literal only in the spelling `Infinity`.
///
/// ```yaml
/// if: ${{ -Infinity < 0 }}  # run 50148310969 ran the step
/// if: ${{ -infinity < 0 }}  # run 50148306002: "Unexpected symbol: '-infinity'" at load
/// ```
const INFINITY_LITERAL_CASE: ProbeDirectory = ProbeDirectory::new(
    "2026-12-17-infinity-literal-case",
    &[
        ProbeFile::new("probe-signed-infinity-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-signed-infinity-lower-case.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "expression-syntax/invalid-syntax")]),
    ],
);

/// GitHub reads `NaN` as a number that equals nothing, itself included.
///
/// ```yaml
/// if: ${{ NaN }}         # run 50149528826 skipped the step
/// if: ${{ NaN == NaN }}  # run 50149528650 skipped the step
/// if: ${{ NaN != NaN }}  # run 50149529884 ran the step
/// timeout-minutes: ${{ NaN }}  # run 50149528590 ran the job
/// ```
const NAN_LITERAL: ProbeDirectory = ProbeDirectory::new(
    "2026-12-17-nan-literal",
    &[
        ProbeFile::new("probe-nan-condition.yml", GithubVerdict::Ran)
            .with_required_findings(&[(Severity::Warning, "if-cond/constant-false-condition")]),
        ProbeFile::new("probe-nan-equals-nan.yml", GithubVerdict::Ran)
            .with_required_findings(&[(Severity::Warning, "if-cond/constant-false-condition")]),
        ProbeFile::new("probe-nan-job-timeout.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-nan-not-equal-nan-control.yml", GithubVerdict::Ran)
            .with_required_findings(&[(Severity::Warning, "if-cond/constant-true-condition")]),
    ],
);

/// GitHub runs a job or step whose `timeout-minutes` is a plain number past the range of a
/// double, such as `+` followed by 400 nines.
///
/// Runs 50149772855, 50149770702 and 50149770805 succeeded.
const TIMEOUT_OVERFLOW: ProbeDirectory = ProbeDirectory::new(
    "2026-12-17-timeout-overflow",
    &[
        ProbeFile::new(
            "probe-job-timeout-negative-overflow.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-job-timeout-positive-overflow.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-step-timeout-positive-overflow.yml",
            GithubVerdict::Ran,
        ),
    ],
);

/// GitHub starts a call whose `number` input gets a plain number past the range of a double, and
/// the called job never runs a step.
///
/// ```yaml
/// with:
///   n: 5  # run 50150877359 ran the called job
///   n: 999…  # 400 nines, run 50150877100: the called job got a runner and was cancelled at 15m
/// ```
const NUMBER_INPUT_OVERFLOW: ProbeDirectory = ProbeDirectory::new(
    "2026-12-17-number-input-overflow",
    &[
        ProbeFile::new("probe-number-input-control.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-number-input-overflow.yml",
            GithubVerdict::RunCancelledWhileItsJobNeverStarted,
        )
        .with_required_findings(&[(
            Severity::Error,
            "workflow-call/number-input-value-past-the-range-of-a-double",
        )]),
    ],
);

/// GitHub printed the command of each shell in the `shell:` line of its log. Every file names its
/// branch in the `push` trigger, as GitHub ran it.
///
/// - [`probe/2026-12-25-which-shell-runs`][first-branch]
/// - [`probe/2026-12-25-conditions-and-shells-follow-up`][second-branch]
///
/// [first-branch]: https://github.com/kjanat/action-ref-lab/tree/508bf061a5e7c6f290e91f1688f114be0155944f
/// [second-branch]: https://github.com/kjanat/action-ref-lab/tree/0ba2b4e915cdb0b7ec8a16a3cec8937baa54f68b
const STEP_SHELLS: ProbeDirectory = ProbeDirectory::new(
    "2026-12-25-step-shells",
    &[
        ProbeFile::new(
            "probe-control-default-shell-on-linux.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-shell-bash-on-linux.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-control-job-defaults-shell-over-workflow-defaults-shell.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-job-defaults-run-without-shell-under-workflow-defaults-shell.yml",
            GithubVerdict::ScriptFailedItsOwnCheckOfItsShell,
        ),
        ProbeFile::new(
            "probe-job-defaults-shell-under-workflow-defaults-working-directory.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-job-defaults-run-empty-mapping-under-workflow-defaults-shell.yml",
            GithubVerdict::Ran,
        )
        .with_findings_github_contradicts(&[(
            Severity::Warning,
            "empty-defaults/defaults-without-setting",
        )]),
        ProbeFile::new(
            "probe-job-defaults-empty-mapping-under-workflow-defaults-shell.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-job-defaults-shell-from-matrix.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-job-defaults-shell-with-matrix-value-between-text.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-action-composite-step-shell-from-logical-expression.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-control-step-shell-from-string-literal-expression.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-step-shell-from-matrix.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/expression-not-allowed")]),
        ProbeFile::new(
            "probe-step-shell-with-text-before-string-literal-expression.yml",
            GithubVerdict::RejectedAtLoad,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/expression-not-allowed")]),
        ProbeFile::new(
            "probe-job-defaults-shell-empty-from-matrix.yml",
            GithubVerdict::JobFailedBeforeItsSteps,
        )
        .with_required_findings(RESULT_TYPE_THAT_GITHUB_REJECTS),
        ProbeFile::new(
            "probe-action-composite-step-shell-empty-under-job-defaults-shell.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-action-composite-step-shell-empty-literal.yml",
            GithubVerdict::Ran,
        )
        .with_findings_github_contradicts(&[(Severity::Error, "syntax-check/empty-string")]),
        ProbeFile::new(
            "probe-action-composite-step-shell-empty-on-windows.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-action-composite-step-shell-empty-in-job-container.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-action-composite-step-without-shell-under-job-defaults-shell.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "syntax-check/missing-required-key")]),
        ProbeFile::new(
            "probe-default-shell-in-job-container-with-bash.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-default-shell-on-macos.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-default-shell-on-windows.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-default-shell-on-windows-without-pwsh.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-control-shell-pwsh-on-windows.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-step-shell-uppercase-bash-on-linux.yml",
            GithubVerdict::StepFailed,
        )
        .with_required_findings(&[(Severity::Error, "shell-name/unknown-shell-name")]),
    ],
)
.with_files_outside_the_workflows_directory(&[
    (
        "probe-composite-step-shell-from-logical-expression/action.yml",
        ".github/actions/probe-composite-step-shell-from-logical-expression/action.yml",
    ),
    (
        "probe-composite-step-shell-empty/action.yml",
        ".github/actions/probe-composite-step-shell-empty/action.yml",
    ),
    (
        "probe-composite-step-without-shell/action.yml",
        ".github/actions/probe-composite-step-without-shell/action.yml",
    ),
    (
        "probe-composite-step-shell-empty-literal/action.yml",
        ".github/actions/probe-composite-step-shell-empty-literal/action.yml",
    ),
    (
        "probe-composite-step-shell-empty-on-windows/action.yml",
        ".github/actions/probe-composite-step-shell-empty-on-windows/action.yml",
    ),
    (
        "probe-composite-step-shell-empty-in-job-container/action.yml",
        ".github/actions/probe-composite-step-shell-empty-in-job-container/action.yml",
    ),
]);

/// GitHub starts no job for a combination that an `exclude` entry matches. An entry matches by the
/// loose equality of expressions on each scalar it holds.
///
/// ```yaml
/// value: [one, two]
/// exclude: [{ value: one }]              # run 51783770370 started (two)
/// exclude: [{ value: three }]            # run 51783770284 started (one) and (two)
/// exclude: [{ VALUE: one }]              # run 51783770347 started (two)
///
/// value: [One, two]
/// exclude: [{ value: one }]              # run 51783770274 started (two)
///
/// value: [1, 2]
/// exclude: [{ value: '1' }]              # run 51783770379 started (2)
///
/// value: [0, 1]
/// exclude: [{ value: '' }]               # run 51783770295 started (1)
///
/// value: [true, false]
/// exclude: [{ value: 1 }]                # run 51783770302 started (false)
///
/// value: [{ Name: one }, two]
/// exclude: [{ value: { name: one } }]    # run 51783770237 started (two)
///
/// value: [{ name: one }, two]
/// exclude: [{ value: one }]              # run 51783770279 started (one) and (two)
///
/// value: [{ name: one }, { name: two, version: 3 }]
/// exclude: [{ value: { version: null } }]  # run 51783770227 started (two, 3)
///
/// value: [[one, two], [three, four]]
/// exclude: [{ value: [one] }]            # run 51783770300 started (three, four)
/// exclude: [{ value: { '1': two } }]     # run 51783770278 started (three, four)
///
/// value: [{ '0': one }, { '0': two }]
/// exclude: [{ value: [one] }]            # run 51783770249 started (two)
///
/// value: [{ name: one }, [two], three]
/// side: [left, right]
/// exclude: [{ value: {}, side: left }]   # run 51783770114 started no job with left
/// exclude: [{ value: [], side: left }]   # run 51783770141 started no job with left
/// ```
const MATRIX_EXCLUDE_MATCHING: ProbeDirectory = ProbeDirectory::new(
    "2026-12-25-matrix-exclude-matching",
    &[
        ProbeFile::new(
            "probe-control-exclude-text-with-the-same-spelling.yml",
            GithubVerdict::Ran,
        )
        .with_findings_github_contradicts(EXCLUDE_THAT_TAKES_NOTHING_OUT),
        ProbeFile::new(
            "probe-control-exclude-text-the-vector-lacks.yml",
            GithubVerdict::Ran,
        )
        .with_required_findings(EXCLUDE_THAT_TAKES_NOTHING_OUT),
        ProbeFile::new("probe-exclude-text-in-other-case.yml", GithubVerdict::Ran)
            .with_findings_github_contradicts(EXCLUDE_THAT_TAKES_NOTHING_OUT),
        ProbeFile::new(
            "probe-exclude-vector-name-in-other-case.yml",
            GithubVerdict::Ran,
        )
        .with_findings_github_contradicts(EXCLUDE_THAT_TAKES_NOTHING_OUT),
        ProbeFile::new("probe-exclude-string-for-a-number.yml", GithubVerdict::Ran)
            .with_findings_github_contradicts(EXCLUDE_THAT_TAKES_NOTHING_OUT),
        ProbeFile::new(
            "probe-exclude-empty-string-for-zero.yml",
            GithubVerdict::Ran,
        )
        .with_findings_github_contradicts(EXCLUDE_THAT_TAKES_NOTHING_OUT),
        ProbeFile::new("probe-exclude-number-for-a-boolean.yml", GithubVerdict::Ran)
            .with_findings_github_contradicts(EXCLUDE_THAT_TAKES_NOTHING_OUT),
        ProbeFile::new(
            "probe-exclude-mapping-key-in-other-case.yml",
            GithubVerdict::Ran,
        )
        .with_findings_github_contradicts(EXCLUDE_THAT_TAKES_NOTHING_OUT),
        ProbeFile::new(
            "probe-exclude-null-for-an-absent-mapping-key.yml",
            GithubVerdict::Ran,
        )
        .with_findings_github_contradicts(EXCLUDE_THAT_TAKES_NOTHING_OUT),
        ProbeFile::new("probe-exclude-start-of-a-sequence.yml", GithubVerdict::Ran)
            .with_findings_github_contradicts(EXCLUDE_THAT_TAKES_NOTHING_OUT),
        ProbeFile::new(
            "probe-exclude-sequence-item-by-its-index-as-a-key.yml",
            GithubVerdict::Ran,
        )
        .with_findings_github_contradicts(EXCLUDE_THAT_TAKES_NOTHING_OUT),
        ProbeFile::new(
            "probe-exclude-mapping-with-index-keys-by-a-sequence.yml",
            GithubVerdict::Ran,
        )
        .with_findings_github_contradicts(EXCLUDE_THAT_TAKES_NOTHING_OUT),
        ProbeFile::new("probe-exclude-text-for-a-mapping.yml", GithubVerdict::Ran)
            .with_required_findings(EXCLUDE_THAT_TAKES_NOTHING_OUT),
        ProbeFile::new("probe-exclude-empty-mapping.yml", GithubVerdict::Ran)
            .with_findings_github_contradicts(EXCLUDE_THAT_TAKES_NOTHING_OUT),
        ProbeFile::new("probe-exclude-empty-sequence.yml", GithubVerdict::Ran)
            .with_findings_github_contradicts(EXCLUDE_THAT_TAKES_NOTHING_OUT),
    ],
);

/// An `include` entry extends each combination that it matches by the loose equality of
/// expressions, and the combination keeps its own values. An entry without a match starts a job
/// of its own.
///
/// ```yaml
/// value: [one, two]
/// include: [{ value: one, extra: added }]     # run 51800636482 extended one
/// include: [{ value: three, extra: added }]   # run 51800636435 added a third job
/// include: [{ VALUE: one, extra: added }]     # run 51800636582 extended one
/// include: [{ extra: added }]                 # run 51800636822 extended one and two
/// include:                                    # run 51800636565 gave one `extra: second`
///   - { value: one, extra: first, kept: first }   # and `kept: first`
///   - { value: one, extra: second }
/// include:                                    # run 51800636607 added two jobs
///   - { value: three, extra: first }
///   - { value: three, other: second }
///
/// value: [One, two]
/// include: [{ value: one, extra: added }]     # run 51800636628 extended One
///
/// value: [1, 2]
/// include: [{ value: '1', extra: added }]     # run 51800636743 extended the number 1
///
/// value: [0, 1]
/// include: [{ value: null, extra: added }]    # run 51800636560 extended 0
///
/// value: [{ Name: one }, two]
/// include:                                    # run 51800636616 extended { Name: one }
///   - { value: { name: one }, extra: added }
///
/// value: [{ name: one, version: 3 }, two]
/// include:                                    # run 51800636772 extended the mapping
///   - { value: { name: one }, extra: added }
///
/// value: [{ name: one }, { name: two, version: 3 }]
/// include:                                    # run 51800636539 extended { name: one }
///   - { value: { version: null }, extra: added }
///
/// value: [{ name: one }, [two], three]
/// include: [{ value: {}, extra: added }]      # run 51800638191 extended all three
///
/// value: [[one, two], [three, four]]
/// include: [{ value: [one], extra: added }]   # run 51800636491 extended [one, two]
///
/// value: [{ name: one }, two]
/// include: [{ value: one, extra: added }]     # run 51800636624 added a third job
///
/// value: [one, two]
/// side: [left, right]
/// include:                                    # run 51800636526 added a fifth job
///   - { value: one, side: up, extra: added }
/// ```
const MATRIX_INCLUDE_MATCHING: ProbeDirectory = ProbeDirectory::new(
    "2026-12-25-matrix-include-matching",
    &[
        ProbeFile::new(
            "probe-control-include-text-with-the-same-spelling.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-control-include-text-the-vector-lacks.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-include-text-in-other-case.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-include-vector-name-in-other-case.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-include-string-for-a-number.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-include-null-for-zero.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-include-mapping-key-in-other-case.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-include-part-of-a-mapping.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-include-empty-mapping.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-include-null-for-an-absent-mapping-key.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new("probe-include-start-of-a-sequence.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-include-text-for-a-mapping.yml", GithubVerdict::Ran),
        ProbeFile::new("probe-include-only-an-extra-key.yml", GithubVerdict::Ran),
        ProbeFile::new(
            "probe-include-value-that-would-overwrite-an-original-value.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-two-includes-that-match-the-same-combination.yml",
            GithubVerdict::Ran,
        ),
        ProbeFile::new(
            "probe-second-include-that-matches-an-added-combination.yml",
            GithubVerdict::Ran,
        ),
    ],
);

const EXCLUDE_THAT_TAKES_NOTHING_OUT: &[(Severity, &str)] =
    &[(Severity::Warning, "matrix/exclude-matches-no-combination")];

const PROBE_DIRECTORIES: [&ProbeDirectory; 100] = [
    &CONSTANT_CONDITIONS,
    &CONDITION_FOLLOW_UPS,
    &MATRIX_EXCLUDE_MATCHING,
    &MATRIX_INCLUDE_MATCHING,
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
    &RUN_EFFECTS_ACTION,
    &RUN_EFFECTS_CALL,
    &RUN_EFFECTS_CONTAINER,
    &RUN_EFFECTS_CRON,
    &RUN_EFFECTS_EXPRESSION,
    &RUN_EFFECTS_GLOB,
    &RUN_EFFECTS_PARALLEL,
    &RUN_EFFECTS_PERMISSION,
    &RUN_EFFECTS_SHAPE,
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
    &CONTAINERS_ON_UBUNTU_SLIM,
    &FILTER_PATTERN_BACKSLASH_BEFORE_LETTER,
    &WORKFLOW_FILE_WITHOUT_A_YAML_DOCUMENT,
    &ACTION_MANIFEST_YAML_DIALECT,
    &EXPRESSION_ARGUMENT_COUNTS_AND_CASE_ARITY,
    &EXPRESSION_SYNTAX_CALLS_AND_LENGTH,
    &NEEDS_MATRIX_AND_ENTRY_JOB,
    &RESULT_TYPES_OF_JOB_AND_MATRIX_FIELDS,
    &RESULT_TYPES_OF_OTHER_FIELDS,
    &STEP_IDS_AND_CONCURRENCY_GROUP,
    &USES_SHELL_AND_CONTAINER_REFERENCES,
    &YAML_ROOT_SCALAR_DOCUMENTS,
    &YAML_SCALAR_TAGS_MERGE_KEYS_AND_TEMPLATE_LIMITS,
    &YAML_SCALAR_TAGS_MERGE_KEYS_AND_TEMPLATE_LIMITS_SECOND_RUN,
    &YAML_SCANNER_AND_TAG_ERRORS_IN_WORKFLOWS,
    &YAML_SCANNER_ERRORS_IN_WORKFLOWS,
    &YAML_STRUCTURE_ERRORS_IN_WORKFLOWS,
    &SELF_REPOSITORY_ACTION_REFERENCES,
    &EXTRA_KEYS_IN_ACTION_MANIFESTS,
    &STRING_LITERAL_CONDITIONS,
    &GO_DIFFERENCES_GAPS,
    &GO_DIFFERENCES_LINTS,
    &GO_DIFFERENCES_POSITIONS,
    &EVENT_KEY_MEASUREMENTS,
    &YAML_ERROR_IN_A_LATER_DOCUMENT,
    &CALL_OF_A_WORKFLOW_ANOTHER_RULE_REJECTS,
    &FLOW_EVENT_KEYS_WITH_A_COLON,
    &CALL_CHAIN_TO_A_WORKFLOW_GITHUB_REJECTS,
    &STRATEGY_INSERT_MAX_PARALLEL,
    &WAIT_ID_CASE,
    &CANCEL_ID_CASE,
    &PARALLEL_CHILD_TARGET,
    &WAIT_STEP_IF,
    &SHORT_CIRCUIT_RUN_TIME_FAILURE,
    &CASE_BRANCH_EVALUATION,
    &SNAPSHOT_IMAGE_NAME_EXPRESSION,
    &INFINITY_LITERAL_CASE,
    &NAN_LITERAL,
    &TIMEOUT_OVERFLOW,
    &NUMBER_INPUT_OVERFLOW,
    &STEP_SHELLS,
];

fn probe_workflows_that_github_ran() -> BTreeSet<String> {
    PROBE_DIRECTORIES
        .iter()
        .flat_map(|directory| {
            files_of_probe_directory(directory.name)
                .into_iter()
                .filter(|(file, text)| {
                    directory
                        .repository_path(file)
                        .starts_with(".github/workflows/")
                        && (text.contains("branches: ['probe/")
                            || text.contains("branches: [\"probe/"))
                })
                .map(|(file, _)| format!("{}/{file}", directory.name))
        })
        .collect()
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

fn probe_files_with_a_verdict() -> BTreeSet<String> {
    PROBE_DIRECTORIES
        .iter()
        .flat_map(|directory| {
            directory
                .probe_files
                .iter()
                .filter(|probe| {
                    !directory
                        .symbolic_links
                        .iter()
                        .any(|(link, _)| *link == probe.file)
                })
                .map(|probe| format!("{}/{}", directory.name, probe.file))
        })
        .collect()
}

#[test]
fn every_probe_workflow_that_github_ran_has_a_verdict_and_every_verdict_names_a_probe_file() {
    let with_a_verdict = probe_files_with_a_verdict();
    let on_disk = probe_files_on_disk();
    similar_asserts::assert_eq!(
        actual: (
            probe_workflows_that_github_ran()
                .difference(&with_a_verdict)
                .cloned()
                .collect::<Vec<_>>(),
            with_a_verdict.difference(&on_disk).cloned().collect::<Vec<_>>(),
        ),
        expected: (Vec::<String>::new(), Vec::<String>::new()),
    );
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
    assert_the_pipeline_agrees_with_github(&RUN_EFFECTS_ACTION);
}

#[test]
fn the_pipeline_fails_the_calls_that_failed_the_run_on_github() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECTS_CALL);
}

#[test]
fn the_pipeline_fails_the_containers_github_could_not_start() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECTS_CONTAINER);
}

#[test]
fn the_pipeline_rejects_the_cron_expressions_github_rejected() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECTS_CRON);
}

#[test]
fn the_pipeline_rejects_the_expressions_github_rejected() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECTS_EXPRESSION);
}

#[test]
fn the_pipeline_rejects_the_filter_patterns_github_rejected() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECTS_GLOB);
}

#[test]
fn the_pipeline_rejects_the_parallel_step_groups_github_rejected() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECTS_PARALLEL);
}

#[test]
fn the_pipeline_rejects_the_permissions_github_rejected() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECTS_PERMISSION);
}

#[test]
fn the_pipeline_rejects_the_jobs_and_steps_github_rejected() {
    assert_the_pipeline_agrees_with_github(&RUN_EFFECTS_SHAPE);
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
fn the_pipeline_loads_a_workflow_with_a_yaml_error_after_its_first_document_as_github_did() {
    assert_the_pipeline_agrees_with_github(&YAML_ERROR_IN_A_LATER_DOCUMENT);
}

#[test]
fn the_pipeline_rejects_a_call_of_a_workflow_that_another_rule_rejects_as_github_did() {
    assert_the_pipeline_agrees_with_github(&CALL_OF_A_WORKFLOW_ANOTHER_RULE_REJECTS);
}

#[test]
fn the_pipeline_compares_flow_event_keys_with_their_colon_as_github_did() {
    assert_the_pipeline_agrees_with_github(&FLOW_EVENT_KEYS_WITH_A_COLON);
}

#[test]
fn the_pipeline_rejects_a_call_path_to_a_workflow_github_rejects_as_github_did() {
    assert_the_pipeline_agrees_with_github(&CALL_CHAIN_TO_A_WORKFLOW_GITHUB_REJECTS);
}

#[test]
fn the_pipeline_runs_a_strategy_with_an_inserted_max_parallel_as_github_did() {
    assert_the_pipeline_agrees_with_github(&STRATEGY_INSERT_MAX_PARALLEL);
}

#[test]
fn the_pipeline_loads_a_wait_in_another_case_than_the_step_id_as_github_did() {
    assert_the_pipeline_agrees_with_github(&WAIT_ID_CASE);
}

#[test]
fn the_pipeline_loads_a_cancel_in_another_case_than_the_step_id_as_github_did() {
    assert_the_pipeline_agrees_with_github(&CANCEL_ID_CASE);
}

#[test]
fn the_pipeline_loads_a_wait_or_cancel_of_a_parallel_group_child_as_github_did() {
    assert_the_pipeline_agrees_with_github(&PARALLEL_CHILD_TARGET);
}

#[test]
fn the_pipeline_matches_matrix_exclude_entries_as_github_did() {
    assert_the_pipeline_agrees_with_github(&MATRIX_EXCLUDE_MATCHING);
}

#[test]
fn the_pipeline_loads_the_matrix_include_entries_github_loaded() {
    assert_the_pipeline_agrees_with_github(&MATRIX_INCLUDE_MATCHING);
}

#[test]
fn the_pipeline_rejects_an_if_on_a_wait_or_cancel_step_as_github_did() {
    assert_the_pipeline_agrees_with_github(&WAIT_STEP_IF);
}

#[test]
fn the_pipeline_skips_a_failing_call_in_an_operand_the_runner_never_evaluates_as_github_did() {
    assert_the_pipeline_agrees_with_github(&SHORT_CIRCUIT_RUN_TIME_FAILURE);
}

#[test]
fn the_pipeline_skips_a_failing_call_in_an_unchosen_case_branch_as_github_did() {
    assert_the_pipeline_agrees_with_github(&CASE_BRANCH_EVALUATION);
}

#[test]
fn the_pipeline_rejects_an_infinity_literal_in_another_case_as_github_did() {
    assert_the_pipeline_agrees_with_github(&INFINITY_LITERAL_CASE);
}

#[test]
fn the_pipeline_reads_a_nan_literal_as_github_did() {
    assert_the_pipeline_agrees_with_github(&NAN_LITERAL);
}

#[test]
fn the_pipeline_runs_a_timeout_past_the_range_of_a_double_as_github_did() {
    assert_the_pipeline_agrees_with_github(&TIMEOUT_OVERFLOW);
}

#[test]
fn the_pipeline_starts_a_call_with_a_number_input_past_the_range_of_a_double_as_github_did() {
    assert_the_pipeline_agrees_with_github(&NUMBER_INPUT_OVERFLOW);
}

#[test]
fn the_pipeline_loads_an_expression_in_a_snapshot_image_name_as_github_did() {
    assert_the_pipeline_agrees_with_github(&SNAPSHOT_IMAGE_NAME_EXPRESSION);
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
fn the_pipeline_runs_the_self_repository_actions_github_ran_without_a_checkout() {
    assert_the_pipeline_agrees_with_github(&SELF_REPOSITORY_ACTION_REFERENCES);
}

#[test]
fn the_pipeline_fails_the_action_manifest_keys_github_rejected_and_notes_the_extra_keys_it_ignored()
{
    assert_the_pipeline_agrees_with_github(&EXTRA_KEYS_IN_ACTION_MANIFESTS);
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

#[test]
fn the_pipeline_fails_the_step_of_an_action_manifest_in_the_yaml_dialect_github_rejected() {
    assert_the_pipeline_agrees_with_github(&ACTION_MANIFEST_YAML_DIALECT);
}

#[test]
fn the_pipeline_rejects_the_argument_counts_github_rejected() {
    assert_the_pipeline_agrees_with_github(&EXPRESSION_ARGUMENT_COUNTS_AND_CASE_ARITY);
}

#[test]
fn the_pipeline_rejects_the_expression_syntax_calls_and_lengths_github_rejected() {
    assert_the_pipeline_agrees_with_github(&EXPRESSION_SYNTAX_CALLS_AND_LENGTH);
}

#[test]
fn the_pipeline_rejects_the_needs_matrix_entries_and_entry_jobs_github_rejected() {
    assert_the_pipeline_agrees_with_github(&NEEDS_MATRIX_AND_ENTRY_JOB);
}

#[test]
fn the_pipeline_fails_the_result_types_of_job_and_matrix_fields_as_github_did() {
    assert_the_pipeline_agrees_with_github(&RESULT_TYPES_OF_JOB_AND_MATRIX_FIELDS);
}

#[test]
fn the_pipeline_fails_the_result_types_of_other_fields_as_github_did() {
    assert_the_pipeline_agrees_with_github(&RESULT_TYPES_OF_OTHER_FIELDS);
}

#[test]
fn the_pipeline_rejects_the_step_ids_and_concurrency_groups_github_rejected() {
    assert_the_pipeline_agrees_with_github(&STEP_IDS_AND_CONCURRENCY_GROUP);
}

#[test]
fn the_pipeline_fails_the_uses_shells_and_container_references_github_failed() {
    assert_the_pipeline_agrees_with_github(&USES_SHELL_AND_CONTAINER_REFERENCES);
}

#[test]
fn the_pipeline_rejects_a_workflow_file_whose_first_document_is_a_scalar_as_github_did() {
    assert_the_pipeline_agrees_with_github(&YAML_ROOT_SCALAR_DOCUMENTS);
}

#[test]
fn the_pipeline_rejects_the_scalar_tags_merge_keys_and_template_limits_github_rejected() {
    assert_the_pipeline_agrees_with_github(&YAML_SCALAR_TAGS_MERGE_KEYS_AND_TEMPLATE_LIMITS);
    assert_the_pipeline_agrees_with_github(
        &YAML_SCALAR_TAGS_MERGE_KEYS_AND_TEMPLATE_LIMITS_SECOND_RUN,
    );
}

#[test]
fn the_pipeline_rejects_the_yaml_scanner_and_tag_errors_github_rejected() {
    assert_the_pipeline_agrees_with_github(&YAML_SCANNER_AND_TAG_ERRORS_IN_WORKFLOWS);
}

#[test]
fn the_pipeline_rejects_the_yaml_scanner_errors_github_rejected() {
    assert_the_pipeline_agrees_with_github(&YAML_SCANNER_ERRORS_IN_WORKFLOWS);
}

#[test]
fn the_pipeline_loads_and_rejects_the_yaml_document_structures_github_did() {
    assert_the_pipeline_agrees_with_github(&YAML_STRUCTURE_ERRORS_IN_WORKFLOWS);
}

#[test]
fn the_pipeline_runs_the_string_literal_conditions_github_ran() {
    assert_the_pipeline_agrees_with_github(&STRING_LITERAL_CONDITIONS);
}

#[test]
fn the_pipeline_reads_constant_conditions_as_github_did() {
    assert_the_pipeline_agrees_with_github(&CONSTANT_CONDITIONS);
}

#[test]
fn the_pipeline_reads_whitespace_text_and_status_calls_in_a_condition_as_github_did() {
    assert_the_pipeline_agrees_with_github(&CONDITION_FOLLOW_UPS);
}

#[test]
fn the_pipeline_agrees_with_github_on_the_gaps_between_go_and_rust() {
    assert_the_pipeline_agrees_with_github(&GO_DIFFERENCES_GAPS);
}

#[test]
fn the_pipeline_agrees_with_github_on_the_lints_where_go_and_rust_differ() {
    assert_the_pipeline_agrees_with_github(&GO_DIFFERENCES_LINTS);
}

#[test]
fn the_pipeline_agrees_with_github_where_go_and_rust_report_a_finding_at_another_place() {
    assert_the_pipeline_agrees_with_github(&GO_DIFFERENCES_POSITIONS);
}

#[test]
fn the_pipeline_agrees_with_github_on_event_keys() {
    assert_the_pipeline_agrees_with_github(&EVENT_KEY_MEASUREMENTS);
}

#[test]
fn the_pipeline_agrees_with_github_on_the_shells_of_steps() {
    assert_the_pipeline_agrees_with_github(&STEP_SHELLS);
}
