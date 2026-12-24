use actionlint_source_text::{SourceId, SourceText, SourceTextTooLarge, Span};
use actionlint_workflow_documents::document_reading::read_document;
use actionlint_workflow_documents::model::{Document, DocumentKind, Job, JobKind};
use indoc::indoc;

const WORKFLOW_FILE: &str = indoc! {r#"
    on: push
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/checkout@v6
          - run: make
      deploy:
        needs: [build]
        uses: ./.github/workflows/deploy.yml
        colour: green
"#};

fn what_the_job_does(job: &Job) -> String {
    match &job.kind {
        JobKind::StepRunning(step_running) => {
            let step_count = step_running
                .steps
                .as_ref()
                .map_or(0, |steps| steps.items.len());
            format!("runs {step_count} steps")
        }
        JobKind::ReusableWorkflowCall(call) => match &call.uses {
            Some(uses) => format!("calls {}", uses.text.value),
            None => "calls no workflow".to_owned(),
        },
    }
}

fn main() -> Result<(), SourceTextTooLarge> {
    let source = SourceText::new(SourceId::new(0), ".github/workflows/ci.yml", WORKFLOW_FILE)?;
    let source_text_under = |span: Span| source.slice(span).unwrap_or_default();
    let reading = read_document(&source, DocumentKind::Workflow);

    for problem in &reading.yaml_syntax_problems {
        println!(
            "YAML syntax problem at `{}`: {:?}",
            source_text_under(problem.span),
            problem.kind
        );
    }
    for problem in &reading.template_problems {
        println!(
            "template problem at `{}`: {:?}",
            source_text_under(problem.span),
            problem.kind
        );
    }
    for problem in &reading.lowering_problems {
        println!(
            "problem at `{}`: {:?}",
            source_text_under(problem.span),
            problem.kind
        );
    }

    let Some(Document::WorkflowFile(workflow)) = &reading.model else {
        println!("GitHub reads no workflow from this file");
        return Ok(());
    };
    for job in workflow.jobs.iter().flat_map(|jobs| &jobs.jobs) {
        let needed_jobs: Vec<&str> = job
            .needs
            .iter()
            .flat_map(|needs| &needs.job_ids)
            .map(|needed| needed.value.as_str())
            .collect();
        println!(
            "job {} {}, needs [{}]",
            job.id.value,
            what_the_job_does(job),
            needed_jobs.join(", ")
        );
    }
    Ok(())
}
