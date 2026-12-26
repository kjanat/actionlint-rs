use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::constant_evaluation::ConstantValue;
use actionlint_github_actions_expressions::constant_evaluation::evaluate_constant;
use actionlint_github_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_glob_matching::RunnerLabelPattern;
use actionlint_project_model::RunnerProvider;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerInventory;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::RunsOn;
use actionlint_rule_analysis::subjects::RunsOnView;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::EmbeddedExpression;
use actionlint_workflow_documents::model::RawValueKind;
use actionlint_workflow_documents::model::RunsOn as RunsOnDeclaration;
use actionlint_workflow_documents::model::ScalarValue;
use actionlint_workflow_documents::model::Spanned;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model_queries::MatrixDomains;
use actionlint_workflow_documents::model_queries::MatrixKeyDomain;
use actionlint_workflow_documents::model_queries::MatrixKeyValues;
use actionlint_workflow_documents::model_queries::RunnerLabelsOfCombination;
use actionlint_workflow_documents::model_queries::matrix_key_name;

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

pub const CONFLICTING_RUNNER_LABELS: RuleCode =
    RuleCode::new("conflicting-runner-labels", Severity::Error);

pub const UNKNOWN_RUNNER_LABEL: RuleCode = RuleCode::new("unknown-runner-label", Severity::Error);

pub const EMPTY_RUNNER_LABEL_LIST: RuleCode =
    RuleCode::new("empty-runner-label-list", Severity::Warning);

pub const NO_RUNNER_MATCHES_INVENTORY: RuleCode =
    RuleCode::new("no-runner-matches-inventory", Severity::Error);

pub const INVALID_RUNNER_GROUP_NAME: RuleCode =
    RuleCode::new("invalid-runner-group-name", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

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
const RUNNER_IMAGES_OF_EACH_LABEL: &[(&str, &[RunnerImage])] = &[
    ("ubuntu-slim", &[RunnerImage::Ubuntu2404]),
    ("ubuntu-latest-4-cores", &[RunnerImage::Ubuntu2404]),
    ("ubuntu-latest-8-cores", &[RunnerImage::Ubuntu2404]),
    ("ubuntu-latest-16-cores", &[RunnerImage::Ubuntu2404]),
    ("ubuntu-24.04", &[RunnerImage::Ubuntu2404]),
    (
        "ubuntu-latest",
        &[RunnerImage::Ubuntu2404, RunnerImage::Ubuntu2604],
    ),
    ("ubuntu-26.04", &[RunnerImage::Ubuntu2604]),
    ("ubuntu-26.04-arm", &[RunnerImage::Ubuntu2604Arm]),
    ("ubuntu-24.04-arm", &[RunnerImage::Ubuntu2404Arm]),
    ("ubuntu-22.04", &[RunnerImage::Ubuntu2204]),
    ("ubuntu-22.04-arm", &[RunnerImage::Ubuntu2204Arm]),
    ("xcode-27", &[RunnerImage::Xcode27]),
    ("xcode-27-xlarge", &[RunnerImage::Xcode27ExtraLarge]),
    ("macos-latest-xlarge", &[RunnerImage::MacOs26ExtraLarge]),
    ("macos-26-xlarge", &[RunnerImage::MacOs26ExtraLarge]),
    ("macos-latest-large", &[RunnerImage::MacOs26Large]),
    ("macos-26-large", &[RunnerImage::MacOs26Large]),
    ("macos-latest", &[RunnerImage::MacOs26]),
    ("macos-26", &[RunnerImage::MacOs26]),
    ("macos-26-intel", &[RunnerImage::MacOs26Intel]),
    ("macos-15-intel", &[RunnerImage::MacOs15Intel]),
    ("macos-15-xlarge", &[RunnerImage::MacOs15ExtraLarge]),
    ("macos-15-large", &[RunnerImage::MacOs15Large]),
    ("macos-15", &[RunnerImage::MacOs15]),
    (
        "windows-latest",
        &[RunnerImage::Windows2025VisualStudio2026],
    ),
    ("windows-2025", &[RunnerImage::Windows2025VisualStudio2026]),
    (
        "windows-2025-vs2026",
        &[RunnerImage::Windows2025VisualStudio2026],
    ),
    ("windows-latest-8-cores", &[RunnerImage::Windows2022]),
    ("windows-2022", &[RunnerImage::Windows2022]),
    (
        "windows-11-arm",
        &[
            RunnerImage::Windows11Arm,
            RunnerImage::Windows11VisualStudio2026Arm,
        ],
    ),
    (
        "windows-11-vs2026-arm",
        &[RunnerImage::Windows11VisualStudio2026Arm],
    ),
    ("linux", LINUX_IMAGES),
    ("macos", MAC_OS_IMAGES),
    ("windows", WINDOWS_IMAGES),
];

fn images_of_label(label: &str) -> Option<&'static [RunnerImage]> {
    RUNNER_IMAGES_OF_EACH_LABEL
        .iter()
        .find(|(known_label, _)| *known_label == label)
        .map(|(_, images)| *images)
}

impl Rule for RunnerLabel {
    type Subject = RunsOn;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "runner-label",
        "Report runner labels that no single runner image carries together, labels outside the hosted labels and repository.runners, and runner group names with an unknown prefix",
        &[
            &CONFLICTING_RUNNER_LABELS,
            &UNKNOWN_RUNNER_LABEL,
            &INVALID_RUNNER_GROUP_NAME,
            &EMPTY_RUNNER_LABEL_LIST,
            &NO_RUNNER_MATCHES_INVENTORY,
        ],
    );

    fn check<'project>(
        &self,
        subject: &RunsOnView<'project>,
        context: &RuleContext<'project, RunsOn>,
        report: &mut Reporter,
    ) {
        if let RunnerProvider::RunnerInventory(inventory) = context.project().runner_provider() {
            check_runner_inventory(subject, context, inventory, report);
        }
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
        check_matrix_label_conflicts(&context.matrix_domains_of(subject.job), labels, report);
        if let RepositoryRunnerLabels::Declared(patterns) = &self.repository_runner_labels {
            check_unknown_labels(labels, patterns, report);
        }
    }
}

/// A complete and fresh inventory answers every `runs-on` with literal labels, as the snapshot
/// provider of the Go implementation does.
///
/// - [`snapshot.go`, lines 145 to 165][resolve]
///
/// [resolve]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/snapshot.go#L145-L165
fn check_runner_inventory<'project>(
    subject: &RunsOnView<'project>,
    context: &RuleContext<'project, RunsOn>,
    inventory: &RunnerInventory,
    report: &mut Reporter,
) {
    if !inventory.answers_runner_selections() {
        return;
    }
    let matrix = context.matrix_of_job(subject.job);
    let Some(runners) = matrix.scheduled_runners() else {
        return;
    };
    let mut unmatched: Vec<(&[String], Option<&str>)> = Vec::new();
    for runner in runners {
        let RunnerLabelsOfCombination::Known {
            labels,
            runner_group,
        } = &runner.labels
        else {
            continue;
        };
        let selection = (labels.as_slice(), runner_group.as_deref());
        if inventory
            .runners_carrying(selection.0, selection.1)
            .is_empty()
            && !unmatched.contains(&selection)
        {
            unmatched.push(selection);
        }
    }
    for (labels, runner_group) in unmatched {
        let quoted: Vec<String> = labels.iter().map(|label| format!("\"{label}\"")).collect();
        let in_group = runner_group
            .map(|group| format!(" in runner group \"{group}\""))
            .unwrap_or_default();
        report.report(
            &NO_RUNNER_MATCHES_INVENTORY,
            subject.runs_on.span(),
            DiagnosticWording::stating(format!(
                "no runner{in_group} in the inventory of \"{}\" carries the labels {}",
                inventory.scope,
                quoted.join(", ")
            ))
            .with_help("fix runs-on, or add a runner that carries these labels to the inventory"),
        );
    }
}

fn report_empty_label_list(span: Span, report: &mut Reporter) {
    report.report(
        &EMPTY_RUNNER_LABEL_LIST,
        span,
        "runs-on has no label, so the job never starts",
    );
}

fn yields_an_empty_array(expression: &EmbeddedExpression) -> bool {
    match evaluate_constant(&expression.expression) {
        ConstantValue::Known(RunnerExpressionValue::Array(items)) => items.is_empty(),
        ConstantValue::Known(
            RunnerExpressionValue::Null
            | RunnerExpressionValue::Boolean(_)
            | RunnerExpressionValue::Number(_)
            | RunnerExpressionValue::String(_)
            | RunnerExpressionValue::Object(_),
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
                DiagnosticWording::stating(format!("GitHub has no runner with the label \"{}\", and it isn't in repository.runners", label.value))
                    .with_help("add the label of a self-hosted runner to repository.runners"),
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
                    "one job can't run on both \"{}\" and \"{}\"",
                    label.value, earlier_label.value
                ))
                .with_help("use a matrix to run the job on each"),
            );
            continue;
        }
        earlier.push((label, images));
    }
}

fn check_matrix_label_conflicts(
    domains: &MatrixDomains<'_>,
    labels: &[Templated<String>],
    report: &mut Reporter,
) {
    let fixed: Vec<(&Spanned<String>, &'static [RunnerImage])> = labels
        .iter()
        .filter_map(|label| match label {
            Templated::Literal(label) => {
                images_of_label(&label.value.to_ascii_lowercase()).map(|images| (label, images))
            }
            Templated::SingleExpression(_) | Templated::Interpolated(_) => None,
        })
        .collect();
    let MatrixDomains::Keys(keys) = domains else {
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
                        "one job can't run on both \"{text}\" from ${{{{ {} }}}} and \"{}\"",
                        expression.text.trim(),
                        fixed_label.value
                    ),
                );
            }
        }
    }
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
                "runner group \"{}\" has no name after \"{prefix}/\"",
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use actionlint_workflow_documents::model_queries::GITHUB_HOSTED_RUNNER_LABELS;

    use super::*;

    #[test]
    fn the_github_hosted_labels_and_three_operating_system_names_have_runner_images() {
        let labels_with_images: BTreeSet<&str> = RUNNER_IMAGES_OF_EACH_LABEL
            .iter()
            .map(|(label, _)| *label)
            .collect();
        let expected_labels: BTreeSet<&str> = GITHUB_HOSTED_RUNNER_LABELS
            .iter()
            .map(|(label, _)| *label)
            .chain(["linux", "macos", "windows"])
            .collect();
        similar_asserts::assert_eq!(actual: labels_with_images, expected: expected_labels);
    }
}
