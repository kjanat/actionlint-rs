use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, WorkflowDispatchInput,
};
use actionlint_workflow_model::{
    ScalarValue, WorkflowDispatchInput as WorkflowDispatchInputDeclaration,
    WorkflowDispatchInputDefinition, WorkflowDispatchInputType,
};

pub struct WorkflowDispatchInputCheck;

/// GitHub loads a choice input with `options: []`.
///
/// - `options: []`: the workflow ran ([probe file][choice-input-with-empty-options],
///   [run][choice-input-with-empty-options-run])
///
/// [choice-input-with-empty-options]: https://github.com/kjanat/actionlint-rs/blob/2a070a00d9f72aa65865364c451cd61f2761bbf2/.github/workflows/probe-choice-input-with-empty-options.yml
/// [choice-input-with-empty-options-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48074543043
pub const CHOICE_WITHOUT_OPTIONS: RuleCode = RuleCode {
    name: "choice-without-options",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const DUPLICATE_CHOICE_OPTION: RuleCode = RuleCode {
    name: "duplicate-choice-option",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const DEFAULT_NOT_AMONG_OPTIONS: RuleCode = RuleCode {
    name: "default-not-among-options",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const OPTIONS_WITHOUT_CHOICE_TYPE: RuleCode = RuleCode {
    name: "options-without-choice-type",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const DISPATCH_DEFAULT_DOES_NOT_MATCH_INPUT_TYPE: RuleCode = RuleCode {
    name: "default-does-not-match-input-type",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for WorkflowDispatchInputCheck {
    type Subject = WorkflowDispatchInput;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "workflow-dispatch-input",
        description: "Check workflow_dispatch input options and defaults against the input type",
        codes: &[
            &CHOICE_WITHOUT_OPTIONS,
            &DUPLICATE_CHOICE_OPTION,
            &DEFAULT_NOT_AMONG_OPTIONS,
            &OPTIONS_WITHOUT_CHOICE_TYPE,
            &DISPATCH_DEFAULT_DOES_NOT_MATCH_INPUT_TYPE,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project WorkflowDispatchInputDeclaration,
        _context: &RuleContext<'project, WorkflowDispatchInput>,
        report: &mut Reporter,
    ) {
        let WorkflowDispatchInputDefinition::Mapping(properties) = &subject.definition else {
            return;
        };
        let name = &subject.name.value;
        let input_type = properties
            .input_type
            .as_ref()
            .map_or(WorkflowDispatchInputType::String, |input_type| {
                input_type.value
            });
        if input_type == WorkflowDispatchInputType::Choice {
            let Some(options) = properties
                .options
                .as_ref()
                .filter(|options| !options.value.is_empty())
            else {
                report.report(
                    &CHOICE_WITHOUT_OPTIONS,
                    subject.name.span,
                    format!("input \"{name}\" has type choice and no options to choose from"),
                );
                return;
            };
            for (index, option) in options.value.iter().enumerate() {
                if options.value[..index]
                    .iter()
                    .any(|earlier| earlier.value == option.value)
                {
                    report.report(
                        &DUPLICATE_CHOICE_OPTION,
                        option.span,
                        format!(
                            "input \"{name}\" lists the option \"{}\" more than once",
                            option.value
                        ),
                    );
                }
            }
            if let Some(default) = &properties.default {
                let text = scalar_text(&default.value);
                if !options.value.iter().any(|option| option.value == text) {
                    report.report(
                        &DEFAULT_NOT_AMONG_OPTIONS,
                        default.span,
                        format!("default \"{text}\" of input \"{name}\" is not one of its options"),
                    );
                }
            }
            return;
        }
        if let Some(options) = &properties.options {
            report.report(
                &OPTIONS_WITHOUT_CHOICE_TYPE,
                options.span,
                format!("input \"{name}\" has options, and GitHub Actions uses them only for type choice"),
            );
        }
        let Some(default) = &properties.default else {
            return;
        };
        let expected = match (input_type, &default.value) {
            (WorkflowDispatchInputType::Boolean, ScalarValue::Boolean(_))
            | (WorkflowDispatchInputType::Number, ScalarValue::Number(_))
            | (
                WorkflowDispatchInputType::String | WorkflowDispatchInputType::Environment,
                ScalarValue::String(_),
            ) => return,
            (WorkflowDispatchInputType::Boolean, ScalarValue::String(text))
                if text.eq_ignore_ascii_case("true") || text.eq_ignore_ascii_case("false") =>
            {
                return;
            }
            (WorkflowDispatchInputType::Number, ScalarValue::String(text))
                if text.trim().parse::<f64>().is_ok() =>
            {
                return;
            }
            (WorkflowDispatchInputType::Boolean, _) => "true or false",
            (WorkflowDispatchInputType::Number, _) => "a number",
            (
                WorkflowDispatchInputType::String
                | WorkflowDispatchInputType::Environment
                | WorkflowDispatchInputType::Choice,
                _,
            ) => "a string",
        };
        report.report(
            &DISPATCH_DEFAULT_DOES_NOT_MATCH_INPUT_TYPE,
            default.span,
            format!(
                "default of input \"{name}\" is not {expected}, the type the input declares, so GitHub Actions passes it as the text \"{}\"",
                scalar_text(&default.value)
            ),
        );
    }
}

fn scalar_text(value: &ScalarValue) -> String {
    match value {
        ScalarValue::Null => String::new(),
        ScalarValue::Boolean(boolean) => boolean.to_string(),
        ScalarValue::Number(number) => number.to_string(),
        ScalarValue::String(text) => text.clone(),
    }
}
