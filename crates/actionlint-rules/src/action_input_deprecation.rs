use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::ActionInputDeclaration;
use actionlint_workflow_documents::model::ActionInput;

pub struct ActionInputDeprecation;

pub const EMPTY_DEPRECATION_MESSAGE: RuleCode =
    RuleCode::new("empty-deprecation-message", Severity::Warning);

impl Rule for ActionInputDeprecation {
    type Subject = ActionInputDeclaration;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "action-input-deprecation",
        "Require a deprecated action input to say what replaces it",
        &[&EMPTY_DEPRECATION_MESSAGE],
    );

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
                )),
            );
        }
    }
}
