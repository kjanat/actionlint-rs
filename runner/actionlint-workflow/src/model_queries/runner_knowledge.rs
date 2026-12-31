use crate::model::Job;
use crate::model::JobKind;
use crate::model::RunsOn;
use crate::model::Templated;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunnerPlatform {
    MacOsOrLinux,
    Windows,
    Undetermined(UndeterminedRunnerPlatform),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UndeterminedRunnerPlatform {
    JobCallsAReusableWorkflow,
    JobWithoutRunsOn,
    RunsOnFromAnExpression,
    RunsOnLabelsWithoutAKnownPlatform,
    RunsOnLabelsOfDifferentPlatforms,
    CompositeActionWithoutAKnownCaller,
    WorkflowDefaultsForEveryJob,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunnerHosting {
    GitHubHosted,
    SelfHosted,
    Undetermined,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RunnerKnowledge {
    pub platform: RunnerPlatform,
    pub hosting: RunnerHosting,
}

impl RunnerKnowledge {
    pub const fn undetermined(reason: UndeterminedRunnerPlatform) -> Self {
        Self {
            platform: RunnerPlatform::Undetermined(reason),
            hosting: RunnerHosting::Undetermined,
        }
    }
}

/// The labels follow `defaultRunnerOSCompats` in the Go implementation.
///
/// - [`labels.go`, line 59][operating-system-compatibility]
///
/// [operating-system-compatibility]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/runners/labels.go#L59
const SELF_HOSTED_MAC_OS_OR_LINUX_LABELS: &[&str] = &["linux", "macos"];

pub(crate) fn is_github_hosted_runner_label(label: &str) -> bool {
    github_hosted_runner_architecture(label).is_some()
}

/// Each GitHub-hosted label with its architecture. The labels follow `allGitHubHostedRunnerLabels`
/// and the architectures follow `githubHostedArchitectures` in the Go implementation.
///
/// - `allGitHubHostedRunnerLabels`: [`labels.go`, line 48][hosted-labels]
/// - `githubHostedArchitectures`: [`provider.go`, lines 17 to 26][hosted-architectures]
///
/// [hosted-labels]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/runners/labels.go#L48
/// [hosted-architectures]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/provider.go#L17-L26
pub const GITHUB_HOSTED_RUNNER_LABELS: &[(&str, &str)] = &[
    ("ubuntu-slim", "x64"),
    ("ubuntu-latest", "x64"),
    ("ubuntu-latest-4-cores", "x64"),
    ("ubuntu-latest-8-cores", "x64"),
    ("ubuntu-latest-16-cores", "x64"),
    ("ubuntu-22.04", "x64"),
    ("ubuntu-24.04", "x64"),
    ("ubuntu-26.04", "x64"),
    ("windows-latest", "x64"),
    ("windows-latest-8-cores", "x64"),
    ("windows-2022", "x64"),
    ("windows-2025", "x64"),
    ("windows-2025-vs2026", "x64"),
    ("macos-15-intel", "x64"),
    ("macos-26-intel", "x64"),
    ("macos-latest-large", "x64"),
    ("macos-15-large", "x64"),
    ("macos-26-large", "x64"),
    ("ubuntu-22.04-arm", "arm64"),
    ("ubuntu-24.04-arm", "arm64"),
    ("ubuntu-26.04-arm", "arm64"),
    ("windows-11-arm", "arm64"),
    ("windows-11-vs2026-arm", "arm64"),
    ("macos-latest", "arm64"),
    ("macos-15", "arm64"),
    ("macos-26", "arm64"),
    ("xcode-27", "arm64"),
    ("macos-latest-xlarge", "arm64"),
    ("macos-15-xlarge", "arm64"),
    ("macos-26-xlarge", "arm64"),
    ("xcode-27-xlarge", "arm64"),
];

pub fn github_hosted_runner_architecture(label: &str) -> Option<&'static str> {
    GITHUB_HOSTED_RUNNER_LABELS
        .iter()
        .find(|(hosted_label, _)| hosted_label.eq_ignore_ascii_case(label))
        .map(|(_, architecture)| *architecture)
}

pub fn runner_knowledge_of_job(job: &Job) -> RunnerKnowledge {
    let JobKind::StepRunning(step_running) = &job.kind else {
        return RunnerKnowledge::undetermined(
            UndeterminedRunnerPlatform::JobCallsAReusableWorkflow,
        );
    };
    let runs_on = match &step_running.runs_on {
        Some(Templated::Literal(runs_on)) => runs_on,
        Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
            return RunnerKnowledge::undetermined(
                UndeterminedRunnerPlatform::RunsOnFromAnExpression,
            );
        }
        None => return RunnerKnowledge::undetermined(UndeterminedRunnerPlatform::JobWithoutRunsOn),
    };
    match &runs_on.value {
        RunsOn::Labels(labels) => runner_knowledge_of_labels(labels, RunnerGroup::Absent),
        RunsOn::Group { labels, .. } => match labels {
            Some(Templated::Literal(labels)) => {
                runner_knowledge_of_labels(&labels.value, RunnerGroup::Present)
            }
            Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                RunnerKnowledge::undetermined(UndeterminedRunnerPlatform::RunsOnFromAnExpression)
            }
            None => runner_knowledge_of_labels(&[], RunnerGroup::Present),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunnerGroup {
    Absent,
    Present,
}

fn runner_knowledge_of_labels(labels: &[Templated<String>], group: RunnerGroup) -> RunnerKnowledge {
    let literal_labels: Vec<String> = labels
        .iter()
        .filter_map(Templated::literal)
        .cloned()
        .collect();
    knowledge_of_labels(&literal_labels, literal_labels.len() == labels.len(), group)
}

pub(crate) fn knowledge_of_labels(
    literal_labels: &[String],
    complete: bool,
    group: RunnerGroup,
) -> RunnerKnowledge {
    let mut platform = None;
    for label in literal_labels {
        match (platform, platform_of_label(&label.to_ascii_lowercase())) {
            (_, None) => {}
            (None, Some(label_platform)) => platform = Some(label_platform),
            (Some(current), Some(next)) if current != next => {
                return RunnerKnowledge::undetermined(
                    UndeterminedRunnerPlatform::RunsOnLabelsOfDifferentPlatforms,
                );
            }
            (Some(_), Some(_)) => {}
        }
    }
    let platform = platform.unwrap_or(if complete {
        RunnerPlatform::Undetermined(UndeterminedRunnerPlatform::RunsOnLabelsWithoutAKnownPlatform)
    } else {
        RunnerPlatform::Undetermined(UndeterminedRunnerPlatform::RunsOnFromAnExpression)
    });
    let hosting = match (group, literal_labels, complete) {
        (_, names, _)
            if names
                .iter()
                .any(|label| label.eq_ignore_ascii_case("self-hosted")) =>
        {
            RunnerHosting::SelfHosted
        }
        (RunnerGroup::Absent, [label], true)
            if is_github_hosted_runner_label(&label.to_ascii_lowercase()) =>
        {
            RunnerHosting::GitHubHosted
        }
        _ => RunnerHosting::Undetermined,
    };
    RunnerKnowledge { platform, hosting }
}

fn platform_of_label(label: &str) -> Option<RunnerPlatform> {
    if label.split('-').any(|segment| segment == "windows") {
        Some(RunnerPlatform::Windows)
    } else if SELF_HOSTED_MAC_OS_OR_LINUX_LABELS.contains(&label)
        || is_github_hosted_runner_label(label)
    {
        Some(RunnerPlatform::MacOsOrLinux)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunnerOperatingSystem {
    Linux,
    LinuxWithoutDockerDaemon,
    MacOs,
    Windows,
    Undetermined,
}

/// The label families follow `allGitHubHostedRunnerLabels` in the Go implementation, and
/// `ubuntu-slim` runs without a Docker daemon.
///
/// - The label families: [`labels.go`, line 48][hosted-labels]
/// - `ubuntu-slim`: [single-CPU runners][single-cpu-runners]
///
/// [hosted-labels]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/runners/labels.go#L48
/// [single-cpu-runners]: https://docs.github.com/en/actions/reference/runners/github-hosted-runners#single-cpu-runners
pub(crate) fn operating_system_of_label(label: &str) -> RunnerOperatingSystem {
    if label.split('-').any(|segment| segment == "windows") {
        RunnerOperatingSystem::Windows
    } else if label == "ubuntu-slim" {
        RunnerOperatingSystem::LinuxWithoutDockerDaemon
    } else if label == "linux" || label.starts_with("ubuntu-") {
        RunnerOperatingSystem::Linux
    } else if label == "macos" || label.starts_with("macos-") || label.starts_with("xcode-") {
        RunnerOperatingSystem::MacOs
    } else {
        RunnerOperatingSystem::Undetermined
    }
}

pub fn runner_operating_system_of_job(job: &Job) -> RunnerOperatingSystem {
    let JobKind::StepRunning(step_running) = &job.kind else {
        return RunnerOperatingSystem::Undetermined;
    };
    let Some(Templated::Literal(runs_on)) = &step_running.runs_on else {
        return RunnerOperatingSystem::Undetermined;
    };
    let labels = match &runs_on.value {
        RunsOn::Labels(labels) => labels.as_slice(),
        RunsOn::Group {
            labels: Some(Templated::Literal(labels)),
            ..
        } => labels.value.as_slice(),
        RunsOn::Group { .. } => return RunnerOperatingSystem::Undetermined,
    };
    let mut operating_system = RunnerOperatingSystem::Undetermined;
    for label in labels {
        let Some(label) = label.literal() else {
            return RunnerOperatingSystem::Undetermined;
        };
        match (
            operating_system,
            operating_system_of_label(&label.to_ascii_lowercase()),
        ) {
            (_, RunnerOperatingSystem::Undetermined) => {}
            (RunnerOperatingSystem::Undetermined, next) => operating_system = next,
            (current, next) if current != next => return RunnerOperatingSystem::Undetermined,
            _ => {}
        }
    }
    operating_system
}
