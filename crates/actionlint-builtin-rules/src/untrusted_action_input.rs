use std::collections::BTreeSet;

use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_types::{TaintSource, tainted_values_in_rendered_text};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Resolution, Rule, RuleCode, RuleContext, RuleMetadata, StepWith,
    StepWithView,
};
use actionlint_workflow_model::{
    EmbeddedExpression, InterpolatedSegment, Templated, TemplatedMappingEntry,
};

use crate::expression_rule_support::{quoted_list, source_span};
use crate::script_value_outcomes::{composite_steps, inputs_reaching, script_expressions};

pub struct UntrustedActionInput;

pub const UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT: RuleCode = RuleCode::new(
    "untrusted-value-pasted-into-action-script",
    Severity::Error,
    GithubRunEffect::NoEffectOnTheRun,
);

impl Rule for UntrustedActionInput {
    type Subject = StepWith;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "untrusted-action-input",
        "Report untrusted input that a step passes to an action input which the action pastes into script text",
        &[&UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT],
    );

    fn check<'project>(
        &self,
        subject: &StepWithView<'project>,
        context: &RuleContext<'project, StepWith>,
        report: &mut Reporter,
    ) {
        let Resolution::Resolved(action) = context.callee() else {
            return;
        };
        let Some(manifest) = context.project().manifest_of_action(action) else {
            return;
        };
        let Templated::Literal(inputs) = subject.inputs else {
            return;
        };
        let steps = composite_steps(manifest);
        let pasted_inputs: BTreeSet<String> = steps
            .iter()
            .flat_map(|step| script_expressions(step))
            .flat_map(|expression| inputs_reaching(expression, &steps))
            .collect();
        for entry in &inputs.value.entries {
            let TemplatedMappingEntry::Named { name, value } = entry else {
                continue;
            };
            if !pasted_inputs.contains(&name.value.to_ascii_lowercase()) {
                continue;
            }
            for expression in embedded_expressions(value) {
                for tainted in tainted_values_in_rendered_text(&expression.expression) {
                    let TaintSource::UntrustedEventInput { paths } = &tainted.source else {
                        continue;
                    };
                    report.report(
                        &UNTRUSTED_VALUE_PASTED_INTO_ACTION_SCRIPT,
                        source_span(expression, tainted.span),
                        DiagnosticWording::stating(format!(
                            "{} is untrusted input, and action \"{}\" pastes input \"{}\" into a script, where it can run as code",
                            quoted_list(paths.iter().map(String::as_str)),
                            subject.uses.text.value,
                            name.value
                        ))
                        .with_help(
                            "pass the value to a step through an environment variable, or let the action read the input from its environment",
                        ),
                    );
                }
            }
        }
    }
}

fn embedded_expressions(value: &Templated<String>) -> Vec<&EmbeddedExpression> {
    match value {
        Templated::SingleExpression(expression) => vec![expression],
        Templated::Interpolated(text) => text
            .segments
            .iter()
            .filter_map(|segment| match segment {
                InterpolatedSegment::Expression(expression) => Some(expression),
                InterpolatedSegment::Text(_) => None,
            })
            .collect(),
        Templated::Literal(_) => Vec::new(),
    }
}
