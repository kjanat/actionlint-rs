use crate::model::ActionExecution;
use crate::model::Document;
use crate::model::JobKind;
use crate::model::Step;
use crate::model::StepSequence;
use crate::model::StepSequenceItem;
use crate::model::StepSequenceItems;
use crate::model::StepSequenceOwner;

impl<'model> StepSequenceOwner<'model> {
    pub fn step_sequence(self) -> Option<StepSequence<'model>> {
        let items = match self {
            Self::Job { job, .. } => match &job.kind {
                JobKind::StepRunning(step_running) => {
                    StepSequenceItems::WithParallelGroups(&step_running.steps.as_ref()?.items)
                }
                JobKind::ReusableWorkflowCall(_) => return None,
            },
            Self::CompositeAction { manifest } => match &manifest.runs.as_ref()?.execution {
                ActionExecution::Composite(composite) => {
                    StepSequenceItems::StepsOnly(&composite.steps.as_ref()?.value)
                }
                ActionExecution::JavaScript(_)
                | ActionExecution::Container(_)
                | ActionExecution::Plugin(_)
                | ActionExecution::Undetermined => return None,
            },
        };
        Some(StepSequence { owner: self, items })
    }
}

pub fn step_sequences_of(document: &Document) -> Vec<StepSequence<'_>> {
    match document {
        Document::WorkflowFile(workflow) => workflow
            .jobs
            .iter()
            .flat_map(|jobs| jobs.jobs.iter())
            .filter_map(|job| StepSequenceOwner::Job { workflow, job }.step_sequence())
            .collect(),
        Document::ActionManifestFile(manifest) => StepSequenceOwner::CompositeAction { manifest }
            .step_sequence()
            .into_iter()
            .collect(),
    }
}

pub fn steps_in_sequence<'model>(items: StepSequenceItems<'model>) -> Vec<&'model Step> {
    match items {
        StepSequenceItems::StepsOnly(steps) => steps.iter().collect(),
        StepSequenceItems::WithParallelGroups(items) => {
            let mut steps = Vec::new();
            collect_steps(items, &mut steps);
            steps
        }
    }
}

fn collect_steps<'model>(items: &'model [StepSequenceItem], steps: &mut Vec<&'model Step>) {
    for item in items {
        match item {
            StepSequenceItem::Step(step) => steps.push(step),
            StepSequenceItem::Parallel(parallel) => collect_steps(&parallel.steps, steps),
        }
    }
}
