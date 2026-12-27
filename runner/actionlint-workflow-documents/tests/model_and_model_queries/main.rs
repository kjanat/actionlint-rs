mod distinct_raw_values;
mod job_graph;
mod matrix_domains;
mod matrix_filter;
mod questions_about_one_model_value;
mod runner_knowledge;
mod scheduled_job_runners;
mod source_values;
mod static_conditions;
mod step_execution_candidates;
mod text_source_maps;

use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_workflow_documents::document_reading::read_document;
use actionlint_workflow_documents::model::ActionManifest;
use actionlint_workflow_documents::model::Document;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model::Workflow;

fn lowered_workflow(text: &str) -> Workflow {
    let source = SourceText::new(SourceId::new(0), "workflow.yml", text).unwrap();
    match read_document(&source, DocumentKind::Workflow).model {
        Some(Document::WorkflowFile(workflow)) => workflow,
        model @ (Some(Document::ActionManifestFile(_)) | None) => panic!("{model:?}"),
    }
}

fn lowered_action_manifest(text: &str) -> ActionManifest {
    let source = SourceText::new(SourceId::new(0), "action.yml", text).unwrap();
    match read_document(&source, DocumentKind::ActionManifest).model {
        Some(Document::ActionManifestFile(manifest)) => manifest,
        model @ (Some(Document::WorkflowFile(_)) | None) => panic!("{model:?}"),
    }
}
