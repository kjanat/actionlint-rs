use std::collections::HashMap;

use actionlint_project_model::{Project, ProjectDocument, StepReference, step_sequences_of};
use actionlint_workflow_model::{Step, StepSequenceItem, StepSequenceItems, StepSequenceOwner};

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

pub(crate) fn index_step_sites(project: &Project) -> HashMap<StepReference, StepSite<'_>> {
    let mut sites = HashMap::new();
    for document in project.documents() {
        let Some(model) = document.model() else {
            continue;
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
    sites: &mut HashMap<StepReference, StepSite<'project>>,
    document: &'project ProjectDocument,
    owner: StepSequenceOwner<'project>,
    step: &'project Step,
    position: StepPosition<'project>,
) {
    let site = StepSite {
        document,
        owner,
        step,
        position,
    };
    sites.insert(site.reference(), site);
}

fn collect_nested_steps<'model>(items: &'model [StepSequenceItem], steps: &mut Vec<&'model Step>) {
    for item in items {
        match item {
            StepSequenceItem::Step(step) => steps.push(step),
            StepSequenceItem::Parallel(parallel) => collect_nested_steps(&parallel.steps, steps),
        }
    }
}
