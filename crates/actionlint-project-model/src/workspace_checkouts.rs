use actionlint_source_text::Span;
use actionlint_workflow_documents::model::{
    Step, StepExecution, StepSequenceItem, StepSequenceItems, StepSequenceOwner, Templated,
    steps_in_sequence,
};
use actionlint_workflow_documents::model_queries::{StaticCondition, static_condition};

use crate::step_site_settings::{StepCheckout, step_checkout};
use crate::step_sites::StepPosition;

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
/// The children of a `parallel` group run at the same time, so two checkouts of one group that
/// hold `workspace_path` leave it undetermined. A background checkout that holds `workspace_path`
/// and that no `wait` ends before the latest checkout can finish after it.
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
    let parallel_groups = parallel_group_of_each_step(earlier);
    let checkouts: Vec<Option<RunningCheckout>> = earlier_steps
        .iter()
        .map(|step| running_checkout(step))
        .collect();
    let holds_the_path = |checkout: &RunningCheckout| {
        checkout
            .directory
            .as_deref()
            .is_none_or(|directory| directory_holds(directory, workspace_path))
    };
    let latest_holding = checkouts
        .iter()
        .enumerate()
        .rev()
        .find_map(|(position, checkout)| {
            checkout
                .as_ref()
                .filter(|checkout| holds_the_path(checkout))
                .map(|checkout| (position, checkout))
        });
    let Some((position, checkout)) = latest_holding else {
        return if checkouts.iter().any(Option::is_some) {
            CheckoutBeforeStep::Undetermined
        } else {
            CheckoutBeforeStep::NoCheckoutStep
        };
    };
    let races_another_checkout_of_its_group = parallel_groups[position].is_some_and(|group| {
        checkouts.iter().enumerate().any(|(other, checkout)| {
            other != position
                && parallel_groups[other] == Some(group)
                && checkout.as_ref().is_some_and(holds_the_path)
        })
    });
    let races_an_earlier_background_checkout =
        checkouts[..position]
            .iter()
            .enumerate()
            .any(|(earlier, other)| {
                other.as_ref().is_some_and(|other| {
                    other.in_background
                        && holds_the_path(other)
                        && !waited_for(
                            earlier_steps[earlier],
                            &earlier_steps[earlier + 1..position],
                        )
                })
            });
    let completes =
        completes_before_later_steps(earlier_steps[position], &earlier_steps[position + 1..]);
    match &checkout.directory {
        Some(directory)
            if checkout.project_repository
                && completes
                && !races_another_checkout_of_its_group
                && !races_an_earlier_background_checkout =>
        {
            CheckoutBeforeStep::ProjectRepository {
                directory: directory.clone(),
            }
        }
        Some(_) | None => CheckoutBeforeStep::Undetermined,
    }
}

/// A checkout step that runs, with its directory in the workspace when its `path` is constant.
struct RunningCheckout {
    directory: Option<String>,
    project_repository: bool,
    in_background: bool,
}

fn running_checkout(step: &Step) -> Option<RunningCheckout> {
    let StepExecution::UsesAction(uses_step) = &step.execution else {
        return None;
    };
    if static_condition(uses_step.condition.as_ref()) == StaticCondition::ConstantFalse {
        return None;
    }
    let (destination, project_repository) = match step_checkout(uses_step) {
        StepCheckout::NoCheckoutAction => return None,
        StepCheckout::ProjectRepository { path } => (Some(path), true),
        StepCheckout::OtherOrUndetermined { path } => (path, false),
    };
    Some(RunningCheckout {
        directory: destination
            .as_deref()
            .and_then(checkout_directory_in_the_workspace),
        project_repository,
        in_background: uses_step
            .background
            .as_ref()
            .is_some_and(|background| background.value),
    })
}

/// The span of the outermost `parallel` group of each step, in the order of `steps_in_sequence`.
fn parallel_group_of_each_step(items: StepSequenceItems<'_>) -> Vec<Option<Span>> {
    fn collect(items: &[StepSequenceItem], group: Option<Span>, groups: &mut Vec<Option<Span>>) {
        for item in items {
            match item {
                StepSequenceItem::Step(_) => groups.push(group),
                StepSequenceItem::Parallel(parallel) => {
                    collect(&parallel.steps, group.or(Some(parallel.span)), groups);
                }
            }
        }
    }
    match items {
        StepSequenceItems::StepsOnly(steps) => vec![None; steps.len()],
        StepSequenceItems::WithParallelGroups(items) => {
            let mut groups = Vec::new();
            collect(items, None, &mut groups);
            groups
        }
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
