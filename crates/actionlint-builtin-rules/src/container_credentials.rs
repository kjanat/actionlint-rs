use actionlint_diagnostic::DiagnosticWording;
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
use actionlint_workflow_documents::model::ContainerCredentials as Credentials;
use actionlint_workflow_documents::model::Templated;

pub struct ContainerCredentials;

pub const HARDCODED_CONTAINER_PASSWORD: RuleCode =
    RuleCode::new("hardcoded-container-password", Severity::Error);

pub const INCOMPLETE_REGISTRY_CREDENTIALS: RuleCode =
    RuleCode::new("incomplete-registry-credentials", Severity::Warning);

impl Rule for ContainerCredentials {
    type Subject = ContainerOrService;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "credentials",
        "Require container registry credentials to give both a username and a password, with the password from an expression such as the secrets context",
        &[
            &HARDCODED_CONTAINER_PASSWORD,
            &INCOMPLETE_REGISTRY_CREDENTIALS,
        ],
    );

    fn check<'project>(
        &self,
        subject: &ContainerOrServiceView<'project>,
        _context: &RuleContext<'project, ContainerOrService>,
        report: &mut Reporter,
    ) {
        let Some(Container::Configured(configuration)) = subject.container.literal() else {
            return;
        };
        let Some(Templated::Literal(credentials)) = &configuration.credentials else {
            return;
        };
        let container = match subject.role {
            ContainerRole::JobContainer => "the job container".to_owned(),
            ContainerRole::ServiceContainer { name } => {
                format!("service container \"{}\"", name.value)
            }
        };
        report_incomplete_credentials(&credentials.value, credentials.span, &container, report);
        let Some(Templated::Literal(password)) = &credentials.value.password else {
            return;
        };
        if password.value.is_empty() {
            return;
        }
        report.report(
            &HARDCODED_CONTAINER_PASSWORD,
            password.span,
            DiagnosticWording::stating(format!(
                "anyone who can read this file can read the registry password of {container}"
            ))
            .with_help("put it in a secret and write secrets.<name> here"),
        );
    }
}

/// The runner logs in only with a username and a password, and GitHub loads a container with only
/// a username.
///
/// - registry login: [`ContainerOperationProvider.cs`, line 455][registry-login-credentials]
///
/// [registry-login-credentials]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ContainerOperationProvider.cs#L455
fn report_incomplete_credentials(
    credentials: &Credentials,
    span: Span,
    container: &str,
    report: &mut Reporter,
) {
    let present = match (
        supplies_value(credentials.username.as_ref()),
        supplies_value(credentials.password.as_ref()),
    ) {
        (true, false) => "a username",
        (false, true) => "a password",
        (true, true) | (false, false) => return,
    };
    report.report(
        &INCOMPLETE_REGISTRY_CREDENTIALS,
        span,
        DiagnosticWording::stating(format!(
            "{container} has only {present} for the registry, so the image is pulled without a login"
        )),
    );
}

fn supplies_value(value: Option<&Templated<String>>) -> bool {
    match value {
        None => false,
        Some(Templated::Literal(text)) => !text.value.is_empty(),
        Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => true,
    }
}
