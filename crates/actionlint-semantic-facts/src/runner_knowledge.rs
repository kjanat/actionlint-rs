use actionlint_workflow_model::{Job, JobKind, RunsOn, Templated};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunnerPlatform {
    MacOsOrLinux,
    Windows,
    Undetermined,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunnerHosting {
    GitHubHosted,
    SelfHostedOrUndetermined,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RunnerKnowledge {
    pub platform: RunnerPlatform,
    pub hosting: RunnerHosting,
}

impl RunnerKnowledge {
    pub const UNDETERMINED: Self = Self {
        platform: RunnerPlatform::Undetermined,
        hosting: RunnerHosting::SelfHostedOrUndetermined,
    };
}

// The label tables follow allGitHubHostedRunnerLabels and defaultRunnerOSCompats in upstream/actionlint internal/model/runners/labels.go:48.
const GITHUB_HOSTED_RUNNER_LABELS: &[&str] = &[
    "windows-latest",
    "windows-latest-8-cores",
    "windows-2025",
    "windows-2025-vs2026",
    "windows-2022",
    "windows-11-arm",
    "windows-11-vs2026-arm",
    "ubuntu-slim",
    "ubuntu-latest",
    "ubuntu-latest-4-cores",
    "ubuntu-latest-8-cores",
    "ubuntu-latest-16-cores",
    "ubuntu-26.04",
    "ubuntu-26.04-arm",
    "ubuntu-24.04",
    "ubuntu-24.04-arm",
    "ubuntu-22.04",
    "ubuntu-22.04-arm",
    "xcode-27",
    "xcode-27-xlarge",
    "macos-latest",
    "macos-latest-xlarge",
    "macos-latest-large",
    "macos-26-intel",
    "macos-26-xlarge",
    "macos-26-large",
    "macos-26",
    "macos-15-intel",
    "macos-15-xlarge",
    "macos-15-large",
    "macos-15",
];

const SELF_HOSTED_MAC_OS_OR_LINUX_LABELS: &[&str] = &["linux", "macos"];

pub fn runner_knowledge_of_job(job: &Job) -> RunnerKnowledge {
    let JobKind::StepRunning(step_running) = &job.kind else {
        return RunnerKnowledge::UNDETERMINED;
    };
    let Some(Templated::Literal(runs_on)) = &step_running.runs_on else {
        return RunnerKnowledge::UNDETERMINED;
    };
    match &runs_on.value {
        RunsOn::Labels(labels) => runner_knowledge_of_labels(labels, RunnerGroup::Absent),
        RunsOn::Group { labels, .. } => match labels {
            Some(Templated::Literal(labels)) => {
                runner_knowledge_of_labels(&labels.value, RunnerGroup::Present)
            }
            Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                RunnerKnowledge::UNDETERMINED
            }
            None => runner_knowledge_of_labels(&[], RunnerGroup::Present),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunnerGroup {
    Absent,
    Present,
}

fn runner_knowledge_of_labels(labels: &[Templated<String>], group: RunnerGroup) -> RunnerKnowledge {
    let literal_labels: Vec<String> = labels
        .iter()
        .filter_map(Templated::literal)
        .map(|label| label.to_ascii_lowercase())
        .collect();
    let mut platform = RunnerPlatform::Undetermined;
    for label in &literal_labels {
        let label_platform = platform_of_label(label);
        match (platform, label_platform) {
            (_, RunnerPlatform::Undetermined) => {}
            (RunnerPlatform::Undetermined, _) => platform = label_platform,
            (current, next) if current != next => return RunnerKnowledge::UNDETERMINED,
            _ => {}
        }
    }
    let hosting = match (group, literal_labels.as_slice(), labels.len()) {
        (RunnerGroup::Absent, [label], 1)
            if GITHUB_HOSTED_RUNNER_LABELS.contains(&label.as_str()) =>
        {
            RunnerHosting::GitHubHosted
        }
        _ => RunnerHosting::SelfHostedOrUndetermined,
    };
    RunnerKnowledge { platform, hosting }
}

fn platform_of_label(label: &str) -> RunnerPlatform {
    if label.split('-').any(|segment| segment == "windows") {
        RunnerPlatform::Windows
    } else if SELF_HOSTED_MAC_OS_OR_LINUX_LABELS.contains(&label)
        || GITHUB_HOSTED_RUNNER_LABELS.contains(&label)
    {
        RunnerPlatform::MacOsOrLinux
    } else {
        RunnerPlatform::Undetermined
    }
}
