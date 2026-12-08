use actionlint_diagnostic::Severity;
use actionlint_github_runner_compatibility::{
    compare_ordinal_ignore_case, equals_ordinal_ignore_case,
};
use actionlint_rule_api::{
    Reporter, Resolution, ReusableWorkflowCall, ReusableWorkflowCallView, Rule, RuleCode,
    RuleContext, RuleMetadata, ScopeOwner,
};
use actionlint_workflow_model::{
    CalledWorkflowSecrets, Permissions, Spanned, TemplatedMapping, TemplatedMappingEntry,
    TriggerConfiguration, TriggerEvent, TriggerEventName, Workflow, WorkflowCallConfiguration,
};

use crate::permission_levels::{access_of, all_permission_scopes};

pub struct WorkflowCall;

pub const REQUIRED_WORKFLOW_INPUT_NOT_SUPPLIED: RuleCode = RuleCode {
    name: "required-input-not-supplied",
    default_severity: Severity::Error,
};

pub const INPUT_NOT_DECLARED_BY_WORKFLOW: RuleCode = RuleCode {
    name: "input-not-declared-by-workflow",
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
        description: "Check the inputs and secrets a job passes to the reusable workflow it calls",
        codes: &[
            &REQUIRED_WORKFLOW_INPUT_NOT_SUPPLIED,
            &INPUT_NOT_DECLARED_BY_WORKFLOW,
            &REQUIRED_SECRET_NOT_SUPPLIED,
            &SECRET_NOT_DECLARED_BY_WORKFLOW,
            &CALLED_WORKFLOW_REQUESTS_MORE_PERMISSIONS,
        ],
    };

    fn check<'project>(
        &self,
        subject: &ReusableWorkflowCallView<'project>,
        context: &RuleContext<'project, ReusableWorkflowCall>,
        report: &mut Reporter,
    ) {
        let Resolution::Resolved(document) = context.callee() else {
            return;
        };
        let Some(called) = document.workflow() else {
            return;
        };
        if let ScopeOwner::Job { workflow, job } = context.scope().owner
            && let Some(allowed) = job.permissions.as_ref().or(workflow.permissions.as_ref())
        {
            check_permissions(report, &subject.uses.text, allowed, called);
        }
        let Some(interface) = workflow_call_interface(called) else {
            return;
        };
        let configuration = interface.configuration;
        let inputs: Vec<DeclaredParameter<'_>> = configuration
            .and_then(|configuration| configuration.inputs.as_ref())
            .map(|inputs| {
                inputs
                    .declarations
                    .iter()
                    .map(|input| DeclaredParameter {
                        name: &input.name.value,
                        // actions/languageservices workflow-parser/src/model/converter/job/inputs.ts:27 requires a value for an input marked required, whatever its default, and skips an input without a type.
                        required: input.input_type.is_some()
                            && input
                                .required
                                .as_ref()
                                .is_some_and(|required| required.value),
                    })
                    .collect()
            })
            .unwrap_or_default();
        check_parameters(
            report,
            &subject.uses.text,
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
        let secrets: Vec<DeclaredParameter<'_>> = configuration
            .and_then(|configuration| configuration.secrets.as_ref())
            .map(|secrets| {
                secrets
                    .declarations
                    .iter()
                    .map(|secret| DeclaredParameter {
                        name: &secret.name.value,
                        required: secret
                            .required
                            .as_ref()
                            .is_some_and(|required| required.value),
                    })
                    .collect()
            })
            .unwrap_or_default();
        check_parameters(
            report,
            &subject.uses.text,
            ParameterKind::Secret,
            &secrets,
            &passed,
        );
    }
}

struct WorkflowCallInterface<'project> {
    configuration: Option<&'project WorkflowCallConfiguration>,
}

fn workflow_call_interface(workflow: &Workflow) -> Option<WorkflowCallInterface<'_>> {
    let trigger = workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
        .find(|trigger| {
            trigger.event.value == TriggerEventName::Known(TriggerEvent::WorkflowCall)
        })?;
    Some(WorkflowCallInterface {
        configuration: match &trigger.configuration {
            TriggerConfiguration::WorkflowCall(configuration) => Some(configuration),
            TriggerConfiguration::Unconfigured
            | TriggerConfiguration::Webhook(_)
            | TriggerConfiguration::Schedule(_)
            | TriggerConfiguration::WorkflowDispatch(_)
            | TriggerConfiguration::RepositoryDispatch(_) => None,
        },
    })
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

// ValidateEmbeddedPermissions rejects a called workflow whose root or job permissions exceed the caller's at upstream/actions-runner src/Sdk/WorkflowParser/Conversion/PermissionsHelper.cs:21.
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
