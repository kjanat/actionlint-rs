use crate::interface::Reporter;
use crate::rules::context_availability::PROPERTY_NOT_AVAILABLE;
use crate::rules::context_availability::site_description;
use crate::rules::expressions::EventNamesAndSubexpressionTypes;
use crate::rules::expressions::PossibleEventNames;
use crate::rules::expressions::owning_job;
use crate::rules::expressions::owning_workflow;
use crate::rules::expressions::possible_workflow_run_event_names;
use crate::rules::expressions::source_span;
use crate::rules::expressions::subexpressions;
use crate::rules::expressions::unevaluated_operand_spans;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_expressions::builtin_functions::BuiltinFunction;
use actionlint_expressions::builtin_functions::FunctionPlacement;
use actionlint_expressions::context_names::ContextName;
use actionlint_expressions::expression_sites::ExpressionSite;
use actionlint_expressions::syntax::Expression;
use actionlint_expressions::syntax::ExpressionKind;
use actionlint_expressions::type_inference::ExpressionAnalysis;
use actionlint_expressions::value_types::ValueType;
use actionlint_semantic::expressions::ExpressionMeaning;
use actionlint_semantic::expressions::ExpressionOccurrence;
use actionlint_semantic::expressions::ExpressionOwner;
use actionlint_semantic::expressions::selected_property;
use actionlint_workflow::model::InterpolatedSegment;
use actionlint_workflow::model::JobKind;
use actionlint_workflow::model::StepExecution;
use actionlint_workflow::model::StepSequenceOwner;
use actionlint_workflow::model::TemplatedMappingEntry;
use actionlint_workflow::model::UsesReference;

pub(super) fn check(subject: &ExpressionOccurrence<'_>, report: &mut Reporter) {
    let ExpressionMeaning::Analyzed(analysis) = &subject.meaning else {
        return;
    };
    let expression = &subject.expression.expression;
    let skipped = std::cell::LazyCell::new(|| {
        let events = possible_workflow_run_event_names(owning_workflow(subject.owner));
        unevaluated_operand_spans(
            expression,
            EventNamesAndSubexpressionTypes {
                possible_event_names: events
                    .as_deref()
                    .map_or(PossibleEventNames::Any, PossibleEventNames::OneOf),
                analysis: Some(analysis),
            },
        )
    });
    let phase = phase(subject);
    for node in subexpressions(expression) {
        if matches!(node.kind, ExpressionKind::Grouping { .. }) {
            continue;
        }
        if let Some(message) = unavailable_property(subject, node, analysis, phase)
            && !skipped.iter().any(|span| span.contains_span(node.span))
        {
            report.report(
                &PROPERTY_NOT_AVAILABLE,
                source_span(subject.expression, node.span),
                message,
            );
        }
    }
}

fn root(expression: &Expression) -> Option<ContextName> {
    let ExpressionKind::ContextAccess(name) = &expression.without_enclosing_parentheses().kind
    else {
        return None;
    };
    ContextName::from_spelling(&name.spelling)
}

fn unavailable_property(
    subject: &ExpressionOccurrence<'_>,
    node: &Expression,
    analysis: &ExpressionAnalysis,
    phase: Phase,
) -> Option<DiagnosticWording> {
    let (receiver, property) = selected_property(node)?;
    let (context, parent) = if let Some(context) = root(receiver) {
        (context, None)
    } else {
        let (receiver, parent) = selected_property(receiver)?;
        (root(receiver)?, Some(parent))
    };
    if !subject.site.availability().allows_context(context) {
        return None;
    }
    let place = site_description(subject.site);
    // Let expression-reference diagnose undeclared names.
    let declared = || {
        parent.is_none()
            && matches!(analysis.type_of_subexpression(receiver), Some(ValueType::Object(object)) if object.property(property).is_some())
    };
    match context {
        ContextName::Github if parent.is_none() => {
            github_property(subject, &property.to_ascii_lowercase(), place, phase)
        }
        ContextName::Job => job_property(subject, parent, property, place, phase),
        ContextName::Steps if phase == Phase::JobSetup && declared() => Some(
            DiagnosticWording::stating(format!(
                "{place} cannot read step results before the job starts running steps"
            ))
            .with_help("read the step result in a later step or a job output"),
        ),
        // StepsRunner.cs:221 evaluates pre-if and post-if before ActionRunner.cs:179
        // evaluates the action inputs. The caller can have inputs with the same names.
        ContextName::Inputs
            if subject.site == ExpressionSite::ActionLifecycleCondition && declared() =>
        {
            Some(
                DiagnosticWording::stating(format!(
                    "{place} cannot read this action's inputs before the runner evaluates them"
                ))
                .with_help("check the input inside the pre or post script"),
            )
        }
        // The workflow and manifest types describe declarations and earlier steps. Caller
        // variables, runner settings and event data can legitimately be empty.
        ContextName::Github
        | ContextName::Inputs
        | ContextName::Steps
        | ContextName::Needs
        | ContextName::Jobs
        | ContextName::Matrix
        | ContextName::Strategy
        | ContextName::Runner
        | ContextName::Env
        | ContextName::Secrets
        | ContextName::Vars => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Server,
    JobSetup,
    InitialStepName,
    StepPreparation,
    ActionExecution,
    JobCompletion,
}

// actions/runner v2.338.2: ExecutionContext.cs:1024-1040 and JobExtension.cs:215-286
// set token, job and workspace before evaluating env, containers and defaults.
// StepsRunner.cs:118-124 sets action before env, condition and timeout. ActionRunner.cs:141-216
// installs the payload, repository details and command files before inputs and defaults.
fn phase(subject: &ExpressionOccurrence<'_>) -> Phase {
    match subject.site {
        ExpressionSite::WorkflowRunName
        | ExpressionSite::WorkflowConcurrency
        | ExpressionSite::WorkflowCallInputDefault
        | ExpressionSite::WorkflowCallOutputValue
        | ExpressionSite::JobName
        | ExpressionSite::JobCondition
        | ExpressionSite::JobStrategy
        | ExpressionSite::JobRunsOn
        | ExpressionSite::JobTimeoutMinutes
        | ExpressionSite::JobCancelTimeoutMinutes
        | ExpressionSite::JobContinueOnError
        | ExpressionSite::JobDeploymentEnvironment
        | ExpressionSite::JobDeploymentEnvironmentName
        | ExpressionSite::JobConcurrency
        | ExpressionSite::ReusableWorkflowCallInput
        | ExpressionSite::ReusableWorkflowCallSecret => Phase::Server,
        ExpressionSite::WorkflowEnvironmentVariables
        | ExpressionSite::JobEnvironmentVariables
        | ExpressionSite::JobContainer
        | ExpressionSite::JobServices
        | ExpressionSite::JobContainerEnvironmentVariables
        | ExpressionSite::JobContainerCredentials
        | ExpressionSite::JobServiceEnvironmentVariables
        | ExpressionSite::JobServiceCredentials
        | ExpressionSite::JobDefaultsRun
        | ExpressionSite::JobSnapshotImageName => Phase::JobSetup,
        ExpressionSite::JobStepName if early_step_name(subject) => Phase::InitialStepName,
        ExpressionSite::JobStepName
        | ExpressionSite::JobStepCondition
        | ExpressionSite::JobStepTimeoutMinutes
        | ExpressionSite::JobStepEnvironmentVariables
        | ExpressionSite::JobStepWaitTargets
        | ExpressionSite::JobStepCancelTarget
        | ExpressionSite::CompositeStepName
        | ExpressionSite::CompositeStepCondition
        | ExpressionSite::CompositeStepEnvironmentVariables
        | ExpressionSite::ActionLifecycleCondition => Phase::StepPreparation,
        ExpressionSite::JobStepRunScript
        | ExpressionSite::JobStepWorkingDirectory
        | ExpressionSite::JobStepInputs
        | ExpressionSite::JobStepContinueOnError
        | ExpressionSite::ActionInputDefault
        | ExpressionSite::ActionOutputValue
        | ExpressionSite::ContainerActionArgument
        | ExpressionSite::ContainerActionEnvironmentVariables
        | ExpressionSite::CompositeStepRunScript
        | ExpressionSite::CompositeStepWorkingDirectory
        | ExpressionSite::CompositeStepShell
        | ExpressionSite::CompositeStepInputs
        | ExpressionSite::CompositeStepContinueOnError => Phase::ActionExecution,
        ExpressionSite::JobOutputValue
        | ExpressionSite::JobDeploymentEnvironmentUrl
        | ExpressionSite::JobSnapshotCondition => Phase::JobCompletion,
    }
}

// JobExtension.cs:343-354 tries to expand the entire name from message.ContextData.
// If a required context is missing, StepsRunner.cs:215 retries with the step context.
fn early_step_name(subject: &ExpressionOccurrence<'_>) -> bool {
    // ExecutionContext.cs:1001-1047 copies the server's job data (including
    // job.check_run_id), then creates secrets, runner and env. StepsRunner adds steps.
    let available = |expression: &Expression| {
        subexpressions(expression).into_iter().all(|node| {
            if let ExpressionKind::ContextAccess(name) = &node.kind {
                return matches!(
                    ContextName::from_spelling(&name.spelling),
                    Some(
                        ContextName::Github
                            | ContextName::Job
                            | ContextName::Inputs
                            | ContextName::Vars
                            | ContextName::Matrix
                            | ContextName::Strategy
                            | ContextName::Needs
                    )
                );
            }
            if let ExpressionKind::FunctionCall { function, .. } = &node.kind {
                return BuiltinFunction::from_spelling(&function.spelling)
                    .is_some_and(|function| function.placement() == FunctionPlacement::Everywhere);
            }
            true
        })
    };
    if let Some(text) = subject.enclosing_text {
        text.segments.iter().all(|segment| match segment {
            InterpolatedSegment::Expression(expression) => available(&expression.expression),
            InterpolatedSegment::Text(_) => true,
        })
    } else {
        available(&subject.expression.expression)
    }
}

fn github_property(
    subject: &ExpressionOccurrence<'_>,
    property: &str,
    place: &str,
    phase: Phase,
) -> Option<DiagnosticWording> {
    let composite_step = matches!(subject.owner, ExpressionOwner::Step(step) if matches!(step.owner, StepSequenceOwner::CompositeAction { .. }));
    if matches!(property, "workspace" | "job" | "token" | "action")
        && phase == Phase::InitialStepName
    {
        return Some(
            DiagnosticWording::stating(format!(
                "{place} can expand before the runner sets github.{property}"
            ))
            .with_help("read this value in the step's env or run script"),
        );
    }
    let help = match property {
        // CompositeActionHandler.cs:144-172,246-248 copies github for each child and
        // returns only inputs and steps to the context used by ProcessOutputs.
        "action_path" | "action_status" => {
            if composite_step {
                return None;
            }
            let help = if subject.site == ExpressionSite::ActionOutputValue {
                "write the value to GITHUB_OUTPUT in a composite step with an id and use steps.<id>.outputs.<name> here"
            } else if subject.site == ExpressionSite::ActionInputDefault {
                "apply the default inside a composite step where the runner supplies this action's value"
            } else {
                "read this value inside a composite action step"
            };
            return Some(
                DiagnosticWording::stating(format!(
                    "{place} cannot read this action's github.{property}"
                ))
                .with_help(help),
            );
        }
        "workspace" | "job" | "token" if phase == Phase::Server => {
            "read this value in a step after the runner starts the job"
        }
        "action"
            if !matches!(phase, Phase::StepPreparation | Phase::ActionExecution)
                || matches!(
                    subject.site,
                    ExpressionSite::JobStepWaitTargets | ExpressionSite::JobStepCancelTarget
                ) =>
        {
            "read the action name in a run or uses step"
        }
        "action_ref" | "action_repository" if phase == Phase::StepPreparation && composite_step => {
            return None;
        }
        "action_ref" | "action_repository"
            if phase != Phase::ActionExecution || clears_repository(subject.owner) =>
        {
            "read this value in the with field of a repository action, or use github.ref or github.repository for the workflow"
        }
        // A pre-action or job hook can write the shared event file before the first
        // main step (JobExtension.cs:585-586, ActionRunner.cs:141, JobHookProvider.cs:54).
        "event_path"
            if matches!(
                phase,
                Phase::JobSetup | Phase::Server | Phase::InitialStepName
            ) =>
        {
            "read the event file in a run script or a step input"
        }
        "env" | "output" | "path" | "state" | "step_summary" | "artifacts" | "artifacts_list" => {
            let reason = match phase {
                Phase::StepPreparation if composite_step => {
                    "the path belongs to the enclosing action"
                }
                Phase::StepPreparation => "the path can still belong to an earlier step",
                Phase::JobCompletion => "the path can still belong to a finished step",
                Phase::JobSetup | Phase::Server | Phase::InitialStepName => {
                    "the runner has yet to create the step files"
                }
                Phase::ActionExecution => return None,
            };
            return Some(
                DiagnosticWording::stating(format!(
                    "{place} has no current github.{property} file because {reason}"
                ))
                .with_help("read the file path in a run script or a step input"),
            );
        }
        _ => return None,
    };
    Some(
        DiagnosticWording::stating(format!("{place} has no current github.{property} value"))
            .with_help(help),
    )
}

fn clears_repository(owner: ExpressionOwner<'_>) -> bool {
    let ExpressionOwner::Step(step) = owner else {
        return false;
    };
    match &step.step.execution {
        StepExecution::RunScript(_) => true,
        StepExecution::UsesAction(action) => action.uses.as_ref().is_some_and(|uses| {
            matches!(
                uses.reference,
                UsesReference::Workspace { .. }
                    | UsesReference::SelfRepository { .. }
                    | UsesReference::ContainerImage { .. }
            )
        }),
        StepExecution::WaitForBackgroundSteps(_)
        | StepExecution::WaitForAllBackgroundSteps(_)
        | StepExecution::CancelBackgroundStep(_)
        | StepExecution::Ambiguous(_)
        | StepExecution::Undetermined => false,
    }
}

// StepsRunner.cs:53 initializes status. ContainerOperationProvider.cs:93-101,281-288
// creates a network even when only service containers run.
fn job_property(
    subject: &ExpressionOccurrence<'_>,
    parent: Option<&str>,
    property: &str,
    place: &str,
    phase: Phase,
) -> Option<DiagnosticWording> {
    let JobKind::StepRunning(job) = &owning_job(subject.owner)?.kind else {
        return None;
    };
    let setup = matches!(phase, Phase::JobSetup | Phase::InitialStepName);
    let reason = match (
        parent.map(str::to_ascii_lowercase).as_deref(),
        property.to_ascii_lowercase().as_str(),
    ) {
        (None, "status") if setup => "the runner sets job.status when it starts running steps",
        (Some("container"), "id" | "network") | (Some("services"), _) if setup => {
            "the runner has yet to start the containers"
        }
        (Some("container"), "id") if job.container.is_none() => "this job has no job container",
        (Some("container"), "network")
            if job.container.is_none()
                && job.services.as_ref().is_none_or(|services| {
                    services
                        .literal()
                        .is_some_and(|mapping| mapping.entries.is_empty())
                }) =>
        {
            "this job has no job or service containers"
        }
        (Some("services"), _)
            if !job.services.as_ref().is_some_and(|services| {
                services.literal().is_none_or(|mapping| {
                    mapping.entries.iter().any(|entry| match entry {
                        TemplatedMappingEntry::Named { name, .. } => {
                            name.value.eq_ignore_ascii_case(property)
                        }
                        TemplatedMappingEntry::ComputedName { .. }
                        | TemplatedMappingEntry::Inserted { .. } => true,
                    })
                })
            }) =>
        {
            "this job has no service with that name"
        }
        _ => return None,
    };
    let help = if setup {
        "read the runtime value in a job step"
    } else {
        "check the job's container and services declarations"
    };
    Some(
        DiagnosticWording::stating(format!("{place} cannot read this value because {reason}"))
            .with_help(help),
    )
}
