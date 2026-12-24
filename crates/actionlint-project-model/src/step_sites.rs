use actionlint_source_text::Span;
use actionlint_workflow_documents::model::{
    ActionExecution, JobKind, Step, StepSequenceItem, StepSequenceItems, StepSequenceOwner,
    step_sequences_of, steps_in_sequence,
};

use crate::{Project, ProjectDocument, StepReference};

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

impl StepSite<'_> {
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

pub fn step_site_at(document: &ProjectDocument, step_span: Span) -> Option<StepSite<'_>> {
    step_sites_of_document(document)
        .into_iter()
        .find(|site| site.step.span == step_span)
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
                                let mut nested = Vec::new();
                                collect_nested_steps(&parallel.steps, &mut nested);
                                for step in nested {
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

fn collect_nested_steps<'model>(items: &'model [StepSequenceItem], steps: &mut Vec<&'model Step>) {
    for item in items {
        match item {
            StepSequenceItem::Step(step) => steps.push(step),
            StepSequenceItem::Parallel(parallel) => collect_nested_steps(&parallel.steps, steps),
        }
    }
}

pub fn steps_of_sequence_owner<'model>(owner: StepSequenceOwner<'model>) -> Vec<&'model Step> {
    let items = match owner {
        StepSequenceOwner::Job { job, .. } => match &job.kind {
            JobKind::StepRunning(step_running) => step_running
                .steps
                .as_ref()
                .map(|steps| StepSequenceItems::WithParallelGroups(&steps.items)),
            JobKind::ReusableWorkflowCall(_) => None,
        },
        StepSequenceOwner::CompositeAction { manifest } => {
            match manifest.runs.as_ref().map(|runs| &runs.execution) {
                Some(ActionExecution::Composite(composite)) => composite
                    .steps
                    .as_ref()
                    .map(|steps| StepSequenceItems::StepsOnly(&steps.value)),
                Some(
                    ActionExecution::JavaScript(_)
                    | ActionExecution::Container(_)
                    | ActionExecution::Plugin(_)
                    | ActionExecution::Undetermined,
                )
                | None => None,
            }
        }
    };
    items.map(steps_in_sequence).unwrap_or_default()
}
