use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    ActionInputDeclaration, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_workflow_model::ActionInput;

pub struct ActionInputDeprecation;

pub const EMPTY_DEPRECATION_MESSAGE: RuleCode = RuleCode {
    name: "empty-deprecation-message",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for ActionInputDeprecation {
    type Subject = ActionInputDeclaration;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "action-input-deprecation",
        description: "Require a deprecated action input to say what replaces it",
        codes: &[&EMPTY_DEPRECATION_MESSAGE],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project ActionInput,
        _context: &RuleContext<'project, ActionInputDeclaration>,
        report: &mut Reporter,
    ) {
        let Some(message) = &subject.deprecation_message else {
            return;
        };
        if message.value.trim().is_empty() {
            report.report(
                &EMPTY_DEPRECATION_MESSAGE,
                message.span,
                DiagnosticWording::stating(format!(
                    "input \"{}\" has an empty deprecationMessage",
                    subject.id.value
                ))
                .with_help("say what replaces the input, or remove deprecationMessage"),
            );
        }
    }
}
