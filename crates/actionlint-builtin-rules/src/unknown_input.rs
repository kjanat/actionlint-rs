use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_github_runner_compatibility::{
    compare_ordinal_ignore_case, equals_ordinal_ignore_case,
};
use actionlint_project_model::ActionContract;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Resolution, Rule, RuleCode, RuleContext, RuleMetadata, StepWith,
    StepWithView,
};
use actionlint_workflow_model::{
    ActionExecution, ActionManifest, Templated, TemplatedMappingEntry,
};

use crate::source_text_edits::{close_spelling_rename, report_with_fix_when_available};

pub struct UnknownInput;

pub const INPUT_NOT_DECLARED_BY_ACTION: RuleCode = RuleCode {
    name: "input-not-declared-by-action",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

/// A container action accepts these inputs without declaring them.
///
/// - [`ActionRunner.cs`, lines 199 to 204][container-inputs]
///
/// [container-inputs]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionRunner.cs#L199-L204
const CONTAINER_ACTION_BUILT_IN_INPUTS: &[&str] = &["entryPoint", "args"];

impl Rule for UnknownInput {
    type Subject = StepWith;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "unknown-input",
        description: "Report step inputs that the called action does not declare",
        codes: &[&INPUT_NOT_DECLARED_BY_ACTION],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &StepWithView<'project>,
        context: &RuleContext<'project, StepWith>,
        report: &mut Reporter,
    ) {
        let Resolution::Resolved(action) = context.callee() else {
            return;
        };
        let ActionContract::Declared { manifest } = context.project().action_contract(action)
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
        for entry in &inputs.value.entries {
            let TemplatedMappingEntry::Named { name, .. } = entry else {
                continue;
            };
            // Input names compare without case in the runner.
            //
            // - the passed names: [`ActionRunner.cs`, line 187][passed-names]
            // - the accepted names: [`ActionRunner.cs`, line 198][accepted-names]
            // - the lookup: [`ActionRunner.cs`, line 227][lookup]
            //
            // [passed-names]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionRunner.cs#L187
            // [accepted-names]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionRunner.cs#L198
            // [lookup]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionRunner.cs#L227
            let declared = accepted
                .iter()
                .any(|accepted| equals_ordinal_ignore_case(accepted, &name.value));
            if declared {
                continue;
            }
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
                name.span,
                DiagnosticWording::stating(format!(
                    "input \"{}\" is not declared by action \"{}\"",
                    name.value, subject.uses.text.value
                ))
                .with_help(declared_list),
                close_spelling_rename(
                    context,
                    name.span,
                    &name.value,
                    accepted_names_not_passed.iter().copied(),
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
