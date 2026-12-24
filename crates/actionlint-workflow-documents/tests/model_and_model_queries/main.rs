mod matrix_domains;
mod runner_knowledge;
mod scheduled_job_runners;
mod source_values;
mod static_conditions;
mod step_execution_candidates;
mod text_source_maps;

use actionlint_source_text::{SourceId, SourceText};
use actionlint_workflow_documents::file_dialects::WORKFLOW_DIALECT;
use actionlint_workflow_documents::lowering::lower_workflow;
use actionlint_workflow_documents::model::Workflow;
use actionlint_workflow_documents::template_tree::read_template_tree;
use actionlint_yaml_syntax::parse_yaml;

fn lowered_workflow(text: &str) -> Workflow {
    let source = SourceText::new(SourceId::new(0), "workflow.yml", text).unwrap();
    let stream = parse_yaml(&source);
    lower_workflow(
        &read_template_tree(
            &stream.documents[0],
            WORKFLOW_DIALECT.template_nesting_depth_limit.value,
        ),
        &stream.syntax_problems,
    )
    .value
    .unwrap()
}
