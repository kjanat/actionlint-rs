use actionlint_workflow::model::Step;
use actionlint_workflow::model::StepExecution;
use actionlint_workflow::model::StepSequenceItem;
use actionlint_workflow::model::StepSequenceItems;
use actionlint_workflow::model::StepSequenceOwner;
use actionlint_workflow::model::step_sequences_of;
use actionlint_workflow::model::steps_in_sequence;

use crate::Project;
use crate::ProjectDocument;
use crate::StepReference;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StepPosition<'project> {
    Sequential {
        earlier: StepSequenceItems<'project>,
    },
    InsideParallelGroup {
        earlier_than_group: StepSequenceItems<'project>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepSite<'project> {
    pub document: &'project ProjectDocument,
    pub owner: StepSequenceOwner<'project>,
    pub step: &'project Step,
    pub position: StepPosition<'project>,
}

impl<'project> StepSite<'project> {
    pub(crate) fn defers_environment(&self) -> bool {
        let background = match &self.step.execution {
            StepExecution::RunScript(run) => run.background.as_ref(),
            StepExecution::UsesAction(action) => action.background.as_ref(),
            StepExecution::WaitForBackgroundSteps(_)
            | StepExecution::WaitForAllBackgroundSteps(_)
            | StepExecution::CancelBackgroundStep(_)
            | StepExecution::Ambiguous(_)
            | StepExecution::Undetermined => return false,
        };
        matches!(self.position, StepPosition::InsideParallelGroup { .. })
            || background.is_some_and(|setting| setting.value)
    }

    /// The runner looks up wait and cancel targets by their exact spelling.
    pub fn synchronization_target(&self, name: &str) -> Option<&'project Step> {
        self.document
            .earlier_steps_with_id(self.owner, self.position, name)
            .filter(|step| step.id.as_ref().is_some_and(|id| id.value == name))
            .last()
    }

    pub fn reference(&self) -> StepReference {
        StepReference {
            document: self.document.id(),
            step_span: self.step.span,
        }
    }
}

pub fn step_sites_of(project: &Project) -> Vec<StepSite<'_>> {
    let mut sites = index_step_sites(project);
    sites.sort_by_key(StepSite::reference);
    sites
}

pub(crate) fn index_step_sites(project: &Project) -> Vec<StepSite<'_>> {
    project
        .documents()
        .iter()
        .flat_map(step_sites_of_document)
        .collect()
}

fn step_sites_of_document(document: &ProjectDocument) -> Vec<StepSite<'_>> {
    let mut sites = Vec::new();
    {
        let Some(model) = document.model() else {
            return sites;
        };
        for sequence in step_sequences_of(model) {
            let mut add = |step, position| {
                insert_site(&mut sites, document, sequence.owner, step, position);
            };
            match sequence.items {
                StepSequenceItems::StepsOnly(steps) => {
                    for (index, step) in steps.iter().enumerate() {
                        let earlier = StepSequenceItems::StepsOnly(&steps[..index]);
                        add(step, StepPosition::Sequential { earlier });
                    }
                }
                StepSequenceItems::WithParallelGroups(items) => {
                    for (index, item) in items.iter().enumerate() {
                        let earlier = StepSequenceItems::WithParallelGroups(&items[..index]);
                        match item {
                            StepSequenceItem::Step(step) => {
                                add(step, StepPosition::Sequential { earlier });
                            }
                            StepSequenceItem::Parallel(parallel) => {
                                let nested = StepSequenceItems::WithParallelGroups(&parallel.steps);
                                for step in steps_in_sequence(nested) {
                                    add(
                                        step,
                                        StepPosition::InsideParallelGroup {
                                            earlier_than_group: earlier,
                                        },
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    sites
}

fn insert_site<'project>(
    sites: &mut Vec<StepSite<'project>>,
    document: &'project ProjectDocument,
    owner: StepSequenceOwner<'project>,
    step: &'project Step,
    position: StepPosition<'project>,
) {
    sites.push(StepSite {
        document,
        owner,
        step,
        position,
    });
}
