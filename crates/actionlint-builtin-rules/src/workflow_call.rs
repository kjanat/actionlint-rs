use actionlint_diagnostic::Severity;
use actionlint_github_runner_compatibility::{
    compare_ordinal_ignore_case, equals_ordinal_ignore_case,
};
use actionlint_rule_api::{
    Reporter, ReusableWorkflowCall, ReusableWorkflowCallView, ReusableWorkflowCallee, Rule,
    RuleCode, RuleContext, RuleMetadata,
};
use actionlint_semantic_facts::{CallableContract, PermissionGrant};
use actionlint_workflow_model::{
    CalledWorkflowSecrets, Permissions, ScalarValue, Spanned, Templated, TemplatedMapping,
    TemplatedMappingEntry, Workflow,
};

use crate::permission_levels::{access_of, all_permission_scopes};
use crate::workflow_call_interface::{expected_value_of_input_type, literal_matches_input_type};

pub struct WorkflowCall;

pub const REQUIRED_WORKFLOW_INPUT_NOT_SUPPLIED: RuleCode = RuleCode {
    name: "required-input-not-supplied",
    default_severity: Severity::Error,
};

pub const INPUT_NOT_DECLARED_BY_WORKFLOW: RuleCode = RuleCode {
    name: "input-not-declared-by-workflow",
    default_severity: Severity::Error,
};

pub const INPUT_VALUE_DOES_NOT_MATCH_INPUT_TYPE: RuleCode = RuleCode {
    name: "input-value-does-not-match-input-type",
    default_severity: Severity::Error,
};

pub const REQUIRED_SECRET_NOT_SUPPLIED: RuleCode = RuleCode {
    name: "required-secret-not-supplied",
    default_severity: Severity::Error,
};

pub const SECRET_NOT_DECLARED_BY_WORKFLOW: RuleCode = RuleCode {
    name: "secret-not-declared-by-workflow",
    default_severity: Severity::Error,
};

pub const CALLED_WORKFLOW_REQUESTS_MORE_PERMISSIONS: RuleCode = RuleCode {
    name: "called-workflow-requests-more-permissions",
    default_severity: Severity::Error,
};

pub const REUSABLE_WORKFLOW_FILE_NOT_FOUND: RuleCode = RuleCode {
    name: "reusable-workflow-file-not-found",
    default_severity: Severity::Error,
};

pub const CALLED_WORKFLOW_LACKS_WORKFLOW_CALL_TRIGGER: RuleCode = RuleCode {
    name: "called-workflow-lacks-workflow-call-trigger",
    default_severity: Severity::Error,
};

pub const REUSABLE_WORKFLOW_CALL_CYCLE: RuleCode = RuleCode {
    name: "reusable-workflow-call-cycle",
    default_severity: Severity::Error,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParameterKind {
    Input,
    Secret,
}

impl ParameterKind {
    fn noun(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Secret => "secret",
        }
    }

    fn missing_code(self) -> &'static RuleCode {
        match self {
            Self::Input => &REQUIRED_WORKFLOW_INPUT_NOT_SUPPLIED,
            Self::Secret => &REQUIRED_SECRET_NOT_SUPPLIED,
        }
    }

    fn undeclared_code(self) -> &'static RuleCode {
        match self {
            Self::Input => &INPUT_NOT_DECLARED_BY_WORKFLOW,
            Self::Secret => &SECRET_NOT_DECLARED_BY_WORKFLOW,
        }
    }

    fn how_to_supply(self) -> &'static str {
        match self {
            Self::Input => "supply it under \"with\"",
            Self::Secret => "pass it under \"secrets\" or pass \"secrets: inherit\"",
        }
    }
}

struct DeclaredParameter<'project> {
    name: &'project str,
    required: bool,
}

struct SuppliedParameters<'project> {
    names: Vec<&'project Spanned<String>>,
    every_name_is_literal: bool,
}

impl Rule for WorkflowCall {
    type Subject = ReusableWorkflowCall;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "workflow-call",
        description: "Check the reusable workflow a job calls and the inputs, secrets and permissions the job passes to it",
        codes: &[
            &REQUIRED_WORKFLOW_INPUT_NOT_SUPPLIED,
            &INPUT_NOT_DECLARED_BY_WORKFLOW,
            &INPUT_VALUE_DOES_NOT_MATCH_INPUT_TYPE,
            &REQUIRED_SECRET_NOT_SUPPLIED,
            &SECRET_NOT_DECLARED_BY_WORKFLOW,
            &CALLED_WORKFLOW_REQUESTS_MORE_PERMISSIONS,
            &REUSABLE_WORKFLOW_FILE_NOT_FOUND,
            &CALLED_WORKFLOW_LACKS_WORKFLOW_CALL_TRIGGER,
            &REUSABLE_WORKFLOW_CALL_CYCLE,
        ],
    };

    fn check<'project>(
        &self,
        subject: &ReusableWorkflowCallView<'project>,
        context: &RuleContext<'project, ReusableWorkflowCall>,
        report: &mut Reporter,
    ) {
        let uses = &subject.uses.text;
        let (called, trigger, calls_back_into_caller) = match context.callee() {
            ReusableWorkflowCallee::Callable {
                document,
                trigger,
                calls_back_into_caller,
            } => match document.workflow() {
                Some(called) => (called, trigger, calls_back_into_caller),
                None => return,
            },
            ReusableWorkflowCallee::LocalWorkflowFileMissing => {
                report.report(
                    &REUSABLE_WORKFLOW_FILE_NOT_FOUND,
                    uses.span,
                    format!(
                        "reusable workflow \"{}\" names a file absent from this repository, and GitHub fails the run that calls it",
                        uses.value
                    ),
                );
                return;
            }
            ReusableWorkflowCallee::LacksWorkflowCallTrigger { .. } => {
                // GitHub calls a workflow only through its workflow_call trigger: https://docs.github.com/en/actions/how-tos/reuse-automations/reuse-workflows#creating-a-reusable-workflow
                report.report(
                    &CALLED_WORKFLOW_LACKS_WORKFLOW_CALL_TRIGGER,
                    uses.span,
                    format!(
                        "workflow \"{}\" lacks the workflow_call trigger, and GitHub calls only a workflow that declares it",
                        uses.value
                    ),
                );
                return;
            }
            ReusableWorkflowCallee::Unavailable(_) | ReusableWorkflowCallee::Unresolved => return,
        };
        if calls_back_into_caller {
            // GitHub rejected a push-triggered workflow that calls a workflow calling it back in run 48126720990.
            report.report(
                &REUSABLE_WORKFLOW_CALL_CYCLE,
                uses.span,
                format!(
                    "reusable workflow \"{}\" leads back to this workflow, and GitHub rejects a loop of workflow calls",
                    uses.value
                ),
            );
        }
        if let PermissionGrant::Declared(allowed) = context.inherited() {
            check_permissions(report, uses, allowed, called);
        }
        let contract = trigger.contract();
        check_input_types(report, uses, &contract, subject.call.inputs.as_ref());
        let inputs: Vec<DeclaredParameter<'_>> = contract
            .inputs
            .iter()
            .map(|input| DeclaredParameter {
                name: &input.name.value,
                required: input.required,
            })
            .collect();
        check_parameters(
            report,
            uses,
            ParameterKind::Input,
            &inputs,
            &supplied_parameters(subject.call.inputs.as_ref()),
        );
        let passed = match &subject.call.secrets {
            Some(CalledWorkflowSecrets::Inherit { .. }) => return,
            Some(CalledWorkflowSecrets::Passed(secrets)) => supplied_parameters(Some(secrets)),
            None => SuppliedParameters {
                names: Vec::new(),
                every_name_is_literal: true,
            },
        };
        let secrets: Vec<DeclaredParameter<'_>> = contract
            .secrets
            .iter()
            .map(|secret| DeclaredParameter {
                name: &secret.name.value,
                required: secret.required,
            })
            .collect();
        check_parameters(report, uses, ParameterKind::Secret, &secrets, &passed);
    }
}

// GitHub failed to start calls that passed bananas or null to a number input and yes, 'foo!' or null to a boolean input in runs 48126721576, 48126721104, 48126721185, 48126721506 and 48126721605, and ran calls that passed null, ~ or nothing to a string input as an empty string in runs 48126721239, 48126721445 and 48126721106.
fn check_input_types(
    report: &mut Reporter,
    uses: &Spanned<String>,
    contract: &CallableContract<'_>,
    supplied: Option<&TemplatedMapping<Templated<ScalarValue>>>,
) {
    for entry in supplied.iter().flat_map(|mapping| &mapping.entries) {
        let TemplatedMappingEntry::Named {
            name,
            value: Templated::Literal(value),
        } = entry
        else {
            continue;
        };
        let Some(input_type) = contract
            .inputs
            .iter()
            .find(|input| equals_ordinal_ignore_case(&input.name.value, &name.value))
            .and_then(|input| input.input_type)
        else {
            continue;
        };
        if !literal_matches_input_type(input_type, &value.value) {
            report.report(
                &INPUT_VALUE_DOES_NOT_MATCH_INPUT_TYPE,
                value.span,
                format!(
                    "value of input \"{}\" must be {}, the type reusable workflow \"{}\" declares for it",
                    name.value,
                    expected_value_of_input_type(input_type),
                    uses.value
                ),
            );
        }
    }
}

fn supplied_parameters<Value>(mapping: Option<&TemplatedMapping<Value>>) -> SuppliedParameters<'_> {
    let mut supplied = SuppliedParameters {
        names: Vec::new(),
        every_name_is_literal: true,
    };
    for entry in mapping.iter().flat_map(|mapping| &mapping.entries) {
        match entry {
            TemplatedMappingEntry::Named { name, .. } => supplied.names.push(name),
            TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
                supplied.every_name_is_literal = false;
            }
        }
    }
    supplied
}

fn check_parameters(
    report: &mut Reporter,
    uses: &Spanned<String>,
    kind: ParameterKind,
    declared: &[DeclaredParameter<'_>],
    supplied: &SuppliedParameters<'_>,
) {
    let noun = kind.noun();
    let workflow = &uses.value;
    if supplied.every_name_is_literal {
        for parameter in declared.iter().filter(|parameter| parameter.required) {
            let is_supplied = supplied
                .names
                .iter()
                .any(|name| equals_ordinal_ignore_case(&name.value, parameter.name));
            if !is_supplied {
                report.report(
                    kind.missing_code(),
                    uses.span,
                    format!(
                        "{noun} \"{}\" is required by reusable workflow \"{workflow}\"; {}",
                        parameter.name,
                        kind.how_to_supply()
                    ),
                );
            }
        }
    }
    let mut declared_names: Vec<&str> = declared.iter().map(|parameter| parameter.name).collect();
    declared_names.sort_by(|left, right| compare_ordinal_ignore_case(left, right));
    let declared_list = match declared_names.as_slice() {
        [] => format!("it declares no {noun}s"),
        names => format!(
            "it declares {}",
            names
                .iter()
                .map(|name| format!("\"{name}\""))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    for name in &supplied.names {
        let is_declared = declared_names
            .iter()
            .any(|declared| equals_ordinal_ignore_case(declared, &name.value));
        if !is_declared {
            report.report(
                kind.undeclared_code(),
                name.span,
                format!(
                    "{noun} \"{}\" is not declared by reusable workflow \"{workflow}\"; {declared_list}",
                    name.value
                ),
            );
        }
    }
}

// GitHub failed to start a call whose callee job asked for more than the permissions granted through an intermediate workflow in run 48126721520.
fn check_permissions(
    report: &mut Reporter,
    uses: &Spanned<String>,
    allowed: &Permissions,
    called: &Workflow,
) {
    let root = called
        .permissions
        .iter()
        .map(|requested| ("the workflow".to_owned(), requested));
    let jobs = called
        .jobs
        .iter()
        .flat_map(|jobs| &jobs.jobs)
        .filter_map(|job| {
            job.permissions
                .as_ref()
                .map(|requested| (format!("its job \"{}\"", job.id.value), requested))
        });
    for (requester, requested) in root.chain(jobs) {
        let violations: Vec<String> = all_permission_scopes()
            .filter_map(|(scope, name)| {
                let wanted = access_of(requested, scope);
                let granted = access_of(allowed, scope);
                (wanted > granted)
                    .then(|| format!("{name}: {} (allowed {})", wanted.name(), granted.name()))
            })
            .collect();
        if violations.is_empty() {
            continue;
        }
        report.report(
            &CALLED_WORKFLOW_REQUESTS_MORE_PERMISSIONS,
            uses.span,
            format!(
                "reusable workflow \"{}\" fails to start: {requester} requests {}, more than this job grants",
                uses.value,
                violations.join(", ")
            ),
        );
    }
}
