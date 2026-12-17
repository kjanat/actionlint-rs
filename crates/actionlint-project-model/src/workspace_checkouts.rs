use actionlint_workflow_model::{
    StaticCondition, Step, StepExecution, StepSequenceOwner, Templated, static_condition,
};

use crate::step_site_settings::{StepCheckout, step_checkout};
use crate::step_sites::StepPosition;
use crate::steps_in_sequence;

/// What the latest `actions/checkout` before a step whose destination holds a workspace path
/// leaves there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckoutBeforeStep {
    NoCheckoutStep,
    /// This repository at the revision of the run, in `directory` of the workspace. An empty
    /// directory is the workspace root.
    ProjectRepository {
        directory: String,
    },
    Undetermined,
}

/// The latest checkout whose destination holds `workspace_path` decides what lies there. A
/// checkout into another directory leaves `workspace_path` as the checkouts before it left it.
/// When only checkouts into other directories run, what lies at `workspace_path` is undetermined.
///
/// A checkout step under a constant-false `if`, its own or the job's, never runs.
pub fn checkout_before_step(
    owner: StepSequenceOwner<'_>,
    position: StepPosition<'_>,
    workspace_path: &str,
) -> CheckoutBeforeStep {
    if let StepSequenceOwner::Job { job, .. } = owner
        && static_condition(job.condition.as_ref()) == StaticCondition::ConstantFalse
    {
        return CheckoutBeforeStep::NoCheckoutStep;
    }
    let earlier = match position {
        StepPosition::Sequential { earlier } => earlier,
        StepPosition::InsideParallelGroup { earlier_than_group } => earlier_than_group,
    };
    let earlier_steps = steps_in_sequence(earlier);
    let mut a_checkout_step_runs = false;
    for (position, step) in earlier_steps.iter().enumerate().rev() {
        let StepExecution::UsesAction(uses_step) = &step.execution else {
            continue;
        };
        if static_condition(uses_step.condition.as_ref()) == StaticCondition::ConstantFalse {
            continue;
        }
        let (destination, project_repository) = match step_checkout(uses_step) {
            StepCheckout::NoCheckoutAction => continue,
            StepCheckout::ProjectRepository { path } => (Some(path), true),
            StepCheckout::OtherOrUndetermined { path } => (path, false),
        };
        a_checkout_step_runs = true;
        let Some(directory) = destination
            .as_deref()
            .and_then(checkout_directory_in_the_workspace)
        else {
            return CheckoutBeforeStep::Undetermined;
        };
        if !directory_holds(&directory, workspace_path) {
            continue;
        }
        let completes = completes_before_later_steps(step, &earlier_steps[position + 1..]);
        return if project_repository && completes {
            CheckoutBeforeStep::ProjectRepository { directory }
        } else {
            CheckoutBeforeStep::Undetermined
        };
    }
    if a_checkout_step_runs {
        CheckoutBeforeStep::Undetermined
    } else {
        CheckoutBeforeStep::NoCheckoutStep
    }
}

fn directory_holds(directory: &str, workspace_path: &str) -> bool {
    directory.is_empty()
        || workspace_path
            .strip_prefix(directory)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// A step completes before the steps after it when it runs under an absent or constant-true
/// condition, fails the job on an error, and runs in sequence or in the background with a later
/// `wait` for it.
fn completes_before_later_steps(step: &Step, later_steps: &[&Step]) -> bool {
    let (condition, background) = match &step.execution {
        StepExecution::UsesAction(uses) => (uses.condition.as_ref(), uses.background.as_ref()),
        StepExecution::RunScript(run) => (run.condition.as_ref(), run.background.as_ref()),
        StepExecution::WaitForBackgroundSteps(_)
        | StepExecution::WaitForAllBackgroundSteps(_)
        | StepExecution::CancelBackgroundStep(_)
        | StepExecution::Ambiguous(_)
        | StepExecution::Undetermined => (None, None),
    };
    let runs_and_completes = matches!(
        static_condition(condition),
        StaticCondition::Absent | StaticCondition::ConstantTrue
    ) && step
        .continue_on_error
        .as_ref()
        .is_none_or(|continue_on_error| continue_on_error.literal() == Some(&false));
    let waited = match background {
        Some(background) if background.value => waited_for(step, later_steps),
        Some(_) | None => true,
    };
    runs_and_completes && waited
}

/// `wait-all` waits for every earlier background step, and `wait` for the ones it names.
fn waited_for(background_step: &Step, later_steps: &[&Step]) -> bool {
    later_steps.iter().any(|later| match &later.execution {
        StepExecution::WaitForAllBackgroundSteps(_) => true,
        StepExecution::WaitForBackgroundSteps(wait) => {
            let Some(Templated::Literal(step_ids)) = &wait.step_ids else {
                return false;
            };
            background_step
                .id
                .as_ref()
                .is_some_and(|id| step_ids.value.iter().any(|waited| waited.value == id.value))
        }
        StepExecution::RunScript(_)
        | StepExecution::UsesAction(_)
        | StepExecution::CancelBackgroundStep(_)
        | StepExecution::Ambiguous(_)
        | StepExecution::Undetermined => false,
    })
}

/// The directory below the workspace root that a constant checkout `path` names.
fn checkout_directory_in_the_workspace(path: &str) -> Option<String> {
    if path.starts_with('/') || path.contains(['\\', '$', '~', ':']) {
        return None;
    }
    let segments: Vec<&str> = path
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .collect();
    if segments.contains(&"..") {
        return None;
    }
    Some(segments.join("/"))
}
