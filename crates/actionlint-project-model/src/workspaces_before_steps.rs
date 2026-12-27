use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use actionlint_diagnostics::source_text::Span;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepSequenceItem;
use actionlint_workflow_documents::model::StepSequenceItems;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::UsesReference;
use actionlint_workflow_documents::model_queries::StaticCondition;
use actionlint_workflow_documents::model_queries::static_condition;

use crate::DocumentId;
use crate::inherited_environment::EnvironmentBlock;
use crate::inherited_environment::InheritedEnvironment;
use crate::project_call_graph::StepSequenceInvocation;
use crate::step_site_settings::WorkspaceCheckout;
use crate::step_site_settings::checks_out_project_repository_unmodified;
use crate::step_site_settings::continue_on_error_is_off;
use crate::step_sites::StepPosition;
use crate::step_sites::StepSite;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum EnvironmentAroundSteps {
    LeavesGitCheckoutAsWritten,
    MayAlterGitCheckout,
}

/// One step sequence with every value of an invocation that decides the workspace of its steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct StartedStepSequence {
    document: DocumentId,
    /// The id of the job that holds the steps. The steps of a composite action have none.
    job_id: Option<Span>,
    workspace_at_start: WorkspaceCheckout,
    environment: EnvironmentAroundSteps,
}

/// What the workspace holds before each item of the step sequences of a project.
#[derive(Debug, Default)]
pub(crate) struct WorkspacesBeforeSteps {
    after_each_item: RefCell<HashMap<StartedStepSequence, Vec<WorkspaceCheckout>>>,
}

impl WorkspacesBeforeSteps {
    pub(crate) fn workspace_before(
        &self,
        site: &StepSite<'_>,
        invocation: &StepSequenceInvocation<'_>,
    ) -> WorkspaceCheckout {
        let StepPosition::Sequential { earlier } = site.position else {
            return WorkspaceCheckout::Undetermined;
        };
        let environment = if invocation.environment.may_alter_git_checkout() {
            EnvironmentAroundSteps::MayAlterGitCheckout
        } else {
            EnvironmentAroundSteps::LeavesGitCheckoutAsWritten
        };
        let started = StartedStepSequence {
            document: site.document.id(),
            job_id: match site.owner {
                StepSequenceOwner::Job { job, .. } => Some(job.id.span),
                StepSequenceOwner::CompositeAction { .. } => None,
            },
            workspace_at_start: invocation.workspace_at_start,
            environment,
        };
        let earlier_items = match earlier {
            StepSequenceItems::StepsOnly(steps) => steps.len(),
            StepSequenceItems::WithParallelGroups(items) => items.len(),
        };
        let Some(last_earlier_item) = earlier_items.checked_sub(1) else {
            return started.workspace_at_start;
        };
        let mut after_each_item = self.after_each_item.borrow_mut();
        let known = after_each_item.entry(started).or_default();
        if let Some(workspace) = known.get(last_earlier_item) {
            return *workspace;
        }
        let mut workspace = known.last().copied().unwrap_or(started.workspace_at_start);
        for item in known.len()..earlier_items {
            workspace = match earlier {
                StepSequenceItems::StepsOnly(steps) => {
                    workspace_after(&steps[item], workspace, environment)
                }
                StepSequenceItems::WithParallelGroups(items) => match &items[item] {
                    StepSequenceItem::Step(step) => workspace_after(step, workspace, environment),
                    StepSequenceItem::Parallel(_) => WorkspaceCheckout::Undetermined,
                },
            };
            known.push(workspace);
        }
        workspace
    }

    pub(crate) fn workspace_when_caller_runs(
        &self,
        caller: &StepSite<'_>,
        caller_invocation: &StepSequenceInvocation<'_>,
    ) -> WorkspaceCheckout {
        let StepExecution::UsesAction(uses_step) = &caller.step.execution else {
            return WorkspaceCheckout::Undetermined;
        };
        let skipped =
            static_condition(uses_step.condition.as_ref()) == StaticCondition::ConstantFalse;
        let in_background = uses_step
            .background
            .as_ref()
            .is_some_and(|background| background.value);
        if skipped || in_background {
            return WorkspaceCheckout::Undetermined;
        }
        self.workspace_before(caller, caller_invocation)
    }
}

fn workspace_after(
    step: &Step,
    workspace: WorkspaceCheckout,
    environment: EnvironmentAroundSteps,
) -> WorkspaceCheckout {
    let (condition, background) = match &step.execution {
        StepExecution::RunScript(run) => (run.condition.as_ref(), run.background.as_ref()),
        StepExecution::UsesAction(uses_step) => {
            (uses_step.condition.as_ref(), uses_step.background.as_ref())
        }
        StepExecution::WaitForBackgroundSteps(_)
        | StepExecution::WaitForAllBackgroundSteps(_)
        | StepExecution::CancelBackgroundStep(_) => return workspace,
        StepExecution::Ambiguous(_) | StepExecution::Undetermined => {
            return WorkspaceCheckout::Undetermined;
        }
    };
    if workspace == WorkspaceCheckout::NothingCheckedOut
        && let StepExecution::UsesAction(uses_step) = &step.execution
        && uses_step
            .uses
            .as_ref()
            .is_some_and(|uses| matches!(uses.reference, UsesReference::Workspace { .. }))
    {
        // The runner finds no action in an empty workspace and runs no code of the step.
        return WorkspaceCheckout::NothingCheckedOut;
    }
    let condition = static_condition(condition);
    if condition == StaticCondition::ConstantFalse {
        return workspace;
    }
    if background.is_some_and(|background| background.value) {
        return WorkspaceCheckout::Undetermined;
    }
    let StepExecution::UsesAction(uses_step) = &step.execution else {
        return WorkspaceCheckout::Undetermined;
    };
    let completes = matches!(
        condition,
        StaticCondition::Absent | StaticCondition::ConstantTrue
    ) && continue_on_error_is_off(step);
    let own_environment = InheritedEnvironment::Known {
        blocks: step
            .environment_variables()
            .map(|variables| Rc::new(EnvironmentBlock::new(variables)))
            .into_iter()
            .collect(),
    };
    let unmodified_checkout = workspace != WorkspaceCheckout::Undetermined
        && completes
        && checks_out_project_repository_unmodified(uses_step)
        && environment == EnvironmentAroundSteps::LeavesGitCheckoutAsWritten
        && !own_environment.may_alter_git_checkout();
    if unmodified_checkout {
        WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository
    } else {
        WorkspaceCheckout::Undetermined
    }
}
