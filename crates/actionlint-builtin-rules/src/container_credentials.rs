use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    ContainerOrService, ContainerOrServiceView, ContainerRole, Reporter, Rule, RuleCode,
    RuleContext, RuleMetadata,
};
use actionlint_workflow_model::{Container, Templated};

pub struct ContainerCredentials;

pub const HARDCODED_CONTAINER_PASSWORD: RuleCode = RuleCode {
    name: "hardcoded-container-password",
    default_severity: Severity::Error,
};

impl Rule for ContainerCredentials {
    type Subject = ContainerOrService;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "credentials",
        description: "Require container registry passwords to come from an expression such as the secrets context",
        codes: &[&HARDCODED_CONTAINER_PASSWORD],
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
        let Some(credentials) = configuration
            .credentials
            .as_ref()
            .and_then(Templated::literal)
        else {
            return;
        };
        let Some(Templated::Literal(password)) = &credentials.password else {
            return;
        };
        if password.value.is_empty() {
            return;
        }
        let container = match subject.role {
            ContainerRole::JobContainer => "the job container".to_owned(),
            ContainerRole::ServiceContainer { name } => {
                format!("service container \"{}\"", name.value)
            }
        };
        report.report(
            &HARDCODED_CONTAINER_PASSWORD,
            password.span,
            format!(
                "the registry password of {container} is written in the workflow; pass it from a secret, such as ${{{{ secrets.REGISTRY_PASSWORD }}}}"
            ),
        );
    }
}
