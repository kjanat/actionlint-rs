use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::ContainerOrService;
use actionlint_rule_analysis::subjects::ContainerOrServiceView;
use actionlint_rule_analysis::subjects::ContainerRole;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::Container;
use actionlint_workflow_documents::model::Templated;

pub struct ContainerImage;

/// GitHub rejects a workflow file with a job container mapping without an `image` key, or with
/// a service without an image, at load.
pub const CONTAINER_WITHOUT_IMAGE: RuleCode =
    RuleCode::new("container-without-image", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const EMPTY_IMAGE_AFTER_DOCKER_PREFIX: RuleCode =
    RuleCode::new("empty-image-after-docker-prefix", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

const DOCKER_PREFIX: &str = "docker://";

enum ImageText<'project> {
    Missing,
    Literal(&'project str),
    Templated,
}

impl Rule for ContainerImage {
    type Subject = ContainerOrService;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "container-image",
        "Require an image for job and service containers",
        &[&CONTAINER_WITHOUT_IMAGE, &EMPTY_IMAGE_AFTER_DOCKER_PREFIX],
    );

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

fn report_missing_image_key(role: ContainerRole<'_>, span: Span, report: &mut Reporter) {
    match role {
        ContainerRole::JobContainer => {
            report.report(&CONTAINER_WITHOUT_IMAGE, span, "job container has no image")
        }
        ContainerRole::ServiceContainer { name } => report.report(
            &CONTAINER_WITHOUT_IMAGE,
            span,
            format!("service container \"{}\" has no image", name.value),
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
            format!("{container} has no image after \"{DOCKER_PREFIX}\""),
        );
        return;
    }
    if let ContainerRole::ServiceContainer { .. } = role {
        report.report(
            &CONTAINER_WITHOUT_IMAGE,
            span,
            format!("{container} has no image"),
        );
    }
}
