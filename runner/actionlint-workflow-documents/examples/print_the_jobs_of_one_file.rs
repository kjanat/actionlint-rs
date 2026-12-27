use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_workflow_documents::document_reading::read_document;
use actionlint_workflow_documents::model::Document;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::JobKind;

const WORKFLOW_FILE: &str = "\
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v6
      - run: make
  deploy:
    needs: build
    uses: ./.github/workflows/deploy.yml
";

fn main() {
    print!("{}", jobs_of_the_workflow_file());
}

fn jobs_of_the_workflow_file() -> String {
    let source = SourceText::new(SourceId::new(0), "ci.yml", WORKFLOW_FILE)
        .expect("the workflow file is short");
    let reading = read_document(&source, DocumentKind::Workflow);
    let Some(Document::WorkflowFile(workflow)) = &reading.model else {
        panic!("the text is a workflow file");
    };
    let jobs = workflow.jobs.as_ref().expect("the workflow has jobs");
    jobs.jobs.iter().map(line_about).collect()
}

fn line_about(job: &Job) -> String {
    let what_the_job_does = match &job.kind {
        JobKind::StepRunning(step_running) => {
            let steps = step_running.steps.as_ref().expect("the job has steps");
            format!("runs {} steps", steps.items.len())
        }
        JobKind::ReusableWorkflowCall(call) => {
            let uses = call.uses.as_ref().expect("the job names a workflow");
            format!("calls {}", uses.text.value)
        }
    };
    format!("job {} {what_the_job_does}\n", job.id.value)
}

#[cfg(test)]
#[test]
fn one_job_runs_steps_and_one_calls_a_reusable_workflow() {
    similar_asserts::assert_eq!(
        actual: jobs_of_the_workflow_file(),
        expected: "\
job build runs 2 steps
job deploy calls ./.github/workflows/deploy.yml
"
    );
}
