use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_semantics::{ConstantValue, evaluate_constant};
use actionlint_expression_syntax::{Expression, ExpressionKind};
use actionlint_github_runner_compatibility::LooseJsonValue;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunEffectEvidence,
    RunsOn, RunsOnView,
};
use actionlint_semantic_facts::{
    MatrixDomains, MatrixKeyDomain, MatrixKeyValues, matrix_domains_of,
};
use actionlint_source_text::Span;
use actionlint_workflow_model::{
    EmbeddedExpression, Job, RawValueKind, RunsOn as RunsOnDeclaration, ScalarValue, Spanned,
    Templated,
};

use crate::github_probe_runs;
use crate::runner_label_patterns::RunnerLabelPattern;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RepositoryRunnerLabels {
    #[default]
    Undeclared,
    Declared(Vec<RunnerLabelPattern>),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunnerLabel {
    pub repository_runner_labels: RepositoryRunnerLabels,
}

pub const CONFLICTING_RUNNER_LABELS: RuleCode = RuleCode {
    name: "conflicting-runner-labels",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const UNKNOWN_RUNNER_LABEL: RuleCode = RuleCode {
    name: "unknown-runner-label",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const EMPTY_RUNNER_LABEL_LIST: RuleCode = RuleCode {
    name: "empty-runner-label-list",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const INVALID_RUNNER_GROUP_NAME: RuleCode = RuleCode {
    name: "invalid-runner-group-name",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::RUNNER_GROUP_WITH_UNKNOWN_PREFIX_PROBE,
                github_probe_runs::RUNNER_GROUP_WITHOUT_NAME_PROBE,
            ],
        },
    ),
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

/// The table follows `defaultRunnerOSCompats`.
///
/// - [`labels.go`, line 59][default-runner-os-compats]
///
/// [default-runner-os-compats]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/runners/labels.go#L59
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
        description: "Report runner labels that no single runner image carries together, labels outside the hosted labels and repository.runners, and runner group names with an unknown prefix",
        codes: &[
            &CONFLICTING_RUNNER_LABELS,
            &UNKNOWN_RUNNER_LABEL,
            &INVALID_RUNNER_GROUP_NAME,
            &EMPTY_RUNNER_LABEL_LIST,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &RunsOnView<'project>,
        _context: &RuleContext<'project, RunsOn>,
        report: &mut Reporter,
    ) {
        let runs_on = match subject.runs_on {
            Templated::Literal(runs_on) => runs_on,
            Templated::SingleExpression(expression) => {
                if yields_an_empty_array(expression) {
                    report_empty_label_list(expression.delimited_span, report);
                }
                return;
            }
            Templated::Interpolated(_) => return,
        };
        let labels: &[Templated<String>] = match &runs_on.value {
            // GitHub loads `runs-on: []`, and the job waits for a runner until the run is
            // cancelled.
            //
            // - `runs-on: []`: the run was cancelled while its job waited for a runner
            //   ([probe file][empty-runs-on-sequence], [run][empty-runs-on-sequence-run])
            //
            // [empty-runs-on-sequence]: https://github.com/kjanat/actionlint-rs/blob/2a070a00d9f72aa65865364c451cd61f2761bbf2/.github/workflows/probe-empty-runs-on-sequence.yml
            // [empty-runs-on-sequence-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48074542907
            RunsOnDeclaration::Labels(labels) if labels.is_empty() => {
                report_empty_label_list(runs_on.span, report);
                return;
            }
            RunsOnDeclaration::Labels(labels) => labels,
            RunsOnDeclaration::Group { group, labels } => {
                if let Some(Templated::Literal(group)) = group {
                    check_group_name(group, report);
                }
                match labels {
                    Some(Templated::Literal(labels)) => &labels.value,
                    Some(Templated::SingleExpression(expression)) => {
                        if group.is_none() && yields_an_empty_array(expression) {
                            report_empty_label_list(expression.delimited_span, report);
                        }
                        &[]
                    }
                    Some(Templated::Interpolated(_)) | None => &[],
                }
            }
        };
        check_label_conflicts(labels, report);
        check_matrix_label_conflicts(subject.job, labels, report);
        if let RepositoryRunnerLabels::Declared(patterns) = &self.repository_runner_labels {
            check_unknown_labels(labels, patterns, report);
        }
    }
}

fn report_empty_label_list(span: Span, report: &mut Reporter) {
    report.report(
        &EMPTY_RUNNER_LABEL_LIST,
        span,
        "runs-on lists no label, and the job waits for a runner until it is cancelled",
    );
}

fn yields_an_empty_array(expression: &EmbeddedExpression) -> bool {
    match evaluate_constant(&expression.expression) {
        ConstantValue::Known(LooseJsonValue::Array(items)) => items.is_empty(),
        ConstantValue::Known(
            LooseJsonValue::Null
            | LooseJsonValue::Boolean(_)
            | LooseJsonValue::Number(_)
            | LooseJsonValue::String(_)
            | LooseJsonValue::Object(_),
        )
        | ConstantValue::DependsOnRuntime => false,
    }
}

/// Unlisted labels are unknown only when `repository.runners` is declared.
///
/// - [`labels.go`, lines 233 to 236][labels-unknown]
///
/// [labels-unknown]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/runners/labels.go#L233-L236
const SELF_HOSTED_RUNNER_LABELS: &[&str] = &["self-hosted", "x64", "arm", "arm64"];

fn check_unknown_labels(
    labels: &[Templated<String>],
    patterns: &[RunnerLabelPattern],
    report: &mut Reporter,
) {
    for label in labels {
        let Templated::Literal(label) = label else {
            continue;
        };
        let lowercase = label.value.to_ascii_lowercase();
        let known = images_of_label(&lowercase).is_some()
            || SELF_HOSTED_RUNNER_LABELS.contains(&lowercase.as_str())
            || patterns.iter().any(|pattern| pattern.matches(&label.value));
        if !known {
            report.report(
                &UNKNOWN_RUNNER_LABEL,
                label.span,
                DiagnosticWording::stating(format!(
                    "runner label \"{}\" is neither a GitHub-hosted label nor a self-hosted label, and no pattern in repository.runners matches it",
                    label.value
                ))
                .with_help("fix the label, or add it to repository.runners"),
            );
        }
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
                DiagnosticWording::stating(format!(
                    "runner label \"{}\" selects a different runner image than runner label \"{}\", and a runner needs every label of runs-on",
                    label.value, earlier_label.value
                ))
                .with_help("use a matrix to run the job on each"),
            );
            continue;
        }
        earlier.push((label, images));
    }
}

fn check_matrix_label_conflicts(job: &Job, labels: &[Templated<String>], report: &mut Reporter) {
    let fixed: Vec<(&Spanned<String>, &'static [RunnerImage])> = labels
        .iter()
        .filter_map(|label| match label {
            Templated::Literal(label) => {
                images_of_label(&label.value.to_ascii_lowercase()).map(|images| (label, images))
            }
            Templated::SingleExpression(_) | Templated::Interpolated(_) => None,
        })
        .collect();
    let MatrixDomains::Keys(keys) = matrix_domains_of(job) else {
        return;
    };
    for label in labels {
        let Templated::SingleExpression(expression) = label else {
            continue;
        };
        let Some(key) = matrix_key_name(&expression.expression) else {
            continue;
        };
        let Some(MatrixKeyDomain {
            values: MatrixKeyValues::Enumerated(values),
            ..
        }) = keys.iter().find(|domain| domain.name == key)
        else {
            continue;
        };
        for value in values {
            let RawValueKind::Scalar(ScalarValue::String(text)) = &value.kind else {
                continue;
            };
            let Some(images) = images_of_label(&text.to_ascii_lowercase()) else {
                continue;
            };
            let conflict = fixed
                .iter()
                .find(|(_, fixed_images)| !fixed_images.iter().any(|image| images.contains(image)));
            if let Some((fixed_label, _)) = conflict {
                report.report(
                    &CONFLICTING_RUNNER_LABELS,
                    value.span,
                    format!(
                        "matrix value \"{text}\" reaches runs-on through ${{{{ {} }}}} and selects a different runner image than runner label \"{}\", and a runner needs every label of runs-on",
                        expression.text.trim(),
                        fixed_label.value
                    ),
                );
            }
        }
    }
}

fn matrix_key_name(expression: &Expression) -> Option<String> {
    let ExpressionKind::PropertyDereference { receiver, property } = &expression.kind else {
        return None;
    };
    let ExpressionKind::ContextAccess(context) = &receiver.kind else {
        return None;
    };
    (context.case_insensitive_name() == "matrix").then(|| property.case_insensitive_name())
}

/// The prefixes follow `convertRunsOn`.
///
/// - [`runs-on.ts`, line 38][group-prefixes]
///
/// [group-prefixes]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/job/runs-on.ts#L38
fn check_group_name(group: &Spanned<String>, report: &mut Reporter) {
    let segments: Vec<&str> = group.value.split('/').collect();
    let message = match segments.as_slice() {
        [_] => return,
        [prefix, name] if ["org", "organization", "ent", "enterprise"].contains(prefix) => {
            if !name.is_empty() {
                return;
            }
            DiagnosticWording::stating(format!(
                "runner group \"{}\" names no group after the prefix \"{prefix}/\"",
                group.value
            ))
        }
        _ => DiagnosticWording::stating(format!(
            "runner group \"{}\" has an unknown prefix",
            group.value
        ))
        .with_help("name a group directly, or prefix it with \"organization/\" or \"enterprise/\""),
    };
    report.report(&INVALID_RUNNER_GROUP_NAME, group.span, message);
}
