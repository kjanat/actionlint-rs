use crate::github_probe_runs;
use crate::pinned_sources;
use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    ContainerOrService, ContainerOrServiceView, ContainerRole, GithubRunEffect, Reporter, Rule,
    RuleCode, RuleContext, RuleMetadata, RunEffectEvidence,
};
use actionlint_source_text::Span;
use actionlint_workflow_model::{Container, Templated};

pub struct ContainerImage;

pub const SERVICE_CONTAINER_WITHOUT_IMAGE: RuleCode = RuleCode {
    name: "service-container-without-image",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::SERVICE_WITHOUT_IMAGE_PROBE],
        },
    ),
};

pub const JOB_CONTAINER_MAPPING_WITHOUT_IMAGE_KEY: RuleCode = RuleCode {
    name: "job-container-mapping-without-image-key",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::JOB_CONTAINER_WITHOUT_IMAGE_PROBE],
        },
    ),
};

pub const EMPTY_IMAGE_AFTER_DOCKER_PREFIX: RuleCode = RuleCode {
    name: "empty-image-after-docker-prefix",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line(
            "src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs",
            1214,
        ),
    ),
};

const DOCKER_PREFIX: &str = "docker://";

enum ImageText<'project> {
    Missing,
    Literal(&'project str),
    Templated,
}

impl Rule for ContainerImage {
    type Subject = ContainerOrService;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "container-image",
        description: "Require an image for job and service containers",
        codes: &[
            &SERVICE_CONTAINER_WITHOUT_IMAGE,
            &JOB_CONTAINER_MAPPING_WITHOUT_IMAGE_KEY,
            &EMPTY_IMAGE_AFTER_DOCKER_PREFIX,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &ContainerOrServiceView<'project>,
        _context: &RuleContext<'project, ContainerOrService>,
        report: &mut Reporter,
    ) {
        let Templated::Literal(container) = subject.container else {
            return;
        };
        let (image, span) = match &container.value {
            Container::Image(image) => (ImageText::Literal(image), container.span),
            Container::Configured(configuration) => match &configuration.image {
                None => (ImageText::Missing, container.span),
                Some(Templated::Literal(image)) => (ImageText::Literal(&image.value), image.span),
                Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                    (ImageText::Templated, container.span)
                }
            },
        };
        let has_docker_prefix = match image {
            ImageText::Templated => return,
            ImageText::Missing => {
                report_missing_image_key(subject.role, span, report);
                return;
            }
            ImageText::Literal(text) => {
                let trimmed = text.strip_prefix(DOCKER_PREFIX);
                if !trimmed.unwrap_or(text).is_empty() {
                    return;
                }
                trimmed.is_some()
            }
        };
        report_missing_image(subject.role, has_docker_prefix, span, report);
    }
}

/// GitHub rejects a job container mapping without an `image` key.
///
/// - container without image: GitHub rejected the workflow file at load
///   ([probe file][job-container-without-image], [run][job-container-without-image-run])
///
/// [job-container-without-image]: https://github.com/kjanat/actionlint-rs/blob/6ad04fd3029d3a201316d75bcc1b29c97090be86/.github/workflows/probe-job-container-without-image.yml
/// [job-container-without-image-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48044191166
fn report_missing_image_key(role: ContainerRole<'_>, span: Span, report: &mut Reporter) {
    match role {
        ContainerRole::JobContainer => report.report(
            &JOB_CONTAINER_MAPPING_WITHOUT_IMAGE_KEY,
            span,
            "job container has no key \"image\", and GitHub Actions rejects the workflow",
        ),
        ContainerRole::ServiceContainer { name } => report.report(
            &SERVICE_CONTAINER_WITHOUT_IMAGE,
            span,
            format!(
                "service container \"{}\" has no image, and GitHub Actions rejects a service without one",
                name.value
            ),
        ),
    }
}

/// `ConvertToJobContainer` in the runner rejects an empty image after `docker://` and an empty
/// service image.
///
/// - [`WorkflowTemplateConverter.cs`, line 1203][empty-container-image]
///
/// [empty-container-image]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L1203
fn report_missing_image(
    role: ContainerRole<'_>,
    has_docker_prefix: bool,
    span: Span,
    report: &mut Reporter,
) {
    let container = match role {
        ContainerRole::JobContainer => "job container".to_owned(),
        ContainerRole::ServiceContainer { name } => format!("service container \"{}\"", name.value),
    };
    if has_docker_prefix {
        report.report(
            &EMPTY_IMAGE_AFTER_DOCKER_PREFIX,
            span,
            format!("{container} names no image after \"{DOCKER_PREFIX}\""),
        );
        return;
    }
    if let ContainerRole::ServiceContainer { .. } = role {
        report.report(
            &SERVICE_CONTAINER_WITHOUT_IMAGE,
            span,
            format!("{container} has no image, and GitHub Actions rejects a service without one"),
        );
    }
}
