use actionlint_workflow_model::{
    ActionExecution, Document, JobKind, Step, StepSequence, StepSequenceItem, StepSequenceItems,
    StepSequenceOwner,
};

pub fn step_sequences_of(document: &Document) -> Vec<StepSequence<'_>> {
    match document {
        Document::WorkflowFile(workflow) => workflow
            .jobs
            .iter()
            .flat_map(|jobs| jobs.jobs.iter())
            .filter_map(|job| match &job.kind {
                JobKind::StepRunning(step_running) => {
                    step_running.steps.as_ref().map(|steps| StepSequence {
                        owner: StepSequenceOwner::Job { workflow, job },
                        items: StepSequenceItems::WithParallelGroups(&steps.items),
                    })
                }
                JobKind::ReusableWorkflowCall(_) => None,
            })
            .collect(),
        Document::ActionManifestFile(manifest) => manifest
            .runs
            .iter()
            .filter_map(|runs| match &runs.execution {
                ActionExecution::Composite(composite) => {
                    composite.steps.as_ref().map(|steps| StepSequence {
                        owner: StepSequenceOwner::CompositeAction { manifest },
                        items: StepSequenceItems::StepsOnly(&steps.value),
                    })
                }
                ActionExecution::JavaScript(_)
                | ActionExecution::Container(_)
                | ActionExecution::Plugin(_)
                | ActionExecution::Undetermined => None,
            })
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
