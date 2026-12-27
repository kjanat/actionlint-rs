use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::runner_values::ValuesByName;
use actionlint_github_actions_expressions::runner_values::compare_ordinal_ignore_case;
use actionlint_github_actions_expressions::runner_values::equals_ordinal_ignore_case;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Resolution;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::StepWith;
use actionlint_rule_analysis::subjects::StepWithView;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::ActionExecution;
use actionlint_workflow_documents::model::ActionManifest;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;

use crate::expression_rule_support::quoted_list;
use crate::source_text_edits::UnknownKeysOfOneMapping;
use crate::source_text_edits::report_with_fix_when_available;

pub struct UnknownInput;

pub const INPUT_NOT_DECLARED_BY_ACTION: RuleCode =
    RuleCode::new("input-not-declared-by-action", Severity::Warning);

/// A container action accepts these inputs without declaring them.
///
/// - [`ActionRunner.cs`, lines 199 to 204][container-inputs]
///
/// [container-inputs]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionRunner.cs#L199-L204
const CONTAINER_ACTION_BUILT_IN_INPUTS: &[&str] = &["entryPoint", "args"];

impl Rule for UnknownInput {
    type Subject = StepWith;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "unknown-input",
        "Report step inputs that the called action does not declare",
        &[&INPUT_NOT_DECLARED_BY_ACTION],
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
        let accepted = accepted_input_names(manifest);
        let accepted_by_name: ValuesByName<()> = accepted.iter().copied().collect();
        let passed_by_name: ValuesByName<()> = inputs
            .value
            .entries
            .iter()
            .filter_map(|entry| match entry {
                TemplatedMappingEntry::Named { name, .. } => Some(name.value.as_str()),
                TemplatedMappingEntry::ComputedName { .. }
                | TemplatedMappingEntry::Inserted { .. } => None,
            })
            .collect();
        let accepted_names_not_passed: Vec<&str> = accepted
            .iter()
            .copied()
            .filter(|accepted| !passed_by_name.holds(accepted))
            .collect();
        // Input names compare without case in the runner.
        //
        // - the passed names: [`ActionRunner.cs`, line 187][passed-names]
        // - the accepted names: [`ActionRunner.cs`, line 198][accepted-names]
        // - the lookup: [`ActionRunner.cs`, line 227][lookup]
        //
        // [passed-names]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionRunner.cs#L187
        // [accepted-names]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionRunner.cs#L198
        // [lookup]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionRunner.cs#L227
        let undeclared: Vec<(Span, &str)> = inputs
            .value
            .entries
            .iter()
            .filter_map(|entry| match entry {
                TemplatedMappingEntry::Named { name, .. } => Some((name.span, name.value.as_str())),
                TemplatedMappingEntry::ComputedName { .. }
                | TemplatedMappingEntry::Inserted { .. } => None,
            })
            .filter(|(_, name)| !accepted_by_name.holds(name))
            .collect();
        let undeclared_names = UnknownKeysOfOneMapping::new(
            undeclared.iter().map(|&(_, name)| name),
            accepted_names_not_passed,
        );
        let declared_list = match accepted.as_slice() {
            [] => "it accepts no inputs".to_owned(),
            names => format!("it accepts {}", quoted_list(names.iter().copied())),
        };
        for &(span, name) in &undeclared {
            report_with_fix_when_available(
                report,
                &INPUT_NOT_DECLARED_BY_ACTION,
                span,
                undeclared_names.close_spelling(name).map_or_else(
                    || {
                        DiagnosticWording::stating(format!(
                            "action \"{}\" has no input \"{name}\"",
                            subject.uses.text.value
                        ))
                        .with_help(declared_list.as_str())
                    },
                    |intended| {
                        DiagnosticWording::stating(format!(
                            "action \"{}\" has no input \"{name}\", it has \"{intended}\"",
                            subject.uses.text.value
                        ))
                    },
                ),
                undeclared_names.close_spelling_rename(context, span, name),
            );
        }
    }
}

fn accepted_input_names(manifest: &ActionManifest) -> Vec<&str> {
    let mut names: Vec<&str> = manifest
        .inputs
        .iter()
        .flat_map(|inputs| &inputs.declarations)
        .map(|input| input.id.value.as_str())
        .collect();
    let runs_in_container = manifest
        .runs
        .as_ref()
        .is_some_and(|runs| matches!(runs.execution, ActionExecution::Container(_)));
    if runs_in_container {
        for built_in in CONTAINER_ACTION_BUILT_IN_INPUTS {
            if !names
                .iter()
                .any(|name| equals_ordinal_ignore_case(name, built_in))
            {
                names.push(built_in);
            }
        }
    }
    names.sort_by(|left, right| compare_ordinal_ignore_case(left, right));
    names
}
