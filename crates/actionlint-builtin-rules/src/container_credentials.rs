use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    ContainerOrService, ContainerOrServiceView, ContainerRole, GithubRunEffect, Reporter, Rule,
    RuleCode, RuleContext, RuleMetadata,
};
use actionlint_source_text::Span;
use actionlint_workflow_model::{Container, ContainerCredentials as Credentials, Templated};

pub struct ContainerCredentials;

pub const HARDCODED_CONTAINER_PASSWORD: RuleCode = RuleCode {
    name: "hardcoded-container-password",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const INCOMPLETE_REGISTRY_CREDENTIALS: RuleCode = RuleCode {
    name: "incomplete-registry-credentials",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for ContainerCredentials {
    type Subject = ContainerOrService;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "credentials",
        description: "Require container registry credentials to give both a username and a password, with the password from an expression such as the secrets context",
        codes: &[
            &HARDCODED_CONTAINER_PASSWORD,
            &INCOMPLETE_REGISTRY_CREDENTIALS,
        ],
        code_families: &[],
    };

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
                "the registry password of {container} is written in the workflow"
            ))
            .with_help("pass it from a secret, such as ${{ secrets.REGISTRY_PASSWORD }}"),
        );
    }
}

/// The runner logs in only with a username and a password, and GitHub loads a container with only
/// a username.
///
/// - registry login: [`ContainerOperationProvider.cs`, line 455][registry-login-credentials]
/// - credentials with only a username: the workflow ran
///   ([probe file][container-credentials-with-username-only],
///   [run][container-credentials-with-username-only-run])
///
/// [registry-login-credentials]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ContainerOperationProvider.cs#L455
/// [container-credentials-with-username-only]: https://github.com/kjanat/actionlint-rs/blob/2a070a00d9f72aa65865364c451cd61f2761bbf2/.github/workflows/probe-container-credentials-with-username-only.yml
/// [container-credentials-with-username-only-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48074542895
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
            "the registry credentials of {container} give only {present}, so GitHub pulls this image anonymously"
        ))
        .with_help("give both a username and a password"),
    );
}

fn supplies_value(value: Option<&Templated<String>>) -> bool {
    match value {
        None => false,
        Some(Templated::Literal(text)) => !text.value.is_empty(),
        Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => true,
    }
}
