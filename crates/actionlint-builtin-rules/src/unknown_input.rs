use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_github_runner_compatibility::{
    compare_ordinal_ignore_case, equals_ordinal_ignore_case,
};
use actionlint_project_model::ActionInterface;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Resolution, Rule, RuleCode, RuleContext, RuleMetadata, StepWith,
    StepWithView,
};
use actionlint_source_text::Span;
use actionlint_workflow_model::{
    ActionExecution, ActionManifest, Templated, TemplatedMappingEntry,
};

use crate::source_text_edits::{
    close_spelling_rename_of_unknown_key, report_with_fix_when_available,
};

pub struct UnknownInput;

pub const INPUT_NOT_DECLARED_BY_ACTION: RuleCode = RuleCode::new(
    "input-not-declared-by-action",
    Severity::Warning,
    GithubRunEffect::NoEffectOnTheRun,
);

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
        let ActionInterface::Declared { manifest } = context.project().action_interface(action)
        else {
            return;
        };
        let Templated::Literal(inputs) = subject.inputs else {
            return;
        };
        let accepted = accepted_input_names(manifest);
        let passed_names: Vec<&str> = inputs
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
            .filter(|accepted| {
                !passed_names
                    .iter()
                    .any(|passed| equals_ordinal_ignore_case(accepted, passed))
            })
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
            .filter(|(_, name)| {
                !accepted
                    .iter()
                    .any(|accepted| equals_ordinal_ignore_case(accepted, name))
            })
            .collect();
        let undeclared_names: Vec<&str> = undeclared.iter().map(|&(_, name)| name).collect();
        for &(span, name) in &undeclared {
            let declared_list = match accepted.as_slice() {
                [] => "it accepts no inputs".to_owned(),
                names => format!(
                    "it accepts {}",
                    names
                        .iter()
                        .map(|name| format!("\"{name}\""))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            };
            report_with_fix_when_available(
                report,
                &INPUT_NOT_DECLARED_BY_ACTION,
                span,
                DiagnosticWording::stating(format!(
                    "input \"{name}\" is not declared by action \"{}\"",
                    subject.uses.text.value
                ))
                .with_help(declared_list),
                close_spelling_rename_of_unknown_key(
                    context,
                    span,
                    name,
                    &undeclared_names,
                    &accepted_names_not_passed,
                ),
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
