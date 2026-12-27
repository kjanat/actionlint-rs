use actionlint_analysis::rule_interface::Reporter;
use actionlint_analysis::rule_interface::Rule;
use actionlint_analysis::rule_interface::RuleCode;
use actionlint_analysis::rule_interface::RuleContext;
use actionlint_analysis::rule_interface::RuleMetadata;
use actionlint_analysis::subjects::EnvironmentBlock;
use actionlint_analysis::subjects::EnvironmentBlockView;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::Severity;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;

pub struct EnvironmentVariableNames;

pub const INVALID_ENVIRONMENT_VARIABLE_NAME: RuleCode =
    RuleCode::new("invalid-environment-variable-name", Severity::Error);

impl Rule for EnvironmentVariableNames {
    type Subject = EnvironmentBlock;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "env-var",
        "Report environment variable names that contain \"&\", \"=\" or whitespace",
        &[&INVALID_ENVIRONMENT_VARIABLE_NAME],
    );

    fn check<'project>(
        &self,
        subject: &EnvironmentBlockView<'project>,
        _context: &RuleContext<'project, EnvironmentBlock>,
        report: &mut Reporter,
    ) {
        let Templated::Literal(variables) = subject.variables else {
            return;
        };
        for entry in &variables.value.entries {
            let TemplatedMappingEntry::Named { name, .. } = entry else {
                continue;
            };
            if let Some(wording) = invalid_environment_variable_name_wording(&name.value) {
                report.report(&INVALID_ENVIRONMENT_VARIABLE_NAME, name.span, wording);
            }
        }
    }
}

pub fn invalid_environment_variable_name_wording(name: &str) -> Option<DiagnosticWording> {
    actionlint_analysis::identifiers::invalid_environment_variable_name_wording(name)
}
