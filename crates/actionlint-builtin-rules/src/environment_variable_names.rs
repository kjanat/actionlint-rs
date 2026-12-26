use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::EnvironmentBlock;
use actionlint_rule_analysis::subjects::EnvironmentBlockView;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;

use crate::identifier_validation::character_name;

pub struct EnvironmentVariableNames;

pub const INVALID_ENVIRONMENT_VARIABLE_NAME: RuleCode =
    RuleCode::new("invalid-environment-variable-name", Severity::Error);

/// The rejected characters follow `environmentNameDiagnostics` in the Go implementation.
///
/// - [`env-var.go`, line 62][environment-name-characters]
///
/// [environment-name-characters]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/env-var.go#L62
const REJECTED_CHARACTERS: [char; 4] = ['&', '=', ' ', '\t'];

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
    let character = name
        .chars()
        .find(|character| REJECTED_CHARACTERS.contains(character))?;
    Some(DiagnosticWording::stating(format!(
        "\"{name}\" can't be an environment variable name, it contains {}",
        character_name(character)
    )))
}
