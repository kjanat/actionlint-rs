use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunsOn, RunsOnView,
};
use actionlint_workflow_model::{RunsOn as RunsOnDeclaration, Spanned, Templated};

pub struct RunnerLabel;

pub const CONFLICTING_RUNNER_LABELS: RuleCode = RuleCode {
    name: "conflicting-runner-labels",
    default_severity: Severity::Error,
};

pub const INVALID_RUNNER_GROUP_NAME: RuleCode = RuleCode {
    name: "invalid-runner-group-name",
    default_severity: Severity::Error,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunnerImage {
    Ubuntu2204,
    Ubuntu2404,
    Ubuntu2604,
    Ubuntu2204Arm,
    Ubuntu2404Arm,
    Ubuntu2604Arm,
    Xcode27,
    Xcode27ExtraLarge,
    MacOs15,
    MacOs15Intel,
    MacOs15Large,
    MacOs15ExtraLarge,
    MacOs26,
    MacOs26Intel,
    MacOs26Large,
    MacOs26ExtraLarge,
    Windows2022,
    Windows2025VisualStudio2026,
    Windows11Arm,
    Windows11VisualStudio2026Arm,
}

const LINUX_IMAGES: &[RunnerImage] = &[
    RunnerImage::Ubuntu2604,
    RunnerImage::Ubuntu2404,
    RunnerImage::Ubuntu2204,
    RunnerImage::Ubuntu2604Arm,
    RunnerImage::Ubuntu2404Arm,
    RunnerImage::Ubuntu2204Arm,
];

const MAC_OS_IMAGES: &[RunnerImage] = &[
    RunnerImage::Xcode27,
    RunnerImage::Xcode27ExtraLarge,
    RunnerImage::MacOs26,
    RunnerImage::MacOs26Intel,
    RunnerImage::MacOs26Large,
    RunnerImage::MacOs26ExtraLarge,
    RunnerImage::MacOs15,
    RunnerImage::MacOs15Intel,
    RunnerImage::MacOs15Large,
    RunnerImage::MacOs15ExtraLarge,
];

const WINDOWS_IMAGES: &[RunnerImage] = &[
    RunnerImage::Windows2025VisualStudio2026,
    RunnerImage::Windows2022,
    RunnerImage::Windows11Arm,
    RunnerImage::Windows11VisualStudio2026Arm,
];

// The table follows defaultRunnerOSCompats in upstream/actionlint internal/model/runners/labels.go:59.
fn images_of_label(label: &str) -> Option<&'static [RunnerImage]> {
    let images: &'static [RunnerImage] = match label {
        "ubuntu-slim"
        | "ubuntu-latest-4-cores"
        | "ubuntu-latest-8-cores"
        | "ubuntu-latest-16-cores"
        | "ubuntu-24.04" => &[RunnerImage::Ubuntu2404],
        "ubuntu-latest" => &[RunnerImage::Ubuntu2404, RunnerImage::Ubuntu2604],
        "ubuntu-26.04" => &[RunnerImage::Ubuntu2604],
        "ubuntu-26.04-arm" => &[RunnerImage::Ubuntu2604Arm],
        "ubuntu-24.04-arm" => &[RunnerImage::Ubuntu2404Arm],
        "ubuntu-22.04" => &[RunnerImage::Ubuntu2204],
        "ubuntu-22.04-arm" => &[RunnerImage::Ubuntu2204Arm],
        "xcode-27" => &[RunnerImage::Xcode27],
        "xcode-27-xlarge" => &[RunnerImage::Xcode27ExtraLarge],
        "macos-latest-xlarge" | "macos-26-xlarge" => &[RunnerImage::MacOs26ExtraLarge],
        "macos-latest-large" | "macos-26-large" => &[RunnerImage::MacOs26Large],
        "macos-latest" | "macos-26" => &[RunnerImage::MacOs26],
        "macos-26-intel" => &[RunnerImage::MacOs26Intel],
        "macos-15-intel" => &[RunnerImage::MacOs15Intel],
        "macos-15-xlarge" => &[RunnerImage::MacOs15ExtraLarge],
        "macos-15-large" => &[RunnerImage::MacOs15Large],
        "macos-15" => &[RunnerImage::MacOs15],
        "windows-latest" | "windows-2025" | "windows-2025-vs2026" => {
            &[RunnerImage::Windows2025VisualStudio2026]
        }
        "windows-latest-8-cores" | "windows-2022" => &[RunnerImage::Windows2022],
        "windows-11-arm" => &[
            RunnerImage::Windows11Arm,
            RunnerImage::Windows11VisualStudio2026Arm,
        ],
        "windows-11-vs2026-arm" => &[RunnerImage::Windows11VisualStudio2026Arm],
        "linux" => LINUX_IMAGES,
        "macos" => MAC_OS_IMAGES,
        "windows" => WINDOWS_IMAGES,
        _ => return None,
    };
    Some(images)
}

impl Rule for RunnerLabel {
    type Subject = RunsOn;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "runner-label",
        description: "Report runner labels that no single runner image carries together, and runner group names with an unknown prefix",
        codes: &[&CONFLICTING_RUNNER_LABELS, &INVALID_RUNNER_GROUP_NAME],
    };

    fn check<'project>(
        &self,
        subject: &RunsOnView<'project>,
        _context: &RuleContext<'project, RunsOn>,
        report: &mut Reporter,
    ) {
        let Templated::Literal(runs_on) = subject.runs_on else {
            return;
        };
        let labels: &[Templated<String>] = match &runs_on.value {
            RunsOnDeclaration::Labels(labels) => labels,
            RunsOnDeclaration::Group { group, labels } => {
                if let Some(Templated::Literal(group)) = group {
                    check_group_name(group, report);
                }
                match labels {
                    Some(Templated::Literal(labels)) => &labels.value,
                    Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) | None => &[],
                }
            }
        };
        check_label_conflicts(labels, report);
    }
}

fn check_label_conflicts(labels: &[Templated<String>], report: &mut Reporter) {
    let mut earlier: Vec<(&Spanned<String>, &'static [RunnerImage])> = Vec::new();
    for label in labels {
        let Templated::Literal(label) = label else {
            continue;
        };
        let Some(images) = images_of_label(&label.value.to_ascii_lowercase()) else {
            continue;
        };
        let conflict = earlier
            .iter()
            .find(|(_, earlier_images)| !earlier_images.iter().any(|image| images.contains(image)));
        if let Some((earlier_label, _)) = conflict {
            report.report(
                &CONFLICTING_RUNNER_LABELS,
                label.span,
                format!(
                    "runner label \"{}\" and runner label \"{}\" select different runner images, so no runner matches both; use a matrix to run the job on each",
                    label.value, earlier_label.value
                ),
            );
            continue;
        }
        earlier.push((label, images));
    }
}

// The prefixes follow convertRunsOn in upstream/actions-languageservices workflow-parser/src/model/converter/job/runs-on.ts:25.
fn check_group_name(group: &Spanned<String>, report: &mut Reporter) {
    let segments: Vec<&str> = group.value.split('/').collect();
    let message = match segments.as_slice() {
        [_] => return,
        [prefix, name] if ["org", "organization", "ent", "enterprise"].contains(prefix) => {
            if !name.is_empty() {
                return;
            }
            format!(
                "runner group \"{}\" names no group after the prefix \"{prefix}/\"",
                group.value
            )
        }
        _ => format!(
            "runner group \"{}\" has an unknown prefix; name a group directly, or prefix it with \"organization/\" or \"enterprise/\"",
            group.value
        ),
    };
    report.report(&INVALID_RUNNER_GROUP_NAME, group.span, message);
}
