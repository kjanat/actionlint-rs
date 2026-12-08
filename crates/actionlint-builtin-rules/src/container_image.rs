use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    ContainerOrService, ContainerOrServiceView, ContainerRole, Reporter, Rule, RuleCode,
    RuleContext, RuleMetadata,
};
use actionlint_source_text::Span;
use actionlint_workflow_model::{Container, Templated};

pub struct ContainerImage;

pub const SERVICE_CONTAINER_WITHOUT_IMAGE: RuleCode = RuleCode {
    name: "service-container-without-image",
    default_severity: Severity::Error,
};

pub const JOB_CONTAINER_WITHOUT_IMAGE: RuleCode = RuleCode {
    name: "job-container-without-image",
    default_severity: Severity::Warning,
};

pub const JOB_CONTAINER_MAPPING_WITHOUT_IMAGE_KEY: RuleCode = RuleCode {
    name: "job-container-mapping-without-image-key",
    default_severity: Severity::Error,
};

pub const EMPTY_IMAGE_AFTER_DOCKER_PREFIX: RuleCode = RuleCode {
    name: "empty-image-after-docker-prefix",
    default_severity: Severity::Error,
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
            &JOB_CONTAINER_WITHOUT_IMAGE,
            &JOB_CONTAINER_MAPPING_WITHOUT_IMAGE_KEY,
            &EMPTY_IMAGE_AFTER_DOCKER_PREFIX,
        ],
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

// GitHub rejected a workflow with a job container mapping without an image key in run 48044191166 of kjanat/actionlint-rs.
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

// ConvertToJobContainer rejects an empty image after "docker://" and an empty service image, and runs a job without its container when the image is empty, at upstream/actions-runner src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs:1203.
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
    match role {
        ContainerRole::JobContainer => report.report(
            &JOB_CONTAINER_WITHOUT_IMAGE,
            span,
            "job container has no image, so GitHub Actions runs the job without a container",
        ),
        ContainerRole::ServiceContainer { .. } => report.report(
            &SERVICE_CONTAINER_WITHOUT_IMAGE,
            span,
            format!("{container} has no image, and GitHub Actions rejects a service without one"),
        ),
    }
}
