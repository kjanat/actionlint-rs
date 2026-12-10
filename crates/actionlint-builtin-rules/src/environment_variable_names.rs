use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    EnvironmentBlock, EnvironmentBlockView, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext,
    RuleMetadata,
};
use actionlint_workflow_model::{Templated, TemplatedMappingEntry};

use crate::identifier_validation::character_name;

pub struct EnvironmentVariableNames;

pub const INVALID_ENVIRONMENT_VARIABLE_NAME: RuleCode = RuleCode {
    name: "invalid-environment-variable-name",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

/// The rejected characters follow `environmentNameDiagnostics` in the Go implementation.
///
/// - [`env-var.go`, line 62][environment-name-characters]
///
/// [environment-name-characters]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/env-var.go#L62
const REJECTED_CHARACTERS: [char; 4] = ['&', '=', ' ', '\t'];

impl Rule for EnvironmentVariableNames {
    type Subject = EnvironmentBlock;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "env-var",
        description: "Report environment variable names that contain \"&\", \"=\" or whitespace",
        codes: &[&INVALID_ENVIRONMENT_VARIABLE_NAME],
        code_families: &[],
    };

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
    Some(
        DiagnosticWording::stating(format!(
            "environment variable name \"{name}\" contains {}",
            character_name(character)
        ))
        .with_help("a name cannot contain \"&\", \"=\", U+0020 or U+0009"),
    )
}
