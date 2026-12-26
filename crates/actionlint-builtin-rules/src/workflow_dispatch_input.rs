use actionlint_diagnostic::DistinctValues;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::WorkflowDispatchInput;
use actionlint_workflow_documents::model::ScalarValue;
use actionlint_workflow_documents::model::WorkflowDispatchInput as WorkflowDispatchInputDeclaration;
use actionlint_workflow_documents::model::WorkflowDispatchInputDefinition;
use actionlint_workflow_documents::model::WorkflowDispatchInputType;

pub struct WorkflowDispatchInputCheck;

/// GitHub loads and runs a workflow with a choice input of `options: []`.
pub const CHOICE_WITHOUT_OPTIONS: RuleCode =
    RuleCode::new("choice-without-options", Severity::Warning);

pub const DUPLICATE_CHOICE_OPTION: RuleCode =
    RuleCode::new("duplicate-choice-option", Severity::Warning);

pub const DEFAULT_NOT_AMONG_OPTIONS: RuleCode =
    RuleCode::new("default-not-among-options", Severity::Error);

pub const OPTIONS_WITHOUT_CHOICE_TYPE: RuleCode =
    RuleCode::new("options-without-choice-type", Severity::Warning);

pub const DISPATCH_DEFAULT_DOES_NOT_MATCH_INPUT_TYPE: RuleCode =
    RuleCode::new("default-does-not-match-input-type", Severity::Warning);

impl Rule for WorkflowDispatchInputCheck {
    type Subject = WorkflowDispatchInput;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "workflow-dispatch-input",
        "Check workflow_dispatch input options and defaults against the input type",
        &[
            &CHOICE_WITHOUT_OPTIONS,
            &DUPLICATE_CHOICE_OPTION,
            &DEFAULT_NOT_AMONG_OPTIONS,
            &OPTIONS_WITHOUT_CHOICE_TYPE,
            &DISPATCH_DEFAULT_DOES_NOT_MATCH_INPUT_TYPE,
        ],
    );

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
                    format!("input \"{name}\" is a choice without options"),
                );
                return;
            };
            let mut earlier_options = DistinctValues::default();
            for option in &options.value {
                if !earlier_options.add(&option.value) {
                    report.report(
                        &DUPLICATE_CHOICE_OPTION,
                        option.span,
                        format!(
                            "input \"{name}\" has the option \"{}\" more than once",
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
                format!("GitHub ignores the options of input \"{name}\", its type isn't choice"),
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
                "default of input \"{name}\" must be {expected}, it is \"{}\"",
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
