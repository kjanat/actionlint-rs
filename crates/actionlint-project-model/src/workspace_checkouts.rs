use std::collections::HashMap;
use std::ops::Range;

use actionlint_diagnostics::source_text::Span;
use actionlint_diagnostics::source_text::positions_between;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepSequence;
use actionlint_workflow_documents::model::StepSequenceItem;
use actionlint_workflow_documents::model::StepSequenceItems;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::step_sequences_of;
use actionlint_workflow_documents::model::steps_in_sequence;
use actionlint_workflow_documents::model_queries::StaticCondition;
use actionlint_workflow_documents::model_queries::static_condition;

use crate::documents::ProjectDocument;
use crate::step_site_settings::StepCheckout;
use crate::step_site_settings::continue_on_error_is_off;
use crate::step_site_settings::step_checkout;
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
    document: &ProjectDocument,
    owner: StepSequenceOwner<'_>,
    position: StepPosition<'_>,
    workspace_path: &str,
) -> CheckoutBeforeStep {
    if let StepSequenceOwner::Job { job, .. } = owner
        && static_condition(job.condition.as_ref()) == StaticCondition::ConstantFalse
    {
        return CheckoutBeforeStep::NoCheckoutStep;
    }
    let earlier_steps = document.numbers_of_steps_before(owner, position);
    let checkout_steps = document.checkout_steps();
    let earlier_checkouts = checkout_steps.with_numbers_in(&earlier_steps);
    let latest_holding = earlier_checkouts
        .iter()
        .rev()
        .find(|step| step.holds(workspace_path));
    let Some(latest) = latest_holding else {
        return if earlier_checkouts.is_empty() {
            CheckoutBeforeStep::NoCheckoutStep
        } else {
            CheckoutBeforeStep::Undetermined
        };
    };
    let races_another_checkout_of_its_group = latest.parallel_group.is_some_and(|group| {
        earlier_checkouts.iter().any(|other| {
            other.number != latest.number
                && other.parallel_group == Some(group)
                && other.holds(workspace_path)
        })
    });
    let races_an_earlier_background_checkout = checkout_steps
        .in_background_with_numbers_in(&(earlier_steps.start..latest.number))
        .any(|other| other.holds(workspace_path) && !other.is_waited_for_before(latest.number));
    let completes = latest.checkout.runs_and_completes
        && (!latest.checkout.in_background || latest.is_waited_for_before(earlier_steps.end));
    match &latest.checkout.directory {
        Some(directory)
            if latest.checkout.project_repository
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
#[derive(Debug, Clone, PartialEq, Eq)]
struct RunningCheckout {
    directory: Option<String>,
    project_repository: bool,
    in_background: bool,
    /// Whether the step runs under an absent or constant-true condition and fails the job on an
    /// error.
    runs_and_completes: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CheckoutStep {
    checkout: RunningCheckout,
    /// The number of the step in its document.
    number: usize,
    /// The span of the outermost `parallel` group around the step.
    parallel_group: Option<Span>,
    /// The number of the first later step of the sequence that waits for this background step.
    first_waiting_step: Option<usize>,
}

impl CheckoutStep {
    fn is_waited_for_before(&self, number: usize) -> bool {
        self.first_waiting_step
            .is_some_and(|waiting| waiting < number)
    }

    fn holds(&self, workspace_path: &str) -> bool {
        self.checkout
            .directory
            .as_deref()
            .is_none_or(|directory| directory_holds(directory, workspace_path))
    }
}

/// The checkout steps of a document in the order of their numbers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct CheckoutSteps {
    checkouts: Vec<CheckoutStep>,
    /// The positions of the background steps in `checkouts`.
    in_background: Vec<usize>,
}

impl CheckoutSteps {
    pub(crate) fn of(document: &ProjectDocument) -> Self {
        let mut checkouts = Vec::new();
        let mut first_number = 0;
        for sequence in document.model().into_iter().flat_map(step_sequences_of) {
            let found = checkouts_in_sequence(sequence, first_number);
            first_number += found.step_count;
            checkouts.extend(found.checkouts);
        }
        let in_background = checkouts
            .iter()
            .enumerate()
            .filter(|(_, step)| step.checkout.in_background)
            .map(|(position, _)| position)
            .collect();
        Self {
            checkouts,
            in_background,
        }
    }

    fn with_numbers_in(&self, steps: &Range<usize>) -> &[CheckoutStep] {
        &self.checkouts[positions_between(
            &self.checkouts,
            |checkout| checkout.number < steps.start,
            |checkout| checkout.number >= steps.end,
        )]
    }

    fn in_background_with_numbers_in(
        &self,
        steps: &Range<usize>,
    ) -> impl Iterator<Item = &CheckoutStep> {
        let positions = positions_between(
            &self.in_background,
            |position| self.checkouts[*position].number < steps.start,
            |position| self.checkouts[*position].number >= steps.end,
        );
        self.in_background[positions]
            .iter()
            .map(|position| &self.checkouts[*position])
    }
}

struct CheckoutsInSequence {
    step_count: usize,
    checkouts: Vec<CheckoutStep>,
}

/// `wait-all` waits for every earlier background step, and `wait` for the ones it names.
fn checkouts_in_sequence(sequence: StepSequence<'_>, first_number: usize) -> CheckoutsInSequence {
    let steps = steps_in_sequence(sequence.items);
    let parallel_groups = parallel_group_of_each_step(sequence.items);
    let mut checkouts = Vec::new();
    let mut next_wait_for_all = None;
    let mut next_wait_for_id: HashMap<&str, usize> = HashMap::new();
    for (index, step) in steps.iter().enumerate().rev() {
        let number = first_number + index;
        match &step.execution {
            StepExecution::WaitForAllBackgroundSteps(_) => next_wait_for_all = Some(number),
            StepExecution::WaitForBackgroundSteps(wait) => {
                if let Some(Templated::Literal(step_ids)) = &wait.step_ids {
                    for id in &step_ids.value {
                        next_wait_for_id.insert(&id.value, number);
                    }
                }
            }
            StepExecution::RunScript(_)
            | StepExecution::UsesAction(_)
            | StepExecution::CancelBackgroundStep(_)
            | StepExecution::Ambiguous(_)
            | StepExecution::Undetermined => {}
        }
        let first_waiting_step = step
            .id
            .as_ref()
            .and_then(|id| next_wait_for_id.get(id.value.as_str()).copied())
            .into_iter()
            .chain(next_wait_for_all)
            .min();
        checkouts.extend(running_checkout(step).map(|checkout| CheckoutStep {
            checkout,
            number,
            parallel_group: parallel_groups.get(index).copied().flatten(),
            first_waiting_step,
        }));
    }
    checkouts.reverse();
    CheckoutsInSequence {
        step_count: steps.len(),
        checkouts,
    }
}

fn running_checkout(step: &Step) -> Option<RunningCheckout> {
    let StepExecution::UsesAction(uses_step) = &step.execution else {
        return None;
    };
    let condition = static_condition(uses_step.condition.as_ref());
    if condition == StaticCondition::ConstantFalse {
        return None;
    }
    let (destination, project_repository) = match step_checkout(uses_step) {
        StepCheckout::NoCheckoutAction => return None,
        StepCheckout::ProjectRepository { path } => (Some(path), true),
        StepCheckout::OtherOrUndetermined { path } => (path, false),
    };
    let runs = matches!(
        condition,
        StaticCondition::Absent | StaticCondition::ConstantTrue
    );
    Some(RunningCheckout {
        directory: destination
            .as_deref()
            .and_then(checkout_directory_in_the_workspace),
        project_repository,
        in_background: uses_step
            .background
            .as_ref()
            .is_some_and(|background| background.value),
        runs_and_completes: runs && continue_on_error_is_off(step),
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
